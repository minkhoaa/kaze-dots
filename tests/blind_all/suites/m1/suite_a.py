"""Suite A — Daemon, Binary, IPC & Theme (A01..A07)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    ensure_daemon,
    guest_file_exists,
    hypr_activeworkspace,
    hypr_dispatch,
    inspect_json,
    require_cli_contract,
    stop_daemon_service,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "A"
GROUP = "m1"
CASE_IDS = [f"A{i:02d}" for i in range(1, 8)]


def _case_a01(ctx: SuiteContext) -> None:
    which_res = ctx.in_session("command -v kaze-shell", timeout=5.0)
    if which_res.rc != 0 or not which_res.stdout.strip():
        raise AssertionError("kaze-shell binary not found in session PATH")
    bin_path = which_res.stdout.strip().splitlines()[0]

    audit = ctx.proc.binary_audit(bin_path)
    if not audit.get("passed"):
        raise AssertionError(f"binary_audit failed: {'; '.join(audit.get('issues', []))}")

    require_cli_contract(ctx, ["daemon", "msg", "config", "plugin", "dmenu", "inspect"], key="help")
    require_cli_contract(ctx, ["ping", "layout-set", "dnd-on", "cc-open", "reload"], key="help")
    require_cli_contract(ctx, ["validate", "--strict", "--json"], key="config_help", subcmd=["config", "--help"])
    require_cli_contract(ctx, ["list", "install", "enable", "disable", "reload", "remove"], key="plugin_help", subcmd=["plugin", "--help"])

    msg_help = ctx.cli_snapshot.get("msg_help") or {}
    if msg_help and msg_help.get("rc", 0) != 0:
        raise AssertionError(f"Contract Violation: `kaze-shell msg --help` failed rc={msg_help.get('rc')}")
    if not msg_help:
        r = ctx.kaze(["msg", "--help"], timeout=5.0)
        if r.rc != 0:
            raise AssertionError(f"Contract Violation: `kaze-shell msg --help` failed rc={r.rc}")

    info = inspect_json(ctx)
    if not isinstance(info, dict) or not info:
        raise AssertionError("`kaze-shell inspect` returned empty or non-object JSON")


def _case_a02(ctx: SuiteContext) -> None:
    pid1 = ensure_daemon(ctx)
    sock_info_res = ctx.in_session(
        'python3 -c "import os, stat, json; '
        'p=os.path.join(os.environ[\'XDG_RUNTIME_DIR\'], \'kaze\', \'shell.sock\'); '
        'st=os.stat(p); '
        'print(json.dumps({\'sock\': stat.S_ISSOCK(st.st_mode), \'mode\': oct(stat.S_IMODE(st.st_mode)), \'uid\': st.st_uid, \'euid\': os.geteuid()}))"',
        timeout=5.0,
    )
    if sock_info_res.rc != 0:
        raise AssertionError(f"shell.sock stat failed: {sock_info_res.stderr.strip()}")
    sinfo = json.loads(sock_info_res.stdout)
    if not sinfo["sock"]:
        raise AssertionError("shell.sock is not a UNIX socket")
    if sinfo["mode"] != "0o600":
        raise AssertionError(f"shell.sock mode expected 0o600, got {sinfo['mode']}")
    if sinfo["uid"] != sinfo["euid"]:
        raise AssertionError("shell.sock owner UID mismatch")

    dup = ctx.in_session("timeout 5 kaze-shell daemon", timeout=8.0)
    if dup.rc == 0:
        raise AssertionError("Duplicate `kaze-shell daemon` unexpectedly exited 0")
    if dup.rc == 124:
        raise AssertionError("Duplicate `kaze-shell daemon` hung instead of rejecting cleanly")
    if ctx.proc.kaze_pid() != pid1:
        raise AssertionError("Original daemon PID changed after duplicate start attempt")
    if ctx.kaze_msg(["ping"]).rc != 0:
        raise AssertionError("Original daemon stopped answering ping after duplicate start")


def _case_a03(ctx: SuiteContext) -> None:
    try:
        stop_daemon_service(ctx)
        d1 = ctx.start_guest_bg("kaze-shell daemon", "a03_d1", in_session=True)
        pid1 = wait_until(
            lambda: ctx.proc.kaze_pid() if ctx.kaze_msg(["ping"], timeout=2.0).rc == 0 else None,
            timeout=6.0,
            desc="A03 initial daemon ping",
        )
        if pid1 != d1.pid:
            # Shell wrapper may spawn/exec; verify reported PID is a live kaze-shell process
            comm = ctx.guest_exec(f"ps -p {pid1} -o comm=", timeout=3.0).stdout.strip()
            if comm != "kaze-shell":
                raise AssertionError(f"Expected live kaze-shell comm for pid={pid1}, got {comm!r}")
        ctx.in_session(f"kill -9 {pid1}", timeout=5.0, check=True)
        wait_until(
            lambda: ctx.guest_exec(f"kill -0 {pid1} 2>/dev/null", timeout=3.0).rc != 0,
            timeout=4.0,
            desc="SIGKILL daemon exit",
        )
        stale = ctx.in_session('test -S "$XDG_RUNTIME_DIR/kaze/shell.sock"', timeout=4.0)
        if stale.rc != 0:
            raise AssertionError("Expected stale shell.sock to remain after SIGKILL before restart")

        ctx.start_guest_bg("kaze-shell daemon", "a03_d2", in_session=True)
        pid2 = wait_until(
            lambda: ctx.proc.kaze_pid() if ctx.kaze_msg(["ping"], timeout=2.0).rc == 0 else None,
            timeout=6.0,
            desc="restarted daemon after stale shell.sock",
        )
        if pid2 == pid1:
            raise AssertionError("Restarted daemon has identical PID")
        mode = ctx.in_session('stat -c %a "$XDG_RUNTIME_DIR/kaze/shell.sock"', timeout=4.0).stdout.strip()
        if mode != "600":
            raise AssertionError(f"Recovered shell.sock mode expected 600, got {mode}")
    finally:
        stop_daemon_service(ctx)
        ensure_daemon(ctx)


def _case_a04(ctx: SuiteContext) -> None:
    pid1 = ensure_daemon(ctx)
    m0 = ctx.proc.proc_metrics(pid1)

    fuzz_py = """
