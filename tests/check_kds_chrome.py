import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SHELL = ROOT / "kaze-shell" / "crates"
FORBIDDEN_DIRS = [
    ROOT / "kaze-shell" / "assets",
    ROOT / "tests" / "noctalia-conformance",
    SHELL / "kaze-app" / "src" / "bin" / "kaze_conformance_probe",
]
FORBIDDEN_TERMS = re.compile(
    r"noctalia|tabler_glyph|kaze-tabler|emoji\.json|telemetry_service|external_ip_service|plugin_recommendations|api\.kaze-shell\.dev/ping|api\.kaze-shell\.dev/ip",
    re.IGNORECASE,
)
SURFACE_SHADOW_BLUR = re.compile(r"SURFACE_SHADOW_BLUR\s*:\s*f32\s*=\s*([0-9.]+)")


def has_rust_comment(source: str) -> list[int]:
    lines = []
    i = 0
    n = len(source)
    line = 1
    in_string = False
    raw_hashes = None
    in_char = False
    while i < n:
        ch = source[i]
        if ch == "\n":
            line += 1
            i += 1
            continue
        if raw_hashes is not None:
            if ch == '"':
                k = 0
                while i + 1 + k < n and source[i + 1 + k] == "#" and k < raw_hashes:
                    k += 1
                if k == raw_hashes:
                    raw_hashes = None
                    i += 1 + k
                    continue
            i += 1
            continue
        if in_string:
            if ch == "\\" and i + 1 < n:
                if source[i + 1] == "\n":
                    line += 1
                i += 2
                continue
            if ch == '"':
                in_string = False
            i += 1
            continue
        if in_char:
            if ch == "\\" and i + 1 < n:
                i += 2
                continue
            if ch == "'":
                in_char = False
            i += 1
            continue
        if ch == "r" and (
            i == 0
            or not (source[i - 1].isalnum() or source[i - 1] == "_")
            or (
                source[i - 1] in ("b", "c")
                and (i == 1 or not (source[i - 2].isalnum() or source[i - 2] == "_"))
            )
        ):
            j = i + 1
            while j < n and source[j] == "#":
                j += 1
            if j < n and source[j] == '"':
                raw_hashes = j - (i + 1)
                i = j + 1
                continue
        if ch == '"':
            in_string = True
            i += 1
            continue
        if ch == "'":
            if i + 2 < n and source[i + 1] == "\\" and source[i + 2] != "\n":
                in_char = True
                i += 1
                continue
            if i + 2 < n and source[i + 2] == "'":
                i += 3
                continue
            i += 1
            continue
        if ch == "/" and i + 1 < n and source[i + 1] in ("/", "*"):
            lines.append(line)
            if source[i + 1] == "/":
                while i < n and source[i] != "\n":
                    i += 1
            else:
                i += 2
                while i + 1 < n and not (source[i] == "*" and source[i + 1] == "/"):
                    if source[i] == "\n":
                        line += 1
                    i += 1
                i += 2
            continue
        i += 1
    return lines


def check() -> bool:
    passed = True
    for forbidden in FORBIDDEN_DIRS:
        if forbidden.exists():
            print(f"forbidden Noctalia path exists: {forbidden.relative_to(ROOT)}", file=sys.stderr)
            passed = False

    tokens_path = SHELL / "kaze-ui" / "src" / "kit_layout" / "tokens.rs"
    if tokens_path.is_file():
        m = SURFACE_SHADOW_BLUR.search(tokens_path.read_text())
        if not m or float(m.group(1)) != 0.0:
            print("KDS requires SURFACE_SHADOW_BLUR = 0.0 (zero CPU drop shadows)", file=sys.stderr)
            passed = False
    else:
        print(f"missing KDS token file: {tokens_path.relative_to(ROOT)}", file=sys.stderr)
        passed = False

    for path in sorted(SHELL.rglob("*.rs")):
        rel = path.relative_to(ROOT).as_posix()
        raw = path.read_bytes()
        try:
            text = raw.decode("ascii")
        except UnicodeDecodeError:
            print(f"{rel}: non-ASCII byte found", file=sys.stderr)
            passed = False
            text = raw.decode("utf-8", errors="replace")
        for line_no in has_rust_comment(text):
            print(f"{rel}:{line_no}: comment forbidden by repository rules", file=sys.stderr)
            passed = False
        for idx, line in enumerate(text.splitlines(), 1):
            if FORBIDDEN_TERMS.search(line):
                print(f"{rel}:{idx}: forbidden Noctalia/Tabler reference", file=sys.stderr)
                passed = False
    return passed


if __name__ == "__main__":
    sys.exit(0 if check() else 1)
