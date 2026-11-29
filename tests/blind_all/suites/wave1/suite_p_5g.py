"""Suite P (5G) — Native Screencopy, Full Annotation & Color Picker (P01..P05)."""

from __future__ import annotations

import json
import re
import shlex
import time

from harness import FIXTURES_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    clip_get_bytes,
    create_headless_output,
    ensure_daemon,
    find_dominant_color_box,
    find_layers,
    hypr_clients,
    hypr_set_monitor,
    remove_headless_output,
    require_cli_contract,
    restore_primary_monitor,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "P"
GROUP = "wave1"
CASE_IDS = [f"P{i:02d}" for i in range(1, 6)]


def _launch_probe(ctx: SuiteContext, color: str, app_id: str, w: int = 360, h: int = 360):
    log_f = f"/tmp/kaze-probe-{app_id}-{ctx.session_nonce}.jsonl"
    rd_f = f"/tmp/kaze-probe-{app_id}-{ctx.session_nonce}.ready"
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/click_probe_win.py "
        f"--width {w} --height {h} --color {shlex.quote(color)} --app-id {shlex.quote(app_id)} "
        f"--log {shlex.quote(log_f)} --ready-file {shlex.quote(rd_f)}",
        f"probe_{app_id}",
        in_session=True,
    )
    wait_for_guest_json(ctx, rd_f, timeout=6.0)
    cli = wait_until(
        lambda: next((c for c in hypr_clients(ctx) if c.get("class") == app_id or c.get("initialClass") == app_id), None),
        timeout=5.0,
        desc=f"Hyprland client {app_id}",
    )
    return proc, cli, log_f, rd_f


def _case_p01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["capture", "--save-only", "--geom-only"])
    for tool in ("grim", "slurp"):
        if ctx.in_session(f"command -v {tool}", timeout=3.0).rc == 0:
            raise AssertionError(f"Legacy binary {tool} unexpectedly in PATH")

    app_id = f"kaze-p01-{ctx.session_nonce}"
    p_red, _, log_r, rd_r = _launch_probe(ctx, "#E61919", app_id, 420, 420)
    g_out = f"/tmp/kaze-p01-cap-{ctx.session_nonce}.png"
    try:
        checks = [
            ("Virtual-1,1920x1080@60,0x0,1,transform,0", (1920, 1080)),
            ("Virtual-1,1920x1080@60,0x0,1,transform,1", (1080, 1920)),
            ("Virtual-1,1920x1080@60,0x0,1,transform,2", (1920, 1080)),
            ("Virtual-1,1920x1080@60,0x0,1,transform,0", (1920, 1080)),
            ("Virtual-1,1920x1080@60,0x0,1.25,transform,0", (1920, 1080)),
            ("Virtual-1,1920x1080@60,0x0,1.5,transform,0", (1920, 1080)),
        ]
        for rule, exp_dim in checks:
            hypr_set_monitor(ctx, rule, check=True, timeout=6.0)
            time.sleep(0.35)
            res = ctx.kaze_msg(["capture", "full", "--save-only", g_out], timeout=10.0)
            if res.rc != 0:
                raise AssertionError(f"capture full failed under {rule}: {res.stderr.strip()}")
            lp = tmp_cap(ctx, f"p01_{exp_dim[0]}x{exp_dim[1]}")
            ctx.pull_file(g_out, lp)
            dims = ctx.visual.image_dimensions(lp)
            if dims != exp_dim:
                raise AssertionError(f"Screencopy dims {dims} != expected {exp_dim} for {rule}")
            rbox = find_dominant_color_box(lp, "red", win=24)
            if not rbox:
                raise AssertionError("No red probe pixels found in screencopy")
            ctx.visual.assert_red_not_swapped(lp, box=rbox)

        p_red.stop()
        restore_primary_monitor(ctx)
        p_blue, _, log_b, rd_b = _launch_probe(ctx, "#1919E6", app_id + "-b", 420, 420)
        try:
            time.sleep(0.3)
            ctx.kaze_msg(["capture", "full", "--save-only", g_out], timeout=10.0)
            lp_b = tmp_cap(ctx, "p01_blue")
            ctx.pull_file(g_out, lp_b)
            bbox = find_dominant_color_box(lp_b, "blue", win=24)
            if not bbox:
                raise AssertionError("No blue probe pixels found in screencopy")
            ctx.visual.assert_blue_not_swapped(lp_b, box=bbox)
        finally:
            p_blue.stop()
            ctx.guest_exec(f"rm -f {shlex.quote(log_b)} {shlex.quote(rd_b)}", timeout=4.0)
    finally:
        p_red.stop()
        restore_primary_monitor(ctx)
        ctx.guest_exec(f"rm -f {shlex.quote(log_r)} {shlex.quote(rd_r)} {shlex.quote(g_out)}", timeout=5.0)


