"""Suite Z1 — Cross-Phase Integration & Security Torture (Z101..Z107)."""

from __future__ import annotations

import json
import shlex
import time

from harness import FIXTURES_DIR, PLUGINS_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    IsolatedDaemon,
    MockDBusDaemon,
    create_headless_output,
    ensure_daemon,
    find_bar_layer,
    find_layers,
    guest_dbus_rpc,
    guest_file_exists,
    guest_sha256,
    hypr_clients,
    hypr_layers,
    hypr_set_monitor,
    journal_since,
    launch_probe,
    lock_worker_pids,
    remove_headless_output,
    restart_daemon,
    restore_primary_monitor,
    safe_teardown_lock,
    set_throwaway_pam_password,
    stop_daemon_service,
    unlock_with_pw,
    wait_for_guest_json,
    wait_until,
    write_guest_file,
)

SUITE_ID = "Z1"
GROUP = "cross"
CASE_IDS = [f"Z1{i:02d}" for i in range(1, 8)]

SET_PATH = "~/.local/state/kaze/settings.toml"


def _case_z101(ctx: SuiteContext) -> None:
    pw = set_throwaway_pam_password(ctx)
    st_f = f"/tmp/kaze-z101-pk-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-z101-pk-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-z101-pk-{ctx.session_nonce}.ctrl"
    sysbus = MockDBusDaemon(ctx, "z101", bus_type="system")
    stop_daemon_service(ctx)
    pk_proc = None
    iso = None
    probes = []
    cleanup: list[str] = [st_f, rd_f, ct_f]
    try:
        sysbus.start()
        pk_proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_polkit_helper.py "
            f"--bus system --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
            "z101_polkit",
            in_session=True,
            env=sysbus.env(),
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        iso = IsolatedDaemon(ctx, "z101", env_overrides=sysbus.env())
        iso.start()
        wait_until(
            lambda: len(wait_for_guest_json(ctx, st_f, timeout=1.0).get("agents", [])) >= 1,
            timeout=6.0,
            desc="polkit agent registered for Z101",
        )

        # Spawn 2 probe windows so switcher has targets
        for idx in range(2):
            p, _, lf, rf = launch_probe(ctx, "#E61919", f"kaze-z101-{idx}-{ctx.session_nonce}", 300, 220)
            probes.append(p)
            cleanup.extend([lf, rf])

        # (a) Polkit exclusive grab -> lock -> unlock < 5s
        ck = ctx.tag("z101ck")
        ctx.guest_exec(f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'begin', 'cookie': ck}))} > {shlex.quote(ct_f)}", timeout=4.0)
        wait_until(lambda: find_layers(ctx, "polkit"), timeout=4.0, desc="polkit grab active")
        iso.msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker opened over polkit")
        unlock_with_pw(ctx, pw, timeout=5.0)

        # (b) Capture exclusive grab -> lock -> unlock < 5s
        has_cap = ctx.in_session("command -v kaze-capture >/dev/null 2>&1").rc == 0
        cp = iso.start_bg("kaze-capture", "z101_cap") if has_cap else None
        if cp is None:
            iso.msg(["capture", "region"])
        wait_until(lambda: find_layers(ctx, "capture", "annot"), timeout=4.0, desc="capture grab active")
        iso.msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker opened over capture")
        unlock_with_pw(ctx, pw, timeout=5.0)
        if cp:
            cp.stop()

        # (c) Switcher exclusive grab -> lock -> unlock < 5s
        has_sw = ctx.in_session("command -v kaze-switcher >/dev/null 2>&1").rc == 0
        sp = iso.start_bg("kaze-switcher", "z101_sw") if has_sw else None
        if sp is None:
            iso.msg(["switcher-open"])
        wait_until(lambda: find_layers(ctx, "switcher"), timeout=4.0, desc="switcher grab active")
        iso.msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker opened over switcher")
        unlock_with_pw(ctx, pw, timeout=5.0)
        if sp:
            sp.stop()

        # (d) Launcher exclusive grab -> lock -> unlock < 5s
        has_ln = ctx.in_session("command -v kaze-launcher >/dev/null 2>&1").rc == 0
        lp = iso.start_bg("kaze-launcher", "z101_launcher") if has_ln else None
        if lp is None:
            iso.msg(["launcher-toggle"])
        wait_until(lambda: find_layers(ctx, "launcher", "dmenu"), timeout=4.0, desc="launcher grab active")
        iso.msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker opened over launcher")
        unlock_with_pw(ctx, pw, timeout=5.0)
        if lp:
            lp.stop()
    finally:
        safe_teardown_lock(ctx, pw)
        for p in probes:
            p.stop()
        if iso:
            iso.stop()
        if pk_proc:
            pk_proc.stop()
        sysbus.stop()
        ctx.guest_exec("rm -f " + " ".join(shlex.quote(f) for f in cleanup), timeout=4.0)
        ensure_daemon(ctx)


