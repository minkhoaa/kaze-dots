import re
import sys
from collections import Counter
from pathlib import Path


SHELL = Path(__file__).resolve().parents[1] / "kaze-shell" / "crates"
FUNCTION = re.compile(r"\bfn\s+(\w+)\s*[<(]")
TEST_MODULE = re.compile(r"(?m)^\s*#\[cfg\(test\)\]\s*mod\s+\w+\s*\{")
DIRECT_CHROME = re.compile(
    r"\b(?:Color|SkiaColor|CosmicColor)\s*::\s*(rgba|from_(?:hex(?:_or)?|rgba8))\b"
    r"|\bPaintCmd\s*::\s*(RoundedRect(?:Ex)?|GradientRect|Shadow|Circle|Line|Arc"
    r"|Polyline|NotchPill|Text|TabularText|RichText|UiText|Icon)\b"
)
ASSET_COMMANDS = {
    ("kaze-ext-bar/src/widgets.rs", "build_widget_visuals", "from_hex"): 1,
    ("kaze-ext-bar/src/widgets.rs", "render_visualizer", "Polyline"): 1,
    ("kaze-ext-bar/src/widgets.rs", "render_visualizer", "Arc"): 1,
    ("kaze-ext-canvas/src/lib.rs", "build_desktop_surface", "from_hex"): 1,
    ("kaze-ext-canvas/src/render.rs", "render_widget_group", "from_hex"): 1,
    ("kaze-ext-canvas/src/render.rs", "render_builtin_sticker", "Polyline"): 3,
    ("kaze-ext-canvas/src/render.rs", "render_builtin_sticker", "Circle"): 2,
    ("kaze-ext-canvas/src/render.rs", "parse_svg_sticker", "Circle"): 1,
    ("kaze-ext-canvas/src/render.rs", "parse_svg_sticker", "RoundedRect"): 1,
    ("kaze-ext-canvas/src/render.rs", "parse_svg_sticker", "Line"): 1,
    ("kaze-ext-canvas/src/render.rs", "parse_svg_sticker", "Polyline"): 2,
    ("kaze-ext-canvas/src/render.rs", "parse_svg_paint", "from_hex"): 1,
    ("kaze-ext-capture/src/editor.rs", "apply_shape", "from_rgba8"): 1,
    ("kaze-ext-capture/src/editor.rs", "draw_text", "rgba"): 1,
    ("kaze-ext-capture/src/lib.rs", "rebuild", "rgba"): 3,
    ("kaze-ext-cc/src/lib.rs", "append_plugin_row", "from_hex_or"): 1,
    ("kaze-ext-settings/src/fields.rs", "parse", "from_hex"): 1,
    ("kaze-ext-settings/src/view.rs", "draw", "rgba"): 2,
    ("kaze-ext-theming/src/template.rs", "render_template", "from_hex"): 1,
    ("kaze-ext-wallpaper/src/decode.rs", "solid_color", "from_hex"): 1,
    ("kaze-ext-wallpaper/src/frame.rs", "load_wallpaper_job", "rgba"): 1,
    ("kaze-ext-wallpaper/src/frame.rs", "cover_scale_to_bgra", "rgba"): 1,
    ("kaze-ext-wallpaper/src/lib.rs", "extract_dynamic_palette_with_seed", "rgba"): 1,
    ("kaze-greeter/src/sync.rs", "plain_color", "from_hex_or"): 1,
    ("kaze-greeter/src/sync.rs", "plain_color", "rgba"): 1,
    ("kaze-greeter/src/sync.rs", "placeholder_avatar", "from_hex_or"): 1,
    ("kaze-greeter/src/sync.rs", "placeholder_avatar", "rgba"): 1,
    ("kaze-lock/src/lib.rs", "run_lock_worker", "from_hex_or"): 1,
    ("kaze-lock/src/lib.rs", "run_lock_worker", "rgba"): 1,
}


def check() -> bool:
    usage = Counter()
    passed = True
    for crate in sorted(SHELL.iterdir()):
        if not (crate.name.startswith("kaze-ext-") or crate.name in {"kaze-lock", "kaze-greeter"}):
            continue
        for path in sorted((crate / "src").rglob("*.rs")):
            if path.name == "tests.rs" or "tests" in path.relative_to(crate).parts:
                continue
            source = TEST_MODULE.split(path.read_text(), maxsplit=1)[0]
            function = "<module>"
            relative = path.relative_to(SHELL).as_posix()
            for line_number, line in enumerate(source.splitlines(), 1):
                code = line.split("//", 1)[0]
                match = FUNCTION.search(code)
                if match:
                    function = match[1]
                for use in DIRECT_CHROME.finditer(code):
                    key = (relative, function, use[1] or use[2])
                    usage[key] += 1
                    if usage[key] > ASSET_COMMANDS.get(key, 0):
                        print(f"{relative}:{line_number}: use a KDS primitive for {use[0]}", file=sys.stderr)
                        passed = False
    for key, expected in ASSET_COMMANDS.items():
        if usage[key] < expected:
            print(f"{key[0]}: remove stale KDS exception for {key[1]} ({key[2]})", file=sys.stderr)
            passed = False
    return passed


if __name__ == "__main__":
    sys.exit(0 if check() else 1)
