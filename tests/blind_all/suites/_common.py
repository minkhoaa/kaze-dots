#!/usr/bin/env python3
"""Shared host+guest helpers for blind verification suites (M1 & Wave 1).

Can be imported by suite modules on the host OR executed as a guest CLI helper
via `python3 ~/kaze-dots/tests/blind_all/suites/_common.py <subcmd> ...`.
"""

from __future__ import annotations

import argparse
import array
import base64
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import selectors
import shlex
import shutil
import signal
import socket
import struct
import subprocess
import sys
import time
from typing import Any, Callable

BLIND_ROOT = Path(__file__).resolve().parent.parent
if str(BLIND_ROOT) not in sys.path:
    sys.path.insert(0, str(BLIND_ROOT))


# ---------------------------------------------------------------------------
# Generic polling & contract helpers (Host-side)
# ---------------------------------------------------------------------------


def wait_until(
    pred: Callable[[], Any],
    timeout: float = 5.0,
    interval: float = 0.05,
    desc: str = "condition",
) -> Any:
    deadline = time.monotonic() + timeout
    last_exc: Exception | None = None
    while time.monotonic() < deadline:
        try:
            val = pred()
            if val:
                return val
        except Exception as exc:
            last_exc = exc
        time.sleep(interval)
    extra = f" (last error: {type(last_exc).__name__}: {last_exc})" if last_exc else ""
    raise AssertionError(f"Timed out waiting for {desc}{extra}")


def get_help_text(ctx: Any, key: str = "help", subcmd: list[str] | None = None) -> str:
    snap = getattr(ctx, "cli_snapshot", None) or {}
    entry = snap.get(key)
    if isinstance(entry, dict) and (entry.get("stdout") or entry.get("stderr")):
        return f"{entry.get('stdout', '')}\n{entry.get('stderr', '')}"
    args = subcmd if subcmd is not None else ["--help"]
    res = ctx.kaze(args, timeout=10.0)
    return f"{res.stdout}\n{res.stderr}"


def require_cli_contract(
    ctx: Any,
    tokens: list[str],
    *,
    key: str = "help",
    subcmd: list[str] | None = None,
) -> str:
    """Fail immediately with Contract Violation if a required command/flag is absent in --help."""
    txt = get_help_text(ctx, key=key, subcmd=subcmd)
    if key != "help":
        txt = f"{txt}\n{get_help_text(ctx, key='help')}"
    for tok in tokens:
        if tok not in txt:
            raise AssertionError(f"Contract Violation: required CLI token '{tok}' missing from --help")
    return txt


# ---------------------------------------------------------------------------
# Guest filesystem, daemon & Hyprland helpers
# ---------------------------------------------------------------------------


def _gq(guest_path: str) -> str:
    """Quote a guest path while allowing leading `~` / `~/` expansion."""
    if guest_path == "~":
        return '"$HOME"'
    if guest_path.startswith("~/"):
        return '"$HOME/"' + shlex.quote(guest_path[2:])
    return shlex.quote(guest_path)


def read_guest_file(ctx: Any, guest_path: str) -> str:
    res = ctx.guest_exec(f"bash -lc {shlex.quote('cat ' + _gq(guest_path))}", timeout=10.0)
    if res.rc != 0:
        raise FileNotFoundError(f"Cannot read guest file {guest_path}: {res.stderr.strip()}")
    return res.stdout


def write_guest_file(ctx: Any, guest_path: str, content: str, mode: str | None = None) -> None:
    qp = _gq(guest_path)
    cmd = f'p={qp}; mkdir -p "$(dirname "$p")" && cat > "$p"'
    if mode:
        cmd += f' && chmod {shlex.quote(mode)} "$p"'
    res = ctx.guest_exec(f"bash -lc {shlex.quote(cmd)}", timeout=15.0, input_bytes=content.encode("utf-8"))
    if res.rc != 0:
        raise RuntimeError(f"write_guest_file failed: {res.stderr.strip()}")


def guest_sha256(ctx: Any, guest_path: str) -> str:
    res = ctx.guest_exec(f"bash -lc {shlex.quote('sha256sum ' + _gq(guest_path))}", timeout=10.0)
    if res.rc != 0:
        raise FileNotFoundError(f"sha256sum failed for {guest_path}")
    return res.stdout.split()[0]


def guest_file_exists(ctx: Any, guest_path: str) -> bool:
    return ctx.guest_exec(f"bash -lc {shlex.quote('test -e ' + _gq(guest_path))}", timeout=5.0).rc == 0


def wait_for_guest_json(ctx: Any, guest_path: str, timeout: float = 6.0) -> dict[str, Any]:
    def _read() -> dict[str, Any] | None:
        res = ctx.guest_exec(f"bash -lc {shlex.quote('cat ' + _gq(guest_path) + ' 2>/dev/null || true')}", timeout=5.0)
        raw = res.stdout.strip()
        if not raw:
            return None
        try:
            data = json.loads(raw)
            return data if isinstance(data, dict) else None
        except json.JSONDecodeError:
            return None

    return wait_until(_read, timeout=timeout, interval=0.05, desc=f"JSON file {guest_path}")


def stop_daemon_service(ctx: Any) -> None:
    ctx.in_session("systemctl --user stop kaze-shell.service 2>/dev/null || true", timeout=10.0)
    try:
        pid = ctx.proc.kaze_pid()
        ctx.in_session(f"kill -TERM {pid} 2>/dev/null || true", timeout=5.0)
    except Exception:
        pass
    def _gone() -> bool:
        try:
            ctx.proc.kaze_pid()
            return False
        except Exception:
            return True

    wait_until(_gone, timeout=5.0, interval=0.1, desc="kaze-shell daemon stop")


def wait_layer(
    ctx: Any,
    pred: Callable[[], Any],
    *,
    timeout: float = 5.0,
    interval: float = 0.05,
    desc: str = "layer",
    monitor: str | None = None,
) -> Any:
    """Wait for a layer condition and include observed `hypr_layers` on timeout."""
    try:
        return wait_until(pred, timeout=timeout, interval=interval, desc=desc)
    except AssertionError as exc:
        try:
            observed = hypr_layers(ctx, monitor=monitor)
        except Exception as layer_exc:
            observed = f"<hypr_layers error: {layer_exc}>"
        raise AssertionError(f"{exc}; observed hypr_layers={observed!r}") from exc


