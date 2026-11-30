"""Suite R (5I) — Window Switcher, Hot/Screen Corners & Notify/OSD Polish (R01..R05)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    create_headless_output,
    ensure_daemon,
    find_diff_bbox,
    find_dominant_color_box,
    find_layers,
    guest_dbus_rpc,
    hypr_clients,
    hypr_dispatch,
    launch_probe,
    read_click_probe_events,
    remove_headless_output,
    tmp_cap,
    wait_until,
    write_guest_file,
)

SUITE_ID = "R"
GROUP = "wave2"
CASE_IDS = [f"R{i:02d}" for i in range(1, 6)]

SET_PATH = "~/.local/state/kaze/settings.toml"


def _active_class(ctx: SuiteContext) -> str:
    w = ctx.proc.hypr_json("activewindow")
    return str(w.get("class") or w.get("initialClass") or "")


def _open_switcher_cmd(ctx: SuiteContext, extra: str = "") -> object:
    # Prefer public `kaze-switcher` CLI or `kaze-shell msg switcher-open`
    has_bin = ctx.in_session("command -v kaze-switcher >/dev/null 2>&1", timeout=3.0).rc == 0
    if has_bin:
        return ctx.start_guest_bg(f"kaze-switcher {extra}".strip(), "r_switcher", in_session=True)
    return ctx.start_guest_bg(f"kaze-shell msg switcher-open {extra}".strip(), "r_switcher", in_session=True)


def _require_switcher_surface(ctx: SuiteContext) -> None:
    has_bin = ctx.in_session("command -v kaze-switcher >/dev/null 2>&1", timeout=3.0).rc == 0
    help_txt = ctx.cli_snapshot.get("help", {}).get("stdout", "") + ctx.cli_snapshot.get("help", {}).get("stderr", "")
    if not has_bin and "switcher" not in help_txt.lower():
        raise AssertionError("Contract Violation: neither `kaze-switcher` nor `switcher` IPC command is present")


def _case_r01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    _require_switcher_surface(ctx)
    probes = []
    cleanup_files: list[str] = []
    try:
        ids = [f"kaze-r01-{lbl}-{ctx.session_nonce}" for lbl in ("a", "b", "c")]
        for cid, col in zip(ids, ("#E61919", "#19E619", "#1919E6")):
            p, _, lf, rf = launch_probe(ctx, color=col, app_id=cid, w=360, h=260)
            probes.append(p)
            cleanup_files.extend([lf, rf])
            time.sleep(0.15)

        wait_until(lambda: _active_class(ctx) == ids[2], timeout=4.0, desc="window C focused")

        # Hold Alt + tap Tab -> release Alt -> switches to MRU window B
        ctx.input.combo("alt", "tab", hold_s=0.2)
        wait_until(lambda: _active_class(ctx) == ids[1], timeout=4.0, desc="Alt+Tab MRU switched C -> B")

        # Open switcher, press Escape -> keeps current window B
        sp = _open_switcher_cmd(ctx)
        wait_until(lambda: find_layers(ctx, "switcher"), timeout=4.0, desc="switcher open for Escape test")
        ctx.input.key("esc")
        wait_until(lambda: not find_layers(ctx, "switcher"), timeout=3.0, desc="switcher closed on Escape")
        sp.stop()
        if _active_class(ctx) != ids[1]:
            raise AssertionError(f"Escape changed active window to {_active_class(ctx)} instead of keeping {ids[1]}")

        # 4 styles + 4 evidence screenshots
        shots: list[str] = []
        for style in ("carousel", "compact", "grid", "icons"):
            write_guest_file(ctx, SET_PATH, f'[switcher]\nlayout = "{style}"\n')
            ctx.kaze_msg(["reload"])
            time.sleep(0.25)
            sp = _open_switcher_cmd(ctx, f"--style {style}" if ctx.in_session("command -v kaze-switcher >/dev/null 2>&1").rc == 0 else "")
            try:
                lay = wait_until(lambda: (find_layers(ctx, "switcher") or [None])[0], timeout=4.0, desc=f"switcher {style}")
                cap = tmp_cap(ctx, f"r01_{style}")
                ctx.visual.capture(cap, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
                if ctx.visual.variance(cap) == 0.0:
                    raise AssertionError(f"Switcher style {style} rendered blank")
                ctx.save_evidence(cap, f"switcher_{style}.png")
                shots.append(cap)
                ctx.input.key("esc")
                wait_until(lambda: not find_layers(ctx, "switcher"), timeout=3.0, desc=f"close switcher {style}")
            finally:
                sp.stop()

        if ctx.visual.pixel_diff_ratio(shots[0], shots[2]) < 0.001 and ctx.visual.image_dimensions(shots[0]) == ctx.visual.image_dimensions(shots[2]):
            raise AssertionError("Switcher styles produced indistinguishable captures")
    finally:
        for p in probes:
            p.stop()
        if cleanup_files:
            ctx.guest_exec("rm -f " + " ".join(shlex.quote(f) for f in cleanup_files), timeout=4.0)
        ctx.restore_config(snap)


def _case_r02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    _require_switcher_surface(ctx)
    m0 = ctx.proc.proc_metrics(pid)
    probes = []
    cleanup_files: list[str] = []
    try:
        create_headless_output(ctx, "Virtual-2", "Virtual-2,1280x720@60,1920x0,1")
        hypr_dispatch(ctx, "workspace", "1", timeout=4.0)
        pa, _, la, ra = launch_probe(ctx, "#E61919", f"kaze-r02-same-{ctx.session_nonce}", 320, 240)
        pb, _, lb, rb = launch_probe(ctx, "#19E619", f"kaze-r02-same-{ctx.session_nonce}", 320, 240)
        probes.extend([pa, pb])
        cleanup_files.extend([la, ra, lb, rb])

        # Apply noscreenshare rule to red window A
        ctx.in_session(
            f"hyprctl keyword windowrulev2 'noscreenshare,class:^kaze-r02-same-{ctx.session_nonce}$' >/dev/null 2>&1 || true",
            timeout=4.0,
        )

        hypr_dispatch(ctx, "workspace", "2", timeout=4.0)
        pc, _, lc, rc = launch_probe(ctx, "#1919E6", f"kaze-r02-other-{ctx.session_nonce}", 320, 240)
        probes.append(pc)
        cleanup_files.extend([lc, rc])

        for scope in ("workspace", "monitor", "same-app"):
            sp = _open_switcher_cmd(ctx, f"--scope {scope}")
            try:
                lay = wait_until(lambda: (find_layers(ctx, "switcher") or [None])[0], timeout=4.0, desc=f"switcher --scope {scope}")
                cap = tmp_cap(ctx, f"r02_{scope}")
                ctx.visual.capture(cap, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
                if scope == "same-app":
                    # noscreenshare content of red window must NOT leak raw red pixels in preview
                    rbox = find_dominant_color_box(cap, "red", win=24)
                    if rbox:
                        r, _, b = ctx.visual.mean_rgb(cap, box=rbox)
                        if r > 200.0 and b < 40.0:
                            raise AssertionError("noscreenshare window content leaked raw red thumbnail in switcher")
                ctx.input.key("esc")
                wait_until(lambda: not find_layers(ctx, "switcher"), timeout=3.0, desc=f"close switcher {scope}")
            finally:
                sp.stop()

        # Press Delete repeatedly to close windows down to last one -> auto-exits cleanly
        sp_del = _open_switcher_cmd(ctx, "--scope workspace")
        try:
            wait_until(lambda: find_layers(ctx, "switcher"), timeout=4.0, desc="switcher open for Delete close")
            for _ in range(4):
                if not find_layers(ctx, "switcher"):
                    break
                ctx.input.key("delete")
                time.sleep(0.35)
            wait_until(lambda: not find_layers(ctx, "switcher"), timeout=4.0, desc="switcher auto-closed after last window deleted")
        finally:
            sp_del.stop()

        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        for p in probes:
            p.stop()
        remove_headless_output(ctx, "Virtual-2")
        hypr_dispatch(ctx, "workspace", "1", timeout=4.0)
        if cleanup_files:
            ctx.guest_exec("rm -f " + " ".join(shlex.quote(f) for f in cleanup_files), timeout=4.0)


def _case_r03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    tag = ctx.tag("r03hc")
    cnt_f = f"/tmp/kaze-{tag}.cnt"
    probe = None
    lp = rp = ""
    try:
        cfg = f"""
