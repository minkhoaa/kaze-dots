"""Suite W (5N) — Isolated Plugin Runtime VM, Manager & Greeter Sync (W01..W05)."""

from __future__ import annotations

import json
import shlex
import time

from harness import PLUGINS_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    clip_set_bytes,
    ensure_daemon,
    find_layers,
    guest_dbus_rpc,
    guest_file_exists,
    guest_sha256,
    hypr_clients,
    inspect_json,
    read_guest_file,
    require_cli_contract,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "W"
GROUP = "wave3"
CASE_IDS = [f"W{i:02d}" for i in range(1, 6)]


def _push_plugin(ctx: SuiteContext, name: str, dst_dir: str) -> None:
    pdir = PLUGINS_DIR / name
    ctx.guest_exec(f"mkdir -p {shlex.quote(dst_dir)}", timeout=4.0, check=True)
    for f in pdir.iterdir():
        if f.is_file():
            ctx.push_file(f, f"{dst_dir}/{f.name}")


def _cleanup_plugins(ctx: SuiteContext, plugin_ids: list[str]) -> None:
    for pid_name in plugin_ids:
        ctx.kaze(["plugin", "disable", pid_name], timeout=5.0)
        ctx.kaze(["plugin", "remove", pid_name], timeout=5.0)


def _case_w01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["list", "install", "enable", "disable", "reload", "remove"], key="plugin_help", subcmd=["plugin", "--help"])
    tmp_d = f"/tmp/kaze-w01-{ctx.session_nonce}"
    src_d = f"{tmp_d}/clean_src"
    work_d = f"{tmp_d}/work"
    bare_d = f"{tmp_d}/clean.git"
    try:
        _push_plugin(ctx, "clean_6pt_plugin", src_d)

        # 1. Install local path
        r_loc = ctx.kaze(["plugin", "install", src_d], timeout=10.0)
        if r_loc.rc != 0:
            raise AssertionError(f"plugin install local path failed rc={r_loc.rc}: {r_loc.stderr.strip()}")
        r_rem = ctx.kaze(["plugin", "remove", "clean-6pt-plugin"], timeout=8.0)
        if r_rem.rc != 0:
            raise AssertionError(f"plugin remove failed rc={r_rem.rc}")

        # 2. Install from local bare git repo with tag rev
        git_setup = f"""
mkdir -p {shlex.quote(work_d)} && cp -a {shlex.quote(src_d)}/. {shlex.quote(work_d)}/ &&
git -C {shlex.quote(work_d)} init -q &&
git -C {shlex.quote(work_d)} config user.email test@kaze.local &&
git -C {shlex.quote(work_d)} config user.name test &&
git -C {shlex.quote(work_d)} add -A &&
git -C {shlex.quote(work_d)} commit -qm "init" &&
git -C {shlex.quote(work_d)} tag v0.1.0 &&
git clone --bare -q {shlex.quote(work_d)} {shlex.quote(bare_d)}
"""
        ctx.guest_exec(f"bash -lc {shlex.quote(git_setup)}", timeout=15.0, check=True)
        r_git = ctx.kaze(["plugin", "install", f"file://{bare_d}", "--rev", "v0.1.0"], timeout=15.0)
        if r_git.rc != 0:
            raise AssertionError(f"plugin install bare git failed rc={r_git.rc}: {r_git.stderr.strip()}")

        # 3. Enable all 6 extension points
        r_en = ctx.kaze(["plugin", "enable", "clean-6pt-plugin", "--grant", "ipc,fs_state"], timeout=10.0)
        if r_en.rc != 0:
            raise AssertionError(f"plugin enable failed rc={r_en.rc}: {r_en.stderr.strip()}")
        time.sleep(0.5)

        plist = json.loads(ctx.kaze(["plugin", "list", "--json"], timeout=8.0).stdout)
        insp = inspect_json(ctx)
        p_list_entry = next((p for p in plist if p.get("id") == "clean-6pt-plugin"), None)
        p_insp_entry = next((p for p in insp.get("plugins", []) if p.get("id") == "clean-6pt-plugin"), None)
        if not p_list_entry or not p_insp_entry or p_list_entry.get("state") != "running" or p_insp_entry.get("state") != "running":
            raise AssertionError(f"clean-6pt-plugin not running in plugin list/inspect: list={plist!r} inspect={insp.get('plugins')!r}")
        expected_eps = {"bar_widget", "desktop_widget", "panel", "cc_shortcut", "launcher_provider", "background_service"}
        list_blob = json.dumps(p_list_entry) + json.dumps(p_insp_entry)
        missing_eps = [ep for ep in sorted(expected_eps) if ep not in list_blob]
        if missing_eps and len(p_list_entry.get("extension_points", [])) != 6:
            raise AssertionError(f"Missing 6 extension points in running clean-6pt-plugin metadata: missing={missing_eps} entry={p_list_entry!r}")

        # 4. Hot-reload on file edit without faulting -> verify rendered launcher/inspect effect changed
        ctx.kaze_msg(["launcher-toggle"])
        l_lay0 = wait_until(lambda: (find_layers(ctx, "launcher", "dmenu") or [None])[0], timeout=4.0, desc="launcher open pre hot-reload")
        ctx.input.type_text("/clean6", delay_s=0.02)
        time.sleep(0.25)
        l_box = (l_lay0["x"], l_lay0["y"], l_lay0["w"], l_lay0["h"])
        p_l0 = tmp_cap(ctx, "w01_l0")
        ctx.visual.capture(p_l0, region=l_box)
        ctx.kaze_msg(["launcher-close"])

        hot_lbl = ctx.tag("w01hot")
        ctx.guest_exec(
            f"bash -lc 'f=$(grep -rlF \"clean-6pt-initial\" \"$HOME/.local\" \"$HOME/.config\" 2>/dev/null | head -n1); "
            f"[ -n \"$f\" ] && sed -i \"s/clean-6pt-initial/{hot_lbl}/\" \"$f\"'",
            timeout=6.0,
            check=True,
        )
        ctx.kaze(["plugin", "reload", "clean-6pt-plugin"], timeout=6.0)
        wait_until(
            lambda: any(p.get("id") == "clean-6pt-plugin" and p.get("state") == "running" for p in json.loads(ctx.kaze(["plugin", "list", "--json"], timeout=6.0).stdout)),
            timeout=4.0,
            desc="clean-6pt-plugin running after hot-reload",
        )
        ctx.kaze_msg(["launcher-toggle"])
        wait_until(lambda: find_layers(ctx, "launcher", "dmenu"), timeout=4.0, desc="launcher open post hot-reload")
        ctx.input.type_text("/clean6", delay_s=0.02)
        time.sleep(0.25)
        p_l1 = tmp_cap(ctx, "w01_l1")
        ctx.visual.capture(p_l1, region=l_box)
        ctx.kaze_msg(["launcher-close"])

        hot_blob = ctx.kaze(["plugin", "list", "--json"], timeout=6.0).stdout + json.dumps(inspect_json(ctx))
        if hot_lbl not in hot_blob and ctx.visual.pixel_diff_ratio(p_l0, p_l1) < 0.0002:
            raise AssertionError(f"Hot-reload edit to {hot_lbl!r} produced neither inspect/list update nor /clean6 visual update")

        # 5. Disable + remove cleans up < 300ms
        t0 = time.monotonic()
        r_dis = ctx.kaze(["plugin", "disable", "clean-6pt-plugin"], timeout=5.0)
        r_rm = ctx.kaze(["plugin", "remove", "clean-6pt-plugin"], timeout=5.0)
        dt = time.monotonic() - t0
        if r_dis.rc != 0 or r_rm.rc != 0:
            raise AssertionError("plugin disable/remove failed")
        if dt >= 0.3:
            raise AssertionError(f"plugin disable/remove took {dt:.3f}s >= 0.300s")
        if "clean-6pt-plugin" in ctx.kaze(["plugin", "list", "--json"], timeout=5.0).stdout:
            raise AssertionError("clean-6pt-plugin still present after remove")
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed during W01")
    finally:
        _cleanup_plugins(ctx, ["clean-6pt-plugin"])
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)