def ensure_daemon(ctx: Any, timeout: float = 12.0) -> int:
    try:
        pid = ctx.proc.kaze_pid()
        if ctx.kaze_msg(["ping"], timeout=3.0).rc == 0:
            return pid
    except Exception:
        pass

    res = ctx.in_session("systemctl --user restart kaze-shell.service", timeout=15.0)
    if res.rc != 0:
        ctx.start_guest_bg("kaze-shell daemon", "kaze_daemon_fallback", in_session=True)

    def _ready() -> int | None:
        try:
            pid = ctx.proc.kaze_pid()
            if ctx.kaze_msg(["ping"], timeout=2.0).rc == 0:
                return pid
        except Exception:
            return None
        return None

    return int(wait_until(_ready, timeout=timeout, interval=0.15, desc="kaze-shell daemon ready"))


def restart_daemon(ctx: Any, timeout: float = 12.0) -> int:
    stop_daemon_service(ctx)
    return ensure_daemon(ctx, timeout=timeout)


def hypr_monitors(ctx: Any) -> list[dict[str, Any]]:
    data = ctx.proc.hypr_json("monitors")
    return list(data) if isinstance(data, list) else []


def hypr_clients(ctx: Any) -> list[dict[str, Any]]:
    data = ctx.proc.hypr_json("clients")
    return list(data) if isinstance(data, list) else []


def hypr_activeworkspace(ctx: Any) -> dict[str, Any]:
    data = ctx.proc.hypr_json("activeworkspace")
    return dict(data) if isinstance(data, dict) else {}


def hypr_layers(ctx: Any, monitor: str | None = None) -> list[dict[str, Any]]:
    raw = ctx.proc.hypr_json("layers")
    out: list[dict[str, Any]] = []
    if not isinstance(raw, dict):
        return out
    for mon_name, mon_info in raw.items():
        if monitor and mon_name != monitor:
            continue
        levels = (mon_info or {}).get("levels") or {}
        items = levels.items() if isinstance(levels, dict) else enumerate(levels)
        for lvl, arr in items:
            for item in arr or []:
                if not isinstance(item, dict):
                    continue
                out.append({
                    "monitor": mon_name,
                    "level": int(lvl),
                    "x": int(item.get("x", 0)),
                    "y": int(item.get("y", 0)),
                    "w": int(item.get("w", 0)),
                    "h": int(item.get("h", 0)),
                    "namespace": str(item.get("namespace", "")),
                    "address": str(item.get("address", "")),
                    "pid": int(item.get("pid", 0)),
                })
    return out


def find_layers(ctx: Any, *needles: str, monitor: str | None = None) -> list[dict[str, Any]]:
    low_needles = [n.lower() for n in needles]
    res: list[dict[str, Any]] = []
    for lay in hypr_layers(ctx, monitor=monitor):
        ns = lay["namespace"].lower()
        if any(nd in ns for nd in low_needles):
            res.append(lay)
    return res


def find_bar_layer(ctx: Any, monitor: str = "Virtual-1") -> dict[str, Any] | None:
    for lay in hypr_layers(ctx, monitor=monitor):
        ns = lay["namespace"].lower()
        if "bar" in ns or (lay["w"] > 0 and lay["h"] > 0 and "kaze" in ns and "island" not in ns and "notify" not in ns and "osd" not in ns and "wallpaper" not in ns):
            return lay
    return None


def hypr_set_monitor(ctx: Any, monitor_rule: str, *, check: bool = True, timeout: float = 6.0) -> Any:
    """Apply a monitor rule (`NAME,MODE,POS,SCALE[,transform,T]`) via Hyprland Lua `hl.monitor` (or `keyword`)."""
    parts = [p.strip() for p in monitor_rule.split(",") if p.strip()]
    if len(parts) >= 4:
        fields = [
            f"output = {json.dumps(parts[0])}",
            f"mode = {json.dumps(parts[1])}",
            f"position = {json.dumps(parts[2])}",
            f"scale = {parts[3]}",
        ]
        i = 4
        while i + 1 < len(parts):
            k, v = parts[i], parts[i + 1]
            if k == "transform":
                fields.append(f"transform = {int(v)}")
            i += 2
        lua_expr = f"hl.monitor({{ {', '.join(fields)} }})"
        res = ctx.in_session(f"hyprctl eval {shlex.quote(lua_expr)}", timeout=timeout)
        if res.rc == 0 and "unknown request" not in res.stdout.lower() and not res.stdout.lower().startswith("error:"):
            return res
    res = ctx.in_session(f"hyprctl keyword monitor {shlex.quote(monitor_rule)}", timeout=timeout)
    if check and (res.rc != 0 or "unknown request" in res.stdout.lower()):
        raise RuntimeError(f"hypr_set_monitor failed for {monitor_rule!r}: rc={res.rc} out={res.stdout.strip()} err={res.stderr.strip()}")
    return res


def create_headless_output(ctx: Any, name: str = "kaze-share", monitor_rule: str | None = None) -> None:
    if monitor_rule:
        # Keep Virtual-1 anchored at 0x0 so a cached or explicit secondary monitor rule
        # cannot cause Hyprland auto-placement to relocate Virtual-1 (e.g. to x=3200).
        hypr_set_monitor(ctx, "Virtual-1,1920x1080@60,0x0,1", check=False, timeout=6.0)
    ctx.in_session(f"hyprctl output create headless {shlex.quote(name)}", timeout=8.0, check=True)
    wait_until(
        lambda: any(m.get("name") == name for m in hypr_monitors(ctx)),
        timeout=5.0,
        desc=f"headless output {name}",
    )
    if monitor_rule:
        hypr_set_monitor(ctx, monitor_rule, check=True, timeout=6.0)
        v1 = next((m for m in hypr_monitors(ctx) if m.get("name") == "Virtual-1"), None)
        if v1 and (v1.get("x", 0) != 0 or v1.get("y", 0) != 0):
            hypr_set_monitor(ctx, "Virtual-1,1920x1080@60,0x0,1", check=False, timeout=6.0)


def remove_headless_output(ctx: Any, name: str = "kaze-share") -> None:
    if any(m.get("name") == name for m in hypr_monitors(ctx)):
        ctx.in_session(f"hyprctl output remove {shlex.quote(name)} 2>/dev/null || true", timeout=8.0)
        wait_until(
            lambda: not any(m.get("name") == name for m in hypr_monitors(ctx)),
            timeout=5.0,
            desc=f"remove output {name}",
        )
        v1 = next((m for m in hypr_monitors(ctx) if m.get("name") == "Virtual-1"), None)
        if v1 and (v1.get("x", 0) != 0 or v1.get("y", 0) != 0):
            restore_primary_monitor(ctx)


