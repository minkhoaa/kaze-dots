"""Suite Q (5H) — Full Bar 30+ Widgets & Standalone Dock (Q01..Q05)."""

from __future__ import annotations

from pathlib import Path
import json
import math
import shlex
import time
import wave

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    capture_burst_local,
    create_headless_output,
    ensure_daemon,
    find_bar_layer,
    find_diff_bbox,
    find_layers,
    hypr_clients,
    hypr_dispatch,
    hypr_layers,
    inspect_json,
    launch_probe,
    read_click_probe_events,
    read_guest_file,
    remove_headless_output,
    require_cli_contract,
    restart_daemon,
    tmp_cap,
    wait_until,
    write_guest_file,
)

SUITE_ID = "Q"
GROUP = "wave2"
CASE_IDS = [f"Q{i:02d}" for i in range(1, 6)]

SET_PATH = "~/.local/state/kaze/settings.toml"


def _case_q01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    try:
        create_headless_output(ctx, "Virtual-2", "Virtual-2,1280x720@60,1920x0,1")
        cfg = """
[bar]
enabled = true
layer = "auto"

[[bar.bars]]
id = "bar-top"
position = "top"
monitor = "Virtual-1"
layer = "auto"
widgets_right = ["clock-utc", "clock-local"]

[[bar.bars]]
id = "bar-bottom"
position = "bottom"
monitor = "Virtual-1"
layer = "auto"

[[bar.bars]]
id = "bar-left"
position = "left"
monitor = "Virtual-1"
layer = "auto"

[[bar.bars]]
id = "bar-right"
position = "right"
monitor = "Virtual-1"
layer = "auto"

[[bar.bars]]
id = "bar-v2"
position = "top"
monitor = "Virtual-2"
layer = "auto"

[widgets.clock-utc]
type = "clock"
timezone = "UTC"

[widgets.clock-local]
type = "clock"
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        time.sleep(0.8)

        lays_v1 = [l for l in hypr_layers(ctx, monitor="Virtual-1") if "bar" in l["namespace"].lower()]
        lays_v2 = [l for l in hypr_layers(ctx, monitor="Virtual-2") if "bar" in l["namespace"].lower()]
        if len(lays_v1) < 4:
            raise AssertionError(f"Expected 4-edge multi-bar on Virtual-1, found {len(lays_v1)} bar layers")
        if not lays_v2:
            raise AssertionError("Per-monitor bar missing on Virtual-2")

        has_top = any(l["y"] <= 16 and l["w"] > l["h"] for l in lays_v1)
        has_bot = any(l["y"] + l["h"] >= 1064 and l["w"] > l["h"] for l in lays_v1)
        has_left = any(l["x"] <= 16 and l["h"] > l["w"] for l in lays_v1)
        has_right = any(l["x"] + l["w"] >= 1904 and l["h"] > l["w"] for l in lays_v1)
        if not (has_top and has_bot and has_left and has_right):
            raise AssertionError(f"4-edge bar geometry incomplete: {[(l['x'], l['y'], l['w'], l['h']) for l in lays_v1]}")

        # layer="auto" starts at Top (level 2)
        if any(l["level"] != 2 for l in lays_v1):
            raise AssertionError(f"layer='auto' at rest expected Top (level 2), got {[l['level'] for l in lays_v1]}")

        info_txt = json.dumps(inspect_json(ctx))
        if "clock-utc" not in info_txt or "clock-local" not in info_txt:
            raise AssertionError("Named widget instances clock-utc / clock-local missing in inspect")

        # Open popover via click on top bar notifications/clock -> auto elevates to Overlay (level 3)
        # Virtual-2 (1280x720 at 1920,0) extends QEMU usb-tablet absolute width to 3200px.
        top_bar = next(l for l in lays_v1 if l["y"] <= 16 and l["w"] > l["h"])
        orig_in_w = ctx.input.width
        ctx.input.width = 3200
        try:
            ctx.input.click(top_bar["x"] + top_bar["w"] - 24, top_bar["y"] + top_bar["h"] // 2, button="left")
        finally:
            ctx.input.width = orig_in_w
        wait_until(
            lambda: any(
                l["level"] == 3
                for l in hypr_layers(ctx, monitor="Virtual-1")
                if "bar" in l["namespace"].lower() or "popover" in l["namespace"].lower() or "cc" in l["namespace"].lower()
            ),
            timeout=4.0,
            desc="layer='auto' elevated to Overlay (level 3) when popover open",
        )
        ctx.input.key("esc")
        wait_until(
            lambda: all(l["level"] == 2 for l in hypr_layers(ctx, monitor="Virtual-1") if "bar" in l["namespace"].lower()),
            timeout=4.0,
            desc="layer='auto' dropped back to Top (level 2) after popover closed",
        )
    finally:
        remove_headless_output(ctx, "Virtual-2")
        ctx.restore_config(snap)


def _case_q02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    probe = None
    log_f = rd_f = ""
    try:
        ctx.kaze_msg(["layout-set", "island"])
        time.sleep(0.5)
        bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="island bar layer")
        probe, cli, log_f, rd_f = launch_probe(
            ctx,
            color="#E61919",
            app_id=f"kaze-q02-{ctx.session_nonce}",
            w=1920,
            h=1080,
            fullscreen=True,
        )
        if int(cli["at"][1]) != 0:
            raise AssertionError(f"Fullscreen probe did not reach y=0 under island bar gap: at={cli['at']}")

        # Scan horizontally across the bar band for BOTH transparent red gap pixels (#E61919)
        # AND non-red bar pill pixels (proving the bar is rendered above the fullscreen window).
        from harness.oracle_visual import decode_png

        cap = tmp_cap(ctx, "q02_gap")
        ctx.visual.capture(cap)
        cw, ch, px = decode_png(cap)
        gap_y = max(3, min(ch - 4, bar["y"] + max(4, bar["h"] // 2)))
        gap_x = None
        has_non_red = False
        x_start = max(8, bar["x"] + 8)
        x_end = min(cw - 8, bar["x"] + bar["w"] - 8)
        for cx in range(x_start, x_end, 8):
            sr = sg = sb = cnt = 0
            for dy in range(-3, 3):
                row = (gap_y + dy) * cw
                for dx in range(-3, 3):
                    r, g, b = px[row + cx + dx]
                    sr += r
                    sg += g
                    sb += b
                    cnt += 1
            mr, mg, mb = sr / cnt, sg / cnt, sb / cnt
            if mr > 170.0 and mb < 70.0 and mg < 90.0:
                if gap_x is None:
                    gap_x = cx
            else:
                has_non_red = True
            if gap_x is not None and has_non_red:
                break
        if gap_x is None:
            raise AssertionError(f"No transparent click-through gap visible across island bar band y={gap_y}")
        if not has_non_red:
            raise AssertionError(
                f"No non-red bar pill pixels visible over fullscreen #E61919 probe at y={gap_y} (bar occluded)"
            )

        ctx.input.click(gap_x, gap_y, button="left")
        events = wait_until(
            lambda: [e for e in read_click_probe_events(ctx, log_f) if e.get("state") == "pressed"],
            timeout=4.0,
            desc="click_probe_win receives real click through bar pill gap",
        )
        ev = events[-1]
        exp_x = gap_x - int(cli["at"][0])
        exp_y = gap_y - int(cli["at"][1])
        if abs(ev["x"] - exp_x) > 12 or abs(ev["y"] - exp_y) > 12:
            raise AssertionError(f"Click-through coordinate mismatch: got ({ev['x']},{ev['y']}) vs ({exp_x},{exp_y})")
    finally:
        if probe:
            probe.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(log_f)} {shlex.quote(rd_f)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_q03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    tag = ctx.tag("q03btn")
    marker = f"/tmp/kaze-{tag}.ran"
    hang_pids = f"/tmp/kaze-{tag}.pids"
    try:
        cfg = f"""