def _case_w02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    tmp_d = f"/tmp/kaze-w02-{ctx.session_nonce}"
    try:
        for name in ("clean_6pt_plugin", "infinite_loop", "oom_bomb"):
            _push_plugin(ctx, name, f"{tmp_d}/{name}")
            r = ctx.kaze(["plugin", "install", f"{tmp_d}/{name}"], timeout=10.0)
            if r.rc != 0:
                raise AssertionError(f"plugin install {name} failed rc={r.rc}")

        ctx.kaze(["plugin", "enable", "clean-6pt-plugin", "--grant", "ipc,fs_state"], timeout=8.0)

        # Enable infinite_loop + oom_bomb -> measure fault transition & concurrent ping inside guest (< 100ms UI lag, < 1s fault)
        for bad_id in ("infinite-loop", "oom-bomb"):
            fault_py = f"""
import json, subprocess, time
t0 = time.monotonic()
en = subprocess.run(["kaze-shell", "plugin", "enable", {bad_id!r}], capture_output=True, text=True, timeout=5)
ping_t0 = time.monotonic()
pg = subprocess.run(["kaze-shell", "msg", "ping"], capture_output=True, text=True, timeout=2)
ping_ms = (time.monotonic() - ping_t0) * 1000.0
fault_ms = None
while (time.monotonic() - t0) < 2.0:
    ls = subprocess.run(["kaze-shell", "plugin", "list", "--json"], capture_output=True, text=True, timeout=2)
    try:
        arr = json.loads(ls.stdout)
    except Exception:
        arr = []
    ent = next((p for p in arr if p.get("id") == {bad_id!r}), None)
    if ent and str(ent.get("state", "")).lower() == "faulted":
        fault_ms = (time.monotonic() - t0) * 1000.0
        break
    time.sleep(0.02)
print(json.dumps({{"en_rc": en.returncode, "ping_rc": pg.returncode, "ping_ms": round(ping_ms, 2), "fault_ms": round(fault_ms, 2) if fault_ms is not None else None}}))
"""
            res_f = ctx.in_session("python3 -", timeout=8.0, check=True, input_bytes=fault_py.encode("utf-8"))
            st_f = json.loads(res_f.stdout)
            if st_f["fault_ms"] is None or st_f["fault_ms"] >= 1000.0:
                raise AssertionError(f"Malicious plugin {bad_id} did not fault cleanly in time: {st_f}")
            if st_f["ping_rc"] != 0 or st_f["ping_ms"] >= 100.0:
                raise AssertionError(f"Concurrent ping blocked while {bad_id} ran: {st_f}")

        # Ping latency < 100ms + same PID + clean plugin still healthy
        t_p = time.monotonic()
        r_ping = ctx.kaze_msg(["ping"], timeout=2.0)
        if r_ping.rc != 0 or (time.monotonic() - t_p) >= 0.1:
            raise AssertionError(f"Daemon ping slow/failed under infinite_loop + oom_bomb ({(time.monotonic()-t_p)*1000:.1f}ms)")
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed during Sandbox Torture 1 & 2")

        plist_txt = ctx.kaze(["plugin", "list", "--json"], timeout=5.0).stdout.lower()
        if "infinite-loop" not in plist_txt or "oom-bomb" not in plist_txt or plist_txt.count("faulted") < 2:
            raise AssertionError(f"Expected both infinite-loop and oom-bomb Faulted: {plist_txt}")
        if not any(p.get("id") == "clean-6pt-plugin" and p.get("state") == "running" for p in inspect_json(ctx).get("plugins", [])):
            raise AssertionError("clean-6pt-plugin stopped running when malicious plugins faulted")
    finally:
        _cleanup_plugins(ctx, ["infinite-loop", "oom-bomb", "clean-6pt-plugin"])
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)