def hypr_dispatch(ctx: Any, name: str, *args: str, check: bool = False, timeout: float = 5.0) -> Any:
    """Run `hyprctl dispatch`, falling back to Lua `hl.dispatch(hl.dsp.*)` if Hyprland requires Lua IPC."""
    joined = " ".join(str(a) for a in args if str(a) != "")
    cmd = f"hyprctl dispatch {name} {joined}".strip()
    res = ctx.in_session(cmd, timeout=timeout)
    if res.rc != 0 and "hl.dispatch" in f"{res.stdout}\n{res.stderr}":
        lua_expr = None
        if name == "workspace" and len(args) == 1:
            ws_lit = str(int(args[0])) if str(args[0]).isdigit() else json.dumps(str(args[0]))
            lua_expr = f"hl.dispatch(hl.dsp.focus({{ workspace = {ws_lit} }}))"
        elif name == "togglefloating" and len(args) == 1:
            lua_expr = f"hl.dispatch(hl.dsp.window.float({{ action = 'toggle', window = {json.dumps(str(args[0]))} }}))"
        elif name == "resizewindowpixel":
            m = re.match(r"exact\s+(-?\d+)\s+(-?\d+)\s*,\s*(.+)$", joined)
            if m:
                lua_expr = (
                    f"hl.dispatch(hl.dsp.window.resize({{ x = {int(m.group(1))}, y = {int(m.group(2))}, "
                    f"relative = false, window = {json.dumps(m.group(3).strip())} }}))"
                )
        elif name == "movewindowpixel":
            m = re.match(r"exact\s+(-?\d+)\s+(-?\d+)\s*,\s*(.+)$", joined)
            if m:
                lua_expr = (
                    f"hl.dispatch(hl.dsp.window.move({{ x = {int(m.group(1))}, y = {int(m.group(2))}, "
                    f"relative = false, window = {json.dumps(m.group(3).strip())} }}))"
                )
        if lua_expr:
            res = ctx.in_session(f"hyprctl eval {shlex.quote(lua_expr)}", timeout=timeout)
        if res.rc != 0:
            raw_cmd = f"{name} {joined}".strip()
            res = ctx.in_session(
                f"hyprctl eval {shlex.quote(f'hl.dispatch(hl.dsp.exec_raw({json.dumps(raw_cmd)}))')}",
                timeout=timeout,
            )
    if check and res.rc != 0:
        raise RuntimeError(f"hyprctl failed (rc={res.rc}) for `{cmd}`: {res.stderr.strip() or res.stdout.strip()}")
    return res


def restore_primary_monitor(ctx: Any) -> None:
    try:
        cur_tr = next((m.get("transform", 0) for m in hypr_monitors(ctx) if m.get("name") == "Virtual-1"), 0)
    except Exception:
        cur_tr = 0
    if cur_tr:
        hypr_set_monitor(ctx, "Virtual-1,1920x1080@60,0x0,1.25,transform,0", check=False, timeout=8.0)
        time.sleep(0.15)
    hypr_set_monitor(ctx, "Virtual-1,1920x1080@60,0x0,1,transform,0", check=False, timeout=8.0)
    time.sleep(0.25)
    hypr_dispatch(ctx, "workspace", "1", check=False, timeout=5.0)


def inspect_json(ctx: Any) -> dict[str, Any]:
    res = ctx.kaze(["inspect"], timeout=10.0)
    if res.rc != 0:
        raise RuntimeError(f"kaze-shell inspect failed rc={res.rc}: {res.stderr.strip()}")
    return json.loads(res.stdout)


# ---------------------------------------------------------------------------
# Visual diff & color box discovery helpers
# ---------------------------------------------------------------------------


def tmp_cap(ctx: Any, name: str) -> str:
    p = Path(ctx.tmp_captures_dir) / f"{name}_{ctx.session_nonce}_{int(time.time() * 1000)}.png"
    p.parent.mkdir(parents=True, exist_ok=True)
    return str(p)


def find_diff_bbox(
    png_a: str | Path,
    png_b: str | Path,
    box: tuple[int, int, int, int] | None = None,
    threshold: int = 8,
) -> tuple[int, int, int, int] | None:
    """Return tight `(x, y, w, h)` of all differing pixels between two PNGs."""
    from harness.oracle_visual import decode_png

    wa, ha, pa = decode_png(png_a)
    wb, hb, pb = decode_png(png_b)
    if (wa, ha) != (wb, hb):
        return None
    x0, y0, x1, y1 = (0, 0, wa, ha)
    if box is not None:
        bx, by, bw, bh = box
        x0 = max(0, min(wa, int(bx)))
        y0 = max(0, min(ha, int(by)))
        x1 = max(x0, min(wa, int(bx + bw)))
        y1 = max(y0, min(ha, int(by + bh)))
    min_x, min_y = x1, y1
    max_x, max_y = -1, -1
    for y in range(y0, y1):
        row = y * wa
        for x in range(x0, x1):
            r1, g1, b1 = pa[row + x]
            r2, g2, b2 = pb[row + x]
            if abs(r1 - r2) > threshold or abs(g1 - g2) > threshold or abs(b1 - b2) > threshold:
                if x < min_x:
                    min_x = x
                if x > max_x:
                    max_x = x
                if y < min_y:
                    min_y = y
                if y > max_y:
                    max_y = y
    if max_x < min_x or max_y < min_y:
        return None
    return (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)


def find_diff_clusters_y(
    png_a: str | Path,
    png_b: str | Path,
    box: tuple[int, int, int, int] | None = None,
    threshold: int = 8,
    min_gap: int = 4,
) -> list[tuple[int, int, int, int]]:
    """Split differing pixels along Y into disjoint bounding boxes (e.g. old vs new workspace button)."""
    from harness.oracle_visual import decode_png

    wa, ha, pa = decode_png(png_a)
    wb, hb, pb = decode_png(png_b)
    if (wa, ha) != (wb, hb):
        return []
    x0, y0, x1, y1 = (0, 0, wa, ha)
    if box is not None:
        bx, by, bw, bh = box
        x0 = max(0, min(wa, int(bx)))
        y0 = max(0, min(ha, int(by)))
        x1 = max(x0, min(wa, int(bx + bw)))
        y1 = max(y0, min(ha, int(by + bh)))

    row_ranges: dict[int, tuple[int, int]] = {}
    for y in range(y0, y1):
        row = y * wa
        rx0, rx1 = x1, -1
        for x in range(x0, x1):
            r1, g1, b1 = pa[row + x]
            r2, g2, b2 = pb[row + x]
            if abs(r1 - r2) > threshold or abs(g1 - g2) > threshold or abs(b1 - b2) > threshold:
                if x < rx0:
                    rx0 = x
                if x > rx1:
                    rx1 = x
        if rx1 >= rx0:
            row_ranges[y] = (rx0, rx1)

    if not row_ranges:
        return []
    clusters: list[tuple[int, int, int, int]] = []
    ys = sorted(row_ranges)
    c_y0 = c_y1 = ys[0]
    c_x0, c_x1 = row_ranges[ys[0]]
    for y in ys[1:]:
        rx0, rx1 = row_ranges[y]
        if y - c_y1 <= min_gap:
            c_y1 = y
            c_x0 = min(c_x0, rx0)
            c_x1 = max(c_x1, rx1)
        else:
            clusters.append((c_x0, c_y0, c_x1 - c_x0 + 1, c_y1 - c_y0 + 1))
            c_y0 = c_y1 = y
            c_x0, c_x1 = rx0, rx1
    clusters.append((c_x0, c_y0, c_x1 - c_x0 + 1, c_y1 - c_y0 + 1))
    return clusters


