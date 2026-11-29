#!/usr/bin/env python3
"""Independent visual/pixel oracle for blind verification.

Uses ONLY `/opt/blind-oracle/bin/grim` for guest captures (never PATH `grim`).
Includes a pure Python stdlib PNG decoder (`zlib`/`struct`) with optional Pillow fast path.
"""

from __future__ import annotations

import argparse
import json
import math
import os
from pathlib import Path
import struct
import subprocess
import sys
import time
from typing import Any
import zlib

BLIND_GRIM = "/opt/blind-oracle/bin/grim"
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"

try:
    from PIL import Image as _PILImage  # type: ignore
except ImportError:
    _PILImage = None


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def _unfilter_scanline(filt: int, row: bytes, prev: bytes, bpp: int) -> bytearray:
    n = len(row)
    out = bytearray(n)
    if filt == 0:
        out[:] = row
    elif filt == 1:
        for i in range(n):
            left = out[i - bpp] if i >= bpp else 0
            out[i] = (row[i] + left) & 0xFF
    elif filt == 2:
        for i in range(n):
            out[i] = (row[i] + prev[i]) & 0xFF
    elif filt == 3:
        for i in range(n):
            left = out[i - bpp] if i >= bpp else 0
            out[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
    elif filt == 4:
        for i in range(n):
            left = out[i - bpp] if i >= bpp else 0
            up = prev[i]
            up_left = prev[i - bpp] if i >= bpp else 0
            out[i] = (row[i] + _paeth(left, up, up_left)) & 0xFF
    else:
        raise ValueError(f"Unsupported PNG filter {filt}")
    return out


def decode_png_stdlib(png_path: str | Path) -> tuple[int, int, list[tuple[int, int, int]]]:
    """Pure Python stdlib PNG decoder returning `(width, height, rgb_pixels)`."""
    raw = Path(png_path).read_bytes()
    if len(raw) < 33 or raw[:8] != PNG_MAGIC:
        raise ValueError(f"Not a valid PNG: {png_path}")

    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    idat_chunks: list[bytes] = []
    palette: list[tuple[int, int, int]] = []

    while pos + 8 <= len(raw):
        (length,) = struct.unpack_from(">I", raw, pos)
        ctype = raw[pos + 4 : pos + 8]
        data_start = pos + 8
        data_end = data_start + length
        if data_end + 4 > len(raw):
            raise ValueError(f"Truncated PNG chunk {ctype!r}: {png_path}")
        cdata = raw[data_start:data_end]
        pos = data_end + 4
        if ctype == b"IHDR":
            width, height, bit_depth, color_type, comp, flt, interlace = struct.unpack(">IIBBBBB", cdata)
            if comp != 0 or flt != 0:
                raise ValueError("Unsupported PNG compression/filter method")
        elif ctype == b"PLTE":
            palette = [(cdata[i], cdata[i + 1], cdata[i + 2]) for i in range(0, len(cdata) - 2, 3)]
        elif ctype == b"IDAT":
            idat_chunks.append(cdata)
        elif ctype == b"IEND":
            break

    if width <= 0 or height <= 0:
        raise ValueError(f"Invalid PNG dimensions {width}x{height}")
    if interlace != 0:
        raise ValueError("Interlaced PNG requires Pillow fallback")

    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(color_type)
    if channels is None:
        raise ValueError(f"Unsupported PNG color_type={color_type}")
    if bit_depth not in (8, 16):
        raise ValueError(f"Unsupported PNG bit_depth={bit_depth}")

    step_bytes = 2 if bit_depth == 16 else 1
    bpp = channels * step_bytes
    stride = width * bpp
    decompressed = zlib.decompress(b"".join(idat_chunks))
    expected_len = height * (1 + stride)
    if len(decompressed) < expected_len:
        raise ValueError(f"Truncated PNG IDAT stream: {len(decompressed)} < {expected_len}")

    prev = bytes(stride)
    pixels: list[tuple[int, int, int]] = []
    idx = 0
    for _ in range(height):
        filt = decompressed[idx]
        idx += 1
        row_raw = decompressed[idx : idx + stride]
        idx += stride
        row = _unfilter_scanline(filt, row_raw, prev, bpp)
        prev = bytes(row)
        if color_type == 2 and bit_depth == 8:
            for x in range(0, stride, 3):
                pixels.append((row[x], row[x + 1], row[x + 2]))
        elif color_type == 6 and bit_depth == 8:
            for x in range(0, stride, 4):
                pixels.append((row[x], row[x + 1], row[x + 2]))
        elif color_type == 0:
            for x in range(0, stride, step_bytes):
                g = row[x]
                pixels.append((g, g, g))
        elif color_type == 4:
            for x in range(0, stride, 2 * step_bytes):
                g = row[x]
                pixels.append((g, g, g))
        elif color_type == 3:
            for x in range(stride):
                pixels.append(palette[row[x]] if row[x] < len(palette) else (0, 0, 0))
        else:
            for x in range(0, stride, bpp):
                pixels.append((row[x], row[x + step_bytes], row[x + 2 * step_bytes]))
    return width, height, pixels


def decode_png(png_path: str | Path, *, force_stdlib: bool = False) -> tuple[int, int, list[tuple[int, int, int]]]:
    """Decode PNG into `(width, height, list[(r, g, b)])`."""
    if not force_stdlib and _PILImage is not None:
        with _PILImage.open(png_path) as im:
            rgb = im.convert("RGB")
            w, h = rgb.size
            return w, h, list(rgb.getdata())
    return decode_png_stdlib(png_path)


def encode_png_rgb(out_path: str | Path, width: int, height: int, rgb_pixels: list[tuple[int, int, int]], compress_level: int = 6) -> None:
    """Write an 8-bit RGB PNG using pure Python stdlib."""
    def chunk(ctype: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(ctype + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + ctype + data + struct.pack(">I", crc)

    raw = bytearray()
    for y in range(height):
        raw.append(0)
        row_start = y * width
        for r, g, b in rgb_pixels[row_start : row_start + width]:
            raw.extend((r & 0xFF, g & 0xFF, b & 0xFF))
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=compress_level)
    Path(out_path).write_bytes(PNG_MAGIC + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b""))


def image_dimensions(png: str | Path) -> tuple[int, int]:
    """Return `(width, height)` from PNG IHDR."""
    raw = Path(png).read_bytes()
    if len(raw) < 24 or raw[:8] != PNG_MAGIC or raw[12:16] != b"IHDR":
        raise ValueError(f"Invalid PNG header: {png}")
    w, h = struct.unpack(">II", raw[16:24])
    return int(w), int(h)


def _crop_pixels(
    width: int,
    height: int,
    pixels: list[tuple[int, int, int]],
    box: tuple[int, int, int, int] | None,
) -> tuple[int, int, list[tuple[int, int, int]]]:
    if box is None:
        return width, height, pixels
    bx, by, bw, bh = box
    x0 = max(0, min(width, int(bx)))
    y0 = max(0, min(height, int(by)))
    x1 = max(x0, min(width, int(bx + bw)))
    y1 = max(y0, min(height, int(by + bh)))
    if x1 <= x0 or y1 <= y0:
        raise ValueError(f"Empty crop box {box} for {width}x{height} image")
    cropped: list[tuple[int, int, int]] = []
    for y in range(y0, y1):
        row = y * width
        cropped.extend(pixels[row + x0 : row + x1])
    return x1 - x0, y1 - y0, cropped


def mean_rgb(png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
    """Return `(mean_r, mean_g, mean_b)` inside optional `box=(x, y, w, h)`."""
    w, h, px = decode_png(png)
    _, _, sub = _crop_pixels(w, h, px, box)
    n = len(sub)
    sr = sum(p[0] for p in sub)
    sg = sum(p[1] for p in sub)
    sb = sum(p[2] for p in sub)
    return (sr / n, sg / n, sb / n)


def assert_red_not_swapped(png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
    """Fail if red channel is swapped or missing (`mean(R) > 170 and mean(B) < 70`)."""
    r, g, b = mean_rgb(png, box)
    if not (r > 170.0 and b < 70.0):
        raise AssertionError(f"Red channel swap/mismatch: mean RGB=({r:.1f}, {g:.1f}, {b:.1f})")
    return (r, g, b)


def assert_blue_not_swapped(png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
    """Fail if blue channel is swapped or missing (`mean(B) > 170 and mean(R) < 70`)."""
    r, g, b = mean_rgb(png, box)
    if not (b > 170.0 and r < 70.0):
        raise AssertionError(f"Blue channel swap/mismatch: mean RGB=({r:.1f}, {g:.1f}, {b:.1f})")
    return (r, g, b)


def assert_green_not_swapped(png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
    """Fail if green channel is swapped or missing (`mean(G) > 170 and mean(R) < 70 and mean(B) < 70`)."""
    r, g, b = mean_rgb(png, box)
    if not (g > 170.0 and r < 70.0 and b < 70.0):
        raise AssertionError(f"Green channel swap/mismatch: mean RGB=({r:.1f}, {g:.1f}, {b:.1f})")
    return (r, g, b)


def variance(png: str | Path, box: tuple[int, int, int, int] | None = None) -> float:
    """Mean per-channel RGB variance inside `box`."""
    w, h, px = decode_png(png)
    _, _, sub = _crop_pixels(w, h, px, box)
    n = len(sub)
    mr = sum(p[0] for p in sub) / n
    mg = sum(p[1] for p in sub) / n
    mb = sum(p[2] for p in sub) / n
    vr = sum((p[0] - mr) ** 2 for p in sub) / n
    vg = sum((p[1] - mg) ** 2 for p in sub) / n
    vb = sum((p[2] - mb) ** 2 for p in sub) / n
    return (vr + vg + vb) / 3.0


def pixel_diff_ratio(
    png_a: str | Path,
    png_b: str | Path,
    box: tuple[int, int, int, int] | None = None,
    threshold: int = 2,
) -> float:
    """Fraction of pixels differing by more than `threshold` in any RGB channel."""
    wa, ha, pa = decode_png(png_a)
    wb, hb, pb = decode_png(png_b)
    _, _, sa = _crop_pixels(wa, ha, pa, box)
    _, _, sb = _crop_pixels(wb, hb, pb, box)
    if len(sa) != len(sb):
        return 1.0
    diff = sum(
        1
        for (r1, g1, b1), (r2, g2, b2) in zip(sa, sb)
        if abs(r1 - r2) > threshold or abs(g1 - g2) > threshold or abs(b1 - b2) > threshold
    )
    return diff / len(sa)


def tofu_check(
    rendered_png: str | Path,
    before_png: str | Path,
    tofu_ref_png: str | Path,
    box: tuple[int, int, int, int] | None = None,
) -> tuple[bool, str]:
    """Detect blank renders or U+FFFD tofu replacement glyph fallback."""
    var = variance(rendered_png, box)
    if var == 0.0:
        return (False, "Blank render (pixel variance == 0)")
    d_before = pixel_diff_ratio(rendered_png, before_png, box)
    if d_before < 0.001:
        return (False, f"No visible render change vs before state (diff_ratio={d_before:.6f} < 0.001)")
    d_tofu = pixel_diff_ratio(rendered_png, tofu_ref_png, box)
    if d_tofu < 0.002:
        return (False, f"Rendered output matches U+FFFD tofu reference (diff_ratio={d_tofu:.6f} < 0.002)")
    return (True, "OK")


def _to_rgb_tuple(color: tuple[float, float, float] | str) -> tuple[float, float, float]:
    if isinstance(color, str):
        c = color.lstrip("#")
        if len(c) not in (6, 8):
            raise ValueError(f"Invalid hex color: {color}")
        return (float(int(c[0:2], 16)), float(int(c[2:4], 16)), float(int(c[4:6], 16)))
    return (float(color[0]), float(color[1]), float(color[2]))


def wcag_contrast(rgb1: tuple[float, float, float] | str, rgb2: tuple[float, float, float] | str) -> float:
    """WCAG 2.1 relative luminance contrast ratio."""
    def rel_lum(rgb: tuple[float, float, float]) -> float:
        lin = []
        for ch in rgb:
            s = max(0.0, min(1.0, ch / 255.0))
            lin.append(s / 12.92 if s <= 0.04045 else ((s + 0.055) / 1.055) ** 2.4)
        return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]

    l1 = rel_lum(_to_rgb_tuple(rgb1))
    l2 = rel_lum(_to_rgb_tuple(rgb2))
    hi, lo = max(l1, l2), min(l1, l2)
    return (hi + 0.05) / (lo + 0.05)


def _edge_energy(w: int, h: int, px: list[tuple[int, int, int]]) -> tuple[float, float]:
    """Return `(mean_1px_gradient, rgb_std_dev)` inside cropped pixel buffer."""
    if w < 2 or h < 2:
        return 0.0, 0.0
    grad_sum = 0.0
    count = 0
    for y in range(1, h):
        row = y * w
        prev_row = (y - 1) * w
        for x in range(1, w):
            c = px[row + x]
            left = px[row + x - 1]
            up = px[prev_row + x]
            gx = abs(c[0] - left[0]) + abs(c[1] - left[1]) + abs(c[2] - left[2])
            gy = abs(c[0] - up[0]) + abs(c[1] - up[1]) + abs(c[2] - up[2])
            grad_sum += (gx + gy) / 6.0
            count += 1
    mean_grad = grad_sum / max(1, count)
    n = len(px)
    mr = sum(p[0] for p in px) / n
    mg = sum(p[1] for p in px) / n
    mb = sum(p[2] for p in px) / n
    var = sum((p[0] - mr) ** 2 + (p[1] - mg) ** 2 + (p[2] - mb) ** 2 for p in px) / (3.0 * n)
    return mean_grad, math.sqrt(var)


def blur_destroyed_detail(
    before_png: str | Path,
    after_png: str | Path,
    box: tuple[int, int, int, int] | None = None,
) -> tuple[bool, str]:
    """Verify Blur/Pixelate truly destroyed high-frequency edge detail inside `box`.

    Rejects both unblurred pixels and uniform translucent tinting (where 1px edges scale
    proportionally with overall standard deviation).
    """
    wb, hb, pb = decode_png(before_png)
    wa, ha, pa = decode_png(after_png)
    cw_b, ch_b, sb = _crop_pixels(wb, hb, pb, box)
    cw_a, ch_a, sa = _crop_pixels(wa, ha, pa, box)
    g_before, std_before = _edge_energy(cw_b, ch_b, sb)
    g_after, std_after = _edge_energy(cw_a, ch_a, sa)
    if g_before < 5.0:
        return (False, f"Before image lacks measurable edge detail (grad={g_before:.2f})")
    diff = pixel_diff_ratio(before_png, after_png, box)
    if diff < 0.05:
        return (False, f"Region pixels barely changed after blur/pixelate (diff_ratio={diff:.3f})")

    grad_ratio = g_after / g_before
    sharp_before = g_before / max(1e-6, std_before)
    sharp_after = g_after / max(1e-6, std_after) if std_after > 1e-3 else 0.0
    sharp_ratio = sharp_after / max(1e-6, sharp_before)

    # Pure uniform alpha dimming scales both g and std equally -> sharp_ratio ~ 1.0 and grad_ratio >= 0.45.
    # Real blur collapses high-freq 1px gradient relative to macro variance (or kills >= 65% edge energy).
    # Real pixelation drops interior 1px gradients to near 0 -> grad_ratio < 0.35 and sharp_ratio < 0.55.
    if grad_ratio <= 0.35:
        return (True, "OK")
    if grad_ratio <= 0.65 and sharp_ratio <= 0.72:
        return (True, "OK")
    return (
        False,
        f"Edge detail not destroyed (grad_before={g_before:.2f}, grad_after={g_after:.2f}, "
        f"grad_ratio={grad_ratio:.2f}, sharp_ratio={sharp_ratio:.2f})",
    )


def mean_saturation(png: str | Path, box: tuple[int, int, int, int] | None = None) -> float:
    """Mean HSV saturation [0.0..1.0] inside optional `box`."""
    w, h, px = decode_png(png)
    _, _, sub = _crop_pixels(w, h, px, box)
    total = 0.0
    for r, g, b in sub:
        mx = max(r, g, b)
        if mx > 0:
            total += (mx - min(r, g, b)) / mx
    return total / len(sub)


def capture(out_path: str, region: tuple[int, int, int, int] | None = None) -> str:
    """Capture screen/region inside guest using ONLY `/opt/blind-oracle/bin/grim`."""
    if not Path(BLIND_GRIM).is_file():
        raise FileNotFoundError(f"Missing blind oracle tool: {BLIND_GRIM}")
    Path(out_path).parent.mkdir(parents=True, exist_ok=True)
    cmd = [BLIND_GRIM]
    if region is not None:
        x, y, w, h = region
        cmd.extend(["-g", f"{int(x)},{int(y)} {int(w)}x{int(h)}"])
    cmd.append(out_path)
    subprocess.run(cmd, check=True, capture_output=True, text=True, timeout=10)
    image_dimensions(out_path)
    return out_path


def capture_burst(
    out_dir: str,
    count: int = 8,
    interval_ms: int = 45,
    region: tuple[int, int, int, int] | None = None,
) -> list[str]:
    """Capture `count` PNG frames in a single process to observe sub-second animation."""
    if not Path(BLIND_GRIM).is_file():
        raise FileNotFoundError(f"Missing blind oracle tool: {BLIND_GRIM}")
    d = Path(out_dir)
    d.mkdir(parents=True, exist_ok=True)
    paths: list[str] = []
    start = time.monotonic()
    for i in range(count):
        target = start + (i * interval_ms) / 1000.0
        now = time.monotonic()
        if target > now:
            time.sleep(target - now)
        fp = str(d / f"burst_{i:02d}.png")
        capture(fp, region=region)
        paths.append(fp)
    return paths


class VisualOracle:
    """Host-side wrapper driving `/opt/blind-oracle/bin/grim` on guest and analyzing pulled PNGs."""

    def __init__(self, ctx: Any) -> None:
        self._ctx = ctx
        self._local_tmp = Path(ctx.tmp_captures_dir)
        self._local_tmp.mkdir(parents=True, exist_ok=True)
        self._seq = 0

    def _next_local(self, name: str = "cap.png") -> str:
        self._seq += 1
        return str(self._local_tmp / f"{self._seq:04d}_{name}")

    def capture(self, out_path: str, region: tuple[int, int, int, int] | None = None) -> str:
        guest_tmp = f"/tmp/kaze-blind-cap-{os.getpid()}-{self._seq}.png"
        self._seq += 1
        payload = {"fn": "capture", "out_path": guest_tmp, "region": list(region) if region else None}
        res = self._ctx.in_session(
            "python3 ~/kaze-dots/tests/blind_all/harness/oracle_visual.py --rpc",
            timeout=20,
            input_bytes=json.dumps(payload).encode("utf-8"),
        )
        if res.rc != 0:
            raise RuntimeError(f"oracle_visual capture failed: {res.stderr.strip() or res.stdout.strip()}")
        out = json.loads(res.stdout)
        if not out.get("ok"):
            raise RuntimeError(out.get("error", "capture RPC error"))
        Path(out_path).parent.mkdir(parents=True, exist_ok=True)
        self._ctx.pull_file(guest_tmp, out_path)
        self._ctx.guest_exec(f"rm -f {guest_tmp}")
        image_dimensions(out_path)
        return out_path

    def capture_burst(
        self,
        out_dir: str,
        count: int = 8,
        interval_ms: int = 45,
        region: tuple[int, int, int, int] | None = None,
    ) -> list[str]:
        guest_dir = f"/tmp/kaze-blind-burst-{os.getpid()}-{self._seq}"
        self._seq += 1
        payload = {
            "fn": "capture_burst",
            "out_dir": guest_dir,
            "count": count,
            "interval_ms": interval_ms,
            "region": list(region) if region else None,
        }
        res = self._ctx.in_session(
            "python3 ~/kaze-dots/tests/blind_all/harness/oracle_visual.py --rpc",
            timeout=max(20.0, (count * interval_ms) / 1000.0 + 15.0),
            input_bytes=json.dumps(payload).encode("utf-8"),
        )
        if res.rc != 0:
            raise RuntimeError(f"oracle_visual burst failed: {res.stderr.strip() or res.stdout.strip()}")
        out = json.loads(res.stdout)
        if not out.get("ok"):
            raise RuntimeError(out.get("error", "burst RPC error"))
        local_dir = Path(out_dir)
        local_dir.mkdir(parents=True, exist_ok=True)
        local_files: list[str] = []
        for gpath in out["result"]:
            lp = str(local_dir / Path(gpath).name)
            self._ctx.pull_file(gpath, lp)
            local_files.append(lp)
        self._ctx.guest_exec(f"rm -rf {guest_dir}")
        return local_files

    def image_dimensions(self, png: str | Path) -> tuple[int, int]:
        return image_dimensions(png)

    def mean_rgb(self, png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
        return mean_rgb(png, box)

    def assert_red_not_swapped(self, png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
        return assert_red_not_swapped(png, box)

    def assert_blue_not_swapped(self, png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
        return assert_blue_not_swapped(png, box)

    def assert_green_not_swapped(self, png: str | Path, box: tuple[int, int, int, int] | None = None) -> tuple[float, float, float]:
        return assert_green_not_swapped(png, box)

    def variance(self, png: str | Path, box: tuple[int, int, int, int] | None = None) -> float:
        return variance(png, box)

    def pixel_diff_ratio(
        self,
        png_a: str | Path,
        png_b: str | Path,
        box: tuple[int, int, int, int] | None = None,
        threshold: int = 2,
    ) -> float:
        return pixel_diff_ratio(png_a, png_b, box, threshold=threshold)

    def tofu_check(
        self,
        rendered_png: str | Path,
        before_png: str | Path,
        tofu_ref_png: str | Path,
        box: tuple[int, int, int, int] | None = None,
    ) -> tuple[bool, str]:
        return tofu_check(rendered_png, before_png, tofu_ref_png, box)

    def wcag_contrast(self, rgb1: tuple[float, float, float] | str, rgb2: tuple[float, float, float] | str) -> float:
        return wcag_contrast(rgb1, rgb2)

    def blur_destroyed_detail(
        self,
        before_png: str | Path,
        after_png: str | Path,
        box: tuple[int, int, int, int] | None = None,
    ) -> tuple[bool, str]:
        return blur_destroyed_detail(before_png, after_png, box)

    def mean_saturation(self, png: str | Path, box: tuple[int, int, int, int] | None = None) -> float:
        return mean_saturation(png, box)


def main() -> int:
    parser = argparse.ArgumentParser(description="Visual/pixel oracle CLI")
    parser.add_argument("--rpc", action="store_true")
    sub = parser.add_subparsers(dest="cmd")
    p_c = sub.add_parser("capture")
    p_c.add_argument("out_path")
    p_b = sub.add_parser("burst")
    p_b.add_argument("out_dir")
    p_b.add_argument("--count", type=int, default=8)
    p_b.add_argument("--interval-ms", type=int, default=45)
    p_m = sub.add_parser("mean-rgb")
    p_m.add_argument("png")
    args = parser.parse_args()

    if args.rpc:
        payload = json.loads(sys.stdin.read() or "{}")
        fn = payload.get("fn")
        try:
            if fn == "capture":
                reg = tuple(payload["region"]) if payload.get("region") else None
                res: Any = capture(payload["out_path"], region=reg)
            elif fn == "capture_burst":
                reg = tuple(payload["region"]) if payload.get("region") else None
                res = capture_burst(
                    payload["out_dir"],
                    count=int(payload.get("count", 8)),
                    interval_ms=int(payload.get("interval_ms", 45)),
                    region=reg,
                )
            else:
                raise ValueError(f"Unknown RPC fn: {fn}")
            print(json.dumps({"ok": True, "result": res}))
            return 0
        except Exception as exc:
            print(json.dumps({"ok": False, "error": f"{type(exc).__name__}: {exc}"}))
            return 0

    if args.cmd == "capture":
        capture(args.out_path)
    elif args.cmd == "burst":
        print(json.dumps(capture_burst(args.out_dir, args.count, args.interval_ms)))
    elif args.cmd == "mean-rgb":
        print(json.dumps(mean_rgb(args.png)))
    else:
        parser.print_help()
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
