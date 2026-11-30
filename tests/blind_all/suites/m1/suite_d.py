"""Suite D — Notifications & DND (D01..D07)."""

from __future__ import annotations

import json
from pathlib import Path
import shlex
import time

from harness import FIXTURES_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    ensure_daemon,
    find_diff_bbox,
    find_dominant_color_box,
    find_layers,
    guest_dbus_rpc,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "D"
GROUP = "m1"
CASE_IDS = [f"D{i:02d}" for i in range(1, 8)]


def _notify_layers(ctx: SuiteContext) -> list[dict]:
    return [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()]


def _clear_notifs(ctx: SuiteContext) -> None:
    ctx.kaze_msg(["notify-clear"])
    time.sleep(0.2)


def _start_notify_signal_spy(ctx: SuiteContext, state_file: str, ready_file: str):
    spy_py = f"""
import json, os, signal, sys, time
from pathlib import Path
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from harness.dbus_wire import DBusConnection

conn = DBusConnection("session")
conn.add_match("type='signal',interface='org.freedesktop.Notifications'")
events = []
stop = False

def on_sig(msg):
    events.append({{"member": msg.member, "args": list(msg.args), "ts": time.time()}})
    Path({state_file!r}).write_text(json.dumps({{"events": events}}))

conn.signal_handlers.append(({{"interface": "org.freedesktop.Notifications"}}, on_sig))
Path({state_file!r}).write_text(json.dumps({{"events": events}}))
Path({ready_file!r}).write_text(json.dumps({{"pid": os.getpid()}}))

def _stop(_s, _f):
    global stop
    stop = True

signal.signal(signal.SIGTERM, _stop)
signal.signal(signal.SIGINT, _stop)
while not stop:
    conn.pump(0.03)
conn.close()
"""
    cmd = f"python3 -c {shlex.quote(spy_py)}"
    proc = ctx.start_guest_bg(cmd, "d_notify_spy", in_session=True)
    wait_for_guest_json(ctx, ready_file, timeout=5.0)
    return proc


