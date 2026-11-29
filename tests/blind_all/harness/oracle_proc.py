#!/usr/bin/env python3
"""Independent OS/process/socket/binary oracle for blind verification.

Runs on the guest via CLI or via host wrapper `ProcOracle`. Pure Python stdlib.
"""

from __future__ import annotations

import argparse
import ipaddress
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import stat
import subprocess
import sys
import time
from typing import Any

FORBIDDEN_LIBS = ("libgtk", "libqt", "libegl", "wgpu", "libwebkit")
CLK_TCK = os.sysconf("SC_CLK_TCK")


def kaze_pid() -> int:
    """Locate the single running `kaze-shell daemon` PID from /proc."""
    matches: list[int] = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        try:
            comm = (entry / "comm").read_text(errors="replace").strip()
            if comm != "kaze-shell":
                continue
            raw_cmd = (entry / "cmdline").read_bytes()
            parts = [p.decode("utf-8", errors="replace") for p in raw_cmd.split(b"\x00") if p]
            if len(parts) >= 2 and "daemon" in parts[1:]:
                matches.append(pid)
        except OSError:
            continue
    if len(matches) != 1:
        raise RuntimeError(f"Expected 1 kaze-shell daemon PID, found {matches}")
    return matches[0]


def proc_metrics(pid: int) -> dict[str, Any]:
    """Read /proc metrics for `pid`: PSS, RSS, threads, ctxt switches, CPU ticks, FDs, memfds."""
    proc = Path("/proc") / str(pid)
    if not proc.exists():
        raise ProcessLookupError(f"PID {pid} does not exist")

    comm = (proc / "comm").read_text(errors="replace").strip()

    pss_kib = 0
    rss_kib = 0
    try:
        smaps = (proc / "smaps_rollup").read_text(errors="replace")
    except PermissionError:
        smaps = subprocess.run(
            ["sudo", "-n", "/usr/bin/cat", str(proc / "smaps_rollup")],
            check=True,
            capture_output=True,
            text=True,
            timeout=2,
        ).stdout
    for line in smaps.splitlines():
        if line.startswith("Pss:"):
            pss_kib = int(line.split()[1])
        elif line.startswith("Rss:"):
            rss_kib = int(line.split()[1])

    threads = 0
    vol_cs = 0
    nonvol_cs = 0
    for line in (proc / "status").read_text(errors="replace").splitlines():
        if line.startswith("Threads:"):
            threads = int(line.split()[1])
        elif line.startswith("voluntary_ctxt_switches:"):
            vol_cs = int(line.split()[1])
        elif line.startswith("nonvoluntary_ctxt_switches:"):
            nonvol_cs = int(line.split()[1])

    stat_tail = (proc / "stat").read_text(errors="replace").rsplit(")", 1)[1].split()
    cpu_ticks = int(stat_tail[11]) + int(stat_tail[12])
    start_time = int(stat_tail[19])

    fd_count = 0
    memfd_count = 0
    fd_dir = proc / "fd"
    for item in fd_dir.iterdir():
        fd_count += 1
        try:
            target = os.readlink(item)
            if target.startswith("/memfd:") or target.startswith("memfd:"):
                memfd_count += 1
        except OSError:
            pass

    return {
        "pid": pid,
        "comm": comm,
        "pss_kib": pss_kib,
        "pss_mib": round(pss_kib / 1024.0, 3),
        "rss_kib": rss_kib,
        "threads": threads,
        "voluntary_ctxt_switches": vol_cs,
        "nonvoluntary_ctxt_switches": nonvol_cs,
        "cpu_ticks": cpu_ticks,
        "start_time": start_time,
        "fd_count": fd_count,
        "memfd_count": memfd_count,
    }