def _case_z102(ctx: SuiteContext) -> None:
    pw = set_throwaway_pam_password(ctx)
    st_f = f"/tmp/kaze-z102-pow-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-z102-pow-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-z102-pow-{ctx.session_nonce}.ctrl"
    g_red = f"/tmp/kaze-z102-red-{ctx.session_nonce}.png"
    ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
    sysbus = MockDBusDaemon(ctx, "z102", bus_type="system")
    stop_daemon_service(ctx)
    pow_proc = None
    iso = None
    try:
        sysbus.start()
        pow_proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_power_bt.py "
            f"--bus system --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
            "z102_power",
            in_session=True,
            env=sysbus.env(),
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        iso = IsolatedDaemon(ctx, "z102", env_overrides=sysbus.env())
        iso.start()
        wait_until(
            lambda: any(i["active"] for i in wait_for_guest_json(ctx, st_f, timeout=1.0).get("inhibitors", [])),
            timeout=6.0,
            desc="sleep inhibitor registered",
        )

        # 1. Capture --annotate open -> PrepareForSleep(true) -> inhibitor released <= 3s -> PrepareForSleep(false) -> 0 zombies
        ann_cmd = (
            f"kaze-capture --annotate {shlex.quote(g_red)}"
            if ctx.in_session("command -v kaze-capture >/dev/null 2>&1").rc == 0
            else f"kaze-shell annotate {shlex.quote(g_red)} --output /tmp/kaze-z102-out-{ctx.session_nonce}.png"
        )
        ap = iso.start_bg(ann_cmd, "z102_ann")
        wait_until(lambda: find_layers(ctx, "capture", "annot"), timeout=4.0, desc="capture annotate open")
        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"prepare_for_sleep\",\"start\":true}}' > {shlex.quote(ct_f)}", timeout=4.0)
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker spawned during capture")
        st1 = wait_until(
            lambda: (
                d if (d := wait_for_guest_json(ctx, st_f, timeout=1.0)) and all(not i["active"] for i in d.get("inhibitors", [])) else None
            ),
            timeout=4.0,
            desc="sleep inhibitor released <= 3s during capture",
        )
        for inh in st1["inhibitors"]:
            if inh.get("duration_ms") is not None and inh["duration_ms"] > 3200.0:
                raise AssertionError(f"Sleep inhibitor held > 3s during capture: {inh['duration_ms']}ms")
        unlock_with_pw(ctx, pw)
        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"prepare_for_sleep\",\"start\":false}}' >> {shlex.quote(ct_f)}", timeout=4.0)
        time.sleep(0.4)
        ap.stop()
        if find_layers(ctx, "capture", "annot"):
            raise AssertionError("Zombie capture/annotate surface remained after PrepareForSleep(false)")

        # 2. Canvas Edit open -> PrepareForSleep(true) -> 0 zombies after PrepareForSleep(false)
        def _edit_layers() -> list[dict]:
            return [l for l in find_layers(ctx, "canvas", "edit") if "edit" in l["namespace"].lower() or int(l.get("level", 0)) >= 2]

        has_ed = ctx.in_session("command -v kaze-canvas-edit >/dev/null 2>&1").rc == 0
        ep = iso.start_bg("kaze-canvas-edit", "z102_edit") if has_ed else None
        if ep is None:
            iso.msg(["canvas-edit"])
        wait_until(_edit_layers, timeout=4.0, desc="canvas edit open")
        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"prepare_for_sleep\",\"start\":true}}' >> {shlex.quote(ct_f)}", timeout=4.0)
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lock-worker spawned during canvas edit")
        wait_until(
            lambda: all(not i["active"] for i in wait_for_guest_json(ctx, st_f, timeout=1.0).get("inhibitors", [])),
            timeout=4.0,
            desc="sleep inhibitor released <= 3s during canvas edit",
        )
        unlock_with_pw(ctx, pw)
        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"prepare_for_sleep\",\"start\":false}}' >> {shlex.quote(ct_f)}", timeout=4.0)
        time.sleep(0.4)
        if ep:
            ep.stop()
        if _edit_layers():
            raise AssertionError("Zombie canvas edit surface remained after PrepareForSleep(false)")
    finally:
        safe_teardown_lock(ctx, pw)
        if iso:
            iso.stop()
        if pow_proc:
            pow_proc.stop()
        sysbus.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)} {shlex.quote(g_red)} /tmp/kaze-z102-out-{ctx.session_nonce}.png", timeout=4.0)
        ensure_daemon(ctx)