def _locate_notify_button(png_act: str, lay0: dict[str, int], lay1: dict[str, int]) -> tuple[int, int]:
    from collections import Counter
    from harness.oracle_visual import decode_png

    w, h, px = decode_png(png_act)
    x0 = max(0, lay1["x"])
    y0 = max(0, lay1["y"])
    x1 = min(w, lay1["x"] + lay1["w"])
    y1 = min(h, lay1["y"] + lay1["h"])
    pad_in = 22
    samples = []
    for yy in range(min(y1 - 1, y0 + pad_in), min(y1 - 1, y0 + pad_in + 16)):
        for xx in (min(x1 - 1, x0 + pad_in), max(x0, x1 - pad_in)):
            if 0 <= xx < w and 0 <= yy < h:
                samples.append(px[yy * w + xx])
    bg = Counter(samples).most_common(1)[0][0] if samples else px[min(h - 1, y0 + pad_in) * w + min(w - 1, x0 + pad_in)]

    bx0 = min(x1 - 1, x0 + 56)
    bx1 = max(bx0 + 1, x1 - 20)
    by0 = (y0 + lay0["h"] - 18) if (lay1["y"] == lay0["y"] and lay1["h"] > lay0["h"] + 4) else (y0 + int(lay1["h"] * 0.56))
    by0 = max(y0 + pad_in, min(y1 - 22, by0))
    by1 = max(by0 + 1, y1 - 18)

    fg_pts: list[tuple[int, int]] = []
    bw = max(1, bx1 - bx0)
    for yy in range(by0, by1):
        row_pts = [
            (xx, yy)
            for xx in range(bx0, bx1)
            if max(abs(px[yy * w + xx][0] - bg[0]), abs(px[yy * w + xx][1] - bg[1]), abs(px[yy * w + xx][2] - bg[2])) > 10
        ]
        if row_pts and len(row_pts) < int(bw * 0.90):
            fg_pts.extend(row_pts)

    if not fg_pts:
        return (bx0 + min((bx1 - bx0) // 2, 60), by0 + (by1 - by0) // 2)

    xs_only = sorted({pt[0] for pt in fg_pts})
    clusters: list[tuple[int, int]] = []
    c_start = c_end = xs_only[0]
    for x in xs_only[1:]:
        if x - c_end > 14:
            clusters.append((c_start, c_end))
            c_start = c_end = x
        else:
            c_end = x
    clusters.append((c_start, c_end))
    cx0, cx1 = clusters[0]
    ys = sorted(pt[1] for pt in fg_pts if cx0 <= pt[0] <= cx1)
    return ((cx0 + cx1) // 2, ys[len(ys) // 2])


def _case_d01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    owner = ctx.proc.dbus_owner_pid("org.freedesktop.Notifications")
    if owner != pid:
        raise AssertionError(f"org.freedesktop.Notifications owned by {owner}, expected {pid}")
    caps = guest_dbus_rpc(ctx, "notify_caps")
    if not caps.get("caps"):
        raise AssertionError("GetCapabilities returned empty list")

    state_f = f"/tmp/kaze-d01-spy-{ctx.session_nonce}.json"
    ready_f = f"/tmp/kaze-d01-spy-{ctx.session_nonce}.ready"
    spy = _start_notify_signal_spy(ctx, state_f, ready_f)
    snap = ctx.snapshot_config()
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        time.sleep(0.25)
        ctx.kaze_msg(["dnd-off"])
        same_sum = ctx.tag("d01same")
        same_body = "Action card probe"
        r0 = guest_dbus_rpc(ctx, "notify", {"summary": same_sum, "body": same_body, "expire_timeout": 10000})
        lay0 = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc="baseline popup")[0]
        guest_dbus_rpc(ctx, "close_notify", {"id": r0["id"]})
        wait_until(lambda: not _notify_layers(ctx), timeout=3.0, desc="close baseline popup")

        r1 = guest_dbus_rpc(
            ctx,
            "notify",
            {"summary": same_sum, "body": same_body, "actions": ["act1", "Run"], "expire_timeout": 15000},
        )
        nid1 = r1["id"]
        lay1 = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc="action popup")[0]
        p_act = tmp_cap(ctx, "d01_act")
        ctx.visual.capture(p_act)

        ax, ay = _locate_notify_button(p_act, lay0, lay1)
        ctx.input.click(ax, ay, button="left")

        wait_until(
            lambda: any(
                e["member"] == "ActionInvoked" and e["args"][0] == nid1
                for e in wait_for_guest_json(ctx, state_f, timeout=1.0).get("events", [])
            ),
            timeout=4.0,
            desc="ActionInvoked D-Bus signal",
        )

        r2 = guest_dbus_rpc(ctx, "notify", {"summary": ctx.tag("d01c"), "body": "Close test", "expire_timeout": 15000})
        nid2 = r2["id"]
        wait_until(lambda: _notify_layers(ctx), timeout=3.0, desc="second popup")
        guest_dbus_rpc(ctx, "close_notify", {"id": nid2})
        wait_until(
            lambda: any(
                e["member"] == "NotificationClosed" and e["args"][0] == nid2
                for e in wait_for_guest_json(ctx, state_f, timeout=1.0).get("events", [])
            ),
            timeout=4.0,
            desc="NotificationClosed D-Bus signal",
        )
    finally:
        spy.stop()
        _clear_notifs(ctx)
        ctx.guest_exec(f"rm -f {shlex.quote(state_f)} {shlex.quote(ready_f)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_d02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    ctx.kaze_msg(["dnd-off"])
    _clear_notifs(ctx)
    bidi = (FIXTURES_DIR / "unicode_bidi.txt").read_text(encoding="utf-8").strip()
    tofu_txt = (FIXTURES_DIR / "tofu_ref.txt").read_text(encoding="utf-8").strip()
    tag = ctx.tag("d02")
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        time.sleep(0.25)
        p_before = tmp_cap(ctx, "d02_before")
        ctx.visual.capture(p_before)

        guest_dbus_rpc(
            ctx,
            "notify",
            {
                "summary": f"{tag} Việt مرحبا 日本語",
                "body": f"{bidi} 中文 한국어 🚀 {tag}",
                "expire_timeout": 15000,
            },
        )
        lay = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc="unicode notification layer")[0]
        box = (lay["x"], lay["y"], lay["w"], lay["h"])
        p_evidence_box = tmp_cap(ctx, "d02_evidence")
        ctx.visual.capture(p_evidence_box, region=box)
        ctx.save_evidence(p_evidence_box, "notify_unicode_rtl.png")

        script_groups = [
            ("viet", "Việt Tiếng Việt ắằ", "Phở Hà Nội Đẹp Quá"),
            ("rtl", f"مرحبا {bidi}", f"שלום {bidi}"),
            ("cjk", "日本語中文한국어", "東京大阪京都首爾"),
            ("emoji", "🚀 👨‍👩‍👧‍👦 🧪 🔥", "🌊 🎸 💎 🎯"),
        ]
        failures: list[str] = []
        for grp, sample_a, sample_b in script_groups:
            _clear_notifs(ctx)
            wait_until(lambda: not _notify_layers(ctx), timeout=3.0, desc=f"clear before {grp}")
            sum_txt = f"{tag} {grp}"
            g_before = tmp_cap(ctx, f"d02_{grp}_before")
            ctx.visual.capture(g_before)

            guest_dbus_rpc(ctx, "notify", {"summary": sum_txt, "body": sample_a, "expire_timeout": 15000})
            g_lay = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc=f"{grp} sample_a popup")[0]
            g_box = (g_lay["x"], g_lay["y"], g_lay["w"], g_lay["h"])
            p_a = tmp_cap(ctx, f"d02_{grp}_a")
            ctx.visual.capture(p_a)

            _clear_notifs(ctx)
            wait_until(lambda: not _notify_layers(ctx), timeout=3.0, desc=f"clear before {grp}_b")
            guest_dbus_rpc(ctx, "notify", {"summary": sum_txt, "body": sample_b, "expire_timeout": 15000})
            wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc=f"{grp} sample_b popup")
            p_b = tmp_cap(ctx, f"d02_{grp}_b")
            ctx.visual.capture(p_b)

            _clear_notifs(ctx)
            wait_until(lambda: not _notify_layers(ctx), timeout=3.0, desc=f"clear before {grp}_notdef")
            notdef_str = "\U0010fffd" * max(4, min(10, len(sample_a)))
            guest_dbus_rpc(ctx, "notify", {"summary": sum_txt, "body": notdef_str, "expire_timeout": 15000})
            wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc=f"{grp} notdef popup")
            p_notdef = tmp_cap(ctx, f"d02_{grp}_notdef")
            ctx.visual.capture(p_notdef)

            _clear_notifs(ctx)
            wait_until(lambda: not _notify_layers(ctx), timeout=3.0, desc=f"clear before {grp}_fffd")
            fffd_str = (tofu_txt * 4)[: max(4, min(10, len(sample_a)))]
            guest_dbus_rpc(ctx, "notify", {"summary": sum_txt, "body": fffd_str, "expire_timeout": 15000})
            wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc=f"{grp} fffd popup")
            p_fffd = tmp_cap(ctx, f"d02_{grp}_fffd")
            ctx.visual.capture(p_fffd)

            ok1, msg1 = ctx.visual.tofu_check(p_a, g_before, p_fffd, box=g_box)
            ok2, msg2 = ctx.visual.tofu_check(p_a, g_before, p_notdef, box=g_box)
            pair_diff = ctx.visual.pixel_diff_ratio(p_a, p_b, box=g_box)
            if not ok1:
                failures.append(f"{grp}: {msg1}")
            elif not ok2:
                failures.append(f"{grp}: {msg2} (.notdef tofu match)")
            elif pair_diff < 0.001:
                failures.append(f"{grp}: distinct strings {sample_a!r} vs {sample_b!r} rendered identically (diff={pair_diff:.6f} < 0.001, likely tofu boxes)")
        if failures:
            raise AssertionError("Unicode/RTL per-script tofu_check failed: " + "; ".join(failures))
    finally:
        _clear_notifs(ctx)
        ctx.restore_config(snap)


