#!/usr/bin/env python3
"""Black-box firewall report generator for `tests/blind_all/artifacts/blind-report.md`."""

from __future__ import annotations

import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
from typing import Any, Iterable

from harness import ARTIFACTS_DIR, SCREENSHOTS_DIR
from harness.oracle_visual import image_dimensions

REQUIRED_SCREENSHOTS: list[str] = [
    "notify_unicode_rtl.png",
    "preset_omarchy.png",
    "preset_island.png",
    "preset_swiss.png",
    "preset_ghost.png",
    "capture_annotation_blur_backdrop.png",
    "dock_mag_colorize.png",
    "switcher_carousel.png",
    "switcher_compact.png",
    "switcher_grid.png",
    "switcher_icons.png",
    "notify_group_by_app.png",
    "cc_tabs.png",
    "cc_sysmon.png",
    "cc_screentime.png",
    "cc_calendar.png",
    "canvas_edit_rotated_flipped.png",
    "lockscreen_widgets.png",
    "settings_gui.png",
    "settings_search_deeplink.png",
]

_BLIND_PATH_RE = re.compile(r"(?:[A-Za-z0-9_./~-]*?)tests/blind_all(?:/[^\s:'\")\]>,]*)?")
_TRACEBACK_BLOCK_RE = re.compile(r"Traceback \(most recent call last\):.*?(?=\n\S|\Z)", re.DOTALL)
_FILE_FRAME_RE = re.compile(r'File\s+"[^"]+",\s+line\s+\d+(?:,\s+in\s+\S+)?')
_CODE_LINE_RE = re.compile(r"^\s*(?:raise|assert|def|class|import|from)\s+.*$", re.MULTILINE)


def redact_text(text: str, secrets: Iterable[str] = ()) -> str:
    """Strip registered secrets/nonces, harness paths, tracebacks, and source snippets."""
    out = str(text or "")
    # Longest secrets first so prefixes don't mask full tags
    unique_secrets = sorted({s for s in secrets if isinstance(s, str) and len(s) >= 3}, key=len, reverse=True)
    for sec in unique_secrets:
        if sec in out:
            out = out.replace(sec, "[REDACTED]")
    out = _TRACEBACK_BLOCK_RE.sub("", out)
    out = _FILE_FRAME_RE.sub("[FRAME]", out)
    out = _CODE_LINE_RE.sub("", out)
    out = _BLIND_PATH_RE.sub("[HARNESS_PATH]", out)
    # Strip leftover word "SKIP" if any stray exception text tried to smuggle it
    out = re.sub(r"\s+", " ", out).strip()
    return out or "Oracle assertion failed"


CANONICAL_SUITE_ORDER: list[str] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I",
    "J", "K", "L", "M", "N", "O", "P",
    "Q", "R", "S", "T",
    "U", "V", "W", "X",
    "Z1", "Z2",
]


def load_jsonl_results(results_paths: Path | Iterable[Path]) -> list[dict[str, Any]]:
    paths = [results_paths] if isinstance(results_paths, Path) else list(results_paths)
    rows: list[dict[str, Any]] = []
    for rp in paths:
        if not rp.exists():
            continue
        for line in rp.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if not line:
                continue
            rows.append(json.loads(line))
    return rows


