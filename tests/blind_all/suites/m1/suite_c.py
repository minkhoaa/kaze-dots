"""Suite C — D-Bus 1-Thread & OSD (C01..C04)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    ensure_daemon,
    find_bar_layer,
    find_diff_bbox,
    find_layers,
    inspect_json,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "C"
GROUP = "m1"
CASE_IDS = [f"C{i:02d}" for i in range(1, 5)]


def _get_wpctl_vol(ctx: SuiteContext) -> tuple[float, bool]:
    r = ctx.in_session("wpctl get-volume @DEFAULT_AUDIO_SINK@", timeout=5.0, check=True)
    txt = r.stdout.strip()
    muted = "[MUTED]" in txt
    parts = txt.split()
    val = float(parts[1]) if len(parts) >= 2 else 0.0
    return val, muted


def _case_c01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    m0 = ctx.proc.proc_metrics(pid)
    if m0["threads"] > 7:
        raise AssertionError(f"Thread cap violated at rest: {m0['threads']} > 7")

    state_f = f"/tmp/kaze-c01-mpris-{ctx.session_nonce}.json"
    ready_f = f"/tmp/kaze-c01-mpris-{ctx.session_nonce}.ready"
    p1 = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_mpris.py "
        f"--title {shlex.quote(ctx.tag('c01a'))} --state-file {shlex.quote(state_f)} --ready-file {shlex.quote(ready_f)}",
        "c01_mpris1",
        in_session=True,
    )
    p2 = None
    try:
        wait_for_guest_json(ctx, ready_f, timeout=5.0)
        ctx.kaze_msg(["media", "play-pause"])
        time.sleep(0.3)
        p1.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(ready_f)}", timeout=4.0)

        p2 = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_mpris.py "
            f"--title {shlex.quote(ctx.tag('c01b'))} --state-file {shlex.quote(state_f)} --ready-file {shlex.quote(ready_f)}",
            "c01_mpris2",
            in_session=True,
        )
        wait_for_guest_json(ctx, ready_f, timeout=5.0)
        ctx.kaze_msg(["media", "next"])
        time.sleep(0.5)

        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed after D-Bus peer restart")
        m1 = ctx.proc.proc_metrics(pid)
        if m1["threads"] > 7 or m1["threads"] > m0["threads"] + 1:
            raise AssertionError(f"Thread count exploded: before={m0['threads']} after={m1['threads']}")
    finally:
        p1.stop()
        if p2:
            p2.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(state_f)} {shlex.quote(ready_f)}", timeout=4.0)


def _case_c02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    hw_res = ctx.guest_exec(
        'python3 -c "import json, pathlib; '
        'bats=[p.name for p in pathlib.Path(\'/sys/class/power_supply\').glob(\'BAT*\')] if pathlib.Path(\'/sys/class/power_supply\').exists() else []; '
        'bls=[p.name for p in pathlib.Path(\'/sys/class/backlight\').iterdir()] if pathlib.Path(\'/sys/class/backlight\').exists() else []; '
        'print(json.dumps({\'bats\': bats, \'bls\': bls}))"',
        timeout=5.0,
    )
    hw = json.loads(hw_res.stdout)
    if hw["bats"] or hw["bls"]:
        raise AssertionError(f"Unexpected battery/backlight hardware in headless VM: {hw}")

    info = inspect_json(ctx)
    info_txt = json.dumps(info).lower()
    if '"battery_visible": true' in info_txt or '"backlight_visible": true' in info_txt:
        raise AssertionError("Battery or backlight widget falsely visible on hardware-less VM")

    # Open CC briefly to verify no spurious battery/backlight crash or error
    ctx.kaze_msg(["cc-open"])
    time.sleep(0.4)
    if ctx.kaze_msg(["ping"]).rc != 0:
        raise AssertionError("Daemon failed ping when opening CC without battery/backlight")
    ctx.kaze_msg(["cc-close"])


def _case_c03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    m0 = ctx.proc.proc_metrics(pid)
    orig_vol, orig_mute = _get_wpctl_vol(ctx)
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        wait_until(
            lambda: (b := find_bar_layer(ctx, "Virtual-1")) and b["h"] > b["w"] and b,
            timeout=4.0,
            desc="omarchy bar for c03",
        )
        burst_py = """
import subprocess, time
cmds = [
    ["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "0"],
    ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "0%"],
    ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "50%"],
    ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "100%"],
    ["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "1"],
    ["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "0"],
    ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "25%"],
    ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "75%"],
    ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "40%"],
    ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "60%"],
]
t0 = time.monotonic()
for c in cmds:
    subprocess.run(c, check=True, capture_output=True)
    time.sleep(0.055)
