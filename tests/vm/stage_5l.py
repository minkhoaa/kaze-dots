#!/usr/bin/env python3

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
from typing import NamedTuple
import zlib


class RawImage(NamedTuple):
    width: int
    height: int
    data: bytes


def _read_proc_text(path: Path) -> str:
    try:
        return path.read_text(errors="replace")
    except PermissionError:
        res = subprocess.run(
            ["sudo", "-n", "/usr/bin/cat", str(path)],
            check=True,
            capture_output=True,
            text=True,
            timeout=2,
        )
        return res.stdout


def read_pss_kib(pid: int) -> int:
    text = _read_proc_text(Path(f"/proc/{pid}/smaps_rollup"))
    for line in text.splitlines():
        if line.startswith("Pss:"):
            return int(line.split()[1])
    raise ValueError(f"Pss: not found in /proc/{pid}/smaps_rollup")


def read_stat(pid: int) -> tuple[int, int]:
    raw = Path(f"/proc/{pid}/stat").read_text(errors="replace")
    rparen = raw.rfind(")")
    if rparen == -1:
        raise ValueError(f"Malformed /proc/{pid}/stat")
    fields = raw[rparen + 2 :].split()
    return int(fields[19]), int(fields[11]) + int(fields[12])


def read_fd_counts(pid: int) -> tuple[int, int]:
    fd_dir = Path(f"/proc/{pid}/fd")
    total = 0
    memfd = 0
    try:
        for entry in fd_dir.iterdir():
            total += 1
            try:
                if "memfd:" in os.readlink(entry):
                    memfd += 1
            except OSError:
                pass
        return total, memfd
    except PermissionError:
        res = subprocess.run(
            ["sudo", "-n", "/usr/bin/ls", "-l", str(fd_dir)],
            check=True,
            capture_output=True,
            text=True,
            timeout=2,
        )
        for line in res.stdout.splitlines():
            if " -> " in line:
                total += 1
                if "memfd:" in line.split(" -> ", 1)[1]:
                    memfd += 1
        return total, memfd


def _parse_ppm(blob: bytes) -> RawImage:
    if not blob.startswith(b"P6"):
        raise ValueError("Not a P6 PPM stream")
    idx = 2
    n = len(blob)
    tokens: list[bytes] = []
    while len(tokens) < 3 and idx < n:
        ch = blob[idx : idx + 1]
        if ch in b" \t\r\n":
            idx += 1
            continue
        if ch == b"#":
            nl = blob.find(b"\n", idx)
            if nl == -1:
                break
            idx = nl + 1
            continue
        start = idx
        while idx < n and blob[idx : idx + 1] not in b" \t\r\n#":
            idx += 1
        tokens.append(blob[start:idx])
    if len(tokens) < 3:
        raise ValueError("Incomplete PPM header")
    width, height, maxval = int(tokens[0]), int(tokens[1]), int(tokens[2])
    if maxval != 255:
        raise ValueError(f"Unsupported PPM maxval={maxval}")
    if idx < n and blob[idx : idx + 1] in b" \t\r\n":
        idx += 1
    expected = width * height * 3
    rgb = blob[idx : idx + expected]
    if len(rgb) != expected:
        raise ValueError(f"Truncated PPM payload: got {len(rgb)}, expected {expected}")
    return RawImage(width, height, rgb)


def _grim_args(region: tuple[int, int, int, int] | None, output: str | None) -> list[str]:
    args = ["grim"]
    if region is not None:
        x, y, w, h = region
        args.extend(["-g", f"{int(x)},{int(y)} {int(w)}x{int(h)}"])
    elif output:
        args.extend(["-o", output])
    return args


def capture_ppm(
    region: tuple[int, int, int, int] | None = None,
    output: str | None = "Virtual-1",
) -> RawImage:
    cmd = [*_grim_args(region, output), "-t", "ppm", "-"]
    res = subprocess.run(cmd, check=True, capture_output=True, timeout=5)
    return _parse_ppm(res.stdout)