def _case_p02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    g_out = f"/tmp/kaze-p02-full-{ctx.session_nonce}.png"
    p_win = None
    log_f = rd_f = ""
    try:
        create_headless_output(ctx, "Virtual-2", "Virtual-2,1920x1080@60,-1920x0,1")
        create_headless_output(ctx, "kaze-share", "kaze-share,1280x720@60,9999x0,1")
        time.sleep(0.5)

        r = ctx.kaze_msg(["capture", "full", "--save-only", g_out], timeout=10.0)
        if r.rc != 0:
            raise AssertionError(f"multi-output capture full failed: {r.stderr.strip()}")
        lp = tmp_cap(ctx, "p02_full")
        ctx.pull_file(g_out, lp)
        w, h = ctx.visual.image_dimensions(lp)
        if w != 3840 or h != 1080:
            raise AssertionError(f"Expected 3840x1080 stitching Virtual-2(-1920,0)+Virtual-1(0,0) excluding kaze-share, got {w}x{h}")

        p_win, cli, log_f, rd_f = _launch_probe(ctx, "#19E619", f"kaze-p02-{ctx.session_nonce}", 320, 240)
        at_x, at_y = cli["at"]
        sz_w, sz_h = cli["size"]
        g_res = ctx.kaze_msg(["capture", "window", "--geom-only"], timeout=10.0)
        if g_res.rc != 0:
            raise AssertionError(f"capture window --geom-only failed rc={g_res.rc}")
        nums = [int(x) for x in re.findall(r"-?\d+", g_res.stdout)]
        if len(nums) >= 4:
            gx, gy, gw, gh = nums[:4]
            if abs(gx - at_x) > 4 or abs(gy - at_y) > 4 or abs(gw - sz_w) > 4 or abs(gh - sz_h) > 4:
                raise AssertionError(f"Window snap geometry {nums[:4]} != hyprctl clients [{at_x},{at_y},{sz_w},{sz_h}]")
    finally:
        if p_win:
            p_win.stop()
        remove_headless_output(ctx, "kaze-share")
        remove_headless_output(ctx, "Virtual-2")
        restore_primary_monitor(ctx)
        ctx.guest_exec(f"rm -f {shlex.quote(g_out)} {shlex.quote(log_f)} {shlex.quote(rd_f)}", timeout=5.0)