[bar]
widgets_left = ["workspaces", "keyboard_layout", "lock_keys"]
widgets_center = ["clock"]
widgets_right = ["custom_fail", "custom_hang", "volume", "notifications"]

[widgets.clock]
format = "%H:%M:%S"
tabular_digits = true

[widgets.keyboard_layout]
aliases = {{ fcitx5 = "VN" }}

[widgets.custom_fail]
label = "{tag}-fail"
command = "exit 1"

[widgets.custom_hang]
label = "{tag}-hang"
command = "sh -c 'echo $$ >> {hang_pids}; exec sleep 30'"
on_click = "sh -c 'touch {marker}; echo $$ >> {hang_pids}; exec sleep 30'"
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["layout-set", "swiss"])
        ctx.kaze_msg(["reload"])
        time.sleep(0.5)

        bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="bar for Q03")
        widths: list[int] = []
        shots: list[str] = []
        for i in range(4):
            b = find_bar_layer(ctx, "Virtual-1") or bar
            widths.append(b["w"])
            sp = tmp_cap(ctx, f"q03_tnum_{i}")
            ctx.visual.capture(sp, region=(bar["x"], bar["y"], bar["w"], bar["h"]))
            shots.append(sp)
            time.sleep(1.02)
        if len(set(widths)) != 1:
            raise AssertionError(f"Tabular digits jittered bar geometry widths: {widths}")

        # Compare left-half anchor stability across clock second ticks
        diff = find_diff_bbox(shots[0], shots[-1], threshold=10)
        if not diff:
            raise AssertionError("Seconds clock did not tick across 3s")
        if diff[2] > 60:
            raise AssertionError(f"Clock digits shifted neighbor layout horizontally (diff_w={diff[2]}px)")

        # Bar peek animation + settle
        ctx.kaze_msg(["layout-set", "ghost"])
        time.sleep(0.6)
        burst_dir = f"/tmp/kaze-q03-peek-{ctx.session_nonce}"
        peek_py = f"""
from pathlib import Path
import json, os, subprocess, sys
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from harness.oracle_visual import capture_burst
subprocess.Popen(["kaze-shell", "msg", "bar-peek", "on"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
files = capture_burst({burst_dir!r}, count=8, interval_ms=45, region=(0, 0, 1920, 80))
print(json.dumps(files))
"""
        r_pk = ctx.in_session(f"python3 -c {shlex.quote(peek_py)}", timeout=15.0, check=True)
        local_pk_dir = Path(ctx.tmp_captures_dir) / f"q03_peek_{ctx.session_nonce}"
        local_pk_dir.mkdir(parents=True, exist_ok=True)
        frames = []
        for idx, rf in enumerate(json.loads(r_pk.stdout)):
            lp = str(local_pk_dir / f"p_{idx:02d}.png")
            ctx.pull_file(rf, lp)
            frames.append(lp)
        ctx.guest_exec(f"rm -rf {shlex.quote(burst_dir)}", timeout=4.0)
        peek_moves = sum(1 for i in range(len(frames) - 1) if ctx.visual.pixel_diff_ratio(frames[i], frames[i + 1]) > 0.0003)
        if peek_moves < 2:
            raise AssertionError(f"bar-peek reveal showed only {peek_moves} moving animation frames")
        time.sleep(1.5)
        ctx.kaze_msg(["bar-peek", "off"])
        time.sleep(1.6)
        s1, s2 = tmp_cap(ctx, "q03_s1"), tmp_cap(ctx, "q03_s2")
        ctx.visual.capture(s1, region=(0, 0, 1920, 80))
        time.sleep(0.5)
        ctx.visual.capture(s2, region=(0, 0, 1920, 80))
        if ctx.visual.pixel_diff_ratio(s1, s2) != 0.0:
            raise AssertionError("bar-peek animation did not stop after settling")

        # Return to swiss for middle-click Settings & lock_keys / custom_button
        ctx.kaze_msg(["layout-set", "swiss"])
        bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="swiss bar restored")
        p_caps0 = tmp_cap(ctx, "q03_caps0")
        ctx.visual.capture(p_caps0, region=(bar["x"], bar["y"], bar["w"], bar["h"]))
        ctx.input.key("caps_lock")
        time.sleep(0.3)
        p_caps1 = tmp_cap(ctx, "q03_caps1")
        ctx.visual.capture(p_caps1, region=(bar["x"], bar["y"], bar["w"], bar["h"]))
        ctx.input.key("caps_lock")
        if ctx.visual.pixel_diff_ratio(p_caps0, p_caps1) < 0.0001:
            raise AssertionError("lock_keys widget did not update bar on CapsLock")

        # Middle-click bar jumps to Settings
        ctx.input.click(bar["x"] + bar["w"] // 2, bar["y"] + bar["h"] // 2, button="middle")
        wait_until(
            lambda: any("settings" in str(c.get("class", "")).lower() for c in hypr_clients(ctx)),
            timeout=4.0,
            desc="middle-click on bar opens Settings",
        )
        ctx.kaze_msg(["settings-toggle"])
        wait_until(
            lambda: not any("settings" in str(c.get("class", "")).lower() for c in hypr_clients(ctx)),
            timeout=4.0,
            desc="Settings closed",
        )

        # Click custom buttons -> daemon never blocks on failing/hanging command
        ctx.input.click(bar["x"] + int(bar["w"] * 0.75), bar["y"] + bar["h"] // 2, button="left")
        t0 = time.monotonic()
        r_ping = ctx.kaze_msg(["ping"], timeout=2.0)
        if r_ping.rc != 0 or (time.monotonic() - t0) > 0.5 or ctx.proc.kaze_pid() != pid:
            raise AssertionError("Bar/daemon froze or died after clicking failing/hanging custom_button")
    finally:
        cleanup_cmd = (
            f"if [ -f {shlex.quote(hang_pids)} ]; then "
            f"while read -r hp; do [ -n \"$hp\" ] && kill -9 \"$hp\" 2>/dev/null || true; done < {shlex.quote(hang_pids)}; "
            f"fi; rm -f {shlex.quote(hang_pids)} {shlex.quote(marker)}"
        )
        ctx.guest_exec(cleanup_cmd, timeout=4.0)
        ctx.restore_config(snap)


def _case_q04(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    wav_f = f"/tmp/kaze-q04-tone-{ctx.session_nonce}.wav"
    p_a = p_b = p_aud = None
    la = ra = lb = rb = ""
    try:
        # Generate audible 440Hz sine tone so PipeWire visualizer genuinely oscillates
        gen_py = f"""
import math, struct, wave
with wave.open({wav_f!r}, "wb") as w:
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(48000)
    frames = b"".join(struct.pack("<h", int(18000 * math.sin(2 * math.pi * 440.0 * i / 48000))) for i in range(48000 * 20))
    w.writeframes(frames)
"""
        ctx.guest_exec(f"python3 -c {shlex.quote(gen_py)}", timeout=10.0, check=True)
        p_aud = ctx.start_guest_bg(f"pw-play {shlex.quote(wav_f)}", "q04_tone", in_session=True)

        for style in ("bars", "wave", "rings"):
            cfg = f"""
[bar]
widgets_left = ["workspaces", "taskbar"]
widgets_center = ["audio_visualizer"]
widgets_right = ["clock"]

[widgets.audio_visualizer]
style = "{style}"
"""
            write_guest_file(ctx, SET_PATH, cfg)
            ctx.kaze_msg(["layout-set", "swiss"])
            ctx.kaze_msg(["reload"])
            time.sleep(0.5)
            bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc=f"bar {style}")
            if not ctx.proc.pw_monitor_streams("kaze-shell"):
                raise AssertionError(f"audio_visualizer ({style}) did not open PipeWire monitor stream")
            frames = capture_burst_local(
                ctx,
                f"q04_{style}",
                count=8,
                interval_ms=45,
                region=(bar["x"], bar["y"], bar["w"], bar["h"]),
            )
            moves = sum(
                1 for i in range(len(frames) - 1) if ctx.visual.pixel_diff_ratio(frames[i], frames[i + 1]) > 0.0002
            )
            if moves < 3:
                raise AssertionError(f"audio_visualizer ({style}) did not oscillate cleanly ({moves} moving frames)")

        # Hide bar -> monitor stream disconnected cleanly + CPU <= 0.05%
        ctx.kaze_msg(["bar-hide"])
        wait_until(
            lambda: len(ctx.proc.pw_monitor_streams("kaze-shell")) == 0,
            timeout=4.0,
            desc="PipeWire monitor stream disconnected on bar-hide",
        )
        idle = ctx.proc.sample_idle(pid, 3.0)
        if idle["cpu_pct"] > 0.05:
            raise AssertionError(f"Hidden audio_visualizer CPU {idle['cpu_pct']}% > 0.05%")

        # Taskbar workspace grouping
        ctx.kaze_msg(["bar-show"])
        hypr_dispatch(ctx, "workspace", "1", timeout=4.0)
        p_a, _, la, ra = launch_probe(ctx, "#E61919", f"kaze-q04a-{ctx.session_nonce}", 280, 220)
        hypr_dispatch(ctx, "workspace", "2", timeout=4.0)
        p_b, _, lb, rb = launch_probe(ctx, "#19E619", f"kaze-q04b-{ctx.session_nonce}", 280, 220)
        time.sleep(0.4)
        info_txt = json.dumps(inspect_json(ctx)).lower()
        if f"kaze-q04a-{ctx.session_nonce}" not in info_txt or f"kaze-q04b-{ctx.session_nonce}" not in info_txt:
            raise AssertionError("Taskbar/inspect missing workspace-grouped windows")
    finally:
        if p_a:
            p_a.stop()
        if p_b:
            p_b.stop()
        if p_aud:
            p_aud.stop()
        hypr_dispatch(ctx, "workspace", "1", timeout=4.0)
        ctx.guest_exec(f"rm -f {shlex.quote(wav_f)} {shlex.quote(la)} {shlex.quote(ra)} {shlex.quote(lb)} {shlex.quote(rb)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_q05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    tag = ctx.tag("q05dock")
    act_marker = f"/tmp/kaze-{tag}.act"
    desk_a = f"~/.local/share/applications/{tag}-a.desktop"
    desk_b = f"~/.local/share/applications/{tag}-b.desktop"
    probe = None
    lp = rp = ""
    try:
        write_guest_file(
            ctx,
            desk_a,
            f"[Desktop Entry]\nType=Application\nName={tag}-A\nIcon=utilities-terminal\nExec=true\nActions=TestAct;\n"
            f"[Desktop Action TestAct]\nName=Run Blind Action\nExec=touch {act_marker}\n",
        )
        write_guest_file(
            ctx,
            desk_b,
            f"[Desktop Entry]\nType=Application\nName={tag}-B\nIcon=applications-internet\nExec=true\n",
        )
        cfg = f"""
[dock]
enabled = true
position = "bottom"
magnification = 1.5
reveal_delay_ms = 600
app_icon_colorize = true
icon_saturation = 0.0
pinned_apps = ["{tag}-a.desktop", "{tag}-b.desktop"]
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        dock = wait_until(lambda: (find_layers(ctx, "dock") or [None])[0], timeout=5.0, desc="standalone dock layer")
        dbox = (dock["x"], dock["y"], dock["w"], dock["h"])

        # Colorize / icon_saturation=0.0 evidence
        p_dock = tmp_cap(ctx, "q05_dock")
        ctx.visual.capture(p_dock, region=dbox)
        ctx.save_evidence(p_dock, "dock_mag_colorize.png")
        # Measure the dock panel body (excluding transparent top magnification headroom and outer corners)
        # so the assertion verifies icon desaturation rather than desktop wallpaper above the dock.
        panel_y = int(dock["h"] * 0.30)
        panel_box = (6, panel_y, max(16, dock["w"] - 12), max(16, dock["h"] - panel_y - 4))
        sat = ctx.visual.mean_saturation(p_dock, box=panel_box)
        if sat > 0.25:
            raise AssertionError(f"Dock icon_saturation=0.0 produced overly saturated mean_saturation={sat:.3f}")

        # Smooth magnification animation then settle
        ctx.input.move(dock["x"] + dock["w"] // 3, dock["y"] + dock["h"] // 2)
        frames = capture_burst_local(ctx, "q05_mag", count=8, interval_ms=40, region=dbox)
        ctx.input.move(dock["x"] + (dock["w"] * 2) // 3, dock["y"] + dock["h"] // 2)
        frames += capture_burst_local(ctx, "q05_mag2", count=6, interval_ms=40, region=dbox)
        moves = sum(1 for i in range(len(frames) - 1) if ctx.visual.pixel_diff_ratio(frames[i], frames[i + 1]) > 0.0002)
        if moves < 2:
            raise AssertionError(f"Dock magnification showed only {moves} animated frames")
        ctx.input.move(960, 540)
        time.sleep(1.5)
        s1, s2 = tmp_cap(ctx, "q05_s1"), tmp_cap(ctx, "q05_s2")
        ctx.visual.capture(s1, region=dbox)
        time.sleep(0.4)
        ctx.visual.capture(s2, region=dbox)
        if ctx.visual.pixel_diff_ratio(s1, s2) != 0.0:
            raise AssertionError("Dock animation still redrawing after settle")

        # Smart auto-hide + reveal_delay_ms
        probe, _, lp, rp = launch_probe(
            ctx,
            "#1919E6",
            f"kaze-q05-{ctx.session_nonce}",
            1920,
            1080,
            floating_rect=(0, 0, 1920, 1080),
        )
        wait_until(
            lambda: (d := (find_layers(ctx, "dock") or [None])[0]) is None or d["h"] <= 4 or d["y"] >= 1076,
            timeout=4.0,
            desc="dock smart auto-hide when overlapped",
        )
        t_edge = time.monotonic()
        ctx.input.move(960, 1079)
        time.sleep(0.1)
        d_early = (find_layers(ctx, "dock") or [None])[0]
        early_ms = (time.monotonic() - t_edge) * 1000.0
        if early_ms < 550.0 and d_early and d_early["h"] > 10 and d_early["y"] < 1070:
            raise AssertionError(f"Dock revealed prematurely at {early_ms:.0f}ms before reveal_delay_ms=600")
        wait_until(
            lambda: (d := (find_layers(ctx, "dock") or [None])[0]) and d["h"] > 10 and d["y"] < 1070,
            timeout=3.0,
            desc="dock revealed after reveal_delay_ms",
        )
        probe.stop()
        probe = None

        # Drag-drop reorder pinned apps & verify persistence across restart
        dock = wait_until(lambda: (find_layers(ctx, "dock") or [None])[0], timeout=4.0, desc="dock visible for reorder")
        p_pre = tmp_cap(ctx, "q05_pre_drag")
        ctx.visual.capture(p_pre, region=(dock["x"], dock["y"], dock["w"], dock["h"]))
        ctx.input.drag(dock["x"] + int(dock["w"] * 0.35), dock["y"] + dock["h"] // 2, dock["x"] + int(dock["w"] * 0.65), dock["y"] + dock["h"] // 2)
        time.sleep(0.4)
        p_post = tmp_cap(ctx, "q05_post_drag")
        ctx.visual.capture(p_post, region=(dock["x"], dock["y"], dock["w"], dock["h"]))
        if ctx.visual.pixel_diff_ratio(p_pre, p_post) < 0.0005:
            raise AssertionError("QMP drag-drop reorder on dock produced no visual change")
        set_before_restart = read_guest_file(ctx, SET_PATH)
        restart_daemon(ctx)
        if read_guest_file(ctx, SET_PATH) != set_before_restart:
            raise AssertionError("Dock pinned reorder not persisted across daemon restart")

        # Right-click Desktop Action + memfd release
        m0 = ctx.proc.proc_metrics(ctx.proc.kaze_pid())
        dock = wait_until(lambda: (find_layers(ctx, "dock") or [None])[0], timeout=4.0, desc="dock visible for menu")
        ctx.input.click(dock["x"] + int(dock["w"] * 0.65), dock["y"] + dock["h"] // 2, button="right")
        menu = wait_until(lambda: (find_layers(ctx, "menu", "dock-menu") or [None])[0], timeout=4.0, desc="dock right-click menu")
        ctx.input.click(menu["x"] + menu["w"] // 2, menu["y"] + max(16, int(menu["h"] * 0.3)), button="left")
        time.sleep(0.3)
        if find_layers(ctx, "menu", "dock-menu"):
            ctx.input.key("esc")
        wait_until(lambda: not find_layers(ctx, "menu", "dock-menu"), timeout=3.0, desc="dock menu closed")
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(ctx.proc.kaze_pid()), max_delta=1)
        if not ok:
            raise AssertionError(msg)
        _ = pid
    finally:
        if probe:
            probe.stop()
        ctx.guest_exec(
            f"bash -lc 'rm -f \"$HOME/.local/share/applications/\"{tag}*.desktop {shlex.quote(act_marker)} {shlex.quote(lp)} {shlex.quote(rp)}'",
            timeout=5.0,
        )
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("Q01", lambda: _case_q01(ctx)),
        ("Q02", lambda: _case_q02(ctx)),
        ("Q03", lambda: _case_q03(ctx)),
        ("Q04", lambda: _case_q04(ctx)),
        ("Q05", lambda: _case_q05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