def find_dominant_color_box(
    png: str | Path,
    channel: str,
    box: tuple[int, int, int, int] | None = None,
    win: int = 8,
) -> tuple[int, int, int, int] | None:
    """Locate a small `win x win` window maximizing red/green/blue dominance."""
    from harness.oracle_visual import decode_png

    w, h, px = decode_png(png)
    x0, y0, x1, y1 = (0, 0, w, h)
    if box is not None:
        bx, by, bw, bh = box
        x0 = max(0, min(w, int(bx)))
        y0 = max(0, min(h, int(by)))
        x1 = max(x0, min(w, int(bx + bw)))
        y1 = max(y0, min(h, int(by + bh)))
    if x1 - x0 < win or y1 - y0 < win:
        return (x0, y0, max(1, x1 - x0), max(1, y1 - y0))

    best_score = -1e9
    best_box = None
    step = max(1, win // 2)
    for y in range(y0, y1 - win + 1, step):
        for x in range(x0, x1 - win + 1, step):
            sr = sg = sb = 0
            for dy in range(win):
                row = (y + dy) * w
                for dx in range(win):
                    r, g, b = px[row + x + dx]
                    sr += r
                    sg += g
                    sb += b
            n = win * win
            mr, mg, mb = sr / n, sg / n, sb / n
            if channel == "red":
                score = mr - max(mg, mb)
            elif channel == "green":
                score = mg - max(mr, mb)
            else:
                score = mb - max(mr, mg)
            if score > best_score:
                best_score = score
                best_box = (x, y, win, win)
    return best_box


# ---------------------------------------------------------------------------
# Guest clipboard & PAM helpers (Host-side wrappers)
# ---------------------------------------------------------------------------


def set_throwaway_pam_password(ctx: Any) -> str:
    pw = f"Kz{ctx.session_nonce}9a"
    ctx.register_secret(pw)
    res = ctx.guest_exec(
        f"printf 'bench:%s\\n' {shlex.quote(pw)} | sudo -n chpasswd",
        timeout=10.0,
    )
    if res.rc != 0:
        raise RuntimeError(f"Failed setting throwaway guest PAM password: {res.stderr.strip()}")
    return pw


def clip_set_bytes(
    ctx: Any,
    payload: bytes,
    mime: str = "text/plain;charset=utf-8",
    extra_mimes: dict[str, bytes] | None = None,
    hold_secs: float = 0.8,
) -> None:
    offers = {mime: base64.b64encode(payload).decode("ascii")}
    for k, v in (extra_mimes or {}).items():
        offers[k] = base64.b64encode(v).decode("ascii")
    spec_b64 = base64.b64encode(json.dumps(offers).encode("utf-8")).decode("ascii")
    res = ctx.guest_python(
        "suites/_common.py",
        ["clip-serve", "--spec-b64", spec_b64, "--hold-secs", str(hold_secs)],
        timeout=max(10.0, hold_secs + 5.0),
    )
    if res.rc != 0:
        raise RuntimeError(f"clip_set_bytes failed rc={res.rc}: {res.stderr.strip()}")


def clip_start_bg(
    ctx: Any,
    payload: bytes,
    mime: str = "text/plain;charset=utf-8",
    extra_mimes: dict[str, bytes] | None = None,
    name: str = "clip_src",
) -> Any:
    offers = {mime: base64.b64encode(payload).decode("ascii")}
    for k, v in (extra_mimes or {}).items():
        offers[k] = base64.b64encode(v).decode("ascii")
    spec_b64 = base64.b64encode(json.dumps(offers).encode("utf-8")).decode("ascii")
    ready = f"/tmp/kaze-blind-clipready-{ctx.session_nonce}-{int(time.time() * 1000)}.json"
    cmd = (
        f"python3 {ctx.guest_repo}/tests/blind_all/suites/_common.py "
        f"clip-serve --spec-b64 {shlex.quote(spec_b64)} --hold-secs 60 --ready-file {shlex.quote(ready)}"
    )
    proc = ctx.start_guest_bg(cmd, name=name, in_session=True)
    wait_for_guest_json(ctx, ready, timeout=5.0)
    return proc


def clip_get_bytes(ctx: Any, mime: str = "text/plain;charset=utf-8") -> bytes:
    res = ctx.guest_python(
        "suites/_common.py",
        ["clip-get", "--mime", mime],
        timeout=10.0,
    )
    if res.rc != 0:
        raise RuntimeError(f"clip_get_bytes failed rc={res.rc}: {res.stderr.strip()}")
    info = json.loads(res.stdout)
    return base64.b64decode(info["b64"])


def guest_dbus_rpc(ctx: Any, op: str, params: dict[str, Any] | None = None, timeout: float = 15.0) -> Any:
    payload = json.dumps({"op": op, **(params or {})}).encode("utf-8")
    res = ctx.in_session(
        f"python3 {ctx.guest_repo}/tests/blind_all/suites/_common.py dbus-rpc",
        timeout=timeout,
        input_bytes=payload,
    )
    if res.rc != 0:
        raise RuntimeError(f"guest_dbus_rpc({op}) failed rc={res.rc}: {res.stderr.strip()}")
    out = json.loads(res.stdout)
    if not out.get("ok"):
        raise RuntimeError(out.get("error", f"dbus-rpc error in {op}"))
    return out["result"]


def launch_probe(
    ctx: Any,
    color: str = "#E61919",
    app_id: str = "kaze-probe",
    w: int = 360,
    h: int = 360,
    *,
    fullscreen: bool = False,
    title: str = "Kaze Click Probe",
    floating_rect: tuple[int, int, int, int] | None = None,
) -> tuple[Any, dict[str, Any], str, str]:
    """Launch `click_probe_win.py` in guest session and wait for its Hyprland client."""
    log_f = f"/tmp/kaze-probe-{app_id}-{ctx.session_nonce}.jsonl"
    rd_f = f"/tmp/kaze-probe-{app_id}-{ctx.session_nonce}.ready"
    fs_flag = " --fullscreen" if fullscreen else ""
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/click_probe_win.py "
        f"--width {int(w)} --height {int(h)} --color {shlex.quote(color)} "
        f"--app-id {shlex.quote(app_id)} --title {shlex.quote(title)} "
        f"--log {shlex.quote(log_f)} --ready-file {shlex.quote(rd_f)}{fs_flag}",
        f"probe_{app_id}",
        in_session=True,
    )
    wait_for_guest_json(ctx, rd_f, timeout=6.0)
    cli = wait_until(
        lambda: next(
            (c for c in hypr_clients(ctx) if c.get("class") == app_id or c.get("initialClass") == app_id),
            None,
        ),
        timeout=6.0,
        desc=f"Hyprland client {app_id}",
    )
    if floating_rect is not None and cli.get("address"):
        fx, fy, fw, fh = floating_rect
        addr = str(cli["address"])
        if not cli.get("floating"):
            hypr_dispatch(ctx, "togglefloating", f"address:{addr}", timeout=4.0)
        hypr_dispatch(ctx, "resizewindowpixel", f"exact {int(fw)} {int(fh)},address:{addr}", timeout=5.0)
        hypr_dispatch(ctx, "movewindowpixel", f"exact {int(fx)} {int(fy)},address:{addr}", timeout=5.0)
        time.sleep(0.25)
        cli = next(
            (c for c in hypr_clients(ctx) if c.get("address") == addr),
            cli,
        )
    return proc, cli, log_f, rd_f