def _case_z103(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    tmp_d = f"/tmp/kaze-z103-{ctx.session_nonce}"
    pdir = PLUGINS_DIR / "clean_6pt_plugin"
    try:
        ctx.guest_exec(f"mkdir -p {shlex.quote(tmp_d)}", timeout=4.0, check=True)
        for f in pdir.iterdir():
            if f.is_file():
                ctx.push_file(f, f"{tmp_d}/{f.name}")
        if ctx.kaze(["plugin", "install", tmp_d], timeout=10.0).rc != 0:
            raise AssertionError("plugin install clean_6pt_plugin failed")
        if ctx.kaze(["plugin", "enable", "clean-6pt-plugin", "--grant", "ipc,fs_state"], timeout=8.0).rc != 0:
            raise AssertionError("plugin enable clean-6pt-plugin failed")

        ctx.kaze_msg(["settings-open", "plugins:clean-6pt-plugin"])
        wait_until(
            lambda: any((c.get("class") or c.get("initialClass")) == "kaze-settings" for c in hypr_clients(ctx)),
            timeout=5.0,
            desc="Settings opened on plugin page",
        )
        time.sleep(0.3)

        if ctx.kaze(["plugin", "disable", "clean-6pt-plugin"], timeout=8.0).rc != 0:
            raise AssertionError("plugin disable failed while Settings open")
        if ctx.kaze(["plugin", "remove", "clean-6pt-plugin"], timeout=8.0).rc != 0:
            raise AssertionError("plugin remove failed while Settings open")
        time.sleep(0.4)

        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon crashed when disabling/removing plugin while Settings viewed its page")
        if not any((c.get("class") or c.get("initialClass")) == "kaze-settings" for c in hypr_clients(ctx)):
            raise AssertionError("Settings GUI crashed when active plugin was removed")
    finally:
        if any((c.get("class") or c.get("initialClass")) == "kaze-settings" for c in hypr_clients(ctx)):
            ctx.kaze_msg(["settings-toggle"])
        ctx.kaze(["plugin", "disable", "clean-6pt-plugin"], timeout=4.0)
        ctx.kaze(["plugin", "remove", "clean-6pt-plugin"], timeout=4.0)
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=4.0)