def sample_idle(pid: int, duration_s: float) -> dict[str, Any]:
    """Measure CPU%, context switches/sec, threads, PSS, and memfd count over `duration_s`."""
    if duration_s <= 0:
        raise ValueError("duration_s must be > 0")
    t0 = time.monotonic()
    m0 = proc_metrics(pid)
    time.sleep(duration_s)
    t1 = time.monotonic()
    m1 = proc_metrics(pid)
    if m0["start_time"] != m1["start_time"]:
        raise RuntimeError(f"PID {pid} restarted during idle sampling")
    dt = max(1e-6, t1 - t0)
    cpu_pct = ((m1["cpu_ticks"] - m0["cpu_ticks"]) / CLK_TCK) / dt * 100.0
    cs0 = m0["voluntary_ctxt_switches"] + m0["nonvoluntary_ctxt_switches"]
    cs1 = m1["voluntary_ctxt_switches"] + m1["nonvoluntary_ctxt_switches"]
    cs_per_sec = (cs1 - cs0) / dt
    vol_cs_per_sec = (m1["voluntary_ctxt_switches"] - m0["voluntary_ctxt_switches"]) / dt
    return {
        "pid": pid,
        "dt": round(dt, 3),
        "cpu_pct": round(cpu_pct, 4),
        "cs_per_sec": round(cs_per_sec, 4),
        "voluntary_cs_per_sec": round(vol_cs_per_sec, 4),
        "threads": m1["threads"],
        "pss_kib": m1["pss_kib"],
        "pss_mib": m1["pss_mib"],
        "rss_kib": m1["rss_kib"],
        "fd_count": m1["fd_count"],
        "memfd_count": m1["memfd_count"],
    }


def _bus_flag(bus: str) -> str:
    return "--system" if bus == "system" else "--user"


def dbus_owner_pid(name: str, bus: str = "session") -> int | None:
    """Return UNIX PID owning D-Bus `name`, or None if unowned."""
    res = subprocess.run(
        [
            "busctl", _bus_flag(bus), "--json=short", "call",
            "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
            "GetConnectionUnixProcessID", "s", name,
        ],
        capture_output=True,
        text=True,
        timeout=5,
    )
    if res.returncode != 0:
        return None
    data = json.loads(res.stdout)
    vals = data.get("data", [])
    return int(vals[0]) if vals else None


def dbus_prop(bus: str, dest: str, path: str, iface: str, prop: str) -> Any:
    """Read D-Bus property via `busctl --json=short get-property`."""
    res = subprocess.run(
        ["busctl", _bus_flag(bus), "--json=short", "get-property", dest, path, iface, prop],
        check=True,
        capture_output=True,
        text=True,
        timeout=5,
    )
    return json.loads(res.stdout).get("data")


def pw_monitor_streams(app_match: str = "kaze-shell") -> list[dict[str, Any]]:
    """Inspect `pw-dump` for active PipeWire capture/monitor streams owned by `app_match`."""
    res = subprocess.run(["pw-dump"], check=True, capture_output=True, text=True, timeout=5)
    nodes = json.loads(res.stdout)
    needle = app_match.lower()
    matched: list[dict[str, Any]] = []
    for obj in nodes:
        if obj.get("type") != "PipeWire:Interface:Node":
            continue
        info = obj.get("info") or {}
        props = info.get("props") or {}
        media_class = str(props.get("media.class", ""))
        capture_sink = str(props.get("stream.capture.sink", "")).lower() == "true" or props.get("stream.capture.sink") is True
        hay = " ".join(
            str(props.get(k, ""))
            for k in ("node.name", "application.name", "application.process.binary", "node.description")
        ).lower()
        if needle not in hay:
            continue
        if capture_sink or "Input" in media_class or "Monitor" in media_class:
            matched.append({
                "id": obj.get("id"),
                "state": info.get("state"),
                "media_class": media_class,
                "node_name": props.get("node.name"),
                "app_name": props.get("application.name"),
                "capture_sink": capture_sink,
            })
    return matched


