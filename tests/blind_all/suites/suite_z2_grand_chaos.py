"""Suite Z2 — Legacy Audit, T0 Cold Boot, Forensic Scan & Mega-Chaos Endurance (Z201..Z204)."""

from __future__ import annotations

import json
import re
import shlex
import time

from harness import FIXTURES_DIR, PLUGINS_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    MockDBusDaemon,
    clip_set_bytes,
    create_headless_output,
    ensure_daemon,
    find_layers,
    guest_dbus_rpc,
    hypr_layers,
    inspect_json,
    lock_worker_pids,
    remove_headless_output,
    restart_daemon,
    safe_teardown_lock,
    set_throwaway_pam_password,
    unlock_with_pw,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "Z2"
GROUP = "chaos"
CASE_IDS = [f"Z2{i:02d}" for i in range(1, 5)]

LEGACY_BINS = ("noctalia", "cliphist", "hypridle", "hyprlock", "hyprpolkitagent", "grim", "slurp", "hyprpicker", "hyprsunset")
FX_12 = ("fade", "wipe", "disc", "stripes", "zoom", "honeycomb", "vortex", "pixel", "diamond", "golden", "melt", "crt")
CC_TABS = ("home", "network", "bluetooth", "audio", "sysmon", "weather", "screen", "calendar", "notify")