import json, os, socket, struct, subprocess, threading, time
sock_path = os.path.join(os.environ["XDG_RUNTIME_DIR"], "kaze", "shell.sock")
errors = []

def attack(i: int) -> None:
    mode = i % 6
    try:
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        s.settimeout(2.0)
        s.connect(sock_path)
        if mode == 0:
            pass  # immediate EOF
        elif mode == 1:
            s.sendall(b"\\n")
        elif mode == 2:
            s.sendall(b"\\xff\\xfe\\xfd\\x80\\x81\\n")
        elif mode == 3:
            s.sendall(b"A" * (1024 * 1024))
            time.sleep(0.05)
        elif mode == 4:
            # Force RST / SIGPIPE on server reply write
            s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            s.sendall(b"ping\\n")
        else:
            s.sendall(b"__invalid_fuzz_cmd_999 arg\\n")
        s.close()
    except Exception as exc:
        errors.append(f"{i}:{exc}")

threads = [threading.Thread(target=attack, args=(i,)) for i in range(20)]
for t in threads:
    t.start()
for t in threads:
    t.join(timeout=5.0)

t0 = time.monotonic()
r = subprocess.run(["kaze-shell", "msg", "ping"], capture_output=True, text=True, timeout=5.0)
lat_ms = (time.monotonic() - t0) * 1000.0
print(json.dumps({"rc": r.returncode, "lat_ms": round(lat_ms, 2), "client_errors": len(errors)}))
"""
    res = ctx.in_session(f"python3 -c {shlex.quote(fuzz_py)}", timeout=20.0)
    if res.rc != 0:
        raise AssertionError(f"IPC fuzz runner failed: {res.stderr.strip()}")
    out = json.loads(res.stdout)
    if out["rc"] != 0:
        raise AssertionError(f"Daemon failed ping after 20x concurrent fuzz: rc={out['rc']}")
    if out["lat_ms"] >= 100.0:
        raise AssertionError(f"Post-fuzz ping too slow: {out['lat_ms']}ms >= 100ms")

    pid2 = ctx.proc.kaze_pid()
    m1 = ctx.proc.proc_metrics(pid2)
    if pid2 != pid1 or m1["start_time"] != m0["start_time"]:
        raise AssertionError("Daemon crashed/restarted during 20x IPC fuzz")


def _hyprctl_retry(ctx: SuiteContext, cmd: str, timeout: float = 8.0, attempts: int = 4) -> None:
    last = None
    for idx in range(attempts):
        last = ctx.in_session(cmd, timeout=timeout)
        if last.rc == 0:
            return
        if idx + 1 < attempts:
            time.sleep(0.25)
    assert last is not None
    raise RuntimeError(f"hyprctl failed (rc={last.rc}) for `{cmd}`: {last.stderr.strip() or last.stdout.strip()}")


def _hyprctl_retry_dispatch(ctx: SuiteContext, name: str, *args: str, timeout: float = 5.0, attempts: int = 4) -> None:
    last_exc: Exception | None = None
    for idx in range(attempts):
        try:
            hypr_dispatch(ctx, name, *args, check=True, timeout=timeout)
            return
        except RuntimeError as exc:
            last_exc = exc
            if idx + 1 < attempts:
                time.sleep(0.25)
    assert last_exc is not None
    raise last_exc


def _case_a05(ctx: SuiteContext) -> None:
    pid1 = ensure_daemon(ctx)
    orig_ws = int(hypr_activeworkspace(ctx).get("id", 1))
    try:
        for _ in range(10):
            _hyprctl_retry(ctx, "hyprctl reload", timeout=8.0)
            time.sleep(0.25)
        time.sleep(0.5)
        if ctx.proc.kaze_pid() != pid1:
            raise AssertionError("Daemon PID changed during 10x hyprctl reload")

        _hyprctl_retry_dispatch(ctx, "workspace", "2", timeout=5.0)
        wait_until(lambda: hypr_activeworkspace(ctx).get("id") == 2, timeout=3.0, desc="hyprctl workspace 2")
        wait_until(
            lambda: "2" in json.dumps(inspect_json(ctx)),
            timeout=3.0,
            desc="inspect reflects workspace 2 after hyprctl reloads",
        )

        if ctx.kaze_msg(["workspace-switch", "1"]).rc != 0:
            raise AssertionError("workspace-switch 1 failed after hyprctl reloads")
        wait_until(lambda: hypr_activeworkspace(ctx).get("id") == 1, timeout=3.0, desc="workspace-switch to 1")
    finally:
        hypr_dispatch(ctx, "workspace", str(orig_ws), check=False, timeout=5.0)


def _case_a06(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    btop_state = f"/tmp/kaze-blind-btop-{ctx.session_nonce}.json"
    fake_state = f"/tmp/kaze-blind-btopfake-{ctx.session_nonce}.json"
    btop_ready = f"/tmp/kaze-blind-btop-{ctx.session_nonce}.ready"
    fake_ready = f"/tmp/kaze-blind-btopfake-{ctx.session_nonce}.ready"

    p_btop = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/suites/_common.py dummy-comm "
        f"--comm btop --state-file {shlex.quote(btop_state)} --ready-file {shlex.quote(btop_ready)} --duration 25",
        "a06_btop",
        in_session=True,
    )
    p_fake = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/suites/_common.py dummy-comm "
        f"--comm btop-fake --state-file {shlex.quote(fake_state)} --ready-file {shlex.quote(fake_ready)} --duration 25",
        "a06_btopfake",
        in_session=True,
    )
    try:
        wait_for_guest_json(ctx, btop_ready, timeout=5.0)
        wait_for_guest_json(ctx, fake_ready, timeout=5.0)

        # Verify /proc/<pid>/comm values before triggering theme change
        c_btop = ctx.guest_exec(f"cat /proc/{p_btop.pid}/comm", timeout=3.0).stdout.strip()
        c_fake = ctx.guest_exec(f"cat /proc/{p_fake.pid}/comm", timeout=3.0).stdout.strip()
        if c_btop != "btop" or c_fake != "btop-fake":
            raise AssertionError(f"Dummy proc comm mismatch: {c_btop!r}, {c_fake!r}")

        t_mark = time.time() - 0.1
        r = ctx.kaze_msg(["theme-mode-toggle"], timeout=10.0)
        if r.rc != 0:
            raise AssertionError(f"theme-mode-toggle failed rc={r.rc}: {r.stderr.strip()}")

        wait_until(
            lambda: wait_for_guest_json(ctx, btop_state, timeout=1.0).get("sigusr2", 0) >= 1,
            timeout=5.0,
            desc="SIGUSR2 delivered to comm==btop",
        )
        time.sleep(0.3)
        st_fake = wait_for_guest_json(ctx, fake_state, timeout=2.0)
        if st_fake.get("sigusr2", 0) != 0:
            raise AssertionError(f"btop-fake unexpectedly received SIGUSR2 count={st_fake.get('sigusr2')}")

        # Check atomic theme writes: >= 4 target files updated, 0 leftover .tmp files
        chk = ctx.in_session(
            "python3 -c \"import json, os, pathlib; "
            "roots=[pathlib.Path.home()/'.config', pathlib.Path.home()/'.cache', pathlib.Path.home()/'.local/state']; "
            "tmps=[]; recent=[]; "
            "[tmps.append(str(p)) for r in roots if r.exists() for p in r.rglob('*') if p.is_file() and '.tmp' in p.name]; "
            "theme_dirs=[pathlib.Path.home()/'.config/btop/themes', pathlib.Path.home()/'.config/foot', pathlib.Path.home()/'.config/hypr', pathlib.Path.home()/'.config/gtk-3.0', pathlib.Path.home()/'.config/gtk-4.0', pathlib.Path.home()/'.config/kitty', pathlib.Path.home()/'.config/alacritty', pathlib.Path.home()/'.config/kaze-shell', pathlib.Path.home()/'.cache/kaze', pathlib.Path.home()/'.local/state/kaze']; "
            "[recent.append(str(p)) for d in theme_dirs if d.exists() for p in d.rglob('*') if p.is_file() and p.stat().st_mtime >= " + repr(t_mark) + " and p.stat().st_size > 0]; "
            "print(json.dumps({'tmp_count': len(tmps), 'updated_count': len(recent)}))\"",
            timeout=10.0,
        )
        info = json.loads(chk.stdout)
        if info["tmp_count"] != 0:
            raise AssertionError(f"Atomic write left {info['tmp_count']} .tmp files behind")
        if info["updated_count"] < 4:
            raise AssertionError(f"Expected >= 4 atomic theme target files written, observed {info['updated_count']}")
    finally:
        p_btop.stop()
        p_fake.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(btop_state)} {shlex.quote(fake_state)} {shlex.quote(btop_ready)} {shlex.quote(fake_ready)}", timeout=5.0)
        ctx.kaze_msg(["theme-mode-toggle"], timeout=10.0)
        ctx.restore_config(snap)


def _case_a07(ctx: SuiteContext) -> None:
    try:
        stop_daemon_service(ctx)
        for sig_name in ("SIGTERM", "SIGINT"):
            py = f"""
