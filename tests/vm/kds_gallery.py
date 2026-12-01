from __future__ import annotations

import json
import struct
import subprocess
import sys
import time
from pathlib import Path

OUTPUT = "Virtual-1"
PRESETS = ("omarchy", "island", "swiss", "ghost")
SCALES = (1, 1.25, 1.5, 2)


def command(*args: str) -> str:
    return subprocess.check_output(args, text=True, timeout=10)


def wait_until(predicate, description: str) -> None:
    end = time.monotonic() + 5
    while time.monotonic() < end:
        if predicate():
            return
        time.sleep(0.05)
    raise RuntimeError(description)


def configured(scale: float) -> bool:
    return any(
        item["name"] == OUTPUT
        and item["width"] == 1920
        and item["height"] == 1080
        and abs(item["scale"] - scale) < 0.001
        for item in json.loads(command("hyprctl", "-j", "monitors"))
    )


def set_scale(scale: float) -> None:
    monitor = f'hl.monitor({{ output = "{OUTPUT}", mode = "1920x1080", position = "0x0", scale = {scale} }})'
    command("hyprctl", "eval", monitor)
    wait_until(lambda: configured(scale), f"{OUTPUT} did not configure at {scale}")


def shot(
    binary: Path, output: Path, scale: float, mode: str, preset: str,
    option: str = "", role: str = "layer",
) -> None:
    extra = (f"--{option}",) if option else ()
    output_args = ("--output", OUTPUT) if role == "layer" else ()
    args = [str(binary), "--mode", mode, "--preset", preset, "--role", role, *output_args, *extra]
    client = subprocess.Popen(args)

    def visible() -> bool:
        if role == "xdg":
            return any(
                window["pid"] == client.pid and window["mapped"]
                for window in json.loads(command("hyprctl", "-j", "clients"))
            )
        return "kaze-kds-gallery" in command("hyprctl", "layers")

    try:
        def mapped() -> bool:
            if client.poll() is not None:
                raise RuntimeError(f"Gallery quit with {client.returncode}")
            return visible()

        wait_until(mapped, "KDS gallery did not map")
        time.sleep(0.55)
        suffix = ("-xdg" if role == "xdg" else "") + (f"-{option}" if option else "")
        png = output / f"kds-{preset}-{mode}-{scale:g}{suffix}.png"
        for _ in range(3):
            if not configured(scale):
                set_scale(scale)
                time.sleep(0.55)
            command("grim", "-t", "png", "-o", OUTPUT, "-s", str(scale), str(png))
            with png.open("rb") as image:
                header = image.read(24)
            dimensions = (struct.unpack_from(">II", header, 16)
                          if len(header) == 24 and header[:8] == b"\x89PNG\r\n\x1a\n" else None)
            if dimensions == (1920, 1080) and configured(scale):
                break
            time.sleep(0.25)
        else:
            raise RuntimeError(f"Expected a 1920x1080 PNG at {scale:g}x, got {dimensions} in {png}")
    finally:
        if client.poll() is None:
            client.terminate()
            client.wait(timeout=5)
        wait_until(lambda: not visible(), "KDS gallery remained mapped")


def main() -> None:
    binary = Path(sys.argv[1])
    output = Path(sys.argv[2])
    output.mkdir(parents=True, exist_ok=True)
    try:
        for scale in SCALES:
            set_scale(scale)
            for mode in ("dark", "light"):
                for preset in PRESETS:
                    shot(binary, output, scale, mode, preset)
                if scale in (1.25, 1.5):
                    shot(binary, output, scale, mode, "island", "specimens", "xdg")
            print(f"    KDS gallery captured at {scale:g}x")
        shot(binary, output, 2, "dark", "island", "high-contrast")
        shot(binary, output, 2, "light", "swiss", "high-contrast")
        for mode in ("dark", "light"):
            shot(binary, output, 2, mode, "island", "specimens")
            shot(binary, output, 2, mode, "island", "reduced-motion")
    finally:
        set_scale(1)


if __name__ == "__main__":
    main()