def capture_png(
    path: str | Path,
    region: tuple[int, int, int, int] | None = None,
    output: str | None = "Virtual-1",
) -> Path:
    out_path = Path(path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    cmd = [*_grim_args(region, output), "-t", "png", str(out_path)]
    subprocess.run(cmd, check=True, capture_output=True, timeout=5)
    return out_path


OUTPUT = "Virtual-1"
COLOR = "color:#1A2B3C"
TILE_A = ((42, 116, 176), (36, 183, 103), (210, 121, 22), (88, 22, 164))
TILE_B = ((215, 91, 58), (208, 173, 124), (34, 75, 165), (43, 194, 179))


def run(*args: str) -> str:
    result = subprocess.run(args, capture_output=True, text=True, timeout=10)
    require(
        result.returncode == 0,
        f"{' '.join(args[:3])} returned {result.returncode}: {result.stderr.strip()}",
    )
    return result.stdout.strip()


def msg(*args: str) -> str:
    return run("kaze-shell", "msg", *args)


def inspect() -> dict:
    return json.loads(run("kaze-shell", "inspect"))


def require(condition: bool, detail: str) -> None:
    if not condition:
        raise RuntimeError(detail)


def until(check, detail: str, timeout: float = 4.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.03)
    raise RuntimeError(detail)


def fixture(path: Path, palette: tuple, width: int = 320, height: int = 180) -> None:
    def chunk(tag, value):
        return (
            struct.pack(">I", len(value))
            + tag
            + value
            + struct.pack(">I", zlib.crc32(tag + value))
        )

    def scanline(left, right):
        return b"\0" + bytes(left) * (width // 2) + bytes(right) * (width - width // 2)

    data = scanline(*palette[:2]) * (height // 2) + scanline(*palette[2:]) * (
        height - height // 2
    )
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(data))
        + chunk(b"IEND", b"")
    )


class Screen:
    def __init__(self):
        monitors = json.loads(run("hyprctl", "-j", "monitors"))
        monitor = next(info for info in monitors if info["name"] == OUTPUT)
        require(
            (monitor["width"], monitor["height"], monitor["scale"]) == (1920, 1080, 1),
            f"{OUTPUT}: expected 1920x1080 at scale 1",
        )
        self.x = monitor["x"]
        self.y = monitor["y"]
        self.region = (self.x + 80, self.y + 64, 1760, 952)

    def capture(self):
        return capture_ppm(region=self.region)

    def first_pixel(self, image=None):
        return tuple((image or self.capture()).data[:3])

    def wallpaper_pixel(self):
        x, y, _, _ = self.region
        image = capture_ppm(region=(x, y, 12, 12))
        return tuple(image.data[:3])

    def shot(self, name: str) -> None:
        capture_png(Path("/tmp") / f"shot-5l-{name}.png", output=OUTPUT)


def image_digest(image) -> bytes:
    return hashlib.sha256(image.data).digest()


def pixel_close(actual: tuple[int, int, int], expected: tuple[int, int, int], tol: int = 4) -> bool:
    return all(abs(a - b) <= tol for a, b in zip(actual, expected))


def check_idle(pid: int) -> None:
    start_time, start_ticks = read_stat(pid)
    began = time.monotonic()
    time.sleep(6)
    end_time, end_ticks = read_stat(pid)
    require(start_time == end_time, "shell restarted during wallpaper idle sample")
    pct = 100 * (end_ticks - start_ticks) / os.sysconf("SC_CLK_TCK") / (time.monotonic() - began)
    print(f"    post-wallpaper idle CPU {pct:.3f}%")
    require(pct <= 0.20, f"wallpaper idle CPU {pct:.3f}% exceeded 0.20%")


def check_effects(screen: Screen, first: Path, second: Path, pid: int) -> None:
    msg("config-set", "wallpaper.transition", "[]")
    endpoints = []
    for path, palette in ((first, TILE_A), (second, TILE_B)):
        msg("wallpaper-set", str(path))
        until(
            lambda p=palette: pixel_close(screen.first_pixel(), p[0]),
            f"{path.name} never became visible",
        )
        require(inspect()["wallpaper_count"] == 1, "expected exactly one wallpaper surface")
        require(msg("wallpaper-get") == str(path), "wallpaper-get did not match wallpaper-set")
        endpoints.append(image_digest(screen.capture()))
    require(endpoints[0] != endpoints[1], "test wallpaper endpoints are identical")

    msg("config-set", "wallpaper.directory", json.dumps(str(first.parent)))
    msg("config-set", "wallpaper.transition", '["fade"]')
    msg("config-set", "wallpaper.transition_duration", "450")

    before_next = msg("wallpaper-get")
    msg("wallpaper-next")
    until(lambda: msg("wallpaper-get") != before_next, "wallpaper-next did not update wallpaper-get")
    until(lambda: inspect()["animating_surfaces"] == 0, "wallpaper-next transition never settled")

    images = (first, second)
    current = 0 if msg("wallpaper-get") == str(first) else 1
    for _ in range(2):
        target = 1 - current
        palette = TILE_A if target == 0 else TILE_B
        msg("wallpaper-set", str(images[target]))
        until(
            lambda p=palette: pixel_close(screen.first_pixel(), p[0]),
            "wallpaper warmup cycle did not settle",
            3.0,
        )
        until(lambda: inspect()["animating_surfaces"] == 0, "wallpaper warmup never settled", 1.5)
        current = target
    time.sleep(0.3)

    pss_start = read_pss_kib(pid)
    _, fds_start = read_fd_counts(pid)
    for count in range(10):
        target = 1 - current
        palette = TILE_A if target == 0 else TILE_B
        msg("wallpaper-set", str(images[target]))
        until(
            lambda p=palette: pixel_close(screen.first_pixel(), p[0]),
            f"wallpaper cycle {count + 1} did not settle",
            3.0,
        )
        current = target
    until(lambda: inspect()["animating_surfaces"] == 0, "wallpaper frame callback still active", 1.5)
    time.sleep(0.5)
    pss_end = read_pss_kib(pid)
    _, fds_end = read_fd_counts(pid)
    render = inspect()["render"]
    print(f"    10 cycles PSS {pss_start}->{pss_end} KiB, memfd {fds_start}->{fds_end}")
    require("gpuFallbacks" in render and render["gpuFallbacks"] == 0, f"unexpected GPU fallback: {render}")
    require("shmCommits" in render and render["shmCommits"] == 0, f"unexpected SHM commits: {render}")
    require(pss_end <= 176 * 1024, f"1080p wallpaper post-animation PSS {pss_end} KiB exceeded 176 MiB")
    require(pss_end - pss_start <= 4096, "wallpaper retained more than 4 MiB after warmup")
    require(fds_end <= fds_start + 1, "wallpaper retained additional memfd descriptors")
    check_idle(pid)