def lock_worker_pids(ctx: Any) -> list[int]:
    """Return PIDs of running `kaze-shell lock-worker` processes in the guest."""
    py = (
        "import json, os\n"
        "from pathlib import Path\n"
        "me = os.getpid()\n"
        "pids = []\n"
        "for p in Path('/proc').iterdir():\n"
        "    if not p.name.isdigit() or int(p.name) == me:\n"
        "        continue\n"
        "    try:\n"
        "        if (p / 'comm').read_text(encoding='utf-8', errors='replace').strip() != 'kaze-shell':\n"
        "            continue\n"
        "        argv = [a for a in (p / 'cmdline').read_bytes().decode('utf-8', 'replace').split('\\x00') if a]\n"
        "        if 'lock-worker' in argv:\n"
        "            pids.append(int(p.name))\n"
        "    except OSError:\n"
        "        pass\n"
        "print(json.dumps(sorted(pids)))\n"
    )
    res = ctx.guest_exec("python3 -", timeout=5.0, input_bytes=py.encode("utf-8"))
    return json.loads(res.stdout) if res.rc == 0 and res.stdout.strip() else []


def unlock_with_pw(ctx: Any, pw: str, timeout: float = 6.0) -> None:
    """Unlock `lock-worker` using QMP keyboard input and wait for worker exit."""
    # Allow newly-forked lock-worker to finish ext-session-lock-v1 handshake & keyboard focus.
    time.sleep(0.55)
    ctx.input.type_text(pw, delay_s=0.025)
    time.sleep(0.1)
    ctx.input.key("ret")
    wait_until(lambda: not lock_worker_pids(ctx), timeout=timeout, desc="lock-worker unlocked and exited")


def safe_teardown_lock(ctx: Any, pw: str | None = None) -> None:
    """Best-effort unlock + SIGKILL fallback in finally without masking prior exceptions."""
    try:
        pids = lock_worker_pids(ctx)
        if not pids:
            return
        if pw:
            try:
                ctx.input.combo("ctrl", "a")
                ctx.input.key("backspace")
                unlock_with_pw(ctx, pw, timeout=4.0)
                if not lock_worker_pids(ctx):
                    return
            except Exception:
                pass
        did_kill = False
        for pid in lock_worker_pids(ctx):
            did_kill = True
            try:
                ctx.in_session(f"kill -9 {int(pid)} 2>/dev/null || true", timeout=4.0)
            except Exception:
                pass
        if did_kill:
            ctx.in_session(
                "hyprctl eval 'hl.clear_crashed_lockscreen()' >/dev/null 2>&1 || "
                "hyprctl --instance 0 eval 'hl.clear_crashed_lockscreen()' >/dev/null 2>&1 || true",
                timeout=5.0,
            )
            if ctx.in_session("systemctl --user is-active --quiet kaze-shell.service", timeout=4.0).rc == 0:
                restart_daemon(ctx)
    except Exception:
        pass


def read_click_probe_events(ctx: Any, log_path: str) -> list[dict[str, Any]]:
    res = ctx.guest_exec(f"cat {shlex.quote(log_path)} 2>/dev/null || true", timeout=5.0)
    events: list[dict[str, Any]] = []
    for line in res.stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            obj = json.loads(line)
            if isinstance(obj, dict):
                events.append(obj)
        except json.JSONDecodeError:
            pass
    return events


def journal_since(ctx: Any, since_ts: str, unit: str = "kaze-shell.service") -> str:
    return ctx.guest_exec(
        f"journalctl --user -u {shlex.quote(unit)} --since {shlex.quote(since_ts)} --no-pager -q 2>/dev/null || true",
        timeout=8.0,
    ).stdout


def capture_burst_local(
    ctx: Any,
    name: str,
    count: int = 8,
    interval_ms: int = 45,
    region: tuple[int, int, int, int] | None = None,
) -> list[str]:
    """Capture a burst of frames in-guest via VisualOracle and return local PNG paths."""
    local_dir = Path(ctx.tmp_captures_dir) / f"{name}_{ctx.session_nonce}_{int(time.time() * 1000)}"
    return ctx.visual.capture_burst(str(local_dir), count=count, interval_ms=interval_ms, region=region)


class MockDBusDaemon:
    """Private D-Bus daemon (`system` or `session`) inside the guest via `dbus-daemon`."""

    def __init__(self, ctx: Any, tag_name: str, bus_type: str = "system") -> None:
        if bus_type not in ("system", "session"):
            raise ValueError(f"Invalid bus_type: {bus_type}")
        self.ctx = ctx
        self.bus_type = bus_type
        self.root = f"/tmp/kaze-dbus-{bus_type}-{tag_name}-{ctx.session_nonce}"
        self.sock = f"{self.root}/bus.sock"
        self.cfg = f"{self.root}/bus.conf"
        self.addr = f"unix:path={self.sock}"
        self.proc: Any = None

    def env(self) -> dict[str, str]:
        key = "DBUS_SYSTEM_BUS_ADDRESS" if self.bus_type == "system" else "DBUS_SESSION_BUS_ADDRESS"
        return {key: self.addr}

    def start(self) -> str:
        xml = (
            '<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"\n'
            ' "http://www.freedesktop.org/standards/dbus/1.0/dbus.dtd">\n'
            "<busconfig>\n"
            f"  <type>{self.bus_type}</type>\n"
            "  <keep_umask/>\n"
            f"  <listen>{self.addr}</listen>\n"
            "  <auth>EXTERNAL</auth>\n"
            '  <policy context="default">\n'
            '    <allow own="*"/>\n'
            '    <allow send_destination="*"/>\n'
            '    <allow receive_sender="*"/>\n'
            '    <allow eavesdrop="true"/>\n'
            "  </policy>\n"
            "</busconfig>\n"
        )
        write_guest_file(self.ctx, self.cfg, xml)
        self.proc = self.ctx.start_guest_bg(
            f"dbus-daemon --nofork --config-file={shlex.quote(self.cfg)}",
            f"dbus_{self.bus_type}_{int(time.time() * 1000)}",
            in_session=True,
        )
        wait_until(
            lambda: self.ctx.guest_exec(f"test -S {shlex.quote(self.sock)}", timeout=3.0).rc == 0,
            timeout=5.0,
            desc=f"mock {self.bus_type} dbus-daemon ready",
        )
        return self.addr

    def stop(self) -> None:
        if self.proc is not None:
            try:
                self.proc.stop()
            except Exception:
                pass
            self.proc = None
        try:
            self.ctx.guest_exec(f"rm -rf {shlex.quote(self.root)}", timeout=4.0)
        except Exception:
            pass


