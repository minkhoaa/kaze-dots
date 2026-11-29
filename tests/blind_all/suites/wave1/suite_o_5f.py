"""Suite O (5F) — Native Polkit Authentication Agent (O01..O03)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    IsolatedDaemon,
    MockDBusDaemon,
    ensure_daemon,
    find_layers,
    set_throwaway_pam_password,
    stop_daemon_service,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "O"
GROUP = "wave1"
CASE_IDS = [f"O{i:02d}" for i in range(1, 4)]


def _polkit_layers(ctx: SuiteContext) -> list[dict]:
    return find_layers(ctx, "polkit")


def _helper_pids(ctx: SuiteContext) -> list[int]:
    py = """
import json
from pathlib import Path
pids = []
for p in Path("/proc").iterdir():
    if not p.name.isdigit():
        continue
    try:
        comm = (p / "comm").read_text(errors="replace").strip()
        if "polkit-agent" in comm:
            pids.append(int(p.name))
    except OSError:
        pass
print(json.dumps(pids))
"""
    res = ctx.guest_exec(f"python3 -c {shlex.quote(py)}", timeout=4.0)
    return json.loads(res.stdout) if res.rc == 0 and res.stdout.strip() else []


def _start_mock_polkit(ctx: SuiteContext, prefix: str) -> tuple[MockDBusDaemon, object, IsolatedDaemon, str, str, str]:
    st_f = f"/tmp/kaze-{prefix}-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-{prefix}-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-{prefix}-{ctx.session_nonce}.ctrl"
    sysbus = MockDBusDaemon(ctx, prefix, bus_type="system")
    stop_daemon_service(ctx)
    sysbus.start()
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_polkit_helper.py "
        f"--bus system --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
        prefix,
        in_session=True,
        env=sysbus.env(),
    )
    wait_for_guest_json(ctx, rd_f, timeout=5.0)
    iso = IsolatedDaemon(ctx, prefix, env_overrides=sysbus.env())
    iso.start()
    return sysbus, proc, iso, st_f, rd_f, ct_f


def _stop_mock_polkit(
    ctx: SuiteContext,
    sysbus: MockDBusDaemon,
    proc: object,
    iso: IsolatedDaemon,
    st_f: str,
    rd_f: str,
    ct_f: str,
) -> None:
    iso.stop()
    proc.stop()  # type: ignore[attr-defined]
    sysbus.stop()
    ctx.guest_exec(f"rm -f {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)}", timeout=4.0)
    ensure_daemon(ctx)


def _case_o01(ctx: SuiteContext) -> None:
    bin_path = ctx.in_session("command -v kaze-shell", timeout=4.0, check=True).stdout.strip().splitlines()[0]
    audit = ctx.proc.binary_audit(bin_path)
    if audit["suid"] or audit["sgid"] or audit["caps"]:
        raise AssertionError(f"kaze-shell unexpectedly has privileges: {audit}")

    pw = set_throwaway_pam_password(ctx)
    sysbus, proc, iso, st_f, rd_f, ct_f = _start_mock_polkit(ctx, "o01_pk")
    try:
        pid = iso.pid
        m0 = ctx.proc.proc_metrics(pid)
        wait_until(
            lambda: len(wait_for_guest_json(ctx, st_f, timeout=1.0).get("agents", [])) >= 1,
            timeout=6.0,
            desc="Polkit AuthenticationAgent registered",
        )

        cookie = ctx.tag("o01ck")
        ctx.guest_exec(
            f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'begin', 'cookie': cookie}))} > {shlex.quote(ct_f)}",
            timeout=4.0,
        )
        lay = wait_until(lambda: (_polkit_layers(ctx) or [None])[0], timeout=4.0, desc="polkit modal open")
        box = (lay["x"], lay["y"], lay["w"], lay["h"])
        p_init = tmp_cap(ctx, "o01_init")
        ctx.visual.capture(p_init, region=box)

        # Wrong password -> wait for PAM fail_delay (~2-3s, helper or in-process PAM), verify error feedback, modal stays open
        ctx.input.type_text("wrong-polkit-pw", delay_s=0.015)
        ctx.input.key("ret")
        time.sleep(0.35)
        wait_until(lambda: not _helper_pids(ctx), timeout=6.0, desc="failed polkit-agent-helper-1 exited")
        time.sleep(2.8)
        if not _polkit_layers(ctx):
            raise AssertionError("Polkit modal closed on wrong password instead of retrying")
        p_err = tmp_cap(ctx, "o01_err")
        ctx.visual.capture(p_err, region=box)
        if ctx.visual.pixel_diff_ratio(p_init, p_err) < 0.0005:
            raise AssertionError("Polkit modal did not visually show error on wrong password")

        # Valid PAM password -> completes AuthenticationAgentResponse2
        ctx.input.type_text(pw, delay_s=0.02)
        ctx.input.key("ret")
        wait_until(
            lambda: any(
                r.get("cookie") == cookie and r.get("exit_code") == 0
                for r in wait_for_guest_json(ctx, st_f, timeout=1.0).get("auth_requests", [])
            ),
            timeout=6.0,
            desc="polkit auth completed with exit_code 0",
        )
        wait_until(lambda: not _polkit_layers(ctx), timeout=4.0, desc="polkit modal closed")
        wait_until(lambda: not _helper_pids(ctx), timeout=4.0, desc="0 leftover polkit-agent-helper-1")

        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        _stop_mock_polkit(ctx, sysbus, proc, iso, st_f, rd_f, ct_f)


def _case_o02(ctx: SuiteContext) -> None:
    sysbus, proc, iso, st_f, rd_f, ct_f = _start_mock_polkit(ctx, "o02_pk")
    try:
        wait_until(
            lambda: len(wait_for_guest_json(ctx, st_f, timeout=1.0).get("agents", [])) >= 1,
            timeout=6.0,
            desc="Polkit agent registered for O02",
        )

        # 1. Escape -> dismissed (exit 126)
        ck1 = ctx.tag("o02esc")
        ctx.guest_exec(
            f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'begin', 'cookie': ck1}))} > {shlex.quote(ct_f)}",
            timeout=4.0,
        )
        wait_until(lambda: _polkit_layers(ctx), timeout=4.0, desc="polkit modal for Escape")
        ctx.input.key("esc")
        wait_until(
            lambda: any(
                r.get("cookie") == ck1 and r.get("exit_code") == 126
                for r in wait_for_guest_json(ctx, st_f, timeout=1.0).get("auth_requests", [])
            ),
            timeout=4.0,
            desc="polkit Escape returns exit 126",
        )
        wait_until(lambda: not _polkit_layers(ctx), timeout=3.0, desc="polkit modal closed on Escape")

        # 2. Caller kill -9 -> CancelAuthentication closes modal & cleans helpers
        ck2 = ctx.tag("o02can")
        ctx.guest_exec(
            f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'begin', 'cookie': ck2}))} > {shlex.quote(ct_f)}",
            timeout=4.0,
        )
        wait_until(lambda: _polkit_layers(ctx), timeout=4.0, desc="polkit modal for CancelAuthentication")
        ctx.guest_exec(
            f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'cancel', 'cookie': ck2}))} >> {shlex.quote(ct_f)}",
            timeout=4.0,
        )
        wait_until(lambda: not _polkit_layers(ctx), timeout=4.0, desc="polkit modal closed on CancelAuthentication")
        if _helper_pids(ctx):
            raise AssertionError("Leftover polkit-agent-helper-1 after CancelAuthentication")
    finally:
        _stop_mock_polkit(ctx, sysbus, proc, iso, st_f, rd_f, ct_f)


def _case_o03(ctx: SuiteContext) -> None:
    pw = set_throwaway_pam_password(ctx)
    sysbus, proc, iso, st_f, rd_f, ct_f = _start_mock_polkit(ctx, "o03_pk")
    try:
        pid = iso.pid
        wait_until(
            lambda: len(wait_for_guest_json(ctx, st_f, timeout=1.0).get("agents", [])) >= 1,
            timeout=6.0,
            desc="Polkit agent registered for O03",
        )

        ck_a = ctx.tag("o03a")
        ck_b = ctx.tag("o03b")
        cmds = (
            json.dumps({"cmd": "begin", "cookie": ck_a, "message": "First auth"}) + "\n"
            + json.dumps({"cmd": "begin", "cookie": ck_b, "message": "Second queued auth"}) + "\n"
        )
        ctx.guest_exec(f"printf %s {shlex.quote(cmds)} > {shlex.quote(ct_f)}", timeout=4.0)
        wait_until(lambda: _polkit_layers(ctx), timeout=4.0, desc="first queued polkit modal")

        # Complete first, then verify second queued request pops up and completes/cancels
        ctx.input.type_text(pw, delay_s=0.02)
        ctx.input.key("ret")
        wait_until(
            lambda: any(
                r.get("cookie") == ck_a and r.get("exit_code") == 0
                for r in wait_for_guest_json(ctx, st_f, timeout=1.0).get("auth_requests", [])
            ),
            timeout=5.0,
            desc="first queued cookie completed",
        )
        wait_until(lambda: _polkit_layers(ctx), timeout=4.0, desc="second queued polkit modal active")
        ctx.input.key("esc")
        wait_until(
            lambda: any(
                r.get("cookie") == ck_b and r.get("exit_code") == 126
                for r in wait_for_guest_json(ctx, st_f, timeout=1.0).get("auth_requests", [])
            ),
            timeout=4.0,
            desc="second queued cookie dismissed",
        )

        # Missing helper binary / broken auth -> error shown without daemon panic
        ck_err = ctx.tag("o03err")
        ctx.guest_exec(
            f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'begin', 'cookie': ck_err, 'identities': [['unix-user', {'uid': 65534}]]}))} >> {shlex.quote(ct_f)}",
            timeout=4.0,
        )
        wait_until(lambda: _polkit_layers(ctx), timeout=4.0, desc="polkit modal for missing-uid/helper test")
        ctx.input.type_text("bad", delay_s=0.02)
        ctx.input.key("ret")
        time.sleep(0.4)
        ctx.input.key("esc")
        if iso.inspect().get("pid") != pid or iso.msg(["ping"]).rc != 0:
            raise AssertionError("Daemon panicked during Polkit error/queue handling")
    finally:
        _stop_mock_polkit(ctx, sysbus, proc, iso, st_f, rd_f, ct_f)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("O01", lambda: _case_o01(ctx)),
        ("O02", lambda: _case_o02(ctx)),
        ("O03", lambda: _case_o03(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