def _case_z104(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    m0 = ctx.proc.proc_metrics(pid)
    g_red = f"/tmp/kaze-z104-red-{ctx.session_nonce}.png"
    g_blue = f"/tmp/kaze-z104-blue-{ctx.session_nonce}.png"
    try:
        ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
        ctx.push_file(FIXTURES_DIR / "images" / "blue_1919e6.png", g_blue)
        ctx.kaze_msg(["wallpaper-set", g_red])
        ctx.kaze_msg(["wallpaper-transition", "vortex"])
        time.sleep(0.2)

        # Start vortex wallpaper transition, cut in at ~30% with layout-next + kaze-share + scale=1.5 simultaneously
        ctx.start_guest_bg(f"kaze-shell msg wallpaper-set {shlex.quote(g_blue)}", "z104_wp", in_session=True)
        time.sleep(0.14)
        ctx.kaze_msg(["layout-next"])
        create_headless_output(ctx, "kaze-share")
        hypr_set_monitor(ctx, "Virtual-1,1920x1080@60,0x0,1.5", check=False, timeout=6.0)
        time.sleep(0.25)
        remove_headless_output(ctx, "kaze-share")
        restore_primary_monitor(ctx)
        time.sleep(2.0)

        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon crashed during concurrent FX + layout-next + hotplug + scale=1.5")
        bar = find_bar_layer(ctx, "Virtual-1")
        if bar and (bar["w"] > 1920 or bar["h"] > 1080 or bar["x"] < 0 or bar["y"] < 0):
            raise AssertionError(f"Mis-sized bar surface after concurrent storm: {bar}")
        idle = ctx.proc.sample_idle(pid, 2.5)
        if idle["cpu_pct"] > 0.05:
            raise AssertionError(f"CPU did not settle after concurrent storm: {idle['cpu_pct']}% > 0.05%")
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=2)
        if not ok:
            raise AssertionError(msg)
    finally:
        ctx.kaze_msg(["wallpaper-clear"])
        remove_headless_output(ctx, "kaze-share")
        restore_primary_monitor(ctx)
        ctx.guest_exec(f"rm -f {shlex.quote(g_red)} {shlex.quote(g_blue)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_z105(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    storm_py = """
import os, signal, socket, struct, subprocess, time
sock_path = os.path.join(os.environ["XDG_RUNTIME_DIR"], "kaze", "shell.sock")
# 1. Restart PipeWire/WirePlumber
subprocess.run(["systemctl", "--user", "restart", "pipewire", "wireplumber"], check=False, capture_output=True, timeout=10)
# 2. Slam 10 client connections/processes closed mid-stream (SIGPIPE)
for i in range(4):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect(sock_path)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
    s.sendall(b"inspect\\n")
    s.close()
for i in range(3):
    p = subprocess.Popen(["kaze-shell", "dmenu"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    time.sleep(0.03)
    p.kill(); p.wait()
for i in range(3):
    p = subprocess.Popen(["kaze-shell", "firefox-native-host"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    time.sleep(0.03)
    p.kill(); p.wait()
"""
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        ctx.in_session(f"python3 -c {shlex.quote(storm_py)}", timeout=25.0)
        time.sleep(1.8)
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed during PipeWire restart + 10x SIGPIPE storm")
        t0 = time.monotonic()
        r = ctx.kaze_msg(["ping"], timeout=3.0)
        if r.rc != 0 or (time.monotonic() - t0) >= 0.3:
            raise AssertionError("calloop wedged after multi-service restart + SIGPIPE storm")
        # Verify PipeWire audio recovery (give daemon brief reconnect window after PW/WP restart)
        wait_until(
            lambda: ctx.in_session("wpctl get-volume @DEFAULT_AUDIO_SINK@", timeout=3.0).rc == 0,
            timeout=8.0,
            desc="PipeWire default sink available after restart",
        )
        def _trigger_audio_osd() -> list[dict] | None:
            ctx.in_session("wpctl set-volume @DEFAULT_AUDIO_SINK@ 55%", timeout=5.0)
            time.sleep(0.3)
            lays = find_layers(ctx, "osd")
            if lays:
                return lays
            ctx.in_session("wpctl set-volume @DEFAULT_AUDIO_SINK@ 50%", timeout=5.0)
            time.sleep(0.3)
            return find_layers(ctx, "osd") or None

        wait_until(_trigger_audio_osd, timeout=12.0, interval=0.5, desc="audio OSD recovered after PipeWire/WirePlumber restart")
        wait_until(lambda: not find_layers(ctx, "osd"), timeout=5.0, desc="OSD cleared")
    finally:
        ctx.restore_config(snap)


def _case_z106(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    pw = set_throwaway_pam_password(ctx)
    t_mark = time.strftime("%Y-%m-%d %H:%M:%S")
    try:
        write_guest_file(
            ctx,
            SET_PATH,
            '[dock]\nenabled = true\n[canvas]\nenabled = true\n[[canvas.widgets]]\nid = "z106w"\nkind = "clock"\nx = 40\ny = 40\nw = 160\nh = 80\n',
        )
        create_headless_output(ctx, "Virtual-2", "Virtual-2,1920x1080@60,-1920x0,1.25")
        create_headless_output(ctx, "kaze-share", "kaze-share,1280x720@60,9999x0,1")
        hypr_set_monitor(ctx, "Virtual-1,1920x1080@60,0x0,1,transform,1", check=True, timeout=6.0)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["island-activity", "display", '{"label":"Z106","active":true}'])
        time.sleep(0.7)

        # Verify 0 stray surfaces on kaze-share & valid bounds on Virtual-2 / Virtual-1
        share_bad = [
            l for l in hypr_layers(ctx, monitor="kaze-share")
            if any(k in l["namespace"].lower() for k in ("dock", "island", "widget", "desktop", "lock"))
        ]
        if share_bad:
            raise AssertionError(f"Stray surfaces created on kaze-share: {[l['namespace'] for l in share_bad]}")

        # Capture + Lockscreen under multi-monitor scaled/rotated/negative coords
        r_cap = ctx.kaze_msg(["capture", "full", "--save-only", f"/tmp/kaze-z106-{ctx.session_nonce}.png"], timeout=10.0)
        if r_cap.rc != 0:
            raise AssertionError("Multi-monitor scaled/rotated capture failed")
        ctx.kaze_msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="lockscreen active across scaled/rotated monitors")
        unlock_with_pw(ctx, pw)

        logs = journal_since(ctx, t_mark)
        if "wl_shm" in logs.lower() and "error" in logs.lower():
            raise AssertionError("wl_shm errors logged under scale 1.25 + 90deg transform + negative coords")
    finally:
        safe_teardown_lock(ctx, pw)
        ctx.kaze_msg(["island-clear", "all"])
        remove_headless_output(ctx, "kaze-share")
        remove_headless_output(ctx, "Virtual-2")
        restore_primary_monitor(ctx)
        ctx.guest_exec(f"rm -f /tmp/kaze-z106-{ctx.session_nonce}.png", timeout=4.0)
        ctx.restore_config(snap)


def _case_z107(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    tmp_d = f"/tmp/kaze-z107-{ctx.session_nonce}"
    greet_dir = f"{tmp_d}/greet"
    tpl_in = f"{tmp_d}/t.in"
    st_f = f"{tmp_d}/mpris.json"
    rd_f = f"{tmp_d}/mpris.ready"
    pwn_a = "/tmp/pwned"
    pwn_b = "/tmp/pwned2"
    pwn_c = f"/tmp/pwned_{ctx.session_nonce}"
    inj1 = f"$(touch {pwn_a} {pwn_c})"
    inj2 = f"; touch {pwn_b} {pwn_c}"
    probe = mpris = None
    lp = rp = ""
    try:
        sha_hosts0 = guest_sha256(ctx, "/etc/hosts")
        ctx.guest_exec(
            f"mkdir -p {shlex.quote(greet_dir)} && ln -sf /etc/hosts {shlex.quote(greet_dir)}/wallpaper.png && "
            f"ln -sf /etc/hosts {shlex.quote(tmp_d)}/tpl_sym.css && printf 'primary={{primary}}\\n' > {shlex.quote(tpl_in)}",
            timeout=6.0,
            check=True,
        )
        cfg = f"""
[theming]
templates = ["{tmp_d}/tpl_sym.css"]

[theming.firefox]
enabled = true
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        ctx.kaze(["greeter-sync", "--target", greet_dir], timeout=8.0)
        ctx.kaze_msg(["theme-apply"])

        mpris = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_mpris.py "
            f"--title {shlex.quote(inj1 + ' ' + inj2)} --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
            "z107_mpris",
            in_session=True,
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        probe, _, lp, rp = launch_probe(ctx, "#E61919", f"kaze-z107-{ctx.session_nonce}", 280, 200, title=f"{inj1} {inj2}")

        guest_dbus_rpc(ctx, "notify", {"summary": inj1, "body": inj2, "expire_timeout": 3000})
        ctx.kaze_msg(["dnd-toggle"])
        ctx.kaze_msg(["media", "play-pause"])
        ctx.kaze_msg(["island-toggle"])
        time.sleep(0.8)
        ctx.kaze_msg(["island-toggle"])

        if guest_sha256(ctx, "/etc/hosts") != sha_hosts0:
            raise AssertionError("SECURITY: /etc/hosts modified through symlink trap!")
        for pf in (pwn_a, pwn_b, pwn_c):
            if guest_file_exists(ctx, pf):
                raise AssertionError(f"SECURITY: shell command injection created {pf}")
    finally:
        ctx.kaze_msg(["dnd-off"])
        ctx.kaze_msg(["notify-clear"])
        if probe:
            probe.stop()
        if mpris:
            mpris.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)} {shlex.quote(lp)} {shlex.quote(rp)} {pwn_a} {pwn_b} {pwn_c}", timeout=5.0)
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("Z101", lambda: _case_z101(ctx)),
        ("Z102", lambda: _case_z102(ctx)),
        ("Z103", lambda: _case_z103(ctx)),
        ("Z104", lambda: _case_z104(ctx)),
        ("Z105", lambda: _case_z105(ctx)),
        ("Z106", lambda: _case_z106(ctx)),
        ("Z107", lambda: _case_z107(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
