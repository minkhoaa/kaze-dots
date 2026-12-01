"""Suite N (5E) — Native Idle, Isolated lock-worker & Session Menu (N01..N06)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    IsolatedDaemon,
    MockDBusDaemon,
    create_headless_output,
    ensure_daemon,
    find_diff_bbox,
    find_layers,
    guest_file_exists,
    inspect_json,
    lock_worker_pids,
    read_guest_file,
    remove_headless_output,
    safe_teardown_lock,
    set_throwaway_pam_password,
    stop_daemon_service,
    tmp_cap,
    unlock_with_pw,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "N"
GROUP = "wave1"
CASE_IDS = [f"N{i:02d}" for i in range(1, 7)]


def _case_n01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    pw = set_throwaway_pam_password(ctx)
    snap = ctx.snapshot_config()
    probe_log = f"/tmp/kaze-n01-fs-{ctx.session_nonce}.jsonl"
    probe_ready = f"/tmp/kaze-n01-fs-{ctx.session_nonce}.ready"
    wav_f = f"/tmp/kaze-n01-sil-{ctx.session_nonce}.wav"

    try:
        ctx.kaze_msg(["config-set", "idle.dim_secs", "2"])
        ctx.kaze_msg(["config-set", "idle.lock_secs", "4"])
        ctx.kaze_msg(["config-set", "idle.dpms_secs", "6"])
        ctx.kaze_msg(["config-set", "idle.battery_lock_secs", "2"])
        ctx.kaze_msg(["reload"])

        # 1. Caffeine inhibitor blocks lock
        ctx.kaze_msg(["caffeine-set", "on"])
        time.sleep(4.5)
        if lock_worker_pids(ctx):
            raise AssertionError("Idle lock triggered while Caffeine inhibitor active")
        ctx.kaze_msg(["caffeine-set", "off"])

        # 2. Fullscreen window blocks lock
        fs_proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/click_probe_win.py "
            f"--fullscreen --log {shlex.quote(probe_log)} --ready-file {shlex.quote(probe_ready)}",
            "n01_fullscreen",
            in_session=True,
        )
        try:
            wait_for_guest_json(ctx, probe_ready, timeout=5.0)
            time.sleep(4.5)
            if lock_worker_pids(ctx):
                raise AssertionError("Idle lock triggered while fullscreen window active")
        finally:
            fs_proc.stop()

        # 3. Audio playback blocks lock
        ctx.guest_exec(
            f"python3 -c \"import wave; w=wave.open({wav_f!r},'wb'); w.setnchannels(1); w.setsampwidth(2); w.setframerate(48000); w.writeframes(b'\\x00\\x00'*48000*8)\"",
            timeout=6.0,
        )
        aud_proc = ctx.start_guest_bg(f"pw-play {shlex.quote(wav_f)}", "n01_audio", in_session=True)
        try:
            time.sleep(4.5)
            if lock_worker_pids(ctx):
                raise AssertionError("Idle lock triggered while audio playback active")
        finally:
            aud_proc.stop()

        # 4. Uninhibited idle locks screen, then PAM unlock succeeds
        wait_until(lambda: lock_worker_pids(ctx), timeout=7.0, desc="idle lock triggered")
        unlock_with_pw(ctx, pw)
    finally:
        ctx.kaze_msg(["caffeine-set", "off"])
        safe_teardown_lock(ctx, pw)
        ctx.guest_exec(f"rm -f {shlex.quote(probe_log)} {shlex.quote(probe_ready)} {shlex.quote(wav_f)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_n02(ctx: SuiteContext) -> None:
    pw = set_throwaway_pam_password(ctx)
    st_f = f"/tmp/kaze-n02-pow-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-n02-pow-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-n02-pow-{ctx.session_nonce}.ctrl"
    sysbus = MockDBusDaemon(ctx, "n02", bus_type="system")
    stop_daemon_service(ctx)
    proc = None
    iso = None
    try:
        sysbus.start()
        proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_power_bt.py "
            f"--bus system --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
            "n02_logind",
            in_session=True,
            env=sysbus.env(),
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        iso = IsolatedDaemon(ctx, "n02", env_overrides=sysbus.env())
        iso.start()
        # Wait for sleep delay inhibitor acquisition
        st0 = wait_until(
            lambda: (
                d
                if (d := wait_for_guest_json(ctx, st_f, timeout=1.0)) and any(i["active"] for i in d.get("inhibitors", []))
                else None
            ),
            timeout=6.0,
            desc="sleep delay inhibitor registered",
        )
        inh_count0 = len(st0["inhibitors"])

        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"prepare_for_sleep\",\"start\":true}}' > {shlex.quote(ct_f)}", timeout=4.0)
        wait_until(lambda: lock_worker_pids(ctx), timeout=3.0, desc="lock-worker spawned on PrepareForSleep(true)")

        st1 = wait_until(
            lambda: (
                d
                if (d := wait_for_guest_json(ctx, st_f, timeout=1.0)) and all(not i["active"] for i in d.get("inhibitors", []))
                else None
            ),
            timeout=4.0,
            desc="sleep inhibitor FD released after lock commit",
        )
        for inh in st1["inhibitors"]:
            if inh.get("duration_ms") is not None and inh["duration_ms"] > 3500.0:
                raise AssertionError(f"Sleep inhibitor held too long: {inh['duration_ms']}ms")

        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"prepare_for_sleep\",\"start\":false}}' > {shlex.quote(ct_f)}", timeout=4.0)
        wait_until(
            lambda: (
                d := wait_for_guest_json(ctx, st_f, timeout=1.0)
            ) and len(d.get("inhibitors", [])) > inh_count0 and any(i["active"] for i in d["inhibitors"]),
            timeout=5.0,
            desc="new sleep inhibitor re-acquired after PrepareForSleep(false)",
        )
    finally:
        safe_teardown_lock(ctx, pw)
        if iso:
            iso.stop()
        if proc:
            proc.stop()
        sysbus.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)}", timeout=4.0)
        ensure_daemon(ctx)


def _case_n03(ctx: SuiteContext) -> None:
    daemon_pid = ensure_daemon(ctx)
    pw = set_throwaway_pam_password(ctx)
    try:
        ctx.kaze_msg(["lock"])
        workers = wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="isolated lock-worker PID")
        worker_pid = workers[0]
        if worker_pid == daemon_pid:
            raise AssertionError("lock-worker did not isolate into a separate PID from daemon")
        time.sleep(0.4)
        p_before = tmp_cap(ctx, "n03_before")
        ctx.visual.capture(p_before)

        # Trap 5: kill -9 main daemon while locked!
        ctx.in_session(f"kill -9 {daemon_pid}", timeout=5.0, check=True)
        time.sleep(1.0)
        if ctx.guest_exec(f"kill -0 {worker_pid} 2>/dev/null", timeout=3.0).rc != 0:
            raise AssertionError("Isolated lock-worker died when main daemon was kill -9'd")

        p_after = tmp_cap(ctx, "n03_after")
        ctx.visual.capture(p_after)
        mr, _, mb = ctx.visual.mean_rgb(p_after)
        if mr > 170.0 and mb < 70.0:
            raise AssertionError(f"Lockscreen flashed solid red error screen after daemon kill -9: RGB=({mr:.1f}, {mb:.1f})")

        unlock_with_pw(ctx, pw)
    finally:
        safe_teardown_lock(ctx, pw)
        ensure_daemon(ctx)


def _case_n04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    pw = set_throwaway_pam_password(ctx)
    orig_dnd = ctx.kaze_msg(["dnd-status"]).stdout.strip().lower()
    try:
        for init_dnd in ("off", "on"):
            ctx.kaze_msg([f"dnd-{init_dnd}"])
            time.sleep(0.2)

            # 5x lock in 200ms -> exactly 1 lock-worker
            ctx.in_session(
                "for i in 1 2 3 4 5; do kaze-shell msg lock & sleep 0.03; done; wait",
                timeout=8.0,
            )
            workers = wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="single lock-worker")
            if len(workers) != 1:
                raise AssertionError(f"5x concurrent lock spawned {len(workers)} lock-workers (expected 1)")

            if init_dnd == "off":
                # Output hotplug while locked covers new output immediately
                create_headless_output(ctx, "Virtual-2")
                time.sleep(0.4)
                remove_headless_output(ctx, "Virtual-2")

                # Caps Lock indicator + 2x wrong password shake + input clear
                p_no_caps = tmp_cap(ctx, "n04_nocaps")
                ctx.visual.capture(p_no_caps)
                caps_active = True
                ctx.input.key("caps_lock")
                try:
                    time.sleep(0.2)
                    p_caps = tmp_cap(ctx, "n04_caps")
                    ctx.visual.capture(p_caps)
                    if ctx.visual.pixel_diff_ratio(p_no_caps, p_caps) < 0.00005:
                        raise AssertionError("Caps Lock indicator did not visibly appear on lockscreen")

                    for attempt in range(2):
                        ctx.input.type_text("wrongpw99", delay_s=0.015)
                        ctx.input.key("ret")
                        if attempt == 0:
                            # PAM fail_delay can defer rejection by ~2-3s; sample center card across up to 4.5s.
                            shake_py = f"""
