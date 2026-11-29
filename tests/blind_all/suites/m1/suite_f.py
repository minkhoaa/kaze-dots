"""Suite F — Spring Physics & Multi-Layout (F01..F04)."""

from __future__ import annotations

import json
from pathlib import Path
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    create_headless_output,
    ensure_daemon,
    find_bar_layer,
    guest_file_exists,
    guest_sha256,
    hypr_monitors,
    remove_headless_output,
    require_cli_contract,
    restart_daemon,
    tmp_cap,
    wait_layer,
    wait_until,
)

SUITE_ID = "F"
GROUP = "m1"
CASE_IDS = [f"F{i:02d}" for i in range(1, 5)]


def _case_f01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    try:
        ctx.kaze_msg(["layout-set", "ghost"])
        time.sleep(0.8)

        burst_dir = f"/tmp/kaze-f01-burst-{ctx.session_nonce}"
        burst_py = f"""
import json, os, subprocess, sys, time
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from harness.oracle_visual import capture_burst
subprocess.Popen(["kaze-shell", "msg", "bar-peek", "on"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
files = capture_burst({burst_dir!r}, count=8, interval_ms=45, region=(0, 0, 160, 1080))
print(json.dumps(files))
"""
        res = ctx.in_session(f"python3 -c {shlex.quote(burst_py)}", timeout=15.0, check=True)
        remote_files = json.loads(res.stdout)
        local_dir = Path(ctx.tmp_captures_dir) / f"f01_{ctx.session_nonce}"
        local_dir.mkdir(parents=True, exist_ok=True)
        local_files = []
        for idx, rf in enumerate(remote_files):
            lp = str(local_dir / f"b_{idx:02d}.png")
            ctx.pull_file(rf, lp)
            local_files.append(lp)
        ctx.guest_exec(f"rm -rf {shlex.quote(burst_dir)}", timeout=5.0)

        moving_transitions = sum(
            1
            for i in range(len(local_files) - 1)
            if ctx.visual.pixel_diff_ratio(local_files[i], local_files[i + 1]) > 0.0005
        )
        if moving_transitions < 3:
            raise AssertionError(f"Expected >= 3 moving spring animation frames in 400ms, got {moving_transitions}")

        time.sleep(2.0)
        s1 = tmp_cap(ctx, "f01_settle1")
        s2 = tmp_cap(ctx, "f01_settle2")
        ctx.visual.capture(s1, region=(0, 0, 160, 1080))
        time.sleep(0.8)
        ctx.visual.capture(s2, region=(0, 0, 160, 1080))
        if ctx.visual.pixel_diff_ratio(s1, s2) != 0.0:
            raise AssertionError("Spring animation still redrawing after 2s settle")

        idle = ctx.proc.sample_idle(pid, 3.0)
        if idle["cpu_pct"] > 0.05:
            raise AssertionError(f"Settled CPU {idle['cpu_pct']}% > 0.05%")
    finally:
        ctx.kaze_msg(["bar-peek", "off"])
        ctx.restore_config(snap)