class IsolatedDaemon:
    """Run an isolated `kaze-shell daemon` under temporary XDG dirs sharing live WAYLAND_DISPLAY."""

    def __init__(
        self,
        ctx: Any,
        tag_name: str,
        env_overrides: dict[str, str] | None = None,
        unset_vars: tuple[str, ...] = (),
        settings_toml: str = "",
        custom_session_bus: str | None = None,
    ) -> None:
        self.ctx = ctx
        self.tag_name = tag_name
        self.root = f"/tmp/kaze-iso-{tag_name}-{ctx.session_nonce}"
        self.rt = f"{self.root}/rt"
        self.cfg = f"{self.root}/cfg"
        self.state = f"{self.root}/state"
        self.cache = f"{self.root}/cache"
        self.data = f"{self.root}/data"
        self.env_overrides = dict(env_overrides or {})
        self.unset_vars = tuple(unset_vars)
        self.settings_toml = settings_toml
        self.custom_session_bus = custom_session_bus
        self.proc: Any = None
        self.pid: int = 0

    def _env_map(self) -> dict[str, str]:
        env_map = {
            "XDG_RUNTIME_DIR": self.rt,
            "XDG_CONFIG_HOME": self.cfg,
            "XDG_STATE_HOME": self.state,
            "XDG_CACHE_HOME": self.cache,
            "XDG_DATA_HOME": self.data,
        }
        if self.custom_session_bus:
            env_map["DBUS_SESSION_BUS_ADDRESS"] = self.custom_session_bus
        env_map.update(self.env_overrides)
        return env_map

    def start(self) -> int:
        link_bus = (
            ""
            if self.custom_session_bus or "DBUS_SESSION_BUS_ADDRESS" in self.env_overrides
            else f' && ( [ -S "$XDG_RUNTIME_DIR/bus" ] && ln -sf "$XDG_RUNTIME_DIR/bus" {shlex.quote(self.rt)}/bus || true )'
        )
        setup = (
            f"mkdir -p {shlex.quote(self.rt)} {shlex.quote(self.cfg)}/kaze-shell "
            f"{shlex.quote(self.state)}/kaze {shlex.quote(self.cache)} {shlex.quote(self.data)} && "
            f"chmod 700 {shlex.quote(self.rt)} && "
            f'ln -sf "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" {shlex.quote(self.rt)}/"$WAYLAND_DISPLAY" && '
            f'( [ -d "$XDG_RUNTIME_DIR/hypr" ] && ln -sfn "$XDG_RUNTIME_DIR/hypr" {shlex.quote(self.rt)}/hypr || true )'
            f"{link_bus}"
        )
        self.ctx.in_session(setup, timeout=8.0, check=True)
        if self.settings_toml:
            write_guest_file(self.ctx, f"{self.state}/kaze/settings.toml", self.settings_toml)
        unset_prefix = " ".join(f"-u {shlex.quote(v)}" for v in self.unset_vars)
        exports = " ".join(f"{k}={shlex.quote(v)}" for k, v in self._env_map().items())
        cmd = f"env {unset_prefix} {exports} kaze-shell daemon"
        self.proc = self.ctx.start_guest_bg(cmd, f"iso_{self.tag_name}", in_session=True)
        wait_until(lambda: self.msg(["ping"], timeout=2.0).rc == 0, timeout=8.0, desc=f"isolated daemon {self.tag_name} ready")
        self.pid = int(self.inspect().get("pid") or self.proc.pid)
        return self.pid

    def start_bg(self, cmd: str, name: str) -> Any:
        unset_prefix = " ".join(f"-u {shlex.quote(v)}" for v in self.unset_vars)
        exports = " ".join(f"{k}={shlex.quote(v)}" for k, v in self._env_map().items())
        return self.ctx.start_guest_bg(f"env {unset_prefix} {exports} {cmd}", name, in_session=True)

    def kaze(self, args: list[str], timeout: float = 10.0) -> Any:
        unset_prefix = " ".join(f"-u {shlex.quote(v)}" for v in self.unset_vars)
        exports = " ".join(f"{k}={shlex.quote(v)}" for k, v in self._env_map().items())
        quoted = " ".join(shlex.quote(a) for a in args)
        return self.ctx.in_session(f"env {unset_prefix} {exports} kaze-shell {quoted}", timeout=timeout)

    def msg(self, args: list[str], timeout: float = 10.0) -> Any:
        return self.kaze(["msg", *args], timeout=timeout)

    def inspect(self) -> dict[str, Any]:
        res = self.kaze(["inspect"], timeout=8.0)
        if res.rc != 0:
            raise RuntimeError(f"isolated inspect failed rc={res.rc}: {res.stderr.strip()}")
        return json.loads(res.stdout)

    def stop(self, cleanup: bool = True) -> None:
        if self.proc is not None:
            self.proc.stop()
            self.proc = None
        if cleanup:
            self.ctx.guest_exec(f"rm -rf {shlex.quote(self.root)}", timeout=6.0)


# ---------------------------------------------------------------------------
# Guest-side Pure-Python Wayland Data-Control & Helpers
# ---------------------------------------------------------------------------


def _wl_pack_str(s: str) -> bytes:
    raw = s.encode("utf-8") + b"\x00"
    return struct.pack("<I", len(raw)) + raw + (b"\x00" * ((-len(raw)) % 4))


def _wl_unpack_str(buf: bytes, pos: int) -> tuple[str, int]:
    (slen,) = struct.unpack_from("<I", buf, pos)
    pos += 4
    s = buf[pos : pos + max(0, slen - 1)].decode("utf-8", errors="replace")
    return s, pos + slen + ((-slen) % 4)


