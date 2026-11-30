"""Suite G — Dynamic Island & Live Activities (G01..G04)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    create_headless_output,
    ensure_daemon,
    find_diff_bbox,
    find_diff_clusters_y,
    find_layers,
    guest_dbus_rpc,
    remove_headless_output,
    require_cli_contract,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
    write_guest_file,
)

SUITE_ID = "G"
GROUP = "m1"
CASE_IDS = [f"G{i:02d}" for i in range(1, 5)]

SET_PATH = "~/.local/state/kaze/settings.toml"


def _island_layer(ctx: SuiteContext, monitor: str = "Virtual-1") -> dict | None:
    lays = [l for l in find_layers(ctx, "island", monitor=monitor) if "bar" not in l["namespace"].lower()]
    return lays[0] if lays else None


def _case_g01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["island-style", "floating", "notch"])
    try:
        create_headless_output(ctx, "kaze-share")
        ctx.kaze_msg(["island-activity", "display", '{"label":"G01","active":true}'])
        ctx.kaze_msg(["island-style", "floating"])
        lay_float = wait_until(lambda: _island_layer(ctx, "Virtual-1"), timeout=4.0, desc="floating island layer")
        time.sleep(0.4)
        lay_float = _island_layer(ctx, "Virtual-1") or lay_float
        if not (6 <= lay_float["y"] <= 8):
            # Also allow surface at y=0 if top 6..8px rows are transparent margin
            p_top = tmp_cap(ctx, "g01_float_top")
            ctx.visual.capture(p_top, region=(lay_float["x"], 0, lay_float["w"], 16))
            # Check gap vs filled rows
            r_top = ctx.visual.mean_rgb(p_top, box=(0, 0, lay_float["w"], 6))
            r_pill = ctx.visual.mean_rgb(p_top, box=(0, 8, lay_float["w"], 6))
            if sum(abs(a - b) for a, b in zip(r_top, r_pill)) < 5.0:
                raise AssertionError(f"Floating island expected 6-8px gap from y=0, layer y={lay_float['y']}")

        ctx.kaze_msg(["island-style", "notch"])
        wait_until(
            lambda: (l := _island_layer(ctx, "Virtual-1")) and l["y"] == 0,
            timeout=4.0,
            desc="notch island flush at y=0",
        )
        if _island_layer(ctx, "kaze-share") is not None:
            raise AssertionError("Dynamic Island unexpectedly rendered on kaze-share output")
    finally:
        ctx.kaze_msg(["island-clear", "all"])
        ctx.kaze_msg(["island-style", "floating"])
        remove_headless_output(ctx, "kaze-share")


def _case_g02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    state_f = f"/tmp/kaze-g02-mpris-{ctx.session_nonce}.json"
    ready_f = f"/tmp/kaze-g02-mpris-{ctx.session_nonce}.ready"
    ctrl_f = f"/tmp/kaze-g02-mpris-{ctx.session_nonce}.ctrl"
    title = ctx.tag("g02track")
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_mpris.py "
        f"--title {shlex.quote(title)} --status Playing "
        f"--state-file {shlex.quote(state_f)} --ready-file {shlex.quote(ready_f)} --control-file {shlex.quote(ctrl_f)}",
        "g02_mpris",
        in_session=True,
    )
    try:
        wait_for_guest_json(ctx, ready_f, timeout=5.0)
        ctx.kaze_msg(["island-clear", "all"])
        time.sleep(0.5)
        l_col = wait_until(lambda: _island_layer(ctx, "Virtual-1"), timeout=4.0, desc="collapsed island")
        area_col = l_col["w"] * l_col["h"]

        # Verify 0 Position polling while Collapsed over 3s
        st0 = wait_for_guest_json(ctx, state_f, timeout=2.0)
        pos0 = st0["counts"]["position_get"]
        time.sleep(3.0)
        st1 = wait_for_guest_json(ctx, state_f, timeout=2.0)
        if st1["counts"]["position_get"] != pos0:
            raise AssertionError(
                f"MPRIS Position polled {st1['counts']['position_get'] - pos0} times while Island Collapsed"
            )

        # Compact state (via live activity / compact view)
        ctx.kaze_msg(["island-activity", "media", f'{{"title":"{title}","compact":true}}'])
        time.sleep(0.45)
        l_cmp = _island_layer(ctx, "Virtual-1") or l_col
        area_cmp = l_cmp["w"] * l_cmp["h"]

        # Expanded state
        ctx.kaze_msg(["island-toggle"])
        l_exp = wait_until(
            lambda: (l := _island_layer(ctx, "Virtual-1")) and l["w"] * l["h"] > max(area_col, area_cmp) and l,
            timeout=4.0,
            desc="expanded island larger than collapsed/compact",
        )
        area_exp = l_exp["w"] * l_exp["h"]
        if not (area_col <= area_cmp < area_exp):
            raise AssertionError(f"Island sizes expected Collapsed<=Compact<Expanded, got {area_col}, {area_cmp}, {area_exp}")

        # Locate PlayPause button by diffing Playing vs Paused state
        time.sleep(0.45)
        l_exp = _island_layer(ctx, "Virtual-1") or l_exp
        p_play = tmp_cap(ctx, "g02_playing")
        ctx.visual.capture(p_play)
        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"set_status\",\"status\":\"Paused\"}}' > {shlex.quote(ctrl_f)}", timeout=4.0)
        time.sleep(0.45)
        p_pause = tmp_cap(ctx, "g02_paused")
        ctx.visual.capture(p_pause)

        box = (l_exp["x"], l_exp["y"], l_exp["w"], l_exp["h"])
        clusters = find_diff_clusters_y(p_play, p_pause, box=box, threshold=10, min_gap=4)
        btn_box = clusters[-1] if clusters else find_diff_bbox(p_play, p_pause, box=box, threshold=10)
        if not btn_box:
            raise AssertionError("Could not locate PlayPause button in Expanded island")

        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"set_status\",\"status\":\"Playing\"}}' > {shlex.quote(ctrl_f)}", timeout=4.0)
        time.sleep(0.45)
        before_pp = wait_for_guest_json(ctx, state_f, timeout=2.0)["counts"]["PlayPause"]

        ctx.input.click(btn_box[0] + btn_box[2] // 2, btn_box[1] + btn_box[3] // 2, button="left")
        wait_until(
            lambda: wait_for_guest_json(ctx, state_f, timeout=1.0)["counts"]["PlayPause"] > before_pp,
            timeout=5.0,
            desc="Island Pause button calls D-Bus PlayPause",
        )
    finally:
        proc.stop()
        ctx.kaze_msg(["island-clear", "all"])
        ctx.guest_exec(f"rm -f {shlex.quote(state_f)} {shlex.quote(ready_f)} {shlex.quote(ctrl_f)}", timeout=4.0)


def _case_g03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["island-activity", "island-clear"])
    rec_out = f"/tmp/kaze-g03-rec-{ctx.session_nonce}.mp4"
    disp_proc = ctx.start_guest_bg("kaze-display present", "g03_disp", in_session=True)
    rec_proc = ctx.start_guest_bg(f"kaze-record {shlex.quote(rec_out)}", "g03_rec", in_session=True)
    try:
        # Ensure record activity is active even if kaze-record is headless-limited
        time.sleep(0.8)
        lay = _island_layer(ctx, "Virtual-1")
        if not lay:
            ctx.kaze_msg(["island-activity", "record", '{"label":"REC","active":true}'])
            lay = wait_until(lambda: _island_layer(ctx, "Virtual-1"), timeout=4.0, desc="record activity island")
        box = (lay["x"], lay["y"], lay["w"], lay["h"])

        p0 = tmp_cap(ctx, "g03_t0")
        ctx.visual.capture(p0, region=box)
        time.sleep(2.1)
        p1 = tmp_cap(ctx, "g03_t1")
        ctx.visual.capture(p1, region=box)
        if ctx.visual.pixel_diff_ratio(p0, p1) < 0.0005:
            raise AssertionError("Recording seconds timer did not tick visibly on Dynamic Island")

        ctx.kaze_msg(["island-clear", "record"])
        rec_proc.stop()
        disp_proc.stop()
        ctx.in_session("kaze-display stop-present >/dev/null 2>&1 || true", timeout=4.0)
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["island-clear", "all"])
        time.sleep(0.7)

        # Avoid HH:MM clock minute rollover during the 2.0s static check
        sec_in_min = time.time() % 60.0
        if sec_in_min >= 56.5:
            time.sleep(60.6 - sec_in_min)

        c0 = tmp_cap(ctx, "g03_clear0")
        c1 = tmp_cap(ctx, "g03_clear1")
        ctx.visual.capture(c0, region=box)
        time.sleep(2.0)
        ctx.visual.capture(c1, region=box)
        if ctx.visual.pixel_diff_ratio(c0, c1) != 0.0:
            raise AssertionError("1s live activity timer kept ticking after island-clear record")

        idle = ctx.proc.sample_idle(pid, 2.0)
        if idle["cpu_pct"] > 0.10:
            raise AssertionError(f"Post-clear island CPU too high: {idle['cpu_pct']}%")
    finally:
        rec_proc.stop()
        disp_proc.stop()
        ctx.in_session("kaze-display stop-present >/dev/null 2>&1 || true", timeout=4.0)
        ctx.kaze_msg(["island-clear", "all"])
        ctx.guest_exec(f"rm -f {shlex.quote(rec_out)}", timeout=4.0)


def _case_g04(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    orig_dnd = ctx.kaze_msg(["dnd-status"]).stdout.strip().lower()
    orig_vol = ctx.in_session("wpctl get-volume @DEFAULT_AUDIO_SINK@", timeout=5.0, check=True).stdout.strip()
    try:
        write_guest_file(ctx, SET_PATH, "[island]\nabsorb_osd = true\nabsorb_notify = true\n")
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["dnd-off"])
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["island-clear", "all"])
        time.sleep(0.3)

        # 1. Verify absorb_osd: volume event stays inside island (no standalone OSD layer) and updates island visuals
        p_pre_osd = tmp_cap(ctx, "g04_pre_osd")
        ctx.visual.capture(p_pre_osd, region=(660, 0, 600, 90))
        ctx.in_session("wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.40", timeout=4.0, check=True)
        ctx.kaze_msg(["volume-up", "5"])
        time.sleep(0.25)
        if find_layers(ctx, "osd"):
            raise AssertionError("Standalone OSD layer appeared despite island absorb_osd=true")
        p_post_osd = tmp_cap(ctx, "g04_post_osd")
        ctx.visual.capture(p_post_osd, region=(660, 0, 600, 90))
        if not _island_layer(ctx, "Virtual-1") or ctx.visual.pixel_diff_ratio(p_pre_osd, p_post_osd) < 0.0005:
            raise AssertionError("Dynamic Island did not visibly absorb volume OSD when absorb_osd=true")

        # 2. Verify absorb_notify when DND OFF: normal notification absorbed into island, no standalone card
        ctx.kaze_msg(["island-clear", "all"])
        time.sleep(0.25)
        p_pre_not = tmp_cap(ctx, "g04_pre_not")
        ctx.visual.capture(p_pre_not, region=(660, 0, 600, 90))
        guest_dbus_rpc(
            ctx,
            "notify",
            {"summary": ctx.tag("g04abs"), "body": "Absorbed normal notification", "hints": {"urgency": {"sig": "y", "val": 1}}, "expire_timeout": 5000},
        )
        time.sleep(0.25)
        standalone_not = [l for l in find_layers(ctx, "notif", "notify") if "island" not in l["namespace"].lower()]
        if standalone_not:
            raise AssertionError(f"Standalone notification layer appeared despite absorb_notify=true: {standalone_not}")
        p_post_not = tmp_cap(ctx, "g04_post_not")
        ctx.visual.capture(p_post_not, region=(660, 0, 600, 90))
        if not _island_layer(ctx, "Virtual-1") or ctx.visual.pixel_diff_ratio(p_pre_not, p_post_not) < 0.0005:
            raise AssertionError("Dynamic Island did not visibly absorb normal notification when absorb_notify=true")

        # 3. Critical notification must still appear visually when DND is ON
        ctx.kaze_msg(["dnd-on"])
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["island-clear", "all"])
        time.sleep(0.35)
        p_dnd_base = tmp_cap(ctx, "g04_dnd_base")
        ctx.visual.capture(p_dnd_base)
        guest_dbus_rpc(
            ctx,
            "notify",
            {"summary": ctx.tag("g04crit"), "body": "Critical during island", "hints": {"urgency": {"sig": "y", "val": 2}}, "expire_timeout": 8000},
        )
        crit_lays = wait_until(
            lambda: [l for l in find_layers(ctx, "notif", "notify") if "island" not in l["namespace"].lower()]
            or ([_island_layer(ctx, "Virtual-1")] if _island_layer(ctx, "Virtual-1") else []),
            timeout=3.0,
            desc="critical alert visible despite DND",
        )
        cbox = (crit_lays[0]["x"], crit_lays[0]["y"], crit_lays[0]["w"], crit_lays[0]["h"])
        p_crit = tmp_cap(ctx, "g04_crit")
        ctx.visual.capture(p_crit)
        if ctx.visual.pixel_diff_ratio(p_dnd_base, p_crit, box=cbox) < 0.001:
            raise AssertionError(f"Critical notification rendered no visible change under DND ON (layer={crit_lays[0]['namespace']})")

        # Fuzz island-activity with malformed JSON
        bad_payloads = [
            "{broken_json",
            "null",
            "[]",
            '{"x": 1e9999}',
            "",
            '{"label":"' + ("A" * 65536) + '"}',
        ]
        for bad in bad_payloads:
            ctx.kaze_msg(["island-activity", "fuzz", bad], timeout=5.0)
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon crashed on malformed island-activity JSON")
        if ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon failed ping after island-activity fuzz")
    finally:
        parts = orig_vol.split()
        if len(parts) >= 2:
            ctx.in_session(f"wpctl set-volume @DEFAULT_AUDIO_SINK@ {parts[1]}", timeout=4.0)
        ctx.in_session(f"wpctl set-mute @DEFAULT_AUDIO_SINK@ {1 if '[MUTED]' in orig_vol else 0}", timeout=4.0)
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["island-clear", "all"])
        ctx.kaze_msg(["dnd-on" if "on" in orig_dnd else "dnd-off"])
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("G01", lambda: _case_g01(ctx)),
        ("G02", lambda: _case_g02(ctx)),
        ("G03", lambda: _case_g03(ctx)),
        ("G04", lambda: _case_g04(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