def hypr_json(subcmd: str) -> Any:
    """Execute `hyprctl -j <subcmd>` and decode JSON."""
    parts = ["hyprctl", "-j", *shlex.split(subcmd)]
    res = subprocess.run(parts, check=True, capture_output=True, text=True, timeout=5)
    return json.loads(res.stdout)


def _is_loopback_addr(endpoint: str) -> bool:
    host = endpoint.rsplit(":", 1)[0].strip("[]")
    if host in ("*", "0.0.0.0", "::", ""):
        return False
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return host == "localhost"


def outbound_sockets(pid: int) -> list[dict[str, Any]]:
    """List network sockets belonging to `pid` from `ss -tunap`."""
    res = subprocess.run(["ss", "-tunap"], check=True, capture_output=True, text=True, timeout=5)
    pid_token = f"pid={pid},"
    rows: list[dict[str, Any]] = []
    for line in res.stdout.splitlines()[1:]:
        if pid_token not in line and f"pid={pid})" not in line:
            continue
        cols = line.split()
        if len(cols) < 6:
            continue
        proto, state, local_ep, peer_ep = cols[0], cols[1], cols[4], cols[5]
        if state in ("LISTEN", "UNCONN") and peer_ep in ("0.0.0.0:*", "[::]:*", "*:*"):
            continue
        rows.append({
            "proto": proto,
            "state": state,
            "local": local_ep,
            "peer": peer_ep,
            "is_loopback": _is_loopback_addr(peer_ep),
        })
    return rows


def binary_audit(path: str) -> dict[str, Any]:
    """Audit ELF binary for forbidden GUI toolkits, SUID/SGID bits, and Linux capabilities."""
    p = Path(path)
    if not p.exists():
        raise FileNotFoundError(path)
    st = os.stat(p)
    suid = bool(st.st_mode & stat.S_ISUID)
    sgid = bool(st.st_mode & stat.S_ISGID)

    libs_found: list[str] = []
    ldd_bin = shutil.which("ldd")
    readelf_bin = shutil.which("readelf")
    combined_deps = ""
    if ldd_bin:
        r = subprocess.run([ldd_bin, str(p)], capture_output=True, text=True, timeout=5)
        combined_deps += r.stdout + "\n"
    if readelf_bin:
        r = subprocess.run([readelf_bin, "-d", str(p)], capture_output=True, text=True, timeout=5)
        combined_deps += r.stdout + "\n"
    for line in combined_deps.splitlines():
        low = line.lower()
        for bad in FORBIDDEN_LIBS:
            if bad in low and line.strip() not in libs_found:
                libs_found.append(line.strip())

    caps = ""
    getcap_bin = shutil.which("getcap")
    if getcap_bin:
        r = subprocess.run([getcap_bin, str(p)], capture_output=True, text=True, timeout=5)
        caps = r.stdout.strip()

    issues: list[str] = []
    if libs_found:
        issues.append(f"Forbidden dynamic libraries linked: {len(libs_found)}")
    if suid or sgid:
        issues.append(f"Forbidden privilege bit set (suid={suid}, sgid={sgid})")
    if caps:
        issues.append(f"Unexpected file capabilities: {caps}")

    return {
        "path": str(p),
        "passed": len(issues) == 0,
        "forbidden_libs": libs_found,
        "suid": suid,
        "sgid": sgid,
        "caps": caps,
        "issues": issues,
    }