class _WlDataControl:
    def __init__(self) -> None:
        disp = os.environ.get("WAYLAND_DISPLAY", "wayland-0")
        rt = os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
        sock_path = disp if os.path.isabs(disp) else os.path.join(rt, disp)
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(sock_path)
        self.sock.setblocking(False)
        self.rx = bytearray()
        self.rx_fds: list[int] = []
        self.next_id = 2
        self.reg_id = 0
        self.seat_id = 0
        self.mgr_id = 0
        self.dev_id = 0
        self._callbacks: set[int] = set()
        self.globals: dict[str, tuple[int, int]] = {}
        self.sync_done: set[int] = set()
        self.offers: dict[int, list[str]] = {}
        self.current_offer_id: int | None = None
        self.selection_seen = False
        self.source_id = 0
        self.source_offers: dict[str, bytes] = {}
        self.source_cancelled = False

    def close(self) -> None:
        for fd in self.rx_fds:
            try:
                os.close(fd)
            except OSError:
                pass
        try:
            self.sock.close()
        except OSError:
            pass

    def alloc_id(self) -> int:
        oid = self.next_id
        self.next_id += 1
        return oid

    def send(self, oid: int, op: int, body: bytes = b"", fds: list[int] | None = None) -> None:
        pkt = struct.pack("<II", oid, ((8 + len(body)) << 16) | op) + body
        cmsg = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", fds))] if fds else []
        sent = 0
        first = True
        view = memoryview(pkt)
        while sent < len(pkt):
            try:
                n = self.sock.sendmsg([view[sent:]], cmsg if first else [])
            except BlockingIOError:
                sel = selectors.DefaultSelector()
                sel.register(self.sock, selectors.EVENT_WRITE)
                sel.select(timeout=2.0)
                sel.close()
                continue
            sent += n
            first = False

    def pump(self, timeout: float = 0.05) -> None:
        sel = selectors.DefaultSelector()
        sel.register(self.sock, selectors.EVENT_READ)
        try:
            if not sel.select(timeout=timeout):
                return
        finally:
            sel.close()
        while True:
            try:
                data, anc, _, _ = self.sock.recvmsg(65536, socket.CMSG_SPACE(16 * 4))
            except BlockingIOError:
                break
            if not data:
                raise EOFError("Wayland socket closed")
            self.rx.extend(data)
            for lvl, ct, cd in anc:
                if lvl == socket.SOL_SOCKET and ct == socket.SCM_RIGHTS:
                    arr = array.array("i")
                    arr.frombytes(cd[: len(cd) - (len(cd) % arr.itemsize)])
                    self.rx_fds.extend(arr)
        while len(self.rx) >= 8:
            oid, sz_op = struct.unpack_from("<II", self.rx, 0)
            sz, op = sz_op >> 16, sz_op & 0xFFFF
            if sz < 8 or len(self.rx) < sz:
                break
            body = bytes(self.rx[8:sz])
            del self.rx[:sz]
            self._handle(oid, op, body)

    def _handle(self, oid: int, op: int, body: bytes) -> None:
        if oid == 1:
            if op == 0:
                err_obj, code = struct.unpack_from("<II", body, 0)
                msg, _ = _wl_unpack_str(body, 8)
                raise RuntimeError(f"wl_display::error obj={err_obj} code={code}: {msg}")
            return
        if oid == self.reg_id and op == 0:
            (name,) = struct.unpack_from("<I", body, 0)
            iface, pos = _wl_unpack_str(body, 4)
            (ver,) = struct.unpack_from("<I", body, pos)
            self.globals[iface] = (name, ver)
        elif oid in self._callbacks and op == 0:
            self.sync_done.add(oid)
        elif oid == self.dev_id:
            if op == 0:  # data_offer(new_id)
                (offer_id,) = struct.unpack_from("<I", body, 0)
                self.offers[offer_id] = []
            elif op == 1:  # selection(object)
                (offer_id,) = struct.unpack_from("<I", body, 0)
                self.current_offer_id = offer_id if offer_id != 0 else None
                self.selection_seen = True
        elif oid in self.offers and op == 0:
            mime, _ = _wl_unpack_str(body, 0)
            self.offers[oid].append(mime)
        elif oid == self.source_id:
            if op == 0:  # send(mime_type, fd)
                mime, _ = _wl_unpack_str(body, 0)
                fd = self.rx_fds.pop(0) if self.rx_fds else -1
                if fd >= 0:
                    try:
                        data = self.source_offers.get(mime, b"")
                        view = memoryview(data)
                        written = 0
                        while written < len(data):
                            written += os.write(fd, view[written:])
                    except OSError:
                        pass
                    finally:
                        os.close(fd)
            elif op == 1:  # cancelled
                self.source_cancelled = True

    def init(self) -> None:
        self._callbacks: set[int] = set()
        self.reg_id = self.alloc_id()
        cb = self.alloc_id()
        self._callbacks.add(cb)
        self.send(1, 1, struct.pack("<I", self.reg_id))
        self.send(1, 0, struct.pack("<I", cb))
        deadline = time.monotonic() + 3.0
        while cb not in self.sync_done and time.monotonic() < deadline:
            self.pump(0.05)

        mgr_iface = None
        for cand in ("ext_data_control_manager_v1", "zwlr_data_control_manager_v1"):
            if cand in self.globals:
                mgr_iface = cand
                break
        if not mgr_iface or "wl_seat" not in self.globals:
            raise RuntimeError("No Wayland data-control manager global available")

        sname, sver = self.globals["wl_seat"]
        self.seat_id = self.alloc_id()
        self.send(self.reg_id, 0, struct.pack("<I", sname) + _wl_pack_str("wl_seat") + struct.pack("<II", min(sver, 5), self.seat_id))

        mname, mver = self.globals[mgr_iface]
        self.mgr_id = self.alloc_id()
        self.send(self.reg_id, 0, struct.pack("<I", mname) + _wl_pack_str(mgr_iface) + struct.pack("<II", min(mver, 2), self.mgr_id))

        self.dev_id = self.alloc_id()
        self.send(self.mgr_id, 1, struct.pack("<II", self.dev_id, self.seat_id))

        cb2 = self.alloc_id()
        self._callbacks.add(cb2)
        self.send(1, 0, struct.pack("<I", cb2))
        deadline = time.monotonic() + 3.0
        while cb2 not in self.sync_done and time.monotonic() < deadline:
            self.pump(0.05)

    def serve(self, offers: dict[str, bytes], hold_secs: float, ready_file: str = "") -> None:
        self.source_offers = offers
        self.source_id = self.alloc_id()
        self.send(self.mgr_id, 0, struct.pack("<I", self.source_id))
        for mime in offers:
            self.send(self.source_id, 0, _wl_pack_str(mime))
        self.send(self.dev_id, 0, struct.pack("<I", self.source_id))
        cb = self.alloc_id()
        self._callbacks.add(cb)
        self.send(1, 0, struct.pack("<I", cb))
        while cb not in self.sync_done:
            self.pump(0.03)
        if ready_file:
            Path(ready_file).write_text(json.dumps({"pid": os.getpid()}), encoding="utf-8")

        stop = False
        def _sig(_s: int, _f: object) -> None:
            nonlocal stop
            stop = True

        signal.signal(signal.SIGTERM, _sig)
        signal.signal(signal.SIGINT, _sig)
        end = time.monotonic() + hold_secs
        while not stop and not self.source_cancelled and time.monotonic() < end:
            self.pump(0.05)

    def read_selection(self, mime: str) -> bytes:
        deadline = time.monotonic() + 1.0
        while not self.selection_seen and time.monotonic() < deadline:
            self.pump(0.03)
        oid = self.current_offer_id
        if not oid:
            return b""
        offered = self.offers.get(oid, [])
        target = mime if mime in offered else (offered[0] if offered else mime)
        r_fd, w_fd = os.pipe()
        self.send(oid, 0, _wl_pack_str(target), fds=[w_fd])
        os.close(w_fd)
        cb = self.alloc_id()
        self._callbacks.add(cb)
        self.send(1, 0, struct.pack("<I", cb))
        while cb not in self.sync_done:
            self.pump(0.03)
        chunks: list[bytes] = []
        os.set_blocking(r_fd, False)
        sel = selectors.DefaultSelector()
        sel.register(r_fd, selectors.EVENT_READ)
        try:
            end = time.monotonic() + 2.0
            while time.monotonic() < end:
                if not sel.select(timeout=0.1):
                    continue
                try:
                    part = os.read(r_fd, 65536)
                except BlockingIOError:
                    continue
                if not part:
                    break
                chunks.append(part)
        finally:
            sel.close()
            os.close(r_fd)
        return b"".join(chunks)