def _case_z201(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    bin_path = ctx.in_session("command -v kaze-shell", timeout=5.0, check=True).stdout.strip().splitlines()[0]
    audit = ctx.proc.binary_audit(bin_path)
    if not audit.get("passed"):
        raise AssertionError(f"binary_audit failed: {audit.get('issues')}")

    # 0 legacy binaries in PATH and 0 legacy processes running
    for b in LEGACY_BINS:
        if ctx.in_session(f"command -v {b} >/dev/null 2>&1", timeout=3.0).rc == 0:
            raise AssertionError(f"Legacy binary '{b}' present in session PATH")
    proc_chk = ctx.guest_exec(
        "python3 -c \"import json; from pathlib import Path; "
        f"bad={list(LEGACY_BINS)!r}; found=[]; "
        "[found.append((p.name, (p/'comm').read_text(errors='replace').strip())) for p in Path('/proc').iterdir() "
        "if p.name.isdigit() and (p/'comm').exists() and (p/'comm').read_text(errors='replace').strip() in bad]; "
        'print(json.dumps(found))"',
        timeout=5.0,
        check=True,
    )
    if json.loads(proc_chk.stdout):
        raise AssertionError(f"Legacy daemon/process running: {proc_chk.stdout.strip()}")

    # kaze-doctor, kaze-shell doctor, kaze-shell config validate exit 0
    for cmd_label, res in (
        ("kaze-doctor", ctx.in_session("kaze-doctor", timeout=20.0)),
        ("kaze-shell doctor", ctx.kaze(["doctor"], timeout=20.0)),
        ("kaze-shell config validate", ctx.kaze(["config", "validate"], timeout=10.0)),
    ):
        if res.rc != 0:
            raise AssertionError(f"`{cmd_label}` exited {res.rc}: {res.stderr.strip() or res.stdout.strip()}")

    # 3 D-Bus surfaces owned by kaze-shell PID
    for bus_name in ("org.freedesktop.Notifications", "org.kde.StatusNotifierWatcher"):
        owner = ctx.proc.dbus_owner_pid(bus_name)
        if owner != pid:
            raise AssertionError(f"D-Bus name {bus_name} owned by {owner}, expected kaze-shell PID {pid}")

    polkit_owner = ctx.proc.dbus_owner_pid("org.freedesktop.PolicyKit1.AuthenticationAgent")
    if polkit_owner is not None:
        if polkit_owner != pid:
            raise AssertionError(f"PolicyKit1.AuthenticationAgent owned by {polkit_owner}, expected {pid}")
    else:
        # Verify AuthenticationAgent is owned/registered by kaze-shell via inspect or mock authority
        info_txt = json.dumps(inspect_json(ctx)).lower()
        if "polkit" not in info_txt:
            raise AssertionError("PolicyKit1.AuthenticationAgent not owned/registered by kaze-shell")


def _case_z202(ctx: SuiteContext) -> None:
    ctx.reboot_cold_overlay()
    # Cold T0 idle sample BEFORE any interactive probes! Run directly via guest_exec (never in_session.sh).
    res = ctx.guest_exec(
        f"python3 -u {ctx.guest_repo}/tests/vm/idle_sampler.py --phase T0 --seconds 60 --guest-sudo-pss",
        timeout=170.0,
    )
    if res.rc != 0:
        raise AssertionError(f"T0 idle_sampler failed rc={res.rc}: {res.stderr.strip() or res.stdout.strip()}")
    if "PASS: T0" not in res.stdout:
        raise AssertionError("T0 idle_sampler output missing PASS: T0")
    if "live portals=none" not in res.stdout:
        raise AssertionError("T0 detected early portal process")


def _case_z203(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    clip_sec = ctx.tag("z203clip")
    not_sec = ctx.tag("z203not")
    greet_dir = f"/tmp/kaze-z203-greet-{ctx.session_nonce}"
    try:
        clip_set_bytes(ctx, clip_sec.encode("utf-8"))
        guest_dbus_rpc(ctx, "notify", {"summary": not_sec, "body": not_sec, "expire_timeout": 3000})
        ctx.kaze(["greeter-sync", "--target", greet_dir], timeout=10.0)
        time.sleep(0.5)
        ctx.kaze_msg(["notify-clear"])

        scan = ctx.proc.scan_disk_for_secrets(
            ["~/.local/state/kaze", "~/.cache/kaze", "/tmp", greet_dir],
            ctx.secrets,
        )
        if not scan["clean"]:
            raise AssertionError(f"Forensic disk scan failed (plaintext/mode violation): {scan}")

        # 0 orphaned .tmp files
        tmp_cnt = ctx.in_session(
            'find "$HOME/.local/state/kaze" "$HOME/.cache/kaze" "$HOME/.config/kaze-shell" -name "*.tmp*" 2>/dev/null | wc -l',
            timeout=5.0,
        ).stdout.strip()
        if int(tmp_cnt or "0") != 0:
            raise AssertionError(f"Orphaned .tmp files found on disk: {tmp_cnt}")

        # 0 stray lock-worker, polkit-agent-helper-1, or zombie processes
        proc_py = (
            b"import json, os; from pathlib import Path; me=os.getpid(); bad=[]\n"
            b"for p in Path('/proc').iterdir():\n"
            b"    if not p.name.isdigit() or int(p.name) == me: continue\n"
            b"    try:\n"
            b"        comm=(p/'comm').read_text(errors='replace').strip()\n"
            b"        cmd=(p/'cmdline').read_bytes().decode('utf-8','replace')\n"
            b"        st=(p/'stat').read_text(errors='replace').rsplit(')',1)[1].split()[0]\n"
            b"    except OSError: continue\n"
            b"    argv=[a for a in cmd.split('\\x00') if a]\n"
            b"    if (comm == 'kaze-shell' and 'lock-worker' in argv) or 'polkit-agent' in comm or st == 'Z':\n"
            b"        bad.append((p.name, comm, st))\n"
            b"print(json.dumps(bad))\n"
        )
        proc_chk = ctx.guest_exec("python3 -", timeout=6.0, check=True, input_bytes=proc_py)
        strays = json.loads(proc_chk.stdout)
        if strays:
            raise AssertionError(f"Stray/zombie processes found: {strays}")
    finally:
        ctx.guest_exec(f"rm -rf {shlex.quote(greet_dir)}", timeout=4.0)


def _case_z204(ctx: SuiteContext) -> None:
    snap = ctx.snapshot_config()
    pw = set_throwaway_pam_password(ctx)

    tmp_d = f"/tmp/kaze-z204-{ctx.session_nonce}"
    g_red = f"{tmp_d}/red.png"
    g_blue = f"{tmp_d}/blue.png"
    bt_st = f"{tmp_d}/bt.json"
    bt_rd = f"{tmp_d}/bt.ready"
    pk_st = f"{tmp_d}/pk.json"
    pk_rd = f"{tmp_d}/pk.ready"
    pk_ct = f"{tmp_d}/pk.ctrl"
    ctx.guest_exec(f"mkdir -p {shlex.quote(tmp_d)}", timeout=4.0, check=True)
    sysbus = MockDBusDaemon(ctx, "z204", bus_type="system")
    bt_proc = pk_proc = None
    try:
        sys_addr = sysbus.start()
        bt_proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_power_bt.py "
            f"--bus system --state-file {shlex.quote(bt_st)} --ready-file {shlex.quote(bt_rd)}",
            "z204_bt",
            in_session=True,
            env=sysbus.env(),
        )
        pk_proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_polkit_helper.py "
            f"--bus system --state-file {shlex.quote(pk_st)} --ready-file {shlex.quote(pk_rd)} --control-file {shlex.quote(pk_ct)}",
            "z204_pk",
            in_session=True,
            env=sysbus.env(),
        )
        ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
        ctx.push_file(FIXTURES_DIR / "images" / "blue_1919e6.png", g_blue)
        wait_for_guest_json(ctx, bt_rd, timeout=5.0)
        wait_for_guest_json(ctx, pk_rd, timeout=5.0)
        ctx.in_session(f"systemctl --user set-environment DBUS_SYSTEM_BUS_ADDRESS={shlex.quote(sys_addr)}", timeout=6.0, check=True)
        pid0 = restart_daemon(ctx)
        time.sleep(2.0)
        m0 = ctx.proc.proc_metrics(pid0)
        wait_until(
            lambda: len(wait_for_guest_json(ctx, pk_st, timeout=1.0).get("agents", [])) >= 1,
            timeout=6.0,
            desc="polkit agent registered for Z204",
        )

        # 1. 20x kaze-share hotplug
        for _ in range(20):
            create_headless_output(ctx, "kaze-share")
            remove_headless_output(ctx, "kaze-share")

        # 2. 10x hyprctl reload
        for _ in range(10):
            ctx.in_session("hyprctl reload >/dev/null", timeout=6.0)

        # 3. 20x layout-next
        for _ in range(20):
            ctx.kaze_msg(["layout-next"])

        # 4. 12x Wallpaper 12 FX
        for idx, fx in enumerate(FX_12):
            ctx.kaze_msg(["wallpaper-transition", fx])
            ctx.kaze_msg(["wallpaper-set", g_red if idx % 2 == 0 else g_blue])
            time.sleep(0.1)

        # 5. 20x CC across 9 tabs (including BT & Sysmon)
        for i in range(20):
            ctx.kaze_msg(["cc-open", CC_TABS[i % len(CC_TABS)]])
            time.sleep(0.06)
        ctx.kaze_msg(["cc-close"])

        # 6. 20x Switcher open/cancel
        sw_cmd = "kaze-switcher" if ctx.in_session("command -v kaze-switcher >/dev/null 2>&1").rc == 0 else "kaze-shell msg switcher-open"
        for _ in range(20):
            sp = ctx.start_guest_bg(sw_cmd, "z204_sw", in_session=True)
            time.sleep(0.08)
            ctx.input.key("esc")
            sp.stop()

        # 7. 15x Capture/Annotate open & cancel
        for _ in range(15):
            cp = ctx.start_guest_bg("kaze-shell msg capture region", "z204_cap", in_session=True)
            time.sleep(0.08)
            ctx.input.key("esc")
            cp.stop()

        # 8. 10x Polkit open & cancel
        for i in range(10):
            ck = ctx.tag(f"z204pk{i}")
            ctx.guest_exec(
                f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'begin', 'cookie': ck}))} >> {shlex.quote(pk_ct)}",
                timeout=4.0,
            )
            wait_until(lambda: find_layers(ctx, "polkit"), timeout=4.0, desc="Z204 polkit modal open")
            ctx.input.key("esc")
            wait_until(lambda: not find_layers(ctx, "polkit"), timeout=4.0, desc="Z204 polkit modal cancelled")

        # 9. 10x Settings open/close
        for _ in range(10):
            ctx.kaze_msg(["settings-open"])
            time.sleep(0.12)
            ctx.kaze_msg(["settings-toggle"])
            time.sleep(0.08)

        # 10. 10x Canvas Edit open/close
        ed_cmd = "kaze-canvas-edit" if ctx.in_session("command -v kaze-canvas-edit >/dev/null 2>&1").rc == 0 else "kaze-shell msg canvas-edit"
        for _ in range(10):
            ep = ctx.start_guest_bg(ed_cmd, "z204_ed", in_session=True)
            time.sleep(0.08)
            ctx.input.key("esc")
            ep.stop()

        # 11. 50x Notify (Vi/RTL/Emoji/critical) + clear
        for i in range(50):
            urg = 2 if i % 10 == 0 else 1
            guest_dbus_rpc(
                ctx,
                "notify",
                {"summary": f"{ctx.tag('z204n')} Việt مرحبا 🚀 #{i}", "body": "Endurance storm", "hints": {"urgency": {"sig": "y", "val": urg}}, "expire_timeout": 4000},
            )
        ctx.kaze_msg(["notify-clear"])

        # 12. 10x dmenu open & cancel
        for _ in range(10):
            dp = ctx.start_guest_bg("printf 'one\\ntwo\\n' | kaze-shell dmenu", "z204_dm", in_session=True)
            time.sleep(0.08)
            ctx.input.key("esc")
            dp.stop()

        # 13. Load & remove clean + 5 malicious plugins
        for pname, pid_name, grants in (
            ("clean_6pt_plugin", "clean-6pt-plugin", "ipc,fs_state"),
            ("infinite_loop", "infinite-loop", ""),
            ("oom_bomb", "oom-bomb", ""),
            ("illegal_exec", "illegal-exec", ""),
            ("offline_http", "offline-http", "http"),
            ("crash_3x", "crash-3x", ""),
        ):
            dst = f"{tmp_d}/plug_{pname}"
            ctx.guest_exec(f"mkdir -p {shlex.quote(dst)}", timeout=4.0, check=True)
            for f in (PLUGINS_DIR / pname).iterdir():
                if f.is_file():
                    ctx.push_file(f, f"{dst}/{f.name}")
            ctx.kaze(["plugin", "install", dst], timeout=8.0)
            en_args = ["plugin", "enable", pid_name] + (["--grant", grants] if grants else [])
            ctx.kaze(en_args, timeout=5.0)
            time.sleep(0.1)
            ctx.kaze(["plugin", "disable", pid_name], timeout=5.0)
            ctx.kaze(["plugin", "remove", pid_name], timeout=5.0)

        # 14. 2x Lock / Unlock PAM
        for _ in range(2):
            ctx.kaze_msg(["lock"])
            wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="Z204 lock-worker")
            unlock_with_pw(ctx, pw)

        # Settle & sample 60s via idle_sampler.py --phase T2
        res_t2 = ctx.in_session(
            f"python3 {ctx.guest_repo}/tests/vm/idle_sampler.py --phase T2 --seconds 60 --guest-sudo-pss",
            timeout=120.0,
        )
        if res_t2.rc != 0 or "PASS: T2" not in res_t2.stdout:
            raise AssertionError(f"T2 post-chaos idle_sampler failed rc={res_t2.rc}: {res_t2.stderr.strip() or res_t2.stdout.strip()}")
        if "live portals=none" not in res_t2.stdout:
            raise AssertionError("Portal activated during Mega-Chaos endurance")

        m_shell_cpu = re.search(r"shell\s+total:.*?,\s*([0-9.]+)%\s*CPU,\s*([0-9.]+)\s*CS/s", res_t2.stdout)
        if m_shell_cpu:
            cpu_val, cs_val = float(m_shell_cpu.group(1)), float(m_shell_cpu.group(2))
            if cpu_val > 0.20 or cs_val > 5.0:
                raise AssertionError(f"Post-chaos idle budget exceeded: CPU={cpu_val}%, CS/s={cs_val}")

        if ctx.proc.kaze_pid() != pid0:
            raise AssertionError(f"Daemon PID changed during single-session Mega-Chaos (expected {pid0})")
        m1 = ctx.proc.proc_metrics(pid0)
        if m1["start_time"] != m0["start_time"]:
            raise AssertionError("Daemon restarted during Mega-Chaos")
        if m1["memfd_count"] > m0["memfd_count"] + 2:
            raise AssertionError(f"memfd leaked after Mega-Chaos: {m0['memfd_count']} -> {m1['memfd_count']}")
        if m1["fd_count"] > m0["fd_count"] + 2:
            raise AssertionError(f"fd leaked after Mega-Chaos: {m0['fd_count']} -> {m1['fd_count']}")
        if m1["pss_kib"] > m0["pss_kib"] + 3072 or m1["pss_kib"] > 81920:
            raise AssertionError(f"PSS leak/cap exceeded after Mega-Chaos: {m0['pss_kib']} -> {m1['pss_kib']} KiB")

        if [l for l in hypr_layers(ctx) if l["monitor"] == "kaze-share"]:
            raise AssertionError("Zombie kaze-share layers remained after Mega-Chaos")
        if ctx.proc.pw_monitor_streams("kaze-shell"):
            raise AssertionError("PipeWire monitor stream leaked after Mega-Chaos")
        if wait_for_guest_json(ctx, bt_st, timeout=2.0).get("bt_discovering") is True:
            raise AssertionError("BT Adapter1.Discovering left true after Mega-Chaos")
    finally:
        safe_teardown_lock(ctx, pw)
        ctx.kaze_msg(["wallpaper-clear"])
        remove_headless_output(ctx, "kaze-share")
        if pk_proc:
            pk_proc.stop()
        if bt_proc:
            bt_proc.stop()
        ctx.in_session("systemctl --user unset-environment DBUS_SYSTEM_BUS_ADDRESS 2>/dev/null || true", timeout=5.0)
        sysbus.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)
        ctx.restore_config(snap)
        restart_daemon(ctx)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("Z201", lambda: _case_z201(ctx)),
        ("Z202", lambda: _case_z202(ctx)),
        ("Z203", lambda: _case_z203(ctx)),
        ("Z204", lambda: _case_z204(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