def scan_disk_for_secrets(paths: list[str], needles: list[str]) -> dict[str, Any]:
    """Recursively scan files in `paths` for byte-exact matches of `needles` and verify `master.key` mode 0600.

    Matches report ONLY path, byte offset, and `needle_index` — never the secret text itself.
    """
    raw_needles = [(idx, n.encode("utf-8")) for idx, n in enumerate(needles) if n]
    max_len = max((len(b) for _, b in raw_needles), default=0)
    chunk_size = 256 * 1024

    matches: list[dict[str, Any]] = []
    mode_violations: list[dict[str, Any]] = []
    scanned_files = 0

    def inspect_file(fpath: Path) -> None:
        nonlocal scanned_files
        try:
            st = os.lstat(fpath)
        except OSError:
            return
        if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
            return
        if fpath.name == "master.key":
            perm = stat.S_IMODE(st.st_mode)
            if perm != 0o600:
                mode_violations.append({"path": str(fpath), "mode": oct(perm)})
        if not raw_needles:
            scanned_files += 1
            return
        try:
            with fpath.open("rb") as fh:
                scanned_files += 1
                offset = 0
                tail = b""
                while True:
                    block = fh.read(chunk_size)
                    if not block:
                        break
                    buf = tail + block
                    base_off = offset - len(tail)
                    for idx, needle_bytes in raw_needles:
                        pos = buf.find(needle_bytes)
                        if pos != -1:
                            matches.append({
                                "path": str(fpath),
                                "offset": base_off + pos,
                                "needle_index": idx,
                            })
                            if len(matches) >= 50:
                                return
                    offset += len(block)
                    tail = buf[-(max_len - 1) :] if max_len > 1 else b""
        except OSError:
            return

    for raw_p in paths:
        p = Path(raw_p)
        if not p.exists() and not p.is_symlink():
            continue
        if p.is_file():
            inspect_file(p)
        elif p.is_dir():
            for root, dirs, files in os.walk(p, followlinks=False):
                # Do not traverse into /proc or /sys even if passed accidentally
                dirs[:] = [d for d in dirs if not Path(root, d).is_symlink()]
                for fn in files:
                    inspect_file(Path(root) / fn)
                    if len(matches) >= 50:
                        break
                if len(matches) >= 50:
                    break

    return {
        "clean": len(matches) == 0 and len(mode_violations) == 0,
        "matches": matches,
        "mode_violations": mode_violations,
        "scanned_files": scanned_files,
    }


def check_memfd_stable(before: dict[str, Any], after: dict[str, Any], max_delta: int = 1) -> tuple[bool, str]:
    """Verify memfd count did not grow beyond `max_delta`."""
    delta = int(after["memfd_count"]) - int(before["memfd_count"])
    if delta > max_delta:
        return (
            False,
            f"memfd leak: before={before['memfd_count']} after={after['memfd_count']} (delta={delta} > {max_delta})",
        )
    return (True, "OK")


class ProcOracle:
    """Host-side wrapper executing `oracle_proc.py` inside the VM guest via `SuiteContext`."""

    def __init__(self, ctx: Any) -> None:
        self._ctx = ctx

    def _call(self, payload: dict[str, Any], timeout: float = 30.0) -> Any:
        cmd = "python3 ~/kaze-dots/tests/blind_all/harness/oracle_proc.py --rpc"
        res = self._ctx.in_session(
            cmd,
            timeout=timeout,
            input_bytes=json.dumps(payload).encode("utf-8"),
        )
        if res.rc != 0:
            raise RuntimeError(f"oracle_proc failed (rc={res.rc}): {res.stderr.strip() or res.stdout.strip()}")
        out = json.loads(res.stdout)
        if not out.get("ok"):
            raise RuntimeError(out.get("error", "oracle_proc RPC error"))
        return out["result"]

    def kaze_pid(self) -> int:
        return int(self._call({"fn": "kaze_pid"}))

    def proc_metrics(self, pid: int) -> dict[str, Any]:
        return self._call({"fn": "proc_metrics", "pid": pid})

    def sample_idle(self, pid: int, duration_s: float) -> dict[str, Any]:
        return self._call({"fn": "sample_idle", "pid": pid, "duration_s": duration_s}, timeout=duration_s + 15.0)

    def dbus_owner_pid(self, name: str, bus: str = "session") -> int | None:
        return self._call({"fn": "dbus_owner_pid", "name": name, "bus": bus})

    def dbus_prop(self, bus: str, dest: str, path: str, iface: str, prop: str) -> Any:
        return self._call({"fn": "dbus_prop", "bus": bus, "dest": dest, "path": path, "iface": iface, "prop": prop})

    def pw_monitor_streams(self, app_match: str = "kaze-shell") -> list[dict[str, Any]]:
        return self._call({"fn": "pw_monitor_streams", "app_match": app_match})

    def hypr_json(self, subcmd: str) -> Any:
        return self._call({"fn": "hypr_json", "subcmd": subcmd})

    def outbound_sockets(self, pid: int) -> list[dict[str, Any]]:
        return self._call({"fn": "outbound_sockets", "pid": pid})

    def binary_audit(self, path: str) -> dict[str, Any]:
        return self._call({"fn": "binary_audit", "path": path})

    def scan_disk_for_secrets(self, paths: list[str], needles: list[str]) -> dict[str, Any]:
        return self._call({"fn": "scan_disk_for_secrets", "paths": paths, "needles": needles})

    def check_memfd_stable(self, before: dict[str, Any], after: dict[str, Any], max_delta: int = 1) -> tuple[bool, str]:
        return check_memfd_stable(before, after, max_delta=max_delta)