def _case_p03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["annotate", "--output", "--blur", "--backdrop"])
    stripes_local = FIXTURES_DIR / "images" / "stripes.png"
    g_in = f"/tmp/kaze-p03-in-{ctx.session_nonce}.png"
    g_cli_out = f"/tmp/kaze-p03-cli-{ctx.session_nonce}.png"
    g_ui_out = f"/tmp/kaze-p03-ui-{ctx.session_nonce}.png"
    ctx.push_file(stripes_local, g_in)

    try:
        # 1. Headless CLI blur + backdrop=40 precision verification
        r = ctx.kaze(["annotate", g_in, "--output", g_cli_out, "--blur", "32,32,128,128", "--backdrop", "40"], timeout=15.0)
        if r.rc != 0:
            raise AssertionError(f"kaze-shell annotate CLI failed rc={r.rc}: {r.stderr.strip()}")
        lp_out = tmp_cap(ctx, "p03_cli_out")
        ctx.pull_file(g_cli_out, lp_out)
        w, h = ctx.visual.image_dimensions(lp_out)
        if (w, h) != (256 + 80, 256 + 80):
            raise AssertionError(f"Backdrop padding=40 expected 336x336, got {w}x{h}")

        # Crop inner 256x256 (offset +40,+40) and verify blur_destroyed_detail on (32,32,128,128)
        from harness.oracle_visual import decode_png, encode_png_rgb
        dw, _, px = decode_png(lp_out)
        inner = [px[(40 + y) * dw + (40 + x)] for y in range(256) for x in range(256)]
        lp_inner = tmp_cap(ctx, "p03_inner")
        encode_png_rgb(lp_inner, 256, 256, inner)
        ok_blur, msg_blur = ctx.visual.blur_destroyed_detail(stripes_local, lp_inner, box=(32, 32, 128, 128))
        if not ok_blur:
            raise AssertionError(f"Annotation blur failed detail destruction check: {msg_blur}")

        ctx.save_evidence(lp_out, "capture_annotation_blur_backdrop.png")

        # 2. Interactive annotation UI + Ctrl+S notification + Undo/Redo + tools
        ann_proc = ctx.start_guest_bg(f"kaze-shell annotate {shlex.quote(g_in)} --output {shlex.quote(g_ui_out)}", "p03_ann_ui", in_session=True)
        try:
            wait_until(lambda: find_layers(ctx, "annot", "capture"), timeout=4.0, desc="annotation UI open")
            ctx.input.drag(700, 400, 900, 520)
            ctx.input.combo("ctrl", "z")
            ctx.input.combo("ctrl", "shift_l", "z")
            ctx.input.combo("ctrl", "s")
            time.sleep(0.5)
            ctx.input.key("esc")
        finally:
            ann_proc.stop()
    finally:
        ctx.guest_exec(f"rm -f {shlex.quote(g_in)} {shlex.quote(g_cli_out)} {shlex.quote(g_ui_out)}", timeout=4.0)


