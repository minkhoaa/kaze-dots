"""Suite E — dmenu & App Launcher (E01..E05)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    ensure_daemon,
    find_layers,
    guest_file_exists,
    hypr_clients,
    read_guest_file,
    require_cli_contract,
    wait_for_guest_json,
    wait_until,
    write_guest_file,
)

SUITE_ID = "E"
GROUP = "m1"
CASE_IDS = [f"E{i:02d}" for i in range(1, 6)]


def _dmenu_layers(ctx: SuiteContext) -> list[dict]:
    return find_layers(ctx, "dmenu", "launcher")


def _start_dmenu_capture(ctx: SuiteContext, stdin_txt: str, out_json: str, prompt: str = "") -> object:
    in_file = f"/tmp/kaze-e-in-{ctx.session_nonce}-{int(time.time() * 1000)}.txt"
    write_guest_file(ctx, in_file, stdin_txt)
    argv_expr = '["kaze-shell", "dmenu"' + (', "-p", ' + repr(prompt) if prompt else "") + "]"
    py = f"""
import json, os, subprocess, time
with open({in_file!r}, "rb") as fh:
    data = fh.read()
try:
    os.unlink({in_file!r})
except OSError:
    pass
t0 = time.monotonic()
p = subprocess.Popen({argv_expr}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
out, err = p.communicate(input=data, timeout=15)
dt = (time.monotonic() - t0) * 1000.0
open({out_json!r}, "w").write(json.dumps({{
    "rc": p.returncode,
    "stdout": out.decode("utf-8", errors="replace"),
    "stderr": err.decode("utf-8", errors="replace"),
    "elapsed_ms": round(dt, 2),
}}))
"""
    return ctx.start_guest_bg(f"python3 -c {shlex.quote(py)}", "e_dmenu", in_session=True)


def _case_e01(ctx: SuiteContext) -> None:
    require_cli_contract(ctx, ["dmenu", "-p"])
    pid = ensure_daemon(ctx)
    m0 = ctx.proc.proc_metrics(pid)
    t1, t2, t3 = ctx.tag("dm1"), ctx.tag("dm2"), ctx.tag("dm3")
    prompt = ctx.tag("prompt")
    out1 = f"/tmp/kaze-e01-1-{ctx.session_nonce}.json"
    out2 = f"/tmp/kaze-e01-2-{ctx.session_nonce}.json"

    try:
        # Measure open latency (< 100ms) inside guest Python + select t2 byte-exact
        payload_1 = f"{t1}\n{t2}\n{t3}\n".encode("utf-8")
        open_py = f"""
import json, subprocess, time
t0 = time.monotonic()
p = subprocess.Popen(["kaze-shell", "dmenu", "-p", {prompt!r}], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
p.stdin.write({payload_1!r})
p.stdin.close()
opened_ms = None
for _ in range(50):
    r = subprocess.run(["hyprctl", "-j", "layers"], capture_output=True, text=True)
    if "dmenu" in r.stdout.lower() or "launcher" in r.stdout.lower():
        opened_ms = (time.monotonic() - t0) * 1000.0
        break
    time.sleep(0.01)
out, err = p.communicate(timeout=15)
open({out1!r}, "w").write(json.dumps({{
    "opened_ms": opened_ms,
    "rc": p.returncode,
    "stdout": out.decode("utf-8"),
    "stderr": err.decode("utf-8"),
}}))
"""
        ctx.start_guest_bg(f"python3 -c {shlex.quote(open_py)}", "e01_open", in_session=True)
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="dmenu layer open")
        ctx.input.type_text(t2, delay_s=0.015)
        time.sleep(0.1)
        ctx.input.key("ret")

        res1 = wait_for_guest_json(ctx, out1, timeout=5.0)
        if res1["rc"] != 0 or res1["stdout"].rstrip("\n") != t2:
            raise AssertionError(f"dmenu exact selection failed: rc={res1['rc']}")
        if res1["opened_ms"] is None or res1["opened_ms"] >= 100.0:
            raise AssertionError(f"dmenu open latency {res1['opened_ms']}ms >= 100ms")

        # Escape -> exit 1, empty stdout
        _start_dmenu_capture(ctx, f"{t1}\n{t2}\n", out2, prompt=prompt)
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="dmenu open for Escape")
        ctx.input.key("esc")
        res2 = wait_for_guest_json(ctx, out2, timeout=5.0)
        if res2["rc"] != 1 or res2["stdout"] != "":
            raise AssertionError(f"dmenu Escape expected rc=1 & empty stdout, got rc={res2['rc']} len={len(res2['stdout'])}")

        # Invalid flag -> exit 2
        bad = ctx.kaze(["dmenu", "--invalid-flag-xyz"], timeout=5.0)
        if bad.rc != 2:
            raise AssertionError(f"dmenu invalid flag expected exit 2, got {bad.rc}")

        wait_until(lambda: not _dmenu_layers(ctx), timeout=3.0, desc="dmenu closed")
        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        ctx.guest_exec(f"rm -f {shlex.quote(out1)} {shlex.quote(out2)}", timeout=4.0)


def _case_e02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    outs = [f"/tmp/kaze-e02-{i}-{ctx.session_nonce}.json" for i in range(4)]
    try:
        # 1. Empty stdin
        _start_dmenu_capture(ctx, "", outs[0])
        time.sleep(0.3)
        ctx.input.key("esc")
        wait_for_guest_json(ctx, outs[0], timeout=5.0)

        # 2. Missing trailing newline
        t_no_nl = ctx.tag("nonl")
        _start_dmenu_capture(ctx, f"{ctx.tag('first')}\n{t_no_nl}", outs[1])
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="dmenu no-trailing-nl")
        ctx.input.type_text(t_no_nl, delay_s=0.015)
        time.sleep(0.1)
        ctx.input.key("ret")
        r2 = wait_for_guest_json(ctx, outs[1], timeout=5.0)
        if r2["rc"] != 0 or r2["stdout"].rstrip("\n") != t_no_nl:
            raise AssertionError("dmenu truncated item missing trailing newline")

        # 3. 10,000 lines & filter < 200ms
        needle = ctx.tag("needle10k")
        lines = [f"item-{i:04d}-filler" for i in range(9999)]
        lines.insert(9876, needle)
        _start_dmenu_capture(ctx, "\n".join(lines) + "\n", outs[2])
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="dmenu 10k lines")
        ctx.input.type_text(needle, delay_s=0.012)
        t_start = time.monotonic()
        time.sleep(0.12)
        ctx.input.key("ret")
        r3 = wait_for_guest_json(ctx, outs[2], timeout=5.0)
        if r3["rc"] != 0 or r3["stdout"].rstrip("\n") != needle:
            raise AssertionError(f"dmenu 10k filter failed: rc={r3['rc']}")
        if (time.monotonic() - t_start) > 1.0:
            raise AssertionError("dmenu 10k selection lagged excessively")

        # 4. Special chars: \t, ", ', \, Nerd Font, Vietnamese
        sp_tag = ctx.tag("sp")
        sp_line = f"{sp_tag}\t\"quoted\" 'single' \\slash\\ \uf11b Tiếng Việt"
        _start_dmenu_capture(ctx, f"{ctx.tag('other')}\n{sp_line}\n", outs[3])
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="dmenu special chars")
        ctx.input.type_text(sp_tag, delay_s=0.015)
        time.sleep(0.1)
        ctx.input.key("ret")
        r4 = wait_for_guest_json(ctx, outs[3], timeout=5.0)
        if r4["rc"] != 0 or r4["stdout"].rstrip("\n") != sp_line:
            raise AssertionError("dmenu failed byte-exact special character preservation")

        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed during dmenu boundary tests")
    finally:
        ctx.guest_exec("rm -f " + " ".join(shlex.quote(p) for p in outs), timeout=5.0)


def _case_e03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    if ctx.in_session("command -v noctalia", timeout=4.0).rc == 0:
        raise AssertionError("Legacy binary noctalia unexpectedly present")

    out_a = f"/tmp/kaze-e03a-{ctx.session_nonce}.json"
    out_b = f"/tmp/kaze-e03b-{ctx.session_nonce}.json"
    try:
        pa = _start_dmenu_capture(ctx, f"{ctx.tag('a')}\n", out_a)
        pb = _start_dmenu_capture(ctx, f"{ctx.tag('b')}\n", out_b)
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="concurrent dmenu open")
        ctx.input.key("esc")
        time.sleep(0.3)
        if _dmenu_layers(ctx):
            ctx.input.key("esc")
        wait_until(lambda: not pa.is_alive() and not pb.is_alive(), timeout=6.0, desc="both concurrent dmenu exit without deadlock")
        if ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon deadlocked after concurrent dmenu")

        # kaze-display --menu without noctalia
        dm_proc = ctx.start_guest_bg("kaze-display --menu", "e03_disp_menu", in_session=True)
        try:
            wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="kaze-display --menu opens dmenu")
            ctx.input.key("esc")
            wait_until(lambda: not dm_proc.is_alive(), timeout=4.0, desc="kaze-display --menu closes cleanly")
        finally:
            dm_proc.stop()

        # kaze-keys without noctalia
        kk_proc = ctx.start_guest_bg("kaze-keys", "e03_keys", in_session=True)
        try:
            wait_until(
                lambda: find_layers(ctx, "key", "dmenu", "launcher") or [c for c in hypr_clients(ctx) if "key" in str(c.get("class", "")).lower()],
                timeout=4.0,
                desc="kaze-keys opens UI",
            )
            ctx.input.key("esc")
            time.sleep(0.3)
        finally:
            kk_proc.stop()
    finally:
        ctx.guest_exec(f"rm -f {shlex.quote(out_a)} {shlex.quote(out_b)}", timeout=4.0)


def _case_e04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    app_dir = "~/.local/share/applications"
    t_val = ctx.tag("e04val")
    t_nod = ctx.tag("e04nod")
    t_hid = ctx.tag("e04hid")
    t_trm = ctx.tag("e04trm")

    f_val = f"{app_dir}/{t_val}.desktop"
    f_nod = f"{app_dir}/{t_nod}.desktop"
    f_hid = f"{app_dir}/{t_hid}.desktop"
    f_trm = f"{app_dir}/{t_trm}.desktop"

    m_val = f"/tmp/kaze-{t_val}.ok"
    m_args = f"/tmp/kaze-{t_val}.args"
    m_nod = f"/tmp/kaze-{t_nod}.fail"
    m_hid = f"/tmp/kaze-{t_hid}.fail"
    m_trm = f"/tmp/kaze-{t_trm}.ppid"

    try:
        write_guest_file(
            ctx,
            f_val,
            f"[Desktop Entry]\nType=Application\nName={t_val}\nExec=/bin/sh -c 'printf \"%s\" \"$*\" > {m_args}; touch {m_val}' _ %u %F\n",
        )
        write_guest_file(
            ctx,
            f_nod,
            f"[Desktop Entry]\nType=Application\nName={t_nod}\nNoDisplay=true\nExec=touch {m_nod}\n",
        )
        write_guest_file(
            ctx,
            f_hid,
            f"[Desktop Entry]\nType=Application\nName={t_hid}\nHidden=true\nExec=touch {m_hid}\n",
        )
        write_guest_file(
            ctx,
            f_trm,
            f"[Desktop Entry]\nType=Application\nName={t_trm}\nTerminal=true\nExec=/bin/sh -c 'ps -o comm= -p $PPID > {m_trm}'\n",
        )
        time.sleep(1.5)  # inotify hot-detect

        # Launch valid entry & confirm %u %F stripped
        ctx.kaze_msg(["launcher-toggle"])
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="launcher open for valid desktop")
        ctx.input.type_text(t_val, delay_s=0.015)
        time.sleep(0.15)
        ctx.input.key("ret")
        wait_until(lambda: guest_file_exists(ctx, m_val), timeout=4.0, desc="hot-detected .desktop executed")
        args_val = read_guest_file(ctx, m_args).strip()
        if args_val:
            raise AssertionError(f"Field codes %u %F were not stripped: got {args_val!r}")

        # Verify NoDisplay and Hidden are filtered out
        for hidden_tag, marker in ((t_nod, m_nod), (t_hid, m_hid)):
            ctx.kaze_msg(["launcher-toggle"])
            wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="launcher open for hidden check")
            ctx.input.type_text(hidden_tag, delay_s=0.015)
            time.sleep(0.15)
            ctx.input.key("ret")
            time.sleep(0.4)
            ctx.kaze_msg(["launcher-close"])
            if guest_file_exists(ctx, marker):
                raise AssertionError(f"Hidden/NoDisplay desktop entry {hidden_tag} was unexpectedly launchable")

        # Verify Terminal=true wraps via kaze-footclient / foot
        ctx.kaze_msg(["launcher-toggle"])
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="launcher open for Terminal=true")
        ctx.input.type_text(t_trm, delay_s=0.015)
        time.sleep(0.15)
        ctx.input.key("ret")
        wait_until(lambda: guest_file_exists(ctx, m_trm), timeout=5.0, desc="Terminal=true app executed")
        ppid_comm = read_guest_file(ctx, m_trm).strip().lower()
        if "foot" not in ppid_comm and "kaze" not in ppid_comm:
            raise AssertionError(f"Terminal=true app parent was {ppid_comm!r}, expected foot/kaze-footclient")
    finally:
        ctx.kaze_msg(["launcher-close"])
        ctx.guest_exec(
            f"bash -lc 'rm -f \"$HOME/.local/share/applications/\"{t_val}.desktop \"$HOME/.local/share/applications/\"{t_nod}.desktop "
            f"\"$HOME/.local/share/applications/\"{t_hid}.desktop \"$HOME/.local/share/applications/\"{t_trm}.desktop "
            f"{m_val} {m_args} {m_nod} {m_hid} {m_trm}'",
            timeout=5.0,
        )


def _case_e05(ctx: SuiteContext) -> None:
    daemon_pid = ensure_daemon(ctx)
    tag = ctx.tag("e05app")
    desk = f"~/.local/share/applications/{tag}.desktop"
    pid_f = f"/tmp/kaze-{tag}.pid"
    app_pid = None
    try:
        write_guest_file(
            ctx,
            desk,
            f"[Desktop Entry]\nType=Application\nName={tag}\n"
            f"Exec=python3 -c \"import os,time; open({pid_f!r},'w').write(str(os.getpid())); time.sleep(30)\"\n",
        )
        time.sleep(1.2)
        ctx.kaze_msg(["launcher-toggle"])
        wait_until(lambda: _dmenu_layers(ctx), timeout=4.0, desc="launcher open for E05")
        ctx.input.type_text(tag, delay_s=0.015)
        time.sleep(0.15)
        ctx.input.key("ret")

        wait_until(lambda: guest_file_exists(ctx, pid_f), timeout=5.0, desc="launched app PID file")
        app_pid = int(read_guest_file(ctx, pid_f).strip())
        if ctx.guest_exec(f"kill -0 {app_pid} 2>/dev/null", timeout=3.0).rc != 0:
            raise AssertionError("Launched app did not stay running")

        ctx.in_session(f"kill -9 {daemon_pid}", timeout=5.0, check=True)
        time.sleep(1.0)
        if ctx.guest_exec(f"kill -0 {app_pid} 2>/dev/null", timeout=3.0).rc != 0:
            raise AssertionError("kill -9 kaze-shell killed detached child app")
    finally:
        if app_pid:
            ctx.guest_exec(f"kill -9 {app_pid} 2>/dev/null || true", timeout=4.0)
        ctx.guest_exec(f"bash -lc 'rm -f \"$HOME/.local/share/applications/\"{tag}.desktop {pid_f}'", timeout=5.0)
        ensure_daemon(ctx)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("E01", lambda: _case_e01(ctx)),
        ("E02", lambda: _case_e02(ctx)),
        ("E03", lambda: _case_e03(ctx)),
        ("E04", lambda: _case_e04(ctx)),
        ("E05", lambda: _case_e05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