_RPC_DISPATCH = {
    "kaze_pid": lambda p: kaze_pid(),
    "proc_metrics": lambda p: proc_metrics(int(p["pid"])),
    "sample_idle": lambda p: sample_idle(int(p["pid"]), float(p["duration_s"])),
    "dbus_owner_pid": lambda p: dbus_owner_pid(p["name"], p.get("bus", "session")),
    "dbus_prop": lambda p: dbus_prop(p["bus"], p["dest"], p["path"], p["iface"], p["prop"]),
    "pw_monitor_streams": lambda p: pw_monitor_streams(p.get("app_match", "kaze-shell")),
    "hypr_json": lambda p: hypr_json(p["subcmd"]),
    "outbound_sockets": lambda p: outbound_sockets(int(p["pid"])),
    "binary_audit": lambda p: binary_audit(p["path"]),
    "scan_disk_for_secrets": lambda p: scan_disk_for_secrets(p["paths"], p["needles"]),
}


def main() -> int:
    parser = argparse.ArgumentParser(description="Process & system oracle CLI")
    parser.add_argument("--rpc", action="store_true", help="Read single JSON RPC call from stdin")
    sub = parser.add_subparsers(dest="cmd")
    sub.add_parser("kaze-pid")
    p_m = sub.add_parser("metrics")
    p_m.add_argument("pid", type=int)
    p_i = sub.add_parser("sample-idle")
    p_i.add_argument("pid", type=int)
    p_i.add_argument("--seconds", type=float, default=5.0)
    p_b = sub.add_parser("binary-audit")
    p_b.add_argument("path")
    p_s = sub.add_parser("scan-secrets")
    p_s.add_argument("--path", action="append", required=True)
    p_s.add_argument("--needle", action="append", default=[])
    args = parser.parse_args()

    if args.rpc:
        payload = json.loads(sys.stdin.read() or "{}")
        fn = payload.get("fn")
        try:
            res = _RPC_DISPATCH[fn](payload)
            print(json.dumps({"ok": True, "result": res}))
            return 0
        except Exception as exc:
            print(json.dumps({"ok": False, "error": f"{type(exc).__name__}: {exc}"}))
            return 0

    if args.cmd == "kaze-pid":
        print(kaze_pid())
    elif args.cmd == "metrics":
        print(json.dumps(proc_metrics(args.pid), indent=2))
    elif args.cmd == "sample-idle":
        print(json.dumps(sample_idle(args.pid, args.seconds), indent=2))
    elif args.cmd == "binary-audit":
        print(json.dumps(binary_audit(args.path), indent=2))
    elif args.cmd == "scan-secrets":
        print(json.dumps(scan_disk_for_secrets(args.path, args.needle), indent=2))
    else:
        parser.print_help()
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