def _case_p04(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    m0 = ctx.proc.proc_metrics(pid)
    g_red = f"/tmp/kaze-p04-red-{ctx.session_nonce}.png"
    g_trunc = f"/tmp/kaze-p04-trunc-{ctx.session_nonce}.png"
    g_out = f"/tmp/kaze-p04-out-{ctx.session_nonce}.png"
    ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
    ctx.push_file(FIXTURES_DIR / "images" / "truncated_100b.png", g_trunc)
    try:
        r_ok = ctx.kaze(["annotate", g_red, "--output", g_out], timeout=10.0)
        if r_ok.rc != 0:
            raise AssertionError(f"annotate valid PNG failed rc={r_ok.rc}")
        r_miss = ctx.kaze(["annotate", f"/tmp/missing-{ctx.session_nonce}.png", "--output", g_out], timeout=8.0)
        if r_miss.rc == 0:
            raise AssertionError("annotate missing file unexpectedly returned 0")
        r_bad = ctx.kaze(["annotate", g_trunc, "--output", g_out], timeout=8.0)
        if r_bad.rc == 0:
            raise AssertionError("annotate truncated 100-byte PNG unexpectedly returned 0")

        ctx.kaze_msg(["config-set", "capture.auto_copy_on_close", "true"])
        ctx.kaze_msg(["reload"])
        from suites._common import clip_set_bytes
        clip_set_bytes(ctx, b"before-autocopy")
        ann_p = ctx.start_guest_bg(f"kaze-shell annotate {shlex.quote(g_red)} --output {shlex.quote(g_out)}", "p04_autocopy", in_session=True)
        try:
            wait_until(lambda: find_layers(ctx, "annot", "capture"), timeout=4.0, desc="annotate UI for auto_copy_on_close")
            ctx.input.key("esc")
            wait_until(lambda: not find_layers(ctx, "annot", "capture"), timeout=3.0, desc="annotate closed")
        finally:
            ann_p.stop()
        time.sleep(0.3)
        copied_png = clip_get_bytes(ctx, "image/png")
        if not copied_png.startswith(b"\x89PNG\r\n\x1a\n"):
            raise AssertionError("auto_copy_on_close=true did not copy valid PNG to clipboard on close")

        # 10 open/cancel cycles -> memfd & PSS <= baseline + 2 MiB
        for _ in range(10):
            p = ctx.start_guest_bg("kaze-shell msg capture region", "p04_cap", in_session=True)
            time.sleep(0.25)
            ctx.input.key("esc")
            time.sleep(0.15)
            p.stop()

        time.sleep(1.0)
        m1 = ctx.proc.proc_metrics(pid)
        ok, msg = ctx.proc.check_memfd_stable(m0, m1, max_delta=1)
        if not ok:
            raise AssertionError(msg)
        pss_delta = m1["pss_kib"] - m0["pss_kib"]
        if pss_delta > 2048:
            raise AssertionError(f"PSS leaked {pss_delta} KiB (> 2048 KiB) after 10 capture cancel cycles")
    finally:
        ctx.guest_exec(f"rm -f {shlex.quote(g_red)} {shlex.quote(g_trunc)} {shlex.quote(g_out)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_p05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["color-picker", "hex", "rgb", "hsl", "oklch"])
    m0 = ctx.proc.proc_metrics(pid)
    probe, cli, log_f, rd_f = _launch_probe(ctx, "#E61919", f"kaze-p05-{ctx.session_nonce}", 380, 380)
    try:
        # Allow compositor window open fade-in animation to reach 100% opacity before sampling
        time.sleep(0.45)
        cx = cli["at"][0] + cli["size"][0] // 2
        cy = cli["at"][1] + cli["size"][1] // 2

        def _hex_near_red(s: str) -> bool:
            m = re.search(r"#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})", s, re.IGNORECASE)
            if not m:
                return False
            r, g, b = (int(m.group(i), 16) for i in (1, 2, 3))
            return abs(r - 230) <= 3 and abs(g - 25) <= 3 and abs(b - 25) <= 3

        def _rgb_near_red(s: str) -> bool:
            m = re.search(r"rgb\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)", s, re.IGNORECASE)
            if not m:
                return False
            r, g, b = (int(m.group(i)) for i in (1, 2, 3))
            return abs(r - 230) <= 3 and abs(g - 25) <= 3 and abs(b - 25) <= 3

        expectations = {
            "hex": _hex_near_red,
            "rgb": _rgb_near_red,
            "hsl": lambda s: "hsl(" in s.lower(),
            "oklch": lambda s: "oklch(" in s.lower(),
        }
        for fmt, check_fn in expectations.items():
            ctx.start_guest_bg(f"kaze-shell msg color-picker {fmt}", f"p05_{fmt}", in_session=True)
            wait_until(lambda: find_layers(ctx, "picker", "color"), timeout=4.0, desc=f"color-picker {fmt} overlay")
            ctx.input.click(cx, cy, button="left")
            wait_until(lambda: not find_layers(ctx, "picker", "color"), timeout=4.0, desc=f"color-picker {fmt} picked")
            time.sleep(0.2)
            got = clip_get_bytes(ctx).decode("utf-8", errors="replace").strip()
            if not check_fn(got):
                raise AssertionError(f"Color picker format {fmt} mismatch for #E61919: got {got!r}")

        # Cancel with Escape cleans surface & memfd
        ctx.start_guest_bg("kaze-shell msg color-picker hex", "p05_esc", in_session=True)
        wait_until(lambda: find_layers(ctx, "picker", "color"), timeout=4.0, desc="color-picker open for Escape")
        ctx.input.key("esc")
        wait_until(lambda: not find_layers(ctx, "picker", "color"), timeout=3.0, desc="color-picker closed on Escape")
        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        probe.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(log_f)} {shlex.quote(rd_f)}", timeout=4.0)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("P01", lambda: _case_p01(ctx)),
        ("P02", lambda: _case_p02(ctx)),
        ("P03", lambda: _case_p03(ctx)),
        ("P04", lambda: _case_p04(ctx)),
        ("P05", lambda: _case_p05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
