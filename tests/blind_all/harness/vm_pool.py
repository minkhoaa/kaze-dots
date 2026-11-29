#!/usr/bin/env python3
"""Multi-VM QEMU template capture and per-worker overlay launcher for blind_all."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from typing import Any

_SAFE_ENV_PREFIXES = (
    "MESA_",
    "DRI_",
    "LIBGL_",
    "EGL_",
    "VK_",
    "GALLIUM_",
    "QEMU_",
    "SDL_",
    "XDG_",
    "GBM_",
)


def _find_qemu_pid(root_pid: int) -> int:
    """Resolve `root_pid` or a descendant process whose comm starts with `qemu`."""
    queue = [root_pid]
    seen: set[int] = set()
    while queue:
        pid = queue.pop(0)
        if pid in seen:
            continue
        seen.add(pid)
        proc = Path(f"/proc/{pid}")
        if not proc.is_dir():
            continue
        try:
            comm = (proc / "comm").read_text(encoding="utf-8", errors="replace").strip()
            if comm.startswith("qemu"):
                return pid
        except OSError:
            continue
        task_dir = proc / "task"
        if task_dir.is_dir():
            for tid in task_dir.iterdir():
                cfile = tid / "children"
                try:
                    for tok in cfile.read_text(encoding="utf-8", errors="replace").split():
                        if tok.isdigit():
                            queue.append(int(tok))
                except OSError:
                    pass
    return root_pid


def capture_template(vm_pid: int, staged_dir: str, out_json: str) -> dict[str, Any]:
    """Snapshot live QEMU argv + graphics env from `/proc/<pid>` launched by `launch-vm.sh`."""
    qpid = _find_qemu_pid(vm_pid)
    proc = Path(f"/proc/{qpid}")
    raw_cmd = (proc / "cmdline").read_bytes()
    argv = [a.decode("utf-8", errors="surrogateescape") for a in raw_cmd.split(b"\x00") if a]
    if not argv:
        raise RuntimeError(f"Empty /proc/{qpid}/cmdline")

    env_keep: dict[str, str] = {}
    try:
        raw_env = (proc / "environ").read_bytes()
        for entry in raw_env.split(b"\x00"):
            if b"=" not in entry:
                continue
            k_b, v_b = entry.split(b"=", 1)
            k = k_b.decode("utf-8", errors="replace")
            if k.startswith(_SAFE_ENV_PREFIXES):
                env_keep[k] = v_b.decode("utf-8", errors="replace")
    except OSError:
        pass

    data = {
        "qemu_pid": qpid,
        "staged_dir": str(Path(staged_dir).resolve()),
        "staged_dir_raw": staged_dir,
        "argv": argv,
        "env": env_keep,
    }
    out_p = Path(out_json)
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(data, indent=2), encoding="utf-8")
    return data


def _parse_mem_mib(spec: str) -> int | None:
    m = re.match(r"^(?:size=)?(\d+)([kKmMgG]?)", spec.strip())
    if not m:
        return None
    val = int(m.group(1))
    unit = m.group(2).lower()
    if unit == "g":
        return val * 1024
    if unit == "k":
        return max(1, val // 1024)
    return val


def rewrite_qemu_argv(
    template: dict[str, Any],
    *,
    worker_dir: str,
    worker_name: str,
    ssh_port: int,
    vcpus: int | None = None,
    mem_mib: int | None = None,
) -> list[str]:
    """Rewrite a captured QEMU argv for an isolated CoW worker overlay."""
    src_argv = list(template["argv"])
    staged_paths = list(dict.fromkeys([template.get("staged_dir_raw", ""), template.get("staged_dir", "")]))
    staged_paths = [p for p in staged_paths if p]
    wdir = str(Path(worker_dir).resolve())

    def _sub(arg: str) -> str:
        out = arg
        for sp in staged_paths:
            out = out.replace(sp, wdir)
        out = re.sub(r"(:127\.0\.0\.1:|\b127\.0\.0\.1:|::)22222(-:22\b)", rf"\g<1>{ssh_port}\2", out)
        out = out.replace(":22222-:22", f":{ssh_port}-:22")
        return out

    out: list[str] = []
    i = 0
    saw_name = False
    while i < len(src_argv):
        tok = src_argv[i]
        if tok == "-daemonize":
            i += 1
            continue
        if tok == "-pidfile" and i + 1 < len(src_argv):
            i += 2
            continue
        if tok == "-name" and i + 1 < len(src_argv):
            out.extend(["-name", worker_name])
            saw_name = True
            i += 2
            continue
        if tok == "-smp" and i + 1 < len(src_argv) and vcpus and vcpus > 0:
            out.extend(["-smp", str(vcpus)])
            i += 2
            continue
        if tok == "-m" and i + 1 < len(src_argv) and mem_mib and mem_mib > 0:
            cur_mib = _parse_mem_mib(src_argv[i + 1])
            target_mib = min(cur_mib, mem_mib) if cur_mib else mem_mib
            out.extend(["-m", f"{target_mib}M"])
            i += 2
            continue
        out.append(_sub(tok))
        i += 1

    if not saw_name:
        out.extend(["-name", worker_name])
    return out


def spawn_worker(
    template_json: str,
    *,
    worker_dir: str,
    worker_name: str,
    ssh_port: int,
    vcpus: int | None = None,
    mem_mib: int | None = None,
) -> int:
    template = json.loads(Path(template_json).read_text(encoding="utf-8"))
    argv = rewrite_qemu_argv(
        template,
        worker_dir=worker_dir,
        worker_name=worker_name,
        ssh_port=ssh_port,
        vcpus=vcpus,
        mem_mib=mem_mib,
    )
    env = os.environ.copy()
    env.update(template.get("env") or {})
    wdir = Path(worker_dir)
    wdir.mkdir(parents=True, exist_ok=True)
    log_path = wdir / "qemu.log"
    with log_path.open("wb") as log_fh:
        proc = subprocess.Popen(
            argv,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=log_fh,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
    (wdir / "vm.pid").write_text(f"{proc.pid}\n", encoding="utf-8")
    return proc.pid


def main() -> int:
    p = argparse.ArgumentParser(description="Blind multi-VM QEMU helper")
    sub = p.add_subparsers(dest="cmd", required=True)

    c_cap = sub.add_parser("capture-template")
    c_cap.add_argument("--vm-pid", type=int, required=True)
    c_cap.add_argument("--staged-dir", required=True)
    c_cap.add_argument("--out", required=True)

    c_sp = sub.add_parser("spawn-worker")
    c_sp.add_argument("--template", required=True)
    c_sp.add_argument("--worker-dir", required=True)
    c_sp.add_argument("--worker-name", required=True)
    c_sp.add_argument("--ssh-port", type=int, required=True)
    c_sp.add_argument("--vcpus", type=int, default=0)
    c_sp.add_argument("--mem-mib", type=int, default=0)

    args = p.parse_args()
    if args.cmd == "capture-template":
        info = capture_template(args.vm_pid, args.staged_dir, args.out)
        print(json.dumps({"qemu_pid": info["qemu_pid"], "argc": len(info["argv"])}))
        return 0
    if args.cmd == "spawn-worker":
        pid = spawn_worker(
            args.template,
            worker_dir=args.worker_dir,
            worker_name=args.worker_name,
            ssh_port=args.ssh_port,
            vcpus=args.vcpus or None,
            mem_mib=args.mem_mib or None,
        )
        print(pid)
        return 0
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