def _case_d03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    ctx.kaze_msg(["dnd-off"])
    _clear_notifs(ctx)
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        time.sleep(0.25)
        t1 = ctx.tag("d03a")
        r1 = guest_dbus_rpc(ctx, "notify", {"replaces_id": 0, "summary": t1, "body": "Initial card", "expire_timeout": 15000})
        nid = r1["id"]
        lays1 = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc="initial replaces_id popup")
        p1 = tmp_cap(ctx, "d03_p1")
        ctx.visual.capture(p1, region=(lays1[0]["x"], lays1[0]["y"], lays1[0]["w"], lays1[0]["h"]))

        t2 = ctx.tag("d03b")
        r2 = guest_dbus_rpc(ctx, "notify", {"replaces_id": nid, "summary": t2, "body": "Replaced card in place", "expire_timeout": 15000})
        if r2["id"] != nid:
            raise AssertionError(f"replaces_id returned {r2['id']} != {nid}")
        time.sleep(0.3)
        lays2 = _notify_layers(ctx)
        if len(lays2) != len(lays1):
            raise AssertionError(f"replaces_id duplicated layers: {len(lays1)} -> {len(lays2)}")
        p2 = tmp_cap(ctx, "d03_p2")
        ctx.visual.capture(p2, region=(lays2[0]["x"], lays2[0]["y"], lays2[0]["w"], lays2[0]["h"]))
        if ctx.visual.pixel_diff_ratio(p1, p2) < 0.001:
            raise AssertionError("Notification card pixels did not update in place on replaces_id")
    finally:
        _clear_notifs(ctx)
        ctx.restore_config(snap)