import json, os, signal, subprocess, time
from pathlib import Path
sock = Path(os.environ["XDG_RUNTIME_DIR"]) / "kaze" / "shell.sock"
proc = subprocess.Popen(["kaze-shell", "daemon"], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
try:
    deadline = time.monotonic() + 6.0
    ready = False
    while time.monotonic() < deadline:
        if sock.exists() and subprocess.run(["kaze-shell", "msg", "ping"], capture_output=True).returncode == 0:
            ready = True
            break
        time.sleep(0.05)
    assert ready, "Daemon failed to become ready"
    t0 = time.monotonic()
    os.kill(proc.pid, signal.{sig_name})
    rc = proc.wait(timeout=2.0)
    dt = time.monotonic() - t0
    zombies = 0
    for ent in Path("/proc").iterdir():
        if ent.name.isdigit():
            try:
                st = (ent / "stat").read_text(errors="replace").rsplit(")", 1)[1].split()
                if st[0] == "Z" and int(ent.stat().st_uid) == os.getuid():
                    zombies += 1
            except OSError:
                pass
    print(json.dumps({{"rc": rc, "elapsed_s": round(dt, 4), "sock_exists": sock.exists(), "zombies": zombies}}))
finally:
    if proc.poll() is None:
        proc.kill()
        proc.wait()
"""
            res = ctx.in_session(f"python3 -c {shlex.quote(py)}", timeout=15.0)
            if res.rc != 0:
                raise AssertionError(f"{sig_name} shutdown check failed: {res.stderr.strip()}")
            out = json.loads(res.stdout)
            if out["rc"] != 0:
                raise AssertionError(f"Daemon {sig_name} exit code expected 0, got {out['rc']}")
            if out["elapsed_s"] >= 1.0:
                raise AssertionError(f"Daemon {sig_name} shutdown took {out['elapsed_s']}s >= 1.0s")
            if out["sock_exists"]:
                raise AssertionError(f"Daemon {sig_name} left shell.sock behind")
            if out["zombies"] != 0:
                raise AssertionError(f"Daemon {sig_name} left {out['zombies']} zombie processes")
    finally:
        ensure_daemon(ctx)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("A01", lambda: _case_a01(ctx)),
        ("A02", lambda: _case_a02(ctx)),
        ("A03", lambda: _case_a03(ctx)),
        ("A04", lambda: _case_a04(ctx)),
        ("A05", lambda: _case_a05(ctx)),
        ("A06", lambda: _case_a06(ctx)),
        ("A07", lambda: _case_a07(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