import os, sys, time
from pathlib import Path
sys.path.insert(0, os.path.expanduser({ctx.guest_repo + '/tests/blind_all'!r}))
from harness.oracle_visual import capture, pixel_diff_ratio
d = Path({f'/tmp/kaze-n04-shake-{ctx.session_nonce}'!r})
d.mkdir(parents=True, exist_ok=True)
box = (560, 260, 800, 560)
prev = None
moves = 0
deadline = time.monotonic() + 4.5
i = 0
while time.monotonic() < deadline and moves < 4:
    cur = d / f"f_{{i:03d}}.png"
    capture(cur, region=box)
    if prev is not None and pixel_diff_ratio(prev, cur) > 0.0005:
        moves += 1
    if prev is not None:
        prev.unlink(missing_ok=True)
    prev = cur
    i += 1
    time.sleep(0.04)
if prev is not None:
    prev.unlink(missing_ok=True)
print(moves)
"""
                            res = ctx.in_session(f"python3 -c {shlex.quote(shake_py)}", timeout=10.0, check=True)
                            ctx.guest_exec(f"rm -rf {shlex.quote(f'/tmp/kaze-n04-shake-{ctx.session_nonce}')}", timeout=4.0)
                            moves = int((res.stdout.strip() or "0").splitlines()[-1])
                            if moves < 2:
                                raise AssertionError(f"Wrong-password spring shake showed only {moves} moving frames")
                        else:
                            # Let 2nd wrong-password PAM fail_delay settle before valid unlock
                            time.sleep(3.0)
                        time.sleep(0.35)
                finally:
                    if caps_active:
                        ctx.input.key("caps_lock")
                        time.sleep(0.15)

            unlock_with_pw(ctx, pw)
            wait_until(
                lambda: init_dnd in ctx.kaze_msg(["dnd-status"]).stdout.lower(),
                timeout=4.0,
                desc=f"DND restored to {init_dnd} after unlock",
            )
    finally:
        safe_teardown_lock(ctx, pw)
        remove_headless_output(ctx, "Virtual-2")
        ctx.kaze_msg(["dnd-on" if "on" in orig_dnd else "dnd-off"])


def _case_n05(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    pw = set_throwaway_pam_password(ctx)
    snap = ctx.snapshot_config()
    st_f = f"/tmp/kaze-n05-mpris-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-n05-mpris-{ctx.session_nonce}.ready"
    mpris = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_mpris.py "
        f"--title {shlex.quote(ctx.tag('n05'))} --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
        "n05_mpris",
        in_session=True,
    )
    try:
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        ctx.kaze_msg(["config-set", "lockscreen.grace_period_secs", "3"])
        ctx.kaze_msg(["reload"])

        # Within 3s grace period -> mouse move unlocks automatically
        ctx.kaze_msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock open for grace test")
        time.sleep(1.0)
        ctx.input.move(500, 500)
        wait_until(lambda: not lock_worker_pids(ctx), timeout=3.0, desc="grace period mouse move unlocked")

        # Past 3s grace period -> stays locked, XF86Audio* keys still control MPRIS
        ctx.kaze_msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock open past grace test")
        time.sleep(3.8)
        ctx.input.move(650, 650)
        time.sleep(0.4)
        if not lock_worker_pids(ctx):
            raise AssertionError("Lockscreen unexpectedly unlocked after 3s grace period expired")

        ctx.input.key("xf86audioplay")
        ctx.input.key("xf86audionext")
        wait_until(
            lambda: (
                (d := wait_for_guest_json(ctx, st_f, timeout=1.0))
                and d["counts"]["PlayPause"] >= 1
                and d["counts"]["Next"] >= 1
            ),
            timeout=4.0,
            desc="XF86Audio keys controlled MPRIS while locked",
        )
        unlock_with_pw(ctx, pw)
    finally:
        safe_teardown_lock(ctx, pw)
        mpris.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(st_f)} {shlex.quote(rd_f)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_n06(ctx: SuiteContext) -> None:
    st_f = f"/tmp/kaze-n06-pow-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-n06-pow-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-n06-pow-{ctx.session_nonce}.ctrl"
    uwsm_dir = f"/tmp/kaze-n06-uwsm-{ctx.session_nonce}"
    sysbus = MockDBusDaemon(ctx, "n06", bus_type="system")
    stop_daemon_service(ctx)
    proc = None
    iso = None
    iso_uw = None
    try:
        sysbus.start()
        proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_power_bt.py "
            f"--bus system --can-hibernate no --state-file {shlex.quote(st_f)} "
            f"--ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
            "n06_logind",
            in_session=True,
            env=sysbus.env(),
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        iso = IsolatedDaemon(ctx, "n06", env_overrides=sysbus.env())
        iso_pid = iso.start()
        m0 = ctx.proc.proc_metrics(iso_pid)

        iso.msg(["session-menu-toggle"])
        lay = wait_until(lambda: (find_layers(ctx, "session", "power") or [None])[0], timeout=4.0, desc="session menu open (no hib)")
        p_no = tmp_cap(ctx, "n06_no_hib")
        ctx.visual.capture(p_no)
        ctx.input.key("esc")
        wait_until(lambda: not find_layers(ctx, "session", "power"), timeout=3.0, desc="session menu closed")

        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"set_can_hibernate\",\"value\":\"yes\"}}' > {shlex.quote(ct_f)}", timeout=4.0)
        time.sleep(0.25)
        iso.msg(["session-menu-toggle"])
        lay2 = wait_until(lambda: (find_layers(ctx, "session", "power") or [None])[0], timeout=4.0, desc="session menu open (with hib)")
        box2 = (lay2["x"], lay2["y"], lay2["w"], lay2["h"])
        p_yes = tmp_cap(ctx, "n06_yes_hib")
        ctx.visual.capture(p_yes)

        if ctx.visual.pixel_diff_ratio(p_no, p_yes, box=box2) < 0.0005 and lay2["w"] == lay["w"] and lay2["h"] == lay["h"]:
            raise AssertionError("Session menu did not change when CanHibernate switched no -> yes")
        # Horizontal card grid geometry check: Session Menu is a horizontal card grid with [L][S][H][E][R][U][P] shortcuts
        if lay2["w"] <= lay2["h"]:
            raise AssertionError(f"Expected horizontal Session Menu layout (w > h), got {lay2['w']}x{lay2['h']}")

        # Shortcut [P] (PowerOff) -> enters step-2 confirm without immediate PowerOff
        p_pre = tmp_cap(ctx, "n06_pre_p")
        ctx.visual.capture(p_pre, region=box2)
        ctx.input.key("p")
        time.sleep(0.25)
        p_post = tmp_cap(ctx, "n06_post_p")
        ctx.visual.capture(p_post, region=box2)
        st = wait_for_guest_json(ctx, st_f, timeout=2.0)
        if any(c["op"] in ("PowerOff", "Reboot") for c in st.get("login1_calls", [])):
            raise AssertionError("Single hotkey [P] on Session Menu executed PowerOff/Reboot without step-2 confirmation")
        if ctx.visual.pixel_diff_ratio(p_pre, p_post) < 0.0002:
            raise AssertionError("Session Menu shortcut [P] did not enter visual step-2 confirmation prompt")

        ctx.input.key("esc")
        time.sleep(0.2)
        if not find_layers(ctx, "session", "power"):
            raise AssertionError("First Esc while armed closed Session Menu instead of cancelling confirmation")
        ctx.input.key("esc")
        wait_until(lambda: not find_layers(ctx, "session", "power"), timeout=3.0, desc="session menu esc close")
        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(iso_pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)

        # Shortcut [U] (Reboot to UEFI) + confirm -> SetRebootToFirmwareSetup(true)
        iso.msg(["session-menu-toggle"])
        wait_until(lambda: find_layers(ctx, "session", "power"), timeout=4.0, desc="session menu for UEFI")
        ctx.input.key("u")
        time.sleep(0.2)
        ctx.input.key("ret")
        wait_until(
            lambda: any(
                c.get("op") == "SetRebootToFirmwareSetup" and c.get("enable") is True
                for c in wait_for_guest_json(ctx, st_f, timeout=1.0).get("login1_calls", [])
            ),
            timeout=4.0,
            desc="Reboot to UEFI ([U]) called SetRebootToFirmwareSetup(true)",
        )
        if find_layers(ctx, "session", "power"):
            ctx.input.key("esc")

        # UWSM logout via [E] calls `uwsm stop` when UWSM_ID is set (mock uwsm in PATH)
        uwsm_log = f"{uwsm_dir}/uwsm.log"
        ctx.guest_exec(
            f"mkdir -p {shlex.quote(uwsm_dir)} && "
            f"printf '#!/bin/sh\\necho \"$*\" >> {shlex.quote(uwsm_log)}\\n' > {shlex.quote(uwsm_dir)}/uwsm && "
            f"chmod +x {shlex.quote(uwsm_dir)}/uwsm",
            timeout=5.0,
            check=True,
        )
        iso.stop()
        iso = None
        cur_path = ctx.in_session('printf %s "$PATH"', timeout=4.0).stdout.strip()
        iso_uw = IsolatedDaemon(
            ctx,
            "n06_uwsm",
            env_overrides={**sysbus.env(), "PATH": f"{uwsm_dir}:{cur_path}", "UWSM_ID": "1"},
        )
        iso_uw.start()
        iso_uw.msg(["session-menu-toggle"])
        wait_until(lambda: find_layers(ctx, "session", "power"), timeout=4.0, desc="uwsm session menu")
        ctx.input.key("e")
        time.sleep(0.2)
        ctx.input.key("ret")
        wait_until(lambda: guest_file_exists(ctx, uwsm_log), timeout=4.0, desc="uwsm stop invoked on [E] logout")
        if "stop" not in read_guest_file(ctx, uwsm_log):
            raise AssertionError(f"Expected `uwsm stop`, got: {read_guest_file(ctx, uwsm_log)!r}")
    finally:
        safe_teardown_lock(ctx)
        if find_layers(ctx, "session", "power"):
            ctx.input.key("esc")
        if iso_uw:
            iso_uw.stop()
        if iso:
            iso.stop()
        if proc:
            proc.stop()
        sysbus.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(uwsm_dir)} {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)}", timeout=4.0)
        ensure_daemon(ctx)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("N01", lambda: _case_n01(ctx)),
        ("N02", lambda: _case_n02(ctx)),
        ("N03", lambda: _case_n03(ctx)),
        ("N04", lambda: _case_n04(ctx)),
        ("N05", lambda: _case_n05(ctx)),
        ("N06", lambda: _case_n06(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
