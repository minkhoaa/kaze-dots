"""Suite B — Layer-Shell, Bar & Hotplug (B01..B05)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    create_headless_output,
    ensure_daemon,
    find_bar_layer,
    find_diff_clusters_y,
    find_dominant_color_box,
    hypr_activeworkspace,
    hypr_dispatch,
    hypr_layers,
    hypr_set_monitor,
    inspect_json,
    remove_headless_output,
    require_cli_contract,
    restart_daemon,
    restore_primary_monitor,
    tmp_cap,
    wait_layer,
    wait_until,
)

SUITE_ID = "B"
GROUP = "m1"
CASE_IDS = [f"B{i:02d}" for i in range(1, 6)]


def _case_b01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        bar = wait_layer(
            ctx,
            lambda: (
                lay
                if (lay := find_bar_layer(ctx, "Virtual-1"))
                and lay["w"] == 42
                and lay["x"] <= 16
                and lay["y"] <= 16
                and (lay["h"] == 1080 or lay["h"] + 2 * lay["y"] == 1080)
                else None
            ),
            timeout=5.0,
            desc="omarchy left 42px vertical bar layer",
        )

        ctx.kaze_msg(["wallpaper-set", "color:#E61919"])
        time.sleep(0.5)
        hypr_dispatch(ctx, "workspace", "1", check=True, timeout=5.0)
        time.sleep(0.35)
        p1 = tmp_cap(ctx, "b01_ws1")
        ctx.visual.capture(p1, region=(bar["x"], bar["y"], bar["w"], bar["h"]))

        hypr_dispatch(ctx, "workspace", "2", check=True, timeout=5.0)
        time.sleep(0.35)
        p2 = tmp_cap(ctx, "b01_ws2")
        ctx.visual.capture(p2, region=(bar["x"], bar["y"], bar["w"], bar["h"]))

        scan_box = (0, 0, bar["w"], min(600, bar["h"]))
        clusters = find_diff_clusters_y(p1, p2, box=scan_box, threshold=10, min_gap=4)
        if len(clusters) >= 2:
            active_box = clusters[1]
        else:
            active_box = find_dominant_color_box(p2, "red", box=scan_box, win=8)
        if active_box is None:
            raise AssertionError("Could not locate active workspace indicator on omarchy bar")
        red_box = find_dominant_color_box(p2, "red", box=active_box, win=6) or active_box
        ctx.visual.assert_red_not_swapped(p2, box=red_box)
    finally:
        hypr_dispatch(ctx, "workspace", "1", check=False, timeout=5.0)
        ctx.restore_config(snap)
        # Clear runtime `wallpaper-set color:#E61919` so later suites (e.g. Q05) see clean backdrop.
        restart_daemon(ctx)


def _case_b02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    bar = find_bar_layer(ctx, "Virtual-1")
    if not bar:
        raise AssertionError("Missing bar layer on Virtual-1")
    region = [bar["x"], bar["y"], bar["w"], bar["h"]]

    probe_py = f"""
import json, os, sys, time
from pathlib import Path
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from harness.oracle_proc import proc_metrics
from harness.oracle_visual import capture, pixel_diff_ratio