def generate_report(
    results: list[dict[str, Any]],
    out_path: Path | None = None,
    secrets: Iterable[str] = (),
    screenshots_dir: Path | None = None,
    required_screenshots: list[str] | None = None,
) -> dict[str, Any]:
    """Generate firewall-redacted `blind-report.md` without any SKIP column."""
    target = Path(out_path) if out_path else (ARTIFACTS_DIR / "blind-report.md")
    target.parent.mkdir(parents=True, exist_ok=True)
    sdir = Path(screenshots_dir) if screenshots_dir else SCREENSHOTS_DIR
    req_shots = required_screenshots if required_screenshots is not None else REQUIRED_SCREENSHOTS

    by_suite: dict[str, list[dict[str, Any]]] = defaultdict(list)
    seen_order: list[str] = []
    for row in results:
        sid = str(row["suite_id"])
        if sid not in by_suite:
            seen_order.append(sid)
        by_suite[sid].append(row)

    rank = {sid: idx for idx, sid in enumerate(CANONICAL_SUITE_ORDER)}
    ordered_suites = sorted(seen_order, key=lambda sid: (rank.get(sid, 999), seen_order.index(sid)))

    lines: list[str] = [
        "# Blind Verification Report",
        "",
        "## Suite Summary",
        "",
        "| Suite | Total | PASS | FAIL |",
        "| --- | ---: | ---: | ---: |",
    ]

    total_all = 0
    pass_all = 0
    fail_all = 0
    fails: list[tuple[str, str]] = []

    for sid in ordered_suites:
        items = sorted(by_suite[sid], key=lambda r: str(r.get("case_id", "")))
        tot = len(items)
        pas = sum(1 for r in items if bool(r.get("passed")))
        fal = tot - pas
        total_all += tot
        pass_all += pas
        fail_all += fal
        lines.append(f"| {sid} | {tot} | {pas} | {fal} |")
        for r in items:
            if not r.get("passed"):
                cid = redact_text(str(r.get("case_id", "")), secrets)
                sym = redact_text(str(r.get("oracle_symptom", "Failed")), secrets)
                fails.append((cid, sym))

    lines.append(f"| **TOTAL** | **{total_all}** | **{pass_all}** | **{fail_all}** |")
    lines.append("")
    lines.append("## FAIL Details")
    lines.append("")
    if not fails:
        lines.append("None (0 failures).")
    else:
        for cid, sym in fails:
            lines.append(f"- **ID:** `{cid}` | **Observed Oracle Symptom:** {sym}")

    lines.extend([
        "",
        "## Screenshot Evidence",
        "",
        "| Filename | Status | Dimensions |",
        "| --- | --- | --- |",
    ])
    missing_shots = 0
    for name in req_shots:
        sp = sdir / name
        if sp.is_file():
            try:
                w, h = image_dimensions(sp)
                lines.append(f"| `{name}` | Present | {w}x{h} |")
            except Exception:
                lines.append(f"| `{name}` | Invalid PNG | - |")
                missing_shots += 1
        else:
            lines.append(f"| `{name}` | Missing | - |")
            missing_shots += 1

    content = "\n".join(lines) + "\n"
    # Final defense-in-depth redaction pass across full report body
    for sec in sorted({s for s in secrets if isinstance(s, str) and len(s) >= 3}, key=len, reverse=True):
        content = content.replace(sec, "[REDACTED]")
    content = _BLIND_PATH_RE.sub("[HARNESS_PATH]", content)

    target.write_text(content, encoding="utf-8")
    return {
        "report_path": str(target),
        "total": total_all,
        "passed": pass_all,
        "failed": fail_all,
        "missing_screenshots": missing_shots,
    }


def main() -> int:
    p = argparse.ArgumentParser(description="Generate redacted blind-report.md")
    p.add_argument("--results", nargs="+", required=True, help="One or more JSONL results paths")
    p.add_argument("--out", default=str(ARTIFACTS_DIR / "blind-report.md"))
    p.add_argument("--secrets-file", nargs="*", default=[])
    p.add_argument("--screenshots-dir", default=str(SCREENSHOTS_DIR))
    args = p.parse_args()

    secrets: list[str] = []
    for sf in args.secrets_file:
        sp = Path(sf)
        if sf and sp.is_file():
            secrets.extend(json.loads(sp.read_text(encoding="utf-8")))

    rows = load_jsonl_results([Path(r) for r in args.results])
    summary = generate_report(
        rows,
        out_path=Path(args.out),
        secrets=secrets,
        screenshots_dir=Path(args.screenshots_dir),
    )
    print(json.dumps(summary))
    return 0 if summary["failed"] == 0 and summary["total"] > 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
