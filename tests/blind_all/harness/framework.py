#!/usr/bin/env python3
"""Core blind execution framework, suite registry (26 suites / 130 cases), and SuiteContext."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import fcntl
import importlib
import json
import os
from pathlib import Path
import secrets
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from typing import Any, Callable

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from harness import ARTIFACTS_DIR, BLIND_ROOT, SCREENSHOTS_DIR  # noqa: E402
from harness.mock_input import MockInput  # noqa: E402
from harness.oracle_proc import ProcOracle  # noqa: E402
from harness.oracle_visual import VisualOracle, image_dimensions  # noqa: E402
from report import generate_report, redact_text  # noqa: E402

EXPECTED_SUITES: dict[str, tuple[str, list[str]]] = {
    "A": ("m1", [f"A{i:02d}" for i in range(1, 8)]),
    "B": ("m1", [f"B{i:02d}" for i in range(1, 6)]),
    "C": ("m1", [f"C{i:02d}" for i in range(1, 5)]),
    "D": ("m1", [f"D{i:02d}" for i in range(1, 8)]),
    "E": ("m1", [f"E{i:02d}" for i in range(1, 6)]),
    "F": ("m1", [f"F{i:02d}" for i in range(1, 5)]),
    "G": ("m1", [f"G{i:02d}" for i in range(1, 5)]),
    "H": ("m1", [f"H{i:02d}" for i in range(1, 4)]),
    "I": ("m1", ["I01"]),
    "J": ("wave1", [f"J{i:02d}" for i in range(1, 7)]),
    "K": ("wave1", [f"K{i:02d}" for i in range(1, 6)]),
    "L": ("wave1", [f"L{i:02d}" for i in range(1, 8)]),
    "M": ("wave1", [f"M{i:02d}" for i in range(1, 6)]),
    "N": ("wave1", [f"N{i:02d}" for i in range(1, 7)]),
    "O": ("wave1", [f"O{i:02d}" for i in range(1, 4)]),
    "P": ("wave1", [f"P{i:02d}" for i in range(1, 6)]),
    "Q": ("wave2", [f"Q{i:02d}" for i in range(1, 6)]),
    "R": ("wave2", [f"R{i:02d}" for i in range(1, 6)]),
    "S": ("wave2", [f"S{i:02d}" for i in range(1, 8)]),
    "T": ("wave2", [f"T{i:02d}" for i in range(1, 6)]),
    "U": ("wave3", [f"U{i:02d}" for i in range(1, 7)]),
    "V": ("wave3", [f"V{i:02d}" for i in range(1, 5)]),
    "W": ("wave3", [f"W{i:02d}" for i in range(1, 6)]),
    "X": ("wave3", [f"X{i:02d}" for i in range(1, 6)]),
    "Z1": ("cross", [f"Z1{i:02d}" for i in range(1, 8)]),
    "Z2": ("chaos", [f"Z2{i:02d}" for i in range(1, 5)]),
}

SUITE_MODULES: dict[str, str] = {
    "A": "suites.m1.suite_a",
    "B": "suites.m1.suite_b",
    "C": "suites.m1.suite_c",
    "D": "suites.m1.suite_d",
    "E": "suites.m1.suite_e",
    "F": "suites.m1.suite_f",
    "G": "suites.m1.suite_g",
    "H": "suites.m1.suite_h",
    "I": "suites.m1.suite_i",
    "J": "suites.wave1.suite_j_5a",
    "K": "suites.wave1.suite_k_5b",
    "L": "suites.wave1.suite_l_5c",
    "M": "suites.wave1.suite_m_5d",
    "N": "suites.wave1.suite_n_5e",
    "O": "suites.wave1.suite_o_5f",
    "P": "suites.wave1.suite_p_5g",
    "Q": "suites.wave2.suite_q_5h",
    "R": "suites.wave2.suite_r_5i",
    "S": "suites.wave2.suite_s_5j",
    "T": "suites.wave2.suite_t_5k",
    "U": "suites.wave3.suite_u_5l",
    "V": "suites.wave3.suite_v_5m",
    "W": "suites.wave3.suite_w_5n",
    "X": "suites.wave3.suite_x_5o",
    "Z1": "suites.suite_z1_cross_phase",
    "Z2": "suites.suite_z2_grand_chaos",
}

GROUPS = ("m1", "wave1", "wave2", "wave3", "cross", "chaos")


@dataclass
class CaseResult:
    case_id: str
    suite_id: str
    passed: bool
    oracle_symptom: str


@dataclass
class CmdResult:
    rc: int
    stdout: str
    stderr: str


class RemoteProc:
    """Handle to a background process launched inside the VM guest."""

    def __init__(self, ctx: SuiteContext, name: str, pid: int, log_path: str, pid_file: str) -> None:
        self._ctx = ctx
        self.name = name
        self.pid = pid
        self.log_path = log_path
        self.pid_file = pid_file
        self._stopped = False

    def is_alive(self) -> bool:
        if self._stopped:
            return False
        res = self._ctx.guest_exec(f"kill -0 {self.pid} 2>/dev/null", timeout=5)
        return res.rc == 0

    def read_log(self) -> str:
        res = self._ctx.guest_exec(f"cat {shlex.quote(self.log_path)} 2>/dev/null || true", timeout=5)
        return res.stdout

    def stop(self, timeout: float = 3.0) -> None:
        if self._stopped:
            return
        self._stopped = True
        cmd = (
            f"kill -TERM -{self.pid} {self.pid} 2>/dev/null || true; "
            f"for _ in $(seq 1 {max(1, int(timeout * 10))}); do "
            f"kill -0 {self.pid} 2>/dev/null || break; sleep 0.1; done; "
            f"kill -KILL -{self.pid} {self.pid} 2>/dev/null || true; "
            f"rm -f {shlex.quote(self.pid_file)}"
        )
        self._ctx.guest_exec(cmd, timeout=max(10.0, timeout + 4.0))


class SuiteContext:
    """Execution context handed to each suite's `run(ctx)` entrypoint."""

    def __init__(
        self,
        *,
        vmdir: str | Path | None = None,
        ssh_port: int | None = None,
        results_jsonl: str | Path | None = None,
        secrets_file: str | Path | None = None,
        cli_snapshot: dict[str, Any] | None = None,
        artifacts_dir: str | Path | None = None,
        guest_repo: str = "~/kaze-dots",
        reboot_callback: Callable[[], None] | None = None,
    ) -> None:
        resolved_vmdir = vmdir or os.environ.get("KAZE_VM_DIR") or os.path.join(
            os.environ.get("XDG_DATA_HOME", os.path.expanduser("~/.local/share")),
            "shell-bench-vm",
        )
        self.vmdir = Path(resolved_vmdir)
        self.ssh_port = int(ssh_port if ssh_port is not None else os.environ.get("KAZE_SSH_PORT", "22222"))
        self.ssh_key = self.vmdir / "bench_id_ed25519"
        self.artifacts_dir = Path(artifacts_dir) if artifacts_dir else ARTIFACTS_DIR
        self.screenshots_dir = self.artifacts_dir / "screenshots"
        self.artifacts_dir.mkdir(parents=True, exist_ok=True)
        self.screenshots_dir.mkdir(parents=True, exist_ok=True)
        self.guest_repo = guest_repo

        self.session_nonce = secrets.token_hex(6)
        self.secrets: list[str] = []
        self._secrets_set: set[str] = set()
        priv_root = os.environ.get("KAZE_PRIV_DIR", "")
        if priv_root and Path(priv_root).is_dir():
            self._private_tmp = Path(priv_root) / f"ctx-{os.getpid()}"
            self._private_tmp.mkdir(parents=True, exist_ok=True)
        else:
            self._private_tmp = Path(tempfile.mkdtemp(prefix="kaze-blind-priv-"))
        self.tmp_captures_dir = self._private_tmp / "captures"
        self.tmp_captures_dir.mkdir(parents=True, exist_ok=True)
        self.secrets_file = Path(secrets_file) if secrets_file else (self._private_tmp / "secrets.json")
        self.secrets_file.parent.mkdir(parents=True, exist_ok=True)
        self.results_jsonl = Path(results_jsonl) if results_jsonl else (self._private_tmp / "results.jsonl")
        self.results_jsonl.parent.mkdir(parents=True, exist_ok=True)
        self._ctl_sock = str(self._private_tmp / "ssh_cm_%h_%p_%r")

        self.register_secret(self.session_nonce)
        self.cli_snapshot = cli_snapshot or {}
        self.input = MockInput(self.vmdir / "qmp.sock")
        self.proc = ProcOracle(self)
        self.visual = VisualOracle(self)

        self._reboot_callback = reboot_callback
        self.current_suite_id = ""
        self._case_bg_procs: list[RemoteProc] = []
        self._bg_seq = 0

    def close(self) -> None:
        self._cleanup_case_procs()
        if self.ssh_key.exists():
            subprocess.run(
                self._ssh_base_args() + ["-O", "exit", "bench@127.0.0.1"],
                capture_output=True,
                timeout=5,
            )
        shutil.rmtree(self._private_tmp, ignore_errors=True)

    def tag(self, prefix: str) -> str:
        val = f"{prefix}-{self.session_nonce}-{secrets.token_hex(3)}"
        self.register_secret(val)
        return val

    def register_secret(self, value: str) -> None:
        if not value or value in self._secrets_set:
            return
        self._secrets_set.add(value)
        self.secrets.append(value)
        fd = os.open(self.secrets_file, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            json.dump(self.secrets, fh)

    def _ssh_base_args(self) -> list[str]:
        return [
            "ssh",
            "-i", str(self.ssh_key),
            "-p", str(self.ssh_port),
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-o", "ConnectTimeout=5",
            "-o", "ServerAliveInterval=2",
            "-o", "ServerAliveCountMax=3",
            "-o", "LogLevel=ERROR",
            "-o", "ControlMaster=auto",
            "-o", "ControlPersist=300",
            "-o", f"ControlPath={self._ctl_sock}",
        ]

    @staticmethod
    def _wrap_env(cmd: str, env: dict[str, str] | None) -> str:
        if not env:
            return cmd
        exports = " ".join(f"{k}={shlex.quote(v)}" for k, v in env.items())
        return f"env {exports} {cmd}"

    def guest_exec(
        self,
        cmd: str,
        timeout: float = 30.0,
        check: bool = False,
        env: dict[str, str] | None = None,
        input_bytes: bytes | None = None,
    ) -> CmdResult:
        wrapped = self._wrap_env(cmd, env)
        res = subprocess.run(
            self._ssh_base_args() + ["bench@127.0.0.1", wrapped],
            input=input_bytes,
            capture_output=True,
            timeout=timeout,
        )
        out = CmdResult(
            rc=res.returncode,
            stdout=res.stdout.decode("utf-8", errors="replace"),
            stderr=res.stderr.decode("utf-8", errors="replace"),
        )
        if check and out.rc != 0:
            raise RuntimeError(f"guest_exec failed (rc={out.rc}): {out.stderr.strip() or out.stdout.strip()}")
        return out

    def in_session(
        self,
        cmd: str,
        timeout: float = 30.0,
        check: bool = False,
        env: dict[str, str] | None = None,
        input_bytes: bytes | None = None,
    ) -> CmdResult:
        wrapped = self._wrap_env(cmd, env)
        remote = f"{self.guest_repo}/tests/vm/in_session.sh bash -lc {shlex.quote(wrapped)}"
        return self.guest_exec(remote, timeout=timeout, check=check, input_bytes=input_bytes)

    def kaze(self, args: list[str], timeout: float = 15.0, input_bytes: bytes | None = None) -> CmdResult:
        cmd = "kaze-shell " + " ".join(shlex.quote(a) for a in args)
        return self.in_session(cmd, timeout=timeout, input_bytes=input_bytes)

    def kaze_msg(self, args: list[str], timeout: float = 15.0) -> CmdResult:
        return self.kaze(["msg", *args], timeout=timeout)

    def start_guest_bg(
        self,
        cmd: str,
        name: str,
        in_session: bool = True,
        env: dict[str, str] | None = None,
    ) -> RemoteProc:
        self._bg_seq += 1
        tag = f"{name}_{os.getpid()}_{self._bg_seq}"
        log_path = f"/tmp/kaze-blind-bg-{tag}.log"
        pid_file = f"/tmp/kaze-blind-bg-{tag}.pid"
        wrapped = self._wrap_env(cmd, env)
        launch = (
            f"setsid bash -lc {shlex.quote(wrapped)} > {shlex.quote(log_path)} 2>&1 < /dev/null & "
            f"p=$!; echo $p > {shlex.quote(pid_file)}; echo $p"
        )
        res = self.in_session(launch, timeout=15, check=True) if in_session else self.guest_exec(launch, timeout=15, check=True)
        pid = int(res.stdout.strip().splitlines()[-1])
        proc = RemoteProc(self, name=name, pid=pid, log_path=log_path, pid_file=pid_file)
        self._case_bg_procs.append(proc)
        return proc

    def guest_python(
        self,
        rel_script: str,
        args: list[str],
        in_session: bool = True,
        timeout: float = 30.0,
    ) -> CmdResult:
        script_path = f"{self.guest_repo}/tests/blind_all/{rel_script}"
        cmd = f"python3 {script_path} " + " ".join(shlex.quote(a) for a in args)
        return self.in_session(cmd, timeout=timeout) if in_session else self.guest_exec(cmd, timeout=timeout)

    def pull_file(self, guest_path: str, local_path: str | Path) -> None:
        Path(local_path).parent.mkdir(parents=True, exist_ok=True)
        scp_args = [
            "scp",
            "-i", str(self.ssh_key),
            "-P", str(self.ssh_port),
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-o", "LogLevel=ERROR",
            "-o", f"ControlPath={self._ctl_sock}",
            f"bench@127.0.0.1:{guest_path}",
            str(local_path),
        ]
        subprocess.run(scp_args, check=True, capture_output=True, timeout=30)

    def push_file(self, local_path: str | Path, guest_path: str) -> None:
        scp_args = [
            "scp",
            "-i", str(self.ssh_key),
            "-P", str(self.ssh_port),
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-o", "LogLevel=ERROR",
            "-o", f"ControlPath={self._ctl_sock}",
            str(local_path),
            f"bench@127.0.0.1:{guest_path}",
        ]
        subprocess.run(scp_args, check=True, capture_output=True, timeout=30)

    def save_evidence(self, guest_or_local_png: str | Path, filename: str) -> Path:
        dst = self.screenshots_dir / filename
        dst.parent.mkdir(parents=True, exist_ok=True)
        tmp_dst = dst.with_name(f".{dst.name}.tmp.{os.getpid()}")
        local_src = Path(guest_or_local_png)
        if local_src.is_file():
            if local_src.resolve() != dst.resolve():
                tmp_dst.write_bytes(local_src.read_bytes())
                os.replace(tmp_dst, dst)
        else:
            self.pull_file(str(guest_or_local_png), tmp_dst)
            os.replace(tmp_dst, dst)
        w, h = image_dimensions(dst)
        if w <= 0 or h <= 0:
            raise ValueError(f"Saved evidence PNG has zero dimensions: {filename}")
        return dst

    def snapshot_config(self) -> str:
        snap = f"/tmp/kaze-blind-cfgsnap-{self.session_nonce}-{secrets.token_hex(3)}"
        self.guest_exec(
            f"mkdir -p {shlex.quote(snap)} && "
            f"( [ -d ~/.config/kaze-shell ] && cp -a ~/.config/kaze-shell {shlex.quote(snap)}/kaze-shell || true ) && "
            f"( [ -f ~/.config/hypr/user.lua ] && cp -a ~/.config/hypr/user.lua {shlex.quote(snap)}/user.lua || true ) && "
            f"( [ -f ~/.local/state/kaze/settings.toml ] && cp -a ~/.local/state/kaze/settings.toml {shlex.quote(snap)}/settings.toml || true ) && "
            f"( [ -f ~/.local/state/kaze/layout-state.toml ] && cp -a ~/.local/state/kaze/layout-state.toml {shlex.quote(snap)}/layout-state.toml || true )",
            check=True,
        )
        return snap

    def restore_config(self, snap: str) -> None:
        self.guest_exec(
            f"rm -rf ~/.config/kaze-shell && "
            f"( [ -d {shlex.quote(snap)}/kaze-shell ] && cp -a {shlex.quote(snap)}/kaze-shell ~/.config/kaze-shell || mkdir -p ~/.config/kaze-shell ) && "
            f"( [ -f {shlex.quote(snap)}/user.lua ] && cp -a {shlex.quote(snap)}/user.lua ~/.config/hypr/user.lua || rm -f ~/.config/hypr/user.lua ) && "
            f"mkdir -p ~/.local/state/kaze && "
            f"( [ -f {shlex.quote(snap)}/settings.toml ] && cp -a {shlex.quote(snap)}/settings.toml ~/.local/state/kaze/settings.toml || rm -f ~/.local/state/kaze/settings.toml ) && "
            f"( [ -f {shlex.quote(snap)}/layout-state.toml ] && cp -a {shlex.quote(snap)}/layout-state.toml ~/.local/state/kaze/layout-state.toml || rm -f ~/.local/state/kaze/layout-state.toml ) && "
            f"rm -rf {shlex.quote(snap)}",
            check=True,
        )
        self.kaze_msg(["reload"], timeout=10)

    def reboot_cold_overlay(self) -> None:
        self._cleanup_case_procs()
        # Close any stale SSH ControlMaster socket before/after reboot
        subprocess.run(
            self._ssh_base_args() + ["-O", "exit", "bench@127.0.0.1"],
            capture_output=True,
            timeout=5,
        )
        if self._reboot_callback is not None:
            self._reboot_callback()
        else:
            helper = os.environ.get("KAZE_REBOOT_HELPER", "")
            if not helper:
                raise RuntimeError("reboot_cold_overlay requested outside run.sh overlay runner")
            subprocess.run(["bash", helper], check=True, timeout=360)
        self.input = MockInput(self.vmdir / "qmp.sock")

    def _cleanup_case_procs(self) -> None:
        while self._case_bg_procs:
            proc = self._case_bg_procs.pop()
            try:
                proc.stop()
            except Exception:
                pass

    def _append_result(self, res: CaseResult) -> None:
        row = {
            "case_id": res.case_id,
            "suite_id": res.suite_id,
            "passed": res.passed,
            "oracle_symptom": res.oracle_symptom,
        }
        with self.results_jsonl.open("a", encoding="utf-8") as fh:
            fh.write(json.dumps(row) + "\n")

    def run_case(self, case_id: str, fn: Callable[[], None]) -> CaseResult:
        passed = False
        symptom = "OK"
        try:
            fn()
            passed = True
        except Exception as exc:
            raw_msg = f"{type(exc).__name__}: {exc}"
            symptom = redact_text(raw_msg, self.secrets)
        finally:
            self._cleanup_case_procs()
        res = CaseResult(
            case_id=case_id,
            suite_id=self.current_suite_id,
            passed=passed,
            oracle_symptom=symptom if not passed else "",
        )
        self._append_result(res)
        return res


def select_suite_ids(group: str | None = None, suite: str | None = None) -> list[str]:
    if suite:
        ids = [s.strip() for s in suite.split(",") if s.strip()]
        if not ids:
            raise ValueError("Empty --suite specification")
        for sid in ids:
            if sid not in EXPECTED_SUITES:
                raise ValueError(f"Unknown suite ID: {sid}")
        return list(dict.fromkeys(ids))
    if not group or group == "all":
        return list(EXPECTED_SUITES.keys())
    if group not in GROUPS:
        raise ValueError(f"Unknown group: {group}")
    return [sid for sid, (grp, _) in EXPECTED_SUITES.items() if grp == group]


def _pop_queue_suite(queue_file: Path) -> str | None:
    """Atomically pop one suite ID from a shared newline-delimited queue file."""
    with queue_file.open("r+", encoding="utf-8") as fh:
        fcntl.flock(fh.fileno(), fcntl.LOCK_EX)
        try:
            lines = [ln.strip() for ln in fh.read().splitlines() if ln.strip()]
            if not lines:
                return None
            sid = lines[0]
            fh.seek(0)
            fh.truncate()
            if len(lines) > 1:
                fh.write("\n".join(lines[1:]) + "\n")
            fh.flush()
            return sid
        finally:
            fcntl.flock(fh.fileno(), fcntl.LOCK_UN)


def _run_one_suite(ctx: SuiteContext, sid: str) -> list[CaseResult]:
    expected_grp, expected_cases = EXPECTED_SUITES[sid]
    mod_name = SUITE_MODULES[sid]
    ctx.current_suite_id = sid
    try:
        mod = importlib.import_module(mod_name)
        if getattr(mod, "SUITE_ID", None) != sid or getattr(mod, "GROUP", None) != expected_grp:
            raise RuntimeError("Suite metadata mismatch")
        suite_results = list(mod.run(ctx))
    except Exception as exc:
        err_sym = "Suite/Case missing from runner" if isinstance(exc, ModuleNotFoundError) else redact_text(f"{type(exc).__name__}: {exc}", ctx.secrets)
        suite_results = []
        for cid in expected_cases:
            cr = CaseResult(case_id=cid, suite_id=sid, passed=False, oracle_symptom=err_sym)
            ctx._append_result(cr)
            suite_results.append(cr)

    out: list[CaseResult] = []
    by_id = {r.case_id: r for r in suite_results}
    for cid in expected_cases:
        if cid in by_id:
            out.append(by_id[cid])
        else:
            cr = CaseResult(
                case_id=cid,
                suite_id=sid,
                passed=False,
                oracle_symptom="Suite/Case missing from runner",
            )
            ctx._append_result(cr)
            out.append(cr)
    return out


def run_selected(
    ctx: SuiteContext,
    *,
    group: str | None = None,
    suite: str | None = None,
    worker_label: str = "",
) -> list[CaseResult]:
    selected = select_suite_ids(group=group, suite=suite)
    all_results: list[CaseResult] = []
    if str(BLIND_ROOT) not in sys.path:
        sys.path.insert(0, str(BLIND_ROOT))

    for sid in selected:
        t0 = time.monotonic()
        res = _run_one_suite(ctx, sid)
        all_results.extend(res)
        if worker_label:
            passed = sum(1 for r in res if r.passed)
            print(f"[{worker_label}] Suite {sid}: {passed}/{len(res)} PASS ({time.monotonic() - t0:.1f}s)", flush=True)
    return all_results


def run_queue(ctx: SuiteContext, queue_file: Path, worker_label: str = "worker") -> list[CaseResult]:
    """Drain suites dynamically from `queue_file` until empty."""
    all_results: list[CaseResult] = []
    if str(BLIND_ROOT) not in sys.path:
        sys.path.insert(0, str(BLIND_ROOT))
    while True:
        sid = _pop_queue_suite(queue_file)
        if sid is None:
            break
        t0 = time.monotonic()
        res = _run_one_suite(ctx, sid)
        all_results.extend(res)
        passed = sum(1 for r in res if r.passed)
        print(f"[{worker_label}] Suite {sid}: {passed}/{len(res)} PASS ({time.monotonic() - t0:.1f}s)", flush=True)
    return all_results


def main() -> int:
    p = argparse.ArgumentParser(description="Blind verification runner")
    p.add_argument("--group", choices=(*GROUPS, "all"), default="all")
    p.add_argument("--suite", default="")
    p.add_argument("--queue-file", default="")
    p.add_argument("--worker-label", default="")
    p.add_argument("--vmdir", default="")
    p.add_argument("--ssh-port", type=int, default=int(os.environ.get("KAZE_SSH_PORT", "22222")))
    default_results = str(Path(os.environ.get("KAZE_PRIV_DIR", tempfile.gettempdir())) / "results.jsonl")
    p.add_argument("--results", default=default_results)
    p.add_argument("--secrets-file", default="")
    p.add_argument("--cli-snapshot", default="")
    p.add_argument("--report-out", default=str(ARTIFACTS_DIR / "blind-report.md"))
    p.add_argument("--no-report", action="store_true")
    args = p.parse_args()

    res_path = Path(args.results)
    if res_path.exists():
        res_path.unlink()

    cli_snap: dict[str, Any] = {}
    if args.cli_snapshot and Path(args.cli_snapshot).is_file():
        cli_snap = json.loads(Path(args.cli_snapshot).read_text(encoding="utf-8"))

    ctx = SuiteContext(
        vmdir=args.vmdir or None,
        ssh_port=args.ssh_port,
        results_jsonl=res_path,
        secrets_file=args.secrets_file or None,
        cli_snapshot=cli_snap,
    )
    try:
        if args.queue_file:
            results = run_queue(ctx, Path(args.queue_file), worker_label=args.worker_label or f"w:{args.ssh_port}")
        else:
            results = run_selected(
                ctx,
                group=None if args.suite else args.group,
                suite=args.suite or None,
                worker_label=args.worker_label,
            )
        if args.no_report:
            passed = sum(1 for r in results if r.passed)
            print(json.dumps({"worker": args.worker_label or args.ssh_port, "total": len(results), "passed": passed, "failed": len(results) - passed}), flush=True)
            return 0
        summary = generate_report(
            [
                {
                    "case_id": r.case_id,
                    "suite_id": r.suite_id,
                    "passed": r.passed,
                    "oracle_symptom": r.oracle_symptom,
                }
                for r in results
            ],
            out_path=Path(args.report_out),
            secrets=ctx.secrets,
            screenshots_dir=ctx.screenshots_dir,
        )
        print(json.dumps(summary))
        return 0 if summary["failed"] == 0 and summary["total"] > 0 else 1
    finally:
        ctx.close()


if __name__ == "__main__":
    raise SystemExit(main())