pid = {pid}
reg = tuple({region})
tmp = Path("/tmp") / ("kaze-b02-" + str(os.getpid()))
tmp.mkdir(parents=True, exist_ok=True)
try:
    # Align just after :04 so we span :05 -> :55 -> :00 in one minute window
    now = time.time()
    sec = now % 60.0
    if sec < 4.5:
        time.sleep(5.0 - sec)
    elif sec > 6.5:
        time.sleep(65.0 - sec)

    t0 = time.monotonic()
    m0 = proc_metrics(pid)
    cap_05 = str(tmp / "c05.png")
    capture(cap_05, region=reg)

    # Sleep until :54.5 without polling
    sec = time.time() % 60.0
    wait_idle = max(1.0, 54.5 - sec)
    time.sleep(wait_idle)

    m1 = proc_metrics(pid)
    t1 = time.monotonic()
    cap_55 = str(tmp / "c55.png")
    capture(cap_55, region=reg)

    # Wait until :59.2 (just before :00)
    sec = time.time() % 60.0
    if sec < 59.2:
        time.sleep(59.2 - sec)
    cap_pre = str(tmp / "pre00.png")
    capture(cap_pre, region=reg)

    # Wait until :00.45 (<= 500ms after :00 boundary)
    sec = time.time() % 60.0
    if sec >= 50.0:
        time.sleep((60.0 - sec) + 0.45)
    elif sec < 0.45:
        time.sleep(0.45 - sec)
    cap_post = str(tmp / "post00.png")
    capture(cap_post, region=reg)

    dt = max(1e-6, t1 - t0)
    clk = os.sysconf("SC_CLK_TCK")
    cpu_pct = ((m1["cpu_ticks"] - m0["cpu_ticks"]) / clk) / dt * 100.0
    vol_cs_ps = (m1["voluntary_ctxt_switches"] - m0["voluntary_ctxt_switches"]) / dt
    diff_idle = pixel_diff_ratio(cap_05, cap_55)
    diff_pre = pixel_diff_ratio(cap_05, cap_pre)
    diff_tick = pixel_diff_ratio(cap_pre, cap_post)
    print(json.dumps({{
        "dt": round(dt, 2),
        "cpu_pct": round(cpu_pct, 4),
        "vol_cs_ps": round(vol_cs_ps, 4),
        "diff_idle": round(diff_idle, 6),
        "diff_pre": round(diff_pre, 6),
        "diff_tick": round(diff_tick, 6),
    }}))
finally:
    for f in tmp.glob("*"):
        f.unlink(missing_ok=True)
    tmp.rmdir()