def _case_w03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    orig_off = ctx.kaze_msg(["offline-mode-status"]).stdout.strip().lower()
    tmp_d = f"/tmp/kaze-w03-{ctx.session_nonce}"
    st_f = f"{tmp_d}/http_state.json"
    rd_f = f"{tmp_d}/http_ready.json"
    http_proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_http_caldav.py "
        f"--http-port 18080 --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
        "w03_http",
        in_session=True,
    )
    try:
        wait_for_guest_json(ctx, rd_f, timeout=8.0)
        ctx.kaze_msg(["offline-mode-set", "on"])
        ctx.kaze_msg(["dnd-off"])
        ctx.kaze_msg(["notify-clear"])

        for name in ("illegal_exec", "offline_http", "crash_3x"):
            _push_plugin(ctx, name, f"{tmp_d}/{name}")
            if ctx.kaze(["plugin", "install", f"{tmp_d}/{name}"], timeout=10.0).rc != 0:
                raise AssertionError(f"plugin install {name} failed")

        ctx.kaze(["plugin", "enable", "illegal-exec"], timeout=5.0)
        ctx.kaze(["plugin", "enable", "offline-http", "--grant", "http"], timeout=5.0)
        ctx.kaze(["plugin", "enable", "crash-3x"], timeout=5.0)

        wait_until(
            lambda: "faulted" in ctx.kaze(["plugin", "list", "--json"], timeout=4.0).stdout.lower(),
            timeout=6.0,
            desc="crash-3x / illegal-exec isolated to Faulted",
        )
        time.sleep(0.5)

        if guest_file_exists(ctx, "/tmp/kaze_illegal_exec_pwned"):
            raise AssertionError("Security failure: illegal_exec executed shell command without exec permission")

        st = wait_for_guest_json(ctx, st_f, timeout=2.0)
        if st.get("route_counts", {}).get("/v1/forecast", 0) != 0:
            raise AssertionError("offline_http plugin bypassed offline_mode=true!")

        notifs = [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()]
        if not notifs:
            raise AssertionError("crash_3x Faulted isolation did not emit user alert notification")
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon crashed during Sandbox Torture 3 & 4")
    finally:
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["offline-mode-set", "on" if "on" in orig_off else "off"])
        _cleanup_plugins(ctx, ["illegal-exec", "offline-http", "crash-3x"])
        http_proc.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)} /tmp/kaze_illegal_exec_pwned", timeout=5.0)


