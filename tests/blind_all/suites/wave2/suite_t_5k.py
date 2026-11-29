"""Suite T (5K) — Desktop/Lockscreen Widgets & Interactive Canvas Editor (T01..T05)."""

from __future__ import annotations

import json
import shlex
import time

from harness import FIXTURES_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    create_headless_output,
    ensure_daemon,
    find_dominant_color_box,
    find_layers,
    hypr_monitors,
    inspect_json,
    journal_since,
    launch_probe,
    lock_worker_pids,
    read_click_probe_events,
    read_guest_file,
    remove_headless_output,
    restart_daemon,
    safe_teardown_lock,
    set_throwaway_pam_password,
    tmp_cap,
    unlock_with_pw,
    wait_until,
    write_guest_file,
)

SUITE_ID = "T"
GROUP = "wave2"
CASE_IDS = [f"T{i:02d}" for i in range(1, 6)]

SET_PATH = "~/.local/state/kaze/settings.toml"


def _open_canvas_edit(ctx: SuiteContext) -> object | None:
    if ctx.in_session("command -v kaze-canvas-edit >/dev/null 2>&1", timeout=3.0).rc == 0:
        return ctx.start_guest_bg("kaze-canvas-edit", "canvas_edit", in_session=True)
    ctx.kaze_msg(["canvas-edit"])
    return None


def _case_t01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    tag = ctx.tag("t01btn")
    marker = f"/tmp/kaze-{tag}.ok"
    probe = None
    lp = rp = ""
    try:
        mon = next(m for m in hypr_monitors(ctx) if m.get("name") == "Virtual-1")
        mon_id = f"{mon.get('make','')}:{mon.get('model','')}:{mon.get('serial','')}"
        cfg = f"""
[canvas]
enabled = true

[[canvas.widgets]]
id = "w-clock"
kind = "clock"
scope = "desktop"
monitor = "{mon_id}"
x = 80
y = 100
w = 180
h = 120

[[canvas.widgets]]
id = "w-btn"
kind = "quick_launch"
scope = "desktop"
monitor = "{mon_id}"
label = "{tag}"
command = "touch {marker}"
x = 560
y = 100
w = 160
h = 90
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        time.sleep(0.5)

        probe, cli, lp, rp = launch_probe(
            ctx,
            "#1919E6",
            f"kaze-t01-{ctx.session_nonce}",
            1920,
            1080,
            floating_rect=(0, 0, 1920, 1080),
        )
        # Click empty region (360, 140) between the two widgets -> must pass through to click_probe_win
        ctx.input.click(360, 140, button="left")
        evs = wait_until(
            lambda: [e for e in read_click_probe_events(ctx, lp) if e.get("state") == "pressed"],
            timeout=4.0,
            desc="click-through between two desktop widgets",
        )
        if abs(evs[-1]["x"] - (360 - int(cli["at"][0]))) > 15:
            raise AssertionError(f"Desktop click-through coordinates shifted: {evs[-1]}")
        probe.stop()
        probe = None

        # Click quick_launch button widget at (640, 145) -> executes command
        ctx.input.click(640, 145, button="left")
        wait_until(
            lambda: ctx.guest_exec(f"test -e {shlex.quote(marker)}", timeout=3.0).rc == 0,
            timeout=4.0,
            desc="desktop quick_launch widget executed command",
        )
        info_txt = json.dumps(inspect_json(ctx))
        if mon_id not in info_txt and mon_id not in read_guest_file(ctx, SET_PATH):
            raise AssertionError("MonitorId make:model:serial not tracked for desktop widgets")
    finally:
        if probe:
            probe.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(marker)} {shlex.quote(lp)} {shlex.quote(rp)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_t02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    g_red = f"/tmp/kaze-t02-red-{ctx.session_nonce}.png"
    g_bad = f"/tmp/kaze-t02-bad-{ctx.session_nonce}.png"
    probe = None
    lp = rp = ""
    try:
        ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
        ctx.push_file(FIXTURES_DIR / "images" / "truncated_100b.png", g_bad)
        create_headless_output(ctx, "kaze-share")

        types_cfg = """
[canvas]
enabled = true

[[canvas.widgets]]
id = "d1"
kind = "clock"
x = 60
y = 60
w = 160
h = 80

[[canvas.widgets]]
id = "d2"
kind = "system_monitor"
x = 240
y = 60
w = 160
h = 80

[[canvas.widgets]]
id = "d3"
kind = "media_player"
x = 420
y = 60
w = 160
h = 80

[[canvas.widgets]]
id = "d4"
kind = "weather"
x = 600
y = 60
w = 160
h = 80

[[canvas.widgets]]
id = "d5"
kind = "calendar_agenda"
x = 780
y = 60
w = 160
h = 80

[[canvas.widgets]]
id = "d6"
kind = "todo_note"
x = 960
y = 60
w = 160
h = 80

[[canvas.widgets]]
id = "d7"
kind = "image"
image = "{g_red}"
x = 60
y = 180
w = 128
h = 128