print(round(time.monotonic() - t0, 3))
"""
        ctx.in_session(f"python3 -c {shlex.quote(burst_py)}", timeout=10.0, check=True)
        osd_now = wait_until(lambda: find_layers(ctx, "osd"), timeout=2.0, desc="OSD layer visible after burst")
        if not osd_now:
            raise AssertionError("OSD layer did not appear on volume burst")

        # Timer must reset on the last event (remains visible ~0.9s after burst end)
        time.sleep(0.9)
        if not find_layers(ctx, "osd"):
            raise AssertionError("OSD disappeared prematurely instead of resetting timer on final burst event")

        wait_until(lambda: not find_layers(ctx, "osd"), timeout=4.0, desc="OSD layer auto-dismiss")
        time.sleep(0.3)
        m1 = ctx.proc.proc_metrics(pid)
        ok, msg = ctx.proc.check_memfd_stable(m0, m1, max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        ctx.in_session(f"wpctl set-volume @DEFAULT_AUDIO_SINK@ {orig_vol:.2f}", timeout=5.0)
        ctx.in_session(f"wpctl set-mute @DEFAULT_AUDIO_SINK@ {1 if orig_mute else 0}", timeout=5.0)
        ctx.restore_config(snap)


def _case_c04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    orig_vol, orig_mute = _get_wpctl_vol(ctx)
    orig_dnd = ctx.kaze_msg(["dnd-status"]).stdout.strip().lower()
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        bar = wait_until(
            lambda: (b := find_bar_layer(ctx, "Virtual-1")) and b["h"] > b["w"] and b,
            timeout=4.0,
            desc="omarchy bar layer",
        )
        bar_box = (bar["x"], bar["y"], bar["w"], bar["h"])
        sec_in_min = time.time() % 60.0
        if sec_in_min >= 56.5:
            time.sleep(60.6 - sec_in_min)

        # 1. Locate volume slot by toggling mute via wpctl (retry once if clock minute rolled over)
        vol_box = None
        for _attempt in range(2):
            ctx.in_session("wpctl set-mute @DEFAULT_AUDIO_SINK@ 0", timeout=5.0, check=True)
            ctx.in_session("wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.50", timeout=5.0, check=True)
            time.sleep(0.3)
            p_u = tmp_cap(ctx, f"c04_unmuted_{_attempt}")
            ctx.visual.capture(p_u)

            ctx.in_session("wpctl set-mute @DEFAULT_AUDIO_SINK@ 1", timeout=5.0, check=True)
            time.sleep(0.3)
            p_m = tmp_cap(ctx, f"c04_muted_{_attempt}")
            ctx.visual.capture(p_m)

            cand = find_diff_bbox(p_u, p_m, box=bar_box, threshold=10)
            if cand and cand[2] <= 120 and cand[3] <= 120:
                vol_box = cand
                break
            vol_box = cand
        if not vol_box:
            raise AssertionError("Could not locate vol slot on bar from mute diff")
        vx, vy = vol_box[0] + vol_box[2] // 2, vol_box[1] + vol_box[3] // 2

        # Right-click toggles mute; scroll changes real wpctl volume
        ctx.input.click(vx, vy, button="right")
        wait_until(lambda: _get_wpctl_vol(ctx)[1] is False, timeout=3.0, desc="vol slot right-click unmute")

        v_before, _ = _get_wpctl_vol(ctx)
        ctx.input.scroll(vx, vy, steps=3, direction="up")
        wait_until(lambda: _get_wpctl_vol(ctx)[0] > v_before + 0.01, timeout=3.0, desc="vol slot scroll up")

        # 2. Locate notifications slot by toggling DND via IPC (retry once if clock minute rolled over)
        ctx.input.move(960, 540)
        dnd_box = None
        for _attempt in range(2):
            sec_in_min = time.time() % 60.0
            if sec_in_min >= 57.5:
                time.sleep(60.6 - sec_in_min)
            ctx.kaze_msg(["dnd-off"])
            time.sleep(0.3)
            p_off = tmp_cap(ctx, f"c04_dnd_off_{_attempt}")
            ctx.visual.capture(p_off)

            ctx.kaze_msg(["dnd-on"])
            time.sleep(0.3)
            p_on = tmp_cap(ctx, f"c04_dnd_on_{_attempt}")
            ctx.visual.capture(p_on)

            cand = find_diff_bbox(p_off, p_on, box=bar_box, threshold=10)
            if cand and cand[2] <= 120 and cand[3] <= 120:
                dnd_box = cand
                break
            dnd_box = cand
        if not dnd_box:
            raise AssertionError("Could not locate notifications slot on bar from DND diff")
        nx, ny = dnd_box[0] + dnd_box[2] // 2, dnd_box[1] + dnd_box[3] // 2

        ctx.input.click(nx, ny, button="left")
        wait_until(
            lambda: "off" in ctx.kaze_msg(["dnd-status"]).stdout.lower(),
            timeout=3.0,
            desc="click notifications slot toggles DND off",
        )
    finally:
        ctx.in_session(f"wpctl set-volume @DEFAULT_AUDIO_SINK@ {orig_vol:.2f}", timeout=5.0)
        ctx.in_session(f"wpctl set-mute @DEFAULT_AUDIO_SINK@ {1 if orig_mute else 0}", timeout=5.0)
        ctx.kaze_msg(["dnd-on" if "on" in orig_dnd else "dnd-off"])
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("C01", lambda: _case_c01(ctx)),
        ("C02", lambda: _case_c02(ctx)),
        ("C03", lambda: _case_c03(ctx)),
        ("C04", lambda: _case_c04(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