def _case_f02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["omarchy", "island", "swiss", "ghost", "bar-peek"])
    snap = ctx.snapshot_config()
    try:
        # 1. omarchy
        ctx.kaze_msg(["layout-set", "omarchy"])
        wait_layer(
            ctx,
            lambda: (
                (l := find_bar_layer(ctx, "Virtual-1"))
                and l["w"] == 42
                and l["x"] <= 16
                and l["y"] <= 16
                and (l["h"] == 1080 or l["h"] + 2 * l["y"] == 1080)
            ),
            timeout=5.0,
            desc="omarchy 42px vertical bar",
        )
        time.sleep(0.5)
        p_om = tmp_cap(ctx, "f02_omarchy")
        ctx.visual.capture(p_om)
        ctx.save_evidence(p_om, "preset_omarchy.png")

        # 2. island
        ctx.kaze_msg(["layout-set", "island"])
        wait_layer(
            ctx,
            lambda: (l := find_bar_layer(ctx, "Virtual-1")) and l["w"] > 0 and 0 < l["h"] < 120 and (l["y"] > 0 or l["w"] < 1920),
            timeout=5.0,
            desc="island pill bar geometry",
        )
        time.sleep(0.5)
        p_is = tmp_cap(ctx, "f02_island")
        ctx.visual.capture(p_is)
        ctx.save_evidence(p_is, "preset_island.png")

        # 3. swiss
        ctx.kaze_msg(["layout-set", "swiss"])
        wait_layer(
            ctx,
            lambda: (l := find_bar_layer(ctx, "Virtual-1")) and l["w"] == 1920 and 0 < l["h"] < 120 and l["y"] == 0,
            timeout=5.0,
            desc="swiss full-width top bar",
        )
        time.sleep(0.5)
        p_sw = tmp_cap(ctx, "f02_swiss")
        ctx.visual.capture(p_sw)
        ctx.save_evidence(p_sw, "preset_swiss.png")

        # 4. ghost + bar-peek
        ctx.kaze_msg(["layout-set", "ghost"])
        wait_layer(
            ctx,
            lambda: (l := find_bar_layer(ctx, "Virtual-1")) is None or l["w"] == 0 or l["h"] == 0,
            timeout=5.0,
            desc="ghost hidden bar",
        )
        time.sleep(0.5)
        p_gh = tmp_cap(ctx, "f02_ghost")
        ctx.visual.capture(p_gh)
        ctx.save_evidence(p_gh, "preset_ghost.png")

        ctx.kaze_msg(["bar-peek", "on"])
        wait_layer(
            ctx,
            lambda: (l := find_bar_layer(ctx, "Virtual-1")) and l["w"] > 0 and l["h"] > 0,
            timeout=4.0,
            desc="ghost bar-peek reveals bar",
        )
        ctx.kaze_msg(["bar-peek", "off"])
    finally:
        ctx.kaze_msg(["bar-peek", "off"])
        ctx.restore_config(snap)


def _case_f03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    user_lua = "~/.config/hypr/user.lua"
    had_lua = guest_file_exists(ctx, user_lua)
    sha_before = guest_sha256(ctx, user_lua) if had_lua else ""
    try:
        create_headless_output(ctx, "kaze-share")
        mon = next(m for m in hypr_monitors(ctx) if m.get("name") == "kaze-share")
        mon_w = int(mon.get("width", 1920))

        for preset in ("omarchy", "island", "swiss", "ghost") * 2:
            if ctx.kaze_msg(["layout-set", preset]).rc != 0:
                raise AssertionError(f"layout-set {preset} failed")
            time.sleep(0.25)

        if had_lua:
            sha_after = guest_sha256(ctx, user_lua)
            if sha_after != sha_before:
                raise AssertionError("Switching layout presets mutated ~/.config/hypr/user.lua")
        elif guest_file_exists(ctx, user_lua):
            raise AssertionError("Switching layout presets unexpectedly created ~/.config/hypr/user.lua")

        ctx.kaze_msg(["layout-set", "swiss"])
        share_bar = wait_layer(
            ctx,
            lambda: (l := find_bar_layer(ctx, "kaze-share")) and l["w"] == mon_w and l,
            timeout=5.0,
            desc="kaze-share edge-to-edge bar preserved",
        )
        if share_bar["w"] != mon_w:
            raise AssertionError(f"kaze-share bar width {share_bar['w']} != monitor {mon_w}")
    finally:
        remove_headless_output(ctx, "kaze-share")
        ctx.restore_config(snap)


def _case_f04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    try:
        ctx.kaze_msg(["layout-set", "swiss"])
        wait_until(
            lambda: "swiss" in ctx.kaze_msg(["layout-status"]).stdout.lower(),
            timeout=4.0,
            desc="layout-status swiss before restart",
        )
        restart_daemon(ctx)
        status_after = ctx.kaze_msg(["layout-status"]).stdout.lower()
        if "swiss" not in status_after:
            raise AssertionError(f"Layout preset not preserved across restart: got {status_after!r}")
        wait_until(
            lambda: (l := find_bar_layer(ctx, "Virtual-1")) and l["w"] == 1920 and 0 < l["h"] < 120,
            timeout=5.0,
            desc="swiss bar restored after daemon restart",
        )
    finally:
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("F01", lambda: _case_f01(ctx)),
        ("F02", lambda: _case_f02(ctx)),
        ("F03", lambda: _case_f03(ctx)),
        ("F04", lambda: _case_f04(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
