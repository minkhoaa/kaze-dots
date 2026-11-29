"""Suite H — System Tray SNI & Basic CC (H01..H03)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    ensure_daemon,
    find_bar_layer,
    find_diff_bbox,
    find_dominant_color_box,
    find_layers,
    require_cli_contract,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "H"
GROUP = "m1"
CASE_IDS = [f"H{i:02d}" for i in range(1, 4)]


def _case_h01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    owner = ctx.proc.dbus_owner_pid("org.kde.StatusNotifierWatcher")
    if owner != pid:
        raise AssertionError(f"org.kde.StatusNotifierWatcher owned by {owner}, expected {pid}")
    ver = ctx.proc.dbus_prop(
        "session",
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
        "ProtocolVersion",
    )
    if ver is None:
        raise AssertionError("StatusNotifierWatcher.ProtocolVersion property unreadable")


def _case_h02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="bar layer")
    bar_box = (bar["x"], bar["y"], bar["w"], bar["h"])
    p_before = tmp_cap(ctx, "h02_before")
    ctx.visual.capture(p_before)

    files = []
    procs = []
    try:
        # 1. kde_pixmap (#19E619 green)
        st1 = f"/tmp/kaze-h02-kde-{ctx.session_nonce}.json"
        rd1 = f"/tmp/kaze-h02-kde-{ctx.session_nonce}.ready"
        files.extend([st1, rd1])
        procs.append(ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_sni.py "
            f"--profile kde_pixmap --bus-name org.kde.StatusNotifierItem.h02_kde --register "
            f"--state-file {shlex.quote(st1)} --ready-file {shlex.quote(rd1)}",
            "h02_kde",
            in_session=True,
        ))
        wait_for_guest_json(ctx, rd1, timeout=5.0)
        time.sleep(0.5)
        p_after = tmp_cap(ctx, "h02_kde_after")
        ctx.visual.capture(p_after)

        tray_box = find_diff_bbox(p_before, p_after, box=bar_box, threshold=10)
        if not tray_box:
            raise AssertionError("kde_pixmap SNI icon did not render on bar")
        green_box = find_dominant_color_box(p_after, "green", box=tray_box, win=6) or tray_box
        ctx.visual.assert_green_not_swapped(p_after, box=green_box)

        # 2. appindicator_name
        st2 = f"/tmp/kaze-h02-app-{ctx.session_nonce}.json"
        rd2 = f"/tmp/kaze-h02-app-{ctx.session_nonce}.ready"
        files.extend([st2, rd2])
        procs.append(ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_sni.py "
            f"--profile appindicator_name --bus-name org.kde.StatusNotifierItem.h02_app --register "
            f"--state-file {shlex.quote(st2)} --ready-file {shlex.quote(rd2)}",
            "h02_app",
            in_session=True,
        ))
        wait_for_guest_json(ctx, rd2, timeout=5.0)
        wait_until(
            lambda: "h02_app" in ctx.kaze_msg(["tray-list"]).stdout,
            timeout=4.0,
            desc="appindicator_name listed in tray-list",
        )

        # 3. corrupt_pixmap
        st3 = f"/tmp/kaze-h02-bad-{ctx.session_nonce}.json"
        rd3 = f"/tmp/kaze-h02-bad-{ctx.session_nonce}.ready"
        files.extend([st3, rd3])
        procs.append(ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_sni.py "
            f"--profile corrupt_pixmap --bus-name org.kde.StatusNotifierItem.h02_bad --register "
            f"--state-file {shlex.quote(st3)} --ready-file {shlex.quote(rd3)}",
            "h02_bad",
            in_session=True,
        ))
        wait_for_guest_json(ctx, rd3, timeout=5.0)
        time.sleep(0.5)
        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon crashed on corrupt_pixmap SNI item")
    finally:
        for p in procs:
            p.stop()
        if files:
            ctx.guest_exec("rm -f " + " ".join(shlex.quote(f) for f in files), timeout=5.0)


def _case_h03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["tray-list", "tray-open-menu"])
    m0 = ctx.proc.proc_metrics(pid)
    bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="bar layer")
    bar_box = (bar["x"], bar["y"], bar["w"], bar["h"])
    p_before = tmp_cap(ctx, "h03_before")
    ctx.visual.capture(p_before)

    st = f"/tmp/kaze-h03-{ctx.session_nonce}.json"
    rd = f"/tmp/kaze-h03-{ctx.session_nonce}.ready"
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_sni.py "
        f"--profile kde_pixmap --bus-name org.kde.StatusNotifierItem.h03_test --register "
        f"--state-file {shlex.quote(st)} --ready-file {shlex.quote(rd)}",
        "h03_sni",
        in_session=True,
    )
    try:
        wait_for_guest_json(ctx, rd, timeout=5.0)
        p_after = tmp_cap(ctx, "h03_after")
        tray_box = wait_until(
            lambda: (ctx.visual.capture(p_after) and find_diff_bbox(p_before, p_after, box=bar_box, threshold=10)),
            timeout=4.0,
            desc="SNI tray slot rendered",
        )
        tx, ty = tray_box[0] + tray_box[2] // 2, tray_box[1] + tray_box[3] // 2

        # Left click -> Activate
        ctx.input.click(tx, ty, button="left")
        wait_until(
            lambda: wait_for_guest_json(ctx, st, timeout=1.0)["counts"]["Activate"] >= 1,
            timeout=4.0,
            desc="SNI Activate on left click",
        )

        # Right click -> kaze-tray-menu -> click item -> Event("clicked")
        ctx.input.click(tx, ty, button="right")
        menu_lay = wait_until(
            lambda: (find_layers(ctx, "tray-menu", "tray_menu", "menu") or [None])[0],
            timeout=4.0,
            desc="kaze-tray-menu layer open",
        )
        mx = menu_lay["x"] + menu_lay["w"] // 2
        my = menu_lay["y"] + max(12, int(menu_lay["h"] * 0.30))
        ctx.input.click(mx, my, button="left")

        wait_until(
            lambda: any(
                e.get("op") == "MenuEvent" and e.get("event_id") == "clicked"
                for e in wait_for_guest_json(ctx, st, timeout=1.0).get("events", [])
            ),
            timeout=4.0,
            desc="dbusmenu Event('clicked') received",
        )

        if find_layers(ctx, "tray-menu", "tray_menu", "menu"):
            ctx.input.key("esc")
        wait_until(lambda: not find_layers(ctx, "tray-menu", "tray_menu", "menu"), timeout=3.0, desc="tray menu closed")

        time.sleep(0.3)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)

        # Stopping SNI app removes slot cleanly
        proc.stop()
        wait_until(
            lambda: "h03_test" not in ctx.kaze_msg(["tray-list"]).stdout,
            timeout=4.0,
            desc="SNI item removed after app exit",
        )
        p_gone = tmp_cap(ctx, "h03_gone")
        ctx.visual.capture(p_gone)
        if ctx.visual.pixel_diff_ratio(p_before, p_gone, box=tray_box) > 0.002:
            raise AssertionError("Tray slot visually remained on bar after SNI app terminated")
    finally:
        proc.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(st)} {shlex.quote(rd)}", timeout=4.0)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("H01", lambda: _case_h01(ctx)),
        ("H02", lambda: _case_h02(ctx)),
        ("H03", lambda: _case_h03(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