def _guest_dbus_rpc(req: dict[str, Any]) -> Any:
    from harness.dbus_wire import DBusConnection, Variant

    op = req["op"]
    bus = req.get("bus", "session")
    conn = DBusConnection(bus=bus)
    try:
        if op == "notify":
            hints = {}
            for k, v in (req.get("hints") or {}).items():
                if isinstance(v, dict) and "sig" in v:
                    hints[k] = Variant(v["sig"], v["val"])
                else:
                    hints[k] = Variant("s", str(v))
            res = conn.call_method(
                "org.freedesktop.Notifications",
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                "Notify",
                "susssasa{sv}i",
                (
                    req.get("app_name", "kaze-blind"),
                    int(req.get("replaces_id", 0)),
                    req.get("icon", ""),
                    req.get("summary", "Title"),
                    req.get("body", "Body"),
                    list(req.get("actions", [])),
                    hints,
                    int(req.get("expire_timeout", 5000)),
                ),
            )
            return {"id": int(res[0])}
        if op == "close_notify":
            conn.call_method(
                "org.freedesktop.Notifications",
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                "CloseNotification",
                "u",
                (int(req["id"]),),
            )
            return {"closed": True}
        if op == "notify_caps":
            caps = conn.call_method(
                "org.freedesktop.Notifications",
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                "GetCapabilities",
            )[0]
            info = conn.call_method(
                "org.freedesktop.Notifications",
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                "GetServerInformation",
            )
            return {"caps": caps, "info": info}
        if op == "call":
            return conn.call_method(
                req["dest"],
                req["path"],
                req["iface"],
                req["member"],
                req.get("sig", ""),
                tuple(req.get("args", [])),
            )
        raise ValueError(f"Unknown dbus-rpc op: {op}")
    finally:
        conn.close()


def _guest_main() -> int:
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="cmd", required=True)

    ps = sub.add_parser("clip-serve")
    ps.add_argument("--spec-b64", required=True)
    ps.add_argument("--hold-secs", type=float, default=1.0)
    ps.add_argument("--ready-file", default="")

    pg = sub.add_parser("clip-get")
    pg.add_argument("--mime", default="text/plain;charset=utf-8")

    pd = sub.add_parser("dummy-comm")
    pd.add_argument("--comm", required=True)
    pd.add_argument("--state-file", required=True)
    pd.add_argument("--ready-file", default="")
    pd.add_argument("--duration", type=float, default=30.0)

    sub.add_parser("dbus-rpc")

    args = p.parse_args()
    if args.cmd == "clip-serve":
        spec = json.loads(base64.b64decode(args.spec_b64).decode("utf-8"))
        offers = {k: base64.b64decode(v) for k, v in spec.items()}
        dc = _WlDataControl()
        try:
            dc.init()
            dc.serve(offers, hold_secs=args.hold_secs, ready_file=args.ready_file)
        finally:
            dc.close()
        return 0
    if args.cmd == "clip-get":
        dc = _WlDataControl()
        try:
            dc.init()
            raw = dc.read_selection(args.mime)
        except Exception:
            r = subprocess.run(["wl-paste", "--no-newline", "--type", args.mime], capture_output=True, timeout=5)
            raw = r.stdout if r.returncode == 0 else b""
        finally:
            dc.close()
        print(json.dumps({"b64": base64.b64encode(raw).decode("ascii")}))
        return 0
    if args.cmd == "dummy-comm":
        libc = ctypes.CDLL("libc.so.6")
        libc.prctl(15, args.comm.encode("utf-8")[:15], 0, 0, 0)
        count = 0
        stop = False
        def _flush() -> None:
            Path(args.state_file).write_text(json.dumps({"pid": os.getpid(), "comm": args.comm, "sigusr2": count}), encoding="utf-8")
        def _usr2(_s: int, _f: object) -> None:
            nonlocal count
            count += 1
            _flush()
        def _term(_s: int, _f: object) -> None:
            nonlocal stop
            stop = True
        signal.signal(signal.SIGUSR2, _usr2)
        signal.signal(signal.SIGTERM, _term)
        signal.signal(signal.SIGINT, _term)
        _flush()
        if args.ready_file:
            Path(args.ready_file).write_text(json.dumps({"pid": os.getpid(), "comm": args.comm}), encoding="utf-8")
        end = time.monotonic() + args.duration
        while not stop and time.monotonic() < end:
            time.sleep(0.05)
        return 0
    if args.cmd == "dbus-rpc":
        req = json.loads(sys.stdin.read() or "{}")
        try:
            res = _guest_dbus_rpc(req)
            print(json.dumps({"ok": True, "result": res}))
        except Exception as exc:
            print(json.dumps({"ok": False, "error": f"{type(exc).__name__}: {exc}"}))
        return 0
    return 2


if __name__ == "__main__":
    raise SystemExit(_guest_main())