[hot_corners]
enabled = true
dwell_ms = 350
cooldown_ms = 1500
disable_on_fullscreen = true
top_left = "echo 1 >> {cnt_f}"

[screen_corners]
enabled = true
radius = 12
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        time.sleep(0.4)

        def _count() -> int:
            res = ctx.guest_exec(f"wc -l < {shlex.quote(cnt_f)} 2>/dev/null || echo 0", timeout=3.0)
            return int((res.stdout.strip() or "0").splitlines()[-1])

        # 1. Early leave (< dwell_ms) does not fire
        ctx.input.move(0, 0)
        time.sleep(0.12)
        ctx.input.move(400, 400)
        time.sleep(0.45)
        if _count() != 0:
            raise AssertionError("Hot corner fired despite leaving before dwell_ms")

        # 2. Full dwell fires once, then cooldown_ms prevents immediate re-fire
        ctx.input.move(0, 0)
        wait_until(lambda: _count() >= 1, timeout=2.0, desc="hot corner fired after dwell_ms")
        ctx.input.move(400, 400)
        time.sleep(0.15)
        ctx.input.move(0, 0)
        time.sleep(0.5)
        if _count() != 1:
            raise AssertionError(f"Hot corner bypassed cooldown_ms (count={_count()})")
        ctx.input.move(400, 400)
        time.sleep(1.6)

        # 3. disable_on_fullscreen=true suppresses hot corner
        probe, _, lp, rp = launch_probe(ctx, "#E61919", f"kaze-r03fs-{ctx.session_nonce}", 1920, 1080, fullscreen=True)
        ctx.input.move(0, 0)
        time.sleep(0.55)
        if _count() != 1:
            raise AssertionError("Hot corner fired while fullscreen window active (disable_on_fullscreen=true)")
        probe.stop()
        probe = None
        ctx.guest_exec(f"rm -f {shlex.quote(lp)} {shlex.quote(rp)}", timeout=4.0)

        # 4. Screen Corners (radius=12) 100% click-through at (1918, 1)
        probe, _, lp, rp = launch_probe(
            ctx,
            "#19E619",
            f"kaze-r03sc-{ctx.session_nonce}",
            1920,
            1080,
            fullscreen=False,
            floating_rect=(0, 0, 1920, 1080),
        )
        wait_until(lambda: find_layers(ctx, "corner"), timeout=4.0, desc="screen corner overlay layer present")
        ctx.input.click(1918, 1, button="left")
        evs = wait_until(
            lambda: [e for e in read_click_probe_events(ctx, lp) if e.get("state") == "pressed"],
            timeout=4.0,
            desc="click at (1918, 1) passed through screen corner to probe window",
        )
        if evs[-1]["x"] < 1900 or evs[-1]["y"] > 10:
            raise AssertionError(f"Screen corner click-through coord mismatch: {evs[-1]}")
    finally:
        if probe:
            probe.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(cnt_f)} {shlex.quote(lp)} {shlex.quote(rp)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_r04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    try:
        cfg = """
[notifications]
group_by_app = true
newest_on_edge = true
show_progress_bar = true
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["dnd-off"])
        ctx.kaze_msg(["notify-clear"])
        time.sleep(0.3)

        app = f"kaze-r04-{ctx.session_nonce}"
        for idx in range(6):
            guest_dbus_rpc(
                ctx,
                "notify",
                {"app_name": app, "summary": f"{ctx.tag('r04g')} #{idx}", "body": "Grouped card body", "expire_timeout": 15000},
            )
            time.sleep(0.06)

        lays = wait_until(lambda: [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()], timeout=4.0, desc="grouped notification layer")
        if len(lays) != 1:
            raise AssertionError(f"group_by_app expected 1 grouped surface, got {len(lays)}")
        gbox = (lays[0]["x"], lays[0]["y"], lays[0]["w"], lays[0]["h"])
        p_grp = tmp_cap(ctx, "r04_grouped")
        ctx.visual.capture(p_grp, region=gbox)
        ctx.save_evidence(p_grp, "notify_group_by_app.png")

        # Click grouped card to expand -> height/layers grow; click again to collapse
        ctx.input.click(lays[0]["x"] + lays[0]["w"] // 2, lays[0]["y"] + lays[0]["h"] // 2, button="left")
        time.sleep(0.35)
        lays_exp = [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()]
        total_h_exp = sum(l["h"] for l in lays_exp)
        if len(lays_exp) <= 1 and total_h_exp <= lays[0]["h"] + 20:
            raise AssertionError("Clicking grouped +5 notification card did not expand stack")
        ctx.input.click(lays[0]["x"] + lays[0]["w"] // 2, lays[0]["y"] + 20, button="left")
        time.sleep(0.3)

        # newest_on_edge + show_progress_bar + hover pause 5s + hint value=65
        ctx.kaze_msg(["notify-clear"])
        time.sleep(0.2)
        guest_dbus_rpc(
            ctx,
            "notify",
            {
                "app_name": app + "-prog",
                "summary": ctx.tag("r04prog"),
                "body": "Progress 65% hover pause",
                "hints": {"value": {"sig": "i", "val": 65}},
                "expire_timeout": 1800,
            },
        )
        pl = wait_until(
            lambda: [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()],
            timeout=3.0,
            desc="progress notification shown",
        )[0]
        p_prog = tmp_cap(ctx, "r04_prog")
        ctx.visual.capture(p_prog, region=(pl["x"], pl["y"], pl["w"], pl["h"]))
        if ctx.visual.variance(p_prog) == 0.0:
            raise AssertionError("Notification with value=65 progress bar rendered blank")

        # Hover for 5s (> 1.8s timeout) -> must remain visible
        ctx.input.move(pl["x"] + pl["w"] // 2, pl["y"] + pl["h"] // 2)
        time.sleep(5.0)
        still = [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()]
        if not still:
            raise AssertionError("Notification dismissed despite continuous pointer hover (hover pause failed)")
        ctx.input.move(960, 540)
        wait_until(
            lambda: not [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()],
            timeout=5.0,
            desc="notification expires once pointer leaves",
        )
    finally:
        ctx.input.move(960, 540)
        ctx.kaze_msg(["notify-clear"])
        ctx.restore_config(snap)


def _case_r05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    m0 = ctx.proc.proc_metrics(pid)
    orig_vol = ctx.in_session("wpctl get-volume @DEFAULT_AUDIO_SINK@", timeout=5.0, check=True).stdout.strip()
    orig_kb = ""
    try:
        kb_opt = ctx.in_session("hyprctl -j getoption input:kb_layout", timeout=4.0)
        if kb_opt.rc == 0 and kb_opt.stdout.strip():
            orig_kb = str(json.loads(kb_opt.stdout).get("str", "")).strip()
    except Exception:
        orig_kb = ""
    try:
        write_guest_file(ctx, SET_PATH, '[island]\nabsorb_osd = false\n[osd]\nposition = "center"\n')
        ctx.kaze_msg(["reload"])
        time.sleep(0.3)

        target_vol = "60%" if "0.55" in orig_vol else "55%"
        ctx.in_session(f"wpctl set-volume @DEFAULT_AUDIO_SINK@ {target_vol}", timeout=4.0, check=True)
        osd = wait_until(lambda: (find_layers(ctx, "osd") or [None])[0], timeout=3.0, desc="center OSD visible")
        cx, cy = osd["x"] + osd["w"] / 2.0, osd["y"] + osd["h"] / 2.0
        if abs(cx - 960.0) > 150.0 or abs(cy - 540.0) > 180.0:
            raise AssertionError(f"OSD position='center' not centered: center=({cx:.1f},{cy:.1f})")
        wait_until(lambda: not find_layers(ctx, "osd"), timeout=4.0, desc="volume OSD dismissed")

        # Lock Keys OSD
        ctx.input.key("caps_lock")
        wait_until(lambda: find_layers(ctx, "osd"), timeout=3.0, desc="Lock Keys OSD appeared on CapsLock")
        ctx.input.key("caps_lock")
        wait_until(lambda: not find_layers(ctx, "osd"), timeout=4.0, desc="Lock Keys OSD auto-dismissed")

        # Keyboard Layout OSD (ensure >=2 XKB layouts exist via Hyprland Lua config before cycling)
        ctx.in_session("""hyprctl eval 'hl.config({ input = { kb_layout = "us,de" } })' >/dev/null 2>&1 || hyprctl keyword input:kb_layout us,de >/dev/null 2>&1 || true""", timeout=4.0)
        time.sleep(0.25)
        ctx.in_session("hyprctl switchxkblayout all next >/dev/null 2>&1 || true", timeout=4.0)
        wait_until(lambda: find_layers(ctx, "osd"), timeout=3.0, desc="Keyboard Layout OSD appeared")
        wait_until(lambda: not find_layers(ctx, "osd"), timeout=4.0, desc="Keyboard Layout OSD auto-dismissed")

        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        kb_restore = orig_kb or "us"
        ctx.in_session(
            f"hyprctl eval {shlex.quote(f'hl.config({{ input = {{ kb_layout = {json.dumps(kb_restore)} }} }})')} >/dev/null 2>&1 || "
            f"hyprctl keyword input:kb_layout {shlex.quote(kb_restore)} >/dev/null 2>&1 || true",
            timeout=4.0,
        )
        parts = orig_vol.split()
        if len(parts) >= 2:
            ctx.in_session(f"wpctl set-volume @DEFAULT_AUDIO_SINK@ {parts[1]}", timeout=4.0)
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("R01", lambda: _case_r01(ctx)),
        ("R02", lambda: _case_r02(ctx)),
        ("R03", lambda: _case_r03(ctx)),
        ("R04", lambda: _case_r04(ctx)),
        ("R05", lambda: _case_r05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
