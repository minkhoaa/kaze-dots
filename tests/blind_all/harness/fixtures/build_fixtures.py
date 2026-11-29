#!/usr/bin/env python3
"""Generate deterministic test fixtures (5 image formats, truncated/oversized PNGs, Unicode/tofu, ICS, .desktop)."""

from __future__ import annotations

from pathlib import Path
import shutil
import subprocess
import sys

FIXTURES_DIR = Path(__file__).resolve().parent
HARNESS_DIR = FIXTURES_DIR.parent
sys.path.insert(0, str(HARNESS_DIR))
from oracle_visual import encode_png_rgb  # noqa: E402

IMAGES_DIR = FIXTURES_DIR / "images"
DESKTOP_DIR = FIXTURES_DIR / "desktop"

SOLID_COLORS: dict[str, tuple[int, int, int]] = {
    "red_e61919": (0xE6, 0x19, 0x19),
    "blue_1919e6": (0x19, 0x19, 0xE6),
    "green_19e619": (0x19, 0xE6, 0x19),
}

IMAGE_FORMATS: tuple[tuple[str, str], ...] = (
    ("png", "PNG"),
    ("jpg", "JPEG"),
    ("webp", "WEBP"),
    ("avif", "AVIF"),
    ("heif", "HEIF"),
)


def _convert_image(src_png: Path, dst_path: Path, fmt: str) -> None:
    if fmt == "PNG":
        if src_png.resolve() != dst_path.resolve():
            shutil.copy2(src_png, dst_path)
        return
    magick = shutil.which("magick") or shutil.which("convert")
    if not magick:
        raise RuntimeError(f"ImageMagick `magick` required to encode {fmt}")
    cmd = [magick, str(src_png), "-quality", "95"]
    if fmt in ("AVIF", "HEIF"):
        cmd = [magick, str(src_png), "-quality", "95", f"{fmt.lower()}:{dst_path}"]
    else:
        cmd.append(str(dst_path))
    subprocess.run(cmd, check=True, capture_output=True, text=True, timeout=30)
    if not dst_path.is_file() or dst_path.stat().st_size == 0:
        raise RuntimeError(f"Failed generating {dst_path}")


def build_images() -> None:
    IMAGES_DIR.mkdir(parents=True, exist_ok=True)
    w, h = 128, 128
    for name, rgb in SOLID_COLORS.items():
        base_png = IMAGES_DIR / f"{name}.png"
        encode_png_rgb(base_png, w, h, [rgb] * (w * h))
        for ext, fmt in IMAGE_FORMATS:
            _convert_image(base_png, IMAGES_DIR / f"{name}.{ext}", fmt)

    # High-contrast 4px alternating stripes (256x256) for Blur / Pixelate testing across all 5 formats
    sw, sh = 256, 256
    stripe_px = [
        (255, 255, 255) if ((x // 4) % 2 == 0) else (0, 0, 0)
        for _y in range(sh)
        for x in range(sw)
    ]
    stripes_png = IMAGES_DIR / "stripes.png"
    encode_png_rgb(stripes_png, sw, sh, stripe_px)
    for ext, fmt in IMAGE_FORMATS:
        _convert_image(stripes_png, IMAGES_DIR / f"stripes.{ext}", fmt)

    # Truncated corrupt 100-byte PNG
    (IMAGES_DIR / "truncated_100b.png").write_bytes((IMAGES_DIR / "red_e61919.png").read_bytes()[:100])

    # Oversized > 15 MiB valid PNG using uncompressed deflate blocks (compress_level=0)
    ow, oh = 2400, 2200
    encode_png_rgb(
        IMAGES_DIR / "oversized_15mib.png",
        ow,
        oh,
        [(0xE6, 0x19, 0x19)] * (ow * oh),
        compress_level=0,
    )
    size = (IMAGES_DIR / "oversized_15mib.png").stat().st_size
    if size <= 15 * 1024 * 1024:
        raise RuntimeError(f"oversized_15mib.png unexpectedly small: {size}")


def build_text_and_calendar() -> None:
    sample = "Việt مرحبا 👨‍👩‍👧‍👦 e\u0301 123"
    (FIXTURES_DIR / "unicode_bidi.txt").write_text(sample + "\n", encoding="utf-8")
    # 18 grapheme clusters: V i ệ t ' ' م ر ح ب ا ' ' 👨‍👩‍👧‍👦 ' ' é ' ' 1 2 3
    (FIXTURES_DIR / "tofu_ref.txt").write_text("\uFFFD" * 18 + "\n", encoding="utf-8")

    ics = (
        "BEGIN:VCALENDAR\r\n"
        "VERSION:2.0\r\n"
        "PRODID:-//KazeBlindFixtures//EN\r\n"
        "BEGIN:VEVENT\r\n"
        "UID:fixture-rrule-valarm-1@kaze.local\r\n"
        "DTSTAMP:20261128T000000Z\r\n"
        "DTSTART:20261128T090000Z\r\n"
        "DTEND:20261128T100000Z\r\n"
        "SUMMARY:Fixture Recurring Meeting\r\n"
        "RRULE:FREQ=DAILY;COUNT=10\r\n"
        "BEGIN:VALARM\r\n"
        "ACTION:DISPLAY\r\n"
        "DESCRIPTION:Fixture Alarm\r\n"
        "TRIGGER:-PT15M\r\n"
        "END:VALARM\r\n"
        "END:VEVENT\r\n"
        "END:VCALENDAR\r\n"
    )
    (FIXTURES_DIR / "sample_rrule_valarm.ics").write_text(ics, encoding="utf-8")


def build_desktop_entries() -> None:
    DESKTOP_DIR.mkdir(parents=True, exist_ok=True)
    entries: dict[str, str] = {
        "valid.desktop": (
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=Kaze Fixture Valid App\n"
            "Comment=Fixture app for launcher tests\n"
            "Exec=true %u %F\n"
            "Icon=utilities-terminal\n"
            "Categories=Utility;\n"
        ),
        "nodisplay.desktop": (
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=Kaze Fixture NoDisplay App\n"
            "Exec=true\n"
            "NoDisplay=true\n"
        ),
        "hidden.desktop": (
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=Kaze Fixture Hidden App\n"
            "Exec=true\n"
            "Hidden=true\n"
        ),
        "terminal.desktop": (
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=Kaze Fixture Terminal App\n"
            "Exec=sh -c 'sleep 1'\n"
            "Terminal=true\n"
            "Categories=System;\n"
        ),
        "missing_tryexec.desktop": (
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=Kaze Fixture Missing TryExec\n"
            "TryExec=/nonexistent/kaze_missing_binary_xyz\n"
            "Exec=true\n"
        ),
        "malformed.desktop": (
            "NOT_A_DESKTOP_HEADER\n"
            "Name===Broken\n"
            "\x00\x01corrupt\n"
        ),
    }
    for fname, body in entries.items():
        (DESKTOP_DIR / fname).write_text(body, encoding="utf-8")


def build_all() -> None:
    build_images()
    build_text_and_calendar()
    build_desktop_entries()


if __name__ == "__main__":
    build_all()
    print("Generated all blind_all fixtures cleanly.")