def _case_d04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    orig_dnd = ctx.kaze_msg(["dnd-status"]).stdout.strip().lower()
    _clear_notifs(ctx)
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        time.sleep(0.25)
        ctx.kaze_msg(["dnd-on"])
        for urg in (0, 1):
            guest_dbus_rpc(
                ctx,
                "notify",
                {"summary": ctx.tag(f"d04u{urg}"), "body": "Should stay hidden under DND", "hints": {"urgency": {"sig": "y", "val": urg}}, "expire_timeout": 8000},
            )
        time.sleep(0.5)
        if _notify_layers(ctx):
            raise AssertionError("Low/normal urgency notification popped up while DND is ON")

        guest_dbus_rpc(
            ctx,
            "notify",
            {"summary": ctx.tag("d04crit"), "body": "CRITICAL bypass DND", "hints": {"urgency": {"sig": "y", "val": 2}}, "expire_timeout": 500},
        )
        lay = wait_until(lambda: _notify_layers(ctx), timeout=3.0, desc="critical notification bypass DND")[0]
        p_crit = tmp_cap(ctx, "d04_crit")
        ctx.visual.capture(p_crit, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
        red_box = find_dominant_color_box(p_crit, "red", win=6)
        if not red_box:
            raise AssertionError("No red region found on critical notification")
        ctx.visual.assert_red_not_swapped(p_crit, box=red_box)

        time.sleep(2.0)
        if not _notify_layers(ctx):
            raise AssertionError("Critical notification unexpectedly expired after 2s")
    finally:
        _clear_notifs(ctx)
        ctx.kaze_msg(["dnd-on" if "on" in orig_dnd else "dnd-off"])
        ctx.restore_config(snap)


def _case_d05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    ctx.kaze_msg(["dnd-off"])
    _clear_notifs(ctx)
    m0 = ctx.proc.proc_metrics(pid)
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        time.sleep(0.25)
        burst_py = f"""
import os, sys, time
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from harness.dbus_wire import DBusConnection
c = DBusConnection("session")
for i in range(50):
    c.call_method("org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications", "Notify",
                  "susssasa{{sv}}i", ("kaze-burst", 0, "", f"Burst {ctx.session_nonce} #{{i}}", "Flood body", [], {{}}, 15000))
c.close()
"""
        ctx.in_session(f"python3 -c {shlex.quote(burst_py)}", timeout=15.0, check=True)
        time.sleep(0.45)
        lays = _notify_layers(ctx)
        if not lays:
            raise AssertionError("No notification popup shown after 50-notification burst")
        if len(lays) > 5:
            raise AssertionError(f"Expected <= 5 notification surfaces/cards visible, got {len(lays)}")
        total_h = sum(l["h"] for l in lays)
        if total_h > 900:
            raise AssertionError(f"Stacked notification height {total_h}px exceeds 5-card limit")

        _clear_notifs(ctx)
        wait_until(lambda: not _notify_layers(ctx), timeout=4.0, desc="notify-clear removes all burst popups")
        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        _clear_notifs(ctx)
        ctx.restore_config(snap)


def _case_d06(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    ctx.kaze_msg(["dnd-off"])
    _clear_notifs(ctx)
    state_f = f"/tmp/kaze-d06-spy-{ctx.session_nonce}.json"
    ready_f = f"/tmp/kaze-d06-spy-{ctx.session_nonce}.ready"
    spy = _start_notify_signal_spy(ctx, state_f, ready_f)
    snap = ctx.snapshot_config()
    try:
        ctx.kaze_msg(["layout-set", "omarchy"])
        time.sleep(0.25)
        same_sum = ctx.tag("d06same")
        same_body = "Left click runs action"
        r0 = guest_dbus_rpc(ctx, "notify", {"summary": same_sum, "body": same_body, "expire_timeout": 10000})
        lay0 = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc="d06 base popup")[0]
        guest_dbus_rpc(ctx, "close_notify", {"id": r0["id"]})
        wait_until(lambda: not _notify_layers(ctx), timeout=3.0, desc="close d06 base")

        r1 = guest_dbus_rpc(
            ctx,
            "notify",
            {"summary": same_sum, "body": same_body, "actions": ["open", "Open"], "expire_timeout": 15000},
        )
        nid1 = r1["id"]
        lay1 = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc="d06 action popup")[0]
        p1 = tmp_cap(ctx, "d06_p1")
        ctx.visual.capture(p1)
        ax, ay = _locate_notify_button(p1, lay0, lay1)
        ctx.input.click(ax, ay, button="left")

        wait_until(
            lambda: any(
                e["member"] == "ActionInvoked" and e["args"] == [nid1, "open"]
                for e in wait_for_guest_json(ctx, state_f, timeout=1.0).get("events", [])
            ),
            timeout=4.0,
            desc="QMP left click ActionInvoked",
        )

        _clear_notifs(ctx)
        r2 = guest_dbus_rpc(ctx, "notify", {"summary": ctx.tag("d06rm"), "body": "Right click closes", "expire_timeout": 15000})
        nid2 = r2["id"]
        lay2 = wait_until(lambda: _notify_layers(ctx), timeout=4.0, desc="d06 close popup")[0]
        ctx.input.click(lay2["x"] + lay2["w"] // 2, lay2["y"] + lay2["h"] // 2, button="right")
        wait_until(
            lambda: any(
                e["member"] == "NotificationClosed" and e["args"][0] == nid2
                for e in wait_for_guest_json(ctx, state_f, timeout=1.0).get("events", [])
            ),
            timeout=4.0,
            desc="QMP right click NotificationClosed",
        )
        wait_until(lambda: not _notify_layers(ctx), timeout=3.0, desc="popup vanished on right click")
    finally:
        spy.stop()
        _clear_notifs(ctx)
        ctx.guest_exec(f"rm -f {shlex.quote(state_f)} {shlex.quote(ready_f)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_d07(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    orig_dnd = ctx.kaze_msg(["dnd-status"]).stdout.strip().lower()
    try:
        for init_state in ("off", "on"):
            ctx.kaze_msg([f"dnd-{init_state}"])
            time.sleep(0.2)
            # Run kaze-display present to completion, then exit via documented stop-present
            ctx.in_session("kaze-display present", timeout=8.0, check=True)
            try:
                wait_until(
                    lambda: "on" in ctx.kaze_msg(["dnd-status"]).stdout.lower(),
                    timeout=5.0,
                    desc=f"DND enabled during kaze-display present (init={init_state})",
                )
            finally:
                ctx.in_session("kaze-display stop-present >/dev/null 2>&1 || true", timeout=8.0)
            wait_until(
                lambda: init_state in ctx.kaze_msg(["dnd-status"]).stdout.lower(),
                timeout=5.0,
                desc=f"DND restored to initial '{init_state}' after kaze-display present ended",
            )
    finally:
        ctx.in_session("kaze-display stop-present >/dev/null 2>&1 || true", timeout=4.0)
        ctx.kaze_msg(["dnd-on" if "on" in orig_dnd else "dnd-off"])


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("D01", lambda: _case_d01(ctx)),
        ("D02", lambda: _case_d02(ctx)),
        ("D03", lambda: _case_d03(ctx)),
        ("D04", lambda: _case_d04(ctx)),
        ("D05", lambda: _case_d05(ctx)),
        ("D06", lambda: _case_d06(ctx)),
        ("D07", lambda: _case_d07(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