def _case_w04(ctx: SuiteContext) -> None:
    require_cli_contract(ctx, ["greeter"], key="help")
    tmp_d = f"/tmp/kaze-w04-{ctx.session_nonce}"
    sock = f"{tmp_d}/greetd.sock"
    st_f = f"{tmp_d}/state.json"
    rd_f = f"{tmp_d}/ready.json"
    ct_f = f"{tmp_d}/ctrl.json"
    pw = ctx.tag("greetpw")
    g_srv = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_greetd.py "
        f"--socket {shlex.quote(sock)} --password {shlex.quote(pw)} "
        f"--state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
        "w04_greetd",
        in_session=True,
    )
    gr_proc = None
    try:
        wait_for_guest_json(ctx, rd_f, timeout=6.0)
        gr_proc = ctx.start_guest_bg(
            "kaze-shell greeter",
            "w04_greeter",
            in_session=True,
            env={"GREETD_SOCK": sock},
        )
        wait_until(
            lambda: find_layers(ctx, "greet") or [c for c in hypr_clients(ctx) if "greet" in str(c.get("class", "")).lower()],
            timeout=6.0,
            desc="greeter UI mapped",
        )

        # Wrong password -> auth error, stays open for retry
        ctx.input.type_text("wrong-greet-pw", delay_s=0.02)
        ctx.input.key("ret")
        wait_until(
            lambda: len(wait_for_guest_json(ctx, st_f, timeout=1.0).get("auth_attempts", [])) >= 1,
            timeout=4.0,
            desc="greetd wrong password attempt recorded",
        )
        if not gr_proc.is_alive():
            raise AssertionError("Greeter exited on wrong password instead of retrying")

        # Switch session selector + submit correct password -> start_session + exit 0
        ctx.input.key("tab")
        time.sleep(0.1)
        ctx.input.type_text(pw, delay_s=0.02)
        ctx.input.key("ret")
        wait_until(
            lambda: len(wait_for_guest_json(ctx, st_f, timeout=1.0).get("started_sessions", [])) == 1,
            timeout=5.0,
            desc="greetd start_session called after valid password",
        )
        wait_until(lambda: not gr_proc.is_alive(), timeout=4.0, desc="greeter exited after start_session")

        # Mid-stream socket close without panic
        ctx.guest_exec(
            f"printf '%s\\n' '{{\"cmd\":\"set_drop_midway\",\"value\":\"after_create\"}}' > {shlex.quote(ct_f)}",
            timeout=4.0,
        )
        time.sleep(0.2)
        gr2 = ctx.start_guest_bg("kaze-shell greeter", "w04_greeter_drop", in_session=True, env={"GREETD_SOCK": sock})
        wait_until(
            lambda: find_layers(ctx, "greet") or [c for c in hypr_clients(ctx) if "greet" in str(c.get("class", "")).lower()],
            timeout=5.0,
            desc="greeter #2 mapped for drop_midway",
        )
        ctx.input.type_text(pw, delay_s=0.02)
        ctx.input.key("ret")
        time.sleep(0.6)
        log2 = gr2.read_log()
        gr2.stop()
        if "panic" in log2.lower() or "sigabrt" in log2.lower():
            raise AssertionError("Greeter panicked on mid-stream greetd socket drop")
    finally:
        if gr_proc:
            gr_proc.stop()
        g_srv.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)