"""
    res = ctx.in_session(f"python3 -c {shlex.quote(probe_py)}", timeout=140.0)
    if res.rc != 0:
        raise AssertionError(f"Clock non-polling probe failed: {res.stderr.strip()}")
    out = json.loads(res.stdout)
    if out["diff_idle"] > 0.0005 or out["diff_pre"] > 0.0005:
        raise AssertionError(f"Bar changed between :05 and :59 (possible 1Hz clock polling): {out}")
    if out["diff_tick"] < 0.0005:
        raise AssertionError(f"Bar clock did not tick within <=500ms at :00 boundary: {out}")
    if out["vol_cs_ps"] > 0.8:
        raise AssertionError(f"Excessive voluntary context switches during idle window: {out['vol_cs_ps']}/s")
    if out["cpu_pct"] > 0.15:
        raise AssertionError(f"Excessive idle CPU during clock window: {out['cpu_pct']}%")


def _case_b03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="bar layer")
        box = (bar["x"], bar["y"], bar["w"], bar["h"])

        hypr_dispatch(ctx, "workspace", "1", check=True, timeout=5.0)
        time.sleep(0.35)
        p1 = tmp_cap(ctx, "b03_ws1")
        ctx.visual.capture(p1)

        hypr_dispatch(ctx, "workspace", "2", check=True, timeout=5.0)
        time.sleep(0.35)
        p2 = tmp_cap(ctx, "b03_ws2")
        ctx.visual.capture(p2)

        if ctx.visual.pixel_diff_ratio(p1, p2, box=box) < 0.001:
            raise AssertionError("Bar did not visually update when workspace changed via hyprctl")

        clusters = find_diff_clusters_y(p1, p2, box=box, threshold=10, min_gap=4)
        if len(clusters) < 2:
            raise AssertionError(f"Could not distinguish ws1 and ws2 click targets on bar (clusters={len(clusters)})")

        ws1_box, ws2_box = clusters[0], clusters[1]
        ctx.input.click(ws1_box[0] + ws1_box[2] // 2, ws1_box[1] + ws1_box[3] // 2)
        wait_until(lambda: hypr_activeworkspace(ctx).get("id") == 1, timeout=3.0, desc="click workspace 1")

        ctx.input.click(ws2_box[0] + ws2_box[2] // 2, ws2_box[1] + ws2_box[3] // 2)
        wait_until(lambda: hypr_activeworkspace(ctx).get("id") == 2, timeout=3.0, desc="click workspace 2")
    finally:
        hypr_dispatch(ctx, "workspace", "1", check=False, timeout=5.0)
        ctx.restore_config(snap)


def _case_b04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["bar-hide", "bar-show", "display-status"])
    try:
        create_headless_output(ctx, "kaze-share")
        main_bar0 = wait_layer(ctx, lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="Virtual-1 bar")
        wait_layer(ctx, lambda: find_bar_layer(ctx, "kaze-share"), timeout=4.0, desc="kaze-share bar")

        p_main0 = tmp_cap(ctx, "b04_main0")
        ctx.visual.capture(p_main0, region=(main_bar0["x"], main_bar0["y"], main_bar0["w"], main_bar0["h"]))

        r_hide = ctx.kaze_msg(["bar-hide", "kaze-share"])
        if r_hide.rc != 0:
            # Fallback if [bar] [monitor] order requires bar name first
            r_hide = ctx.kaze_msg(["bar-hide", "main", "kaze-share"])
        if r_hide.rc != 0:
            raise AssertionError(f"bar-hide kaze-share failed rc={r_hide.rc}: {r_hide.stderr.strip()}")

        wait_layer(ctx, lambda: find_bar_layer(ctx, "kaze-share") is None, timeout=4.0, desc="kaze-share bar hidden")
        main_bar1 = find_bar_layer(ctx, "Virtual-1")
        if not main_bar1:
            raise AssertionError("Main monitor bar disappeared when hiding kaze-share bar")
        p_main1 = tmp_cap(ctx, "b04_main1")
        ctx.visual.capture(p_main1, region=(main_bar1["x"], main_bar1["y"], main_bar1["w"], main_bar1["h"]))
        if ctx.visual.pixel_diff_ratio(p_main0, p_main1) > 0.002:
            raise AssertionError("Main bar visually disrupted by bar-hide kaze-share")

        r_show = ctx.kaze_msg(["bar-show", "kaze-share"])
        if r_show.rc != 0:
            r_show = ctx.kaze_msg(["bar-show", "main", "kaze-share"])
        if r_show.rc != 0:
            raise AssertionError(f"bar-show kaze-share failed rc={r_show.rc}")
        wait_layer(ctx, lambda: find_bar_layer(ctx, "kaze-share") is not None, timeout=4.0, desc="kaze-share bar shown")

        if ctx.kaze_msg(["display-status", "virtual-share"]).rc != 0:
            raise AssertionError("display-status virtual-share failed")
        if not find_bar_layer(ctx, "Virtual-1"):
            raise AssertionError("Main bar lost after display-status")
        if "virtual-share" not in json.dumps(inspect_json(ctx)).lower():
            raise AssertionError("inspect did not reflect display-status virtual-share")
    finally:
        ctx.kaze_msg(["display-status", "idle"])
        remove_headless_output(ctx, "kaze-share")


def _case_b05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    m0 = ctx.proc.proc_metrics(pid)
    try:
        for _ in range(20):
            create_headless_output(ctx, "kaze-share")
            remove_headless_output(ctx, "kaze-share")

        for rule in (
            "Virtual-1,1920x1080@60,0x0,1.25",
            "Virtual-1,1920x1080@60,0x0,1.5",
            "Virtual-1,1920x1080@60,0x0,1,transform,1",
        ):
            hypr_set_monitor(ctx, rule, check=True, timeout=6.0)
            time.sleep(0.3)
            if not find_bar_layer(ctx, "Virtual-1"):
                raise AssertionError(f"Bar layer missing under monitor rule {rule}")

        restore_primary_monitor(ctx)
        time.sleep(1.2)

        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon crashed/restarted during output stress")
        zombie_layers = [l for l in hypr_layers(ctx) if l["monitor"] == "kaze-share"]
        if zombie_layers:
            raise AssertionError(f"Found zombie layers after removing kaze-share: {len(zombie_layers)}")

        m1 = ctx.proc.proc_metrics(pid)
        ok, msg = ctx.proc.check_memfd_stable(m0, m1, max_delta=2)
        if not ok:
            raise AssertionError(msg)
        pss_delta = m1["pss_kib"] - m0["pss_kib"]
        if pss_delta > 3072:
            raise AssertionError(f"PSS grew {pss_delta} KiB (> 3072 KiB) after hotplug stress")
    finally:
        remove_headless_output(ctx, "kaze-share")
        restore_primary_monitor(ctx)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("B01", lambda: _case_b01(ctx)),
        ("B02", lambda: _case_b02(ctx)),
        ("B03", lambda: _case_b03(ctx)),
        ("B04", lambda: _case_b04(ctx)),
        ("B05", lambda: _case_b05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