def check_solid_and_backdrop(screen: Screen) -> None:
    msg("config-set", "wallpaper.transition", "[]")
    msg("wallpaper-set", COLOR)
    until(lambda: pixel_close(screen.wallpaper_pixel(), (26, 43, 60)), "solid #1A2B3C mismatch")
    screen.shot("solid")
    msg("config-set", "backdrop.enabled", "true")
    until(
        lambda: "namespace: kaze-backdrop" in run("hyprctl", "layers"),
        "backdrop layer did not open",
    )
    screen.shot("overview")
    msg("config-set", "backdrop.enabled", "false")
    until(
        lambda: "namespace: kaze-backdrop" not in run("hyprctl", "layers"),
        "backdrop layer remained after disabling",
    )
    until(lambda: pixel_close(screen.wallpaper_pixel(), (26, 43, 60)), "wallpaper not restored")


def check_interruption(screen: Screen) -> None:
    msg("config-set", "wallpaper.transition", '["fade"]')
    msg("config-set", "wallpaper.transition_duration", "1000")
    msg("wallpaper-set", "color:#DC2038")
    time.sleep(0.2)
    msg("wallpaper-set", "color:#40BE42")
    screen.shot("interrupted")
    until(
        lambda: pixel_close(screen.wallpaper_pixel(), (64, 190, 66)),
        "replacement fade never reached target",
        3.0,
    )
    until(lambda: inspect()["animating_surfaces"] == 0, "interrupted fade never settled", 2.0)


def check_theme_and_firefox() -> None:
    config_home = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config"))
    foot_theme = config_home / "foot" / "themes" / "kaze-shell"
    hypr_theme = config_home / "hypr" / "kaze-theme.lua"
    sentinel = "# stage-5l-sentinel\n"
    foot_theme.parent.mkdir(parents=True, exist_ok=True)
    foot_theme.write_text(sentinel)
    msg("templates-apply")
    until(
        lambda: foot_theme.is_file()
        and sentinel not in foot_theme.read_text(errors="replace")
        and "background=" in foot_theme.read_text(errors="replace"),
        "templates-apply did not generate foot theme",
        4.0,
    )
    require(
        hypr_theme.is_file() and hypr_theme.stat().st_size > 0,
        f"templates-apply did not generate {hypr_theme}",
    )
    run("kaze-shell", "theme", "--help")
    run("kaze-shell", "firefox-theme", "--help")


def main() -> None:
    pid = int(run("systemctl", "--user", "show", "-p", "MainPID", "--value", "kaze-shell.service"))
    require(pid > 1, "unable to find kaze-shell daemon")
    until(lambda: inspect()["animating_surfaces"] == 0, "shell did not settle before the probe")
    screen = Screen()
    with tempfile.TemporaryDirectory(prefix="kaze-stage-5l-") as tmp:
        first = Path(tmp) / "a.png"
        second = Path(tmp) / "b.png"
        fixture(first, TILE_A)
        fixture(second, TILE_B)
        check_effects(screen, first, second, pid)
        check_solid_and_backdrop(screen)
        check_interruption(screen)
        check_theme_and_firefox()
    require(
        run("systemctl", "--user", "show", "-p", "MainPID", "--value", "kaze-shell.service")
        == str(pid),
        "shell daemon PID changed during Stage 5L probes",
    )
    print("    [PASS] Stage 5L wallpaper transitions, backdrop, interruption, resource & theme probes")


if __name__ == "__main__":
    main()