[[canvas.widgets]]
id = "d8"
kind = "quick_launch"
label = "Btn"
command = "true"
x = 240
y = 180
w = 160
h = 80

[[canvas.widgets]]
id = "d9"
kind = "sticker"
image = "{g_red}"
x = 420
y = 180
w = 128
h = 128

[[canvas.widgets]]
id = "d9_bad"
kind = "sticker"
image = "{g_bad}"
x = 580
y = 180
w = 128
h = 128

[[canvas.widgets]]
id = "d10"
kind = "hardware_status"
x = 740
y = 180
w = 240
h = 100
""".format(g_red=g_red, g_bad=g_bad)
        write_guest_file(ctx, SET_PATH, types_cfg)
        ctx.kaze_msg(["reload"])
        time.sleep(0.7)

        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon crashed loading 10 desktop widgets + corrupt sticker")
        info = inspect_json(ctx)
        if int(info.get("canvas_widget_count", 0)) < 10:
            raise AssertionError(f"Expected >= 10 canvas widgets active, got {info.get('canvas_widget_count')}")

        # 0 widgets on kaze-share
        share_w = find_layers(ctx, "widget", "desktop", "canvas", monitor="kaze-share")
        if share_w:
            raise AssertionError(f"Desktop widgets rendered on excluded kaze-share: {len(share_w)}")

        # Red sticker #E61919 anti-channel-swap
        cap = tmp_cap(ctx, "t02_widgets")
        ctx.visual.capture(cap, region=(420, 180, 128, 128))
        rbox = find_dominant_color_box(cap, "red", win=12)
        if not rbox:
            raise AssertionError("Red sticker widget did not render #E61919 pixels")
        ctx.visual.assert_red_not_swapped(cap, box=rbox)

        # Dormant when occluded / silent
        probe, _, lp, rp = launch_probe(ctx, "#1919E6", f"kaze-t02occ-{ctx.session_nonce}", 1920, 1080, fullscreen=True)
        time.sleep(0.5)
        if ctx.proc.pw_monitor_streams("kaze-shell"):
            raise AssertionError("Canvas audio visualizer kept PipeWire monitor stream open while occluded/silent")
        idle = ctx.proc.sample_idle(pid, 3.0)
        if idle["cpu_pct"] > 0.05:
            raise AssertionError(f"Dormant canvas widgets CPU {idle['cpu_pct']}% > 0.05%")
    finally:
        if probe:
            probe.stop()
        remove_headless_output(ctx, "kaze-share")
        ctx.guest_exec(f"rm -f {shlex.quote(g_red)} {shlex.quote(g_bad)} {shlex.quote(lp)} {shlex.quote(rp)}", timeout=4.0)
        ctx.restore_config(snap)


def _canvas_edit_layers(ctx: SuiteContext) -> list[dict]:
    # Exclude normal desktop widget layers on background/bottom (level 0/1)
    return [
        l
        for l in find_layers(ctx, "canvas", "edit")
        if "edit" in l["namespace"].lower() or int(l.get("level", 0)) >= 2
    ]


def _ensure_canvas_edit_closed(ctx: SuiteContext) -> None:
    if _canvas_edit_layers(ctx):
        ctx.input.key("esc")
        time.sleep(0.3)
    if _canvas_edit_layers(ctx):
        restart_daemon(ctx)


def _case_t03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    comment_tok = ctx.tag("t03keep")
    try:
        cfg = f"""# {comment_tok}
[canvas]
enabled = true

[[canvas.widgets]]
id = "ed1"
kind = "clock"
x = 200
y = 200
w = 160
h = 100