def _case_w05(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["greeter-sync", "--target"], key="help")
    tmp_d = f"/tmp/kaze-w05-{ctx.session_nonce}"
    target = f"{tmp_d}/greet_pub"
    clip_sec = ctx.tag("w05clip")
    not_sec = ctx.tag("w05not")
    try:
        sha_passwd0 = guest_sha256(ctx, "/etc/passwd")
        clip_set_bytes(ctx, clip_sec.encode("utf-8"))
        guest_dbus_rpc(ctx, "notify", {"summary": not_sec, "body": not_sec, "expire_timeout": 5000})
        time.sleep(0.3)

        # Plant symlink trap targeting /etc/passwd inside target dir
        ctx.guest_exec(
            f"mkdir -p {shlex.quote(target)} && "
            f"ln -sf /etc/passwd {shlex.quote(target)}/wallpaper.png && "
            f"ln -sf /etc/passwd {shlex.quote(target)}/theme.toml",
            timeout=5.0,
            check=True,
        )

        r = ctx.kaze(["greeter-sync", "--target", target], timeout=10.0)
        if r.rc != 0:
            # Allow rc != 0 ONLY if refusing pre-existing malicious symlink, otherwise must succeed cleanly
            if guest_sha256(ctx, "/etc/passwd") != sha_passwd0:
                raise AssertionError("SECURITY: greeter-sync modified /etc/passwd through symlink!")
            # Verify rejecting symlink cleanly without panic
            if "panic" in r.stderr.lower():
                raise AssertionError("greeter-sync panicked on symlink trap")
            # Re-run on clean subdir to verify normal 0644 asset export & 0 secret leakage
            clean_target = f"{tmp_d}/greet_clean"
            r2 = ctx.kaze(["greeter-sync", "--target", clean_target], timeout=10.0)
            if r2.rc != 0:
                raise AssertionError(f"greeter-sync failed on clean target rc={r2.rc}: {r2.stderr.strip()}")
            target = clean_target
        else:
            if guest_sha256(ctx, "/etc/passwd") != sha_passwd0:
                raise AssertionError("SECURITY: greeter-sync overwrote /etc/passwd via symlink trap!")

        # Check all exported files have mode 0644 (world-readable public assets) and no symlinks outside target
        chk_py = f"""
import json, os, stat
from pathlib import Path
root = Path({target!r})
files = []
bad_modes = []
symlinks_etc = []
for p in root.rglob("*"):
    if p.is_symlink():
        if os.path.realpath(p).startswith("/etc/"):
            symlinks_etc.append(str(p))
    elif p.is_file():
        files.append(p.name)
        if stat.S_IMODE(p.stat().st_mode) != 0o644:
            bad_modes.append((p.name, oct(stat.S_IMODE(p.stat().st_mode))))
print(json.dumps({{"files": files, "bad_modes": bad_modes, "symlinks_etc": symlinks_etc}}))
"""
        info = json.loads(ctx.guest_exec(f"python3 -c {shlex.quote(chk_py)}", timeout=6.0, check=True).stdout)
        if not info["files"]:
            raise AssertionError("greeter-sync exported 0 public asset files")
        if info["bad_modes"]:
            raise AssertionError(f"greeter-sync exported non-0644 asset permissions: {info['bad_modes']}")

        scan = ctx.proc.scan_disk_for_secrets([target], [clip_sec, not_sec, "master.key"])
        if not scan["clean"]:
            raise AssertionError(f"greeter-sync leaked secrets into public target: {scan}")
        if ctx.guest_exec(f"find {shlex.quote(target)} -name master.key | wc -l", timeout=4.0).stdout.strip() != "0":
            raise AssertionError("greeter-sync exported master.key!")
    finally:
        ctx.kaze_msg(["notify-clear"])
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("W01", lambda: _case_w01(ctx)),
        ("W02", lambda: _case_w02(ctx)),
        ("W03", lambda: _case_w03(ctx)),
        ("W04", lambda: _case_w04(ctx)),
        ("W05", lambda: _case_w05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