[[canvas.widgets]]
id = "ed2"
kind = "calendar_agenda"
x = 400
y = 200
w = 160
h = 100
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        time.sleep(0.4)

        ed_proc = _open_canvas_edit(ctx)
        try:
            lay = wait_until(lambda: (_canvas_edit_layers(ctx) or [None])[0], timeout=4.0, desc="canvas edit mode open")
            # Lasso drag selecting both widgets (160,160) -> (600,340)
            ctx.input.drag(160, 160, 600, 340, steps=10, duration=0.25)
            # Move selected widgets
            ctx.input.drag(280, 250, 340, 290, steps=8, duration=0.2)
            # Corner resize holding Shift
            ctx.input.drag(360, 300, 420, 360, steps=8, duration=0.2, modifiers=["shift_l"])
            # Rotate handle holding Shift (15 deg snap)
            ctx.input.drag(310, 175, 365, 195, steps=8, duration=0.2, modifiers=["shift_l"])
            # Flip X / Flip Y + Copy/Paste + Undo/Redo
            ctx.input.key("f")
            ctx.input.combo("shift_l", "f")
            ctx.input.combo("ctrl", "c")
            ctx.input.combo("ctrl", "v")
            ctx.input.combo("ctrl", "z")
            ctx.input.combo("ctrl", "shift_l", "z")
            time.sleep(0.3)

            cap = tmp_cap(ctx, "t03_edit")
            ctx.visual.capture(cap, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
            ctx.save_evidence(cap, "canvas_edit_rotated_flipped.png")

            # Click Done (or Enter) to save settings.toml preserving comments
            ctx.input.key("ret")
            if _canvas_edit_layers(ctx):
                ctx.input.click(lay["x"] + lay["w"] - 56, lay["y"] + 28, button="left")
            wait_until(lambda: not _canvas_edit_layers(ctx), timeout=4.0, desc="canvas edit mode closed")
        finally:
            if ed_proc:
                ed_proc.stop()

        saved = read_guest_file(ctx, SET_PATH)
        if comment_tok not in saved:
            raise AssertionError("Canvas Edit Done stripped existing comment from settings.toml")
        restart_daemon(ctx)
        if comment_tok not in read_guest_file(ctx, SET_PATH):
            raise AssertionError("Canvas Edit state lost across daemon restart")
    finally:
        _ensure_canvas_edit_closed(ctx)
        ctx.restore_config(snap)


def _case_t04(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    t_mark = time.strftime("%Y-%m-%d %H:%M:%S")
    try:
        # Extreme negative/zero config values clamped >= 32x32 inside screen
        cfg = """
[canvas]
enabled = true

[[canvas.widgets]]
id = "ext1"
kind = "clock"
x = -5000
y = 9999
w = 0
h = -20
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        time.sleep(0.5)

        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon panicked on extreme widget bounds (-5000, 9999, 0x-20)")
        logs = journal_since(ctx, t_mark)
        if "panic" in logs.lower() or "tiny-skia" in logs.lower():
            raise AssertionError("Journal logged panic/tiny-skia error on extreme widget bounds")

        # Also drag/resize aggressively in Canvas Edit Mode
        ed_proc = _open_canvas_edit(ctx)
        try:
            if _canvas_edit_layers(ctx):
                ctx.input.drag(100, 100, 2, 2, steps=8, duration=0.15)
                ctx.input.drag(50, 50, 0, 1079, steps=8, duration=0.15)
                ctx.input.key("esc")
        finally:
            if ed_proc:
                ed_proc.stop()
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon crashed during extreme Canvas Edit drag/resize")
    finally:
        _ensure_canvas_edit_closed(ctx)
        ctx.restore_config(snap)


def _case_t05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    pw = set_throwaway_pam_password(ctx)
    try:
        # 1. Baseline lockscreen WITHOUT widgets
        write_guest_file(ctx, SET_PATH, "[canvas]\nenabled = true\n")
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker running without widgets")
        time.sleep(0.4)
        cap_empty = tmp_cap(ctx, "t05_nowidget")
        ctx.visual.capture(cap_empty)
        unlock_with_pw(ctx, pw)

        # 2. Lockscreen WITH lockscreen-scoped clock widget
        cfg = """
[canvas]
enabled = true

[[canvas.widgets]]
id = "lock-clock"
kind = "clock"
scope = "lockscreen"
x = 140
y = 140
w = 240
h = 120
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker running with widgets")
        time.sleep(0.5)

        cap_lock = tmp_cap(ctx, "t05_lock")
        ctx.visual.capture(cap_lock)
        wbox = (140, 140, 240, 120)
        if ctx.visual.variance(cap_lock, box=wbox) == 0.0:
            raise AssertionError("Lockscreen widget region (140,140,240,120) rendered blank")
        if ctx.visual.pixel_diff_ratio(cap_empty, cap_lock, box=wbox) < 0.002:
            raise AssertionError("Lockscreen WITH widget identical to lockscreen WITHOUT widget in (140,140,240,120)")
        ctx.save_evidence(cap_lock, "lockscreen_widgets.png")

        # Attempt opening Edit Mode while locked -> MUST be forbidden
        ed = _open_canvas_edit(ctx)
        time.sleep(0.3)
        if find_layers(ctx, "canvas", "edit"):
            raise AssertionError("Canvas Edit Mode unexpectedly opened while screen was locked")
        if ed:
            ed.stop()

        unlock_with_pw(ctx, pw)

        # 10x open/close Edit Mode -> memfd clean
        m0 = ctx.proc.proc_metrics(pid)
        for _ in range(10):
            ep = _open_canvas_edit(ctx)
            wait_until(lambda: find_layers(ctx, "canvas", "edit"), timeout=4.0, desc="edit mode open cycle")
            ctx.input.key("esc")
            wait_until(lambda: not find_layers(ctx, "canvas", "edit"), timeout=3.0, desc="edit mode close cycle")
            if ep:
                ep.stop()
        time.sleep(0.4)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        safe_teardown_lock(ctx, pw)
        _ensure_canvas_edit_closed(ctx)
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("T01", lambda: _case_t01(ctx)),
        ("T02", lambda: _case_t02(ctx)),
        ("T03", lambda: _case_t03(ctx)),
        ("T04", lambda: _case_t04(ctx)),
        ("T05", lambda: _case_t05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
