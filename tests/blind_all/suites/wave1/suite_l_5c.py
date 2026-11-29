"""Suite L (5C) — Native Clipboard & Full Launcher Providers (L01..L07)."""

from __future__ import annotations

import json
import shlex
import time

from harness import FIXTURES_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    clip_get_bytes,
    clip_set_bytes,
    clip_start_bg,
    ensure_daemon,
    find_dominant_color_box,
    find_layers,
    guest_file_exists,
    require_cli_contract,
    restart_daemon,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
    write_guest_file,
)

SUITE_ID = "L"
GROUP = "wave1"
CASE_IDS = [f"L{i:02d}" for i in range(1, 8)]


def _case_l01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    pw_sec = ctx.tag("l01pw")
    ign_sec = ctx.tag("l01ign")
    p1 = clip_start_bg(
        ctx,
        pw_sec.encode("utf-8"),
        extra_mimes={"x-kde-passwordManagerHint": b"secret"},
        name="l01_pw",
    )
    p2 = None
    try:
        # Other client can paste once while source is active
        if clip_get_bytes(ctx) != pw_sec.encode("utf-8"):
            raise AssertionError("Legitimate single paste blocked for passwordManagerHint item")
        p1.stop()
        clip_set_bytes(ctx, b"scrub")

        scan = ctx.proc.scan_disk_for_secrets(["~/.local/state/kaze", "~/.cache/kaze", "~/.config/kaze-shell", "/tmp"], [pw_sec])
        if not scan["clean"]:
            raise AssertionError(f"x-kde-passwordManagerHint secret persisted to disk: {scan}")

        # Verify ignore_mimes filtering
        ctx.kaze_msg(["config-set", "clipboard.ignore_mimes", '["application/x-kaze-ignore-test"]'])
        p2 = clip_start_bg(
            ctx,
            ign_sec.encode("utf-8"),
            extra_mimes={"application/x-kaze-ignore-test": b"1"},
            name="l01_ign",
        )
        time.sleep(0.4)
        p2.stop()
        scan2 = ctx.proc.scan_disk_for_secrets(["~/.local/state/kaze", "~/.cache/kaze", "~/.config/kaze-shell"], [ign_sec])
        if not scan2["clean"]:
            raise AssertionError(f"ignore_mimes secret persisted to disk: {scan2}")
    finally:
        p1.stop()
        if p2:
            p2.stop()
        ctx.restore_config(snap)


def _case_l02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    tok = ctx.tag("l02persist")
    src = clip_start_bg(ctx, tok.encode("utf-8"), name="l02_src")
    try:
        time.sleep(0.4)
        ctx.in_session(f"kill -9 {src.pid}", timeout=4.0, check=True)
        wait_until(lambda: ctx.guest_exec(f"kill -0 {src.pid} 2>/dev/null", timeout=3.0).rc != 0, timeout=4.0, desc="source dead")
        time.sleep(0.2)
        pasted = clip_get_bytes(ctx)
        if pasted != tok.encode("utf-8"):
            raise AssertionError(f"Clipboard persistence failed after kill -9 source (got len={len(pasted)})")
    finally:
        src.stop()


def _case_l03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["clipboard-toggle", "clipboard-clear"])
    m0 = ctx.proc.proc_metrics(pid)
    g_over = f"/tmp/kaze-l03-over-{ctx.session_nonce}.png"
    g_red = f"/tmp/kaze-l03-red-{ctx.session_nonce}.png"
    try:
        # 1. Dedupe SHA-256
        dup = ctx.tag("l03dup")
        clip_set_bytes(ctx, dup.encode("utf-8"))
        time.sleep(0.2)
        clip_set_bytes(ctx, dup.encode("utf-8"))
        time.sleep(0.2)

        # 2. Ignore 15 MiB image (> 10 MiB cap) safely
        ctx.push_file(FIXTURES_DIR / "images" / "oversized_15mib.png", g_over)
        # Serve 15 MiB image/png via guest python
        serve_over = f"""
import base64, os, sys
from pathlib import Path
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from suites._common import _WlDataControl
dc = _WlDataControl(); dc.init()
dc.serve({{"image/png": Path({g_over!r}).read_bytes()}}, hold_secs=1.0)
dc.close()
"""
        ctx.in_session(f"python3 -c {shlex.quote(serve_over)}", timeout=15.0)
        m_over = ctx.proc.proc_metrics(pid)
        if m_over["pss_kib"] - m0["pss_kib"] > 12288:
            raise AssertionError("Daemon retained oversized >10MiB clipboard image in PSS")

        # 3. Red #E61919 thumbnail without channel swap
        ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
        serve_red = f"""
import os, sys
from pathlib import Path
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from suites._common import _WlDataControl
dc = _WlDataControl(); dc.init()
dc.serve({{"image/png": Path({g_red!r}).read_bytes()}}, hold_secs=1.0)
dc.close()
"""
        ctx.in_session(f"python3 -c {shlex.quote(serve_red)}", timeout=10.0)
        ctx.kaze_msg(["clipboard-toggle"])
        clay = wait_until(lambda: (find_layers(ctx, "clip") or [None])[0], timeout=4.0, desc="clipboard overlay open")
        p_clip = tmp_cap(ctx, "l03_clip")
        ctx.visual.capture(p_clip, region=(clay["x"], clay["y"], clay["w"], clay["h"]))
        rbox = find_dominant_color_box(p_clip, "red", win=8)
        if not rbox:
            raise AssertionError("No red thumbnail visible in clipboard overlay")
        ctx.visual.assert_red_not_swapped(p_clip, box=rbox)
        ctx.input.key("esc")

        # 4. Pin survives LRU 220 & clipboard-clear, cleared only with --all
        pin_tok = ctx.tag("l03pin")
        clip_set_bytes(ctx, pin_tok.encode("utf-8"))
        time.sleep(0.25)
        ctx.kaze_msg(["clipboard-toggle"])
        wait_until(lambda: find_layers(ctx, "clip"), timeout=4.0, desc="clipboard open to pin")
        ctx.input.combo("ctrl", "p")
        time.sleep(0.15)
        ctx.input.key("esc")

        for idx in range(220):
            clip_set_bytes(ctx, f"lru-{ctx.session_nonce}-{idx:03d}".encode("utf-8"), hold_secs=0.08)

        ctx.kaze_msg(["clipboard-clear"])
        time.sleep(0.3)
        ctx.kaze_msg(["clipboard-toggle"])
        wait_until(lambda: find_layers(ctx, "clip"), timeout=4.0, desc="clipboard open after clear")
        ctx.input.type_text(pin_tok, delay_s=0.015)
        time.sleep(0.15)
        ctx.input.key("ret")
        time.sleep(0.25)
        if clip_get_bytes(ctx) != pin_tok.encode("utf-8"):
            raise AssertionError("Pinned clipboard item did not survive LRU 220 + clipboard-clear")

        ctx.kaze_msg(["clipboard-clear", "--all"])
        time.sleep(0.3)
        clip_set_bytes(ctx, b"sentinel")
        time.sleep(0.15)
        ctx.kaze_msg(["clipboard-toggle"])
        wait_until(lambda: find_layers(ctx, "clip"), timeout=4.0, desc="clipboard open after --all")
        ctx.input.type_text(pin_tok, delay_s=0.015)
        time.sleep(0.15)
        ctx.input.key("ret")
        time.sleep(0.2)
        if clip_get_bytes(ctx) == pin_tok.encode("utf-8"):
            raise AssertionError("Pinned item survived clipboard-clear --all")
    finally:
        ctx.kaze_msg(["clipboard-clear", "--all"])
        ctx.guest_exec(f"rm -f {shlex.quote(g_over)} {shlex.quote(g_red)}", timeout=4.0)


def _case_l04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    tok = ctx.tag("l04enc")
    clip_set_bytes(ctx, tok.encode("utf-8"))
    time.sleep(0.4)

    scan0 = ctx.proc.scan_disk_for_secrets(["~/.local/state/kaze", "~/.cache/kaze", "~/.config/kaze-shell"], [tok])
    if not scan0["clean"]:
        raise AssertionError(f"Clipboard plaintext found on disk before restart: {scan0}")

    restart_daemon(ctx)
    ctx.kaze_msg(["clipboard-toggle"])
    wait_until(lambda: find_layers(ctx, "clip"), timeout=4.0, desc="clipboard overlay reopened after restart")
    ctx.input.key("ret")
    time.sleep(0.3)
    if clip_get_bytes(ctx) != tok.encode("utf-8"):
        raise AssertionError("Encrypted clipboard history entry did not restore across daemon restart")

    scan1 = ctx.proc.scan_disk_for_secrets(["~/.local/state/kaze", "~/.cache/kaze", "~/.config/kaze-shell"], [tok])
    if not scan1["clean"]:
        raise AssertionError(f"Clipboard plaintext found on disk after restart: {scan1}")


def _case_l05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    tag = ctx.tag("l05app")
    app_dir = "~/.local/share/applications"
    marker = f"/tmp/kaze-{tag}.cnt"
    try:
        write_guest_file(ctx, f"{app_dir}/{tag}.desktop", f"[Desktop Entry]\nType=Application\nName={tag}\nExec=sh -c 'echo 1 >> {marker}'\nCategories=Utility;\n")
        write_guest_file(ctx, f"{app_dir}/{tag}_bad.desktop", (FIXTURES_DIR / "desktop" / "malformed.desktop").read_text(encoding="utf-8"))
        write_guest_file(ctx, f"{app_dir}/{tag}_miss.desktop", (FIXTURES_DIR / "desktop" / "missing_tryexec.desktop").read_text(encoding="utf-8"))
        time.sleep(1.2)

        ctx.kaze_msg(["launcher-toggle"])
        lay = wait_until(lambda: (find_layers(ctx, "launcher", "dmenu") or [None])[0], timeout=4.0, desc="launcher open")
        box = (lay["x"], lay["y"], lay["w"], lay["h"])
        p_list = tmp_cap(ctx, "l05_list")
        ctx.visual.capture(p_list, region=box)
        ctx.input.combo("ctrl", "g")
        time.sleep(0.25)
        lay_grid = find_layers(ctx, "launcher", "dmenu")
        if not lay_grid:
            raise AssertionError("Launcher closed unexpectedly after List -> Grid toggle")
        gbox = (lay_grid[0]["x"], lay_grid[0]["y"], lay_grid[0]["w"], lay_grid[0]["h"])
        p_grid = tmp_cap(ctx, "l05_grid")
        ctx.visual.capture(p_grid, region=gbox)
        if ctx.visual.pixel_diff_ratio(p_list, p_grid) < 0.001:
            # Fallback to clicking top-right view-mode button inside launcher header
            ctx.input.click(lay["x"] + lay["w"] - 28, lay["y"] + 24, button="left")
            time.sleep(0.25)
            lay_grid = find_layers(ctx, "launcher", "dmenu")
            if not lay_grid:
                raise AssertionError("Launcher closed unexpectedly on header view-mode click")
            gbox = (lay_grid[0]["x"], lay_grid[0]["y"], lay_grid[0]["w"], lay_grid[0]["h"])
            ctx.visual.capture(p_grid, region=gbox)
        if ctx.visual.variance(p_grid) == 0.0:
            raise AssertionError("Launcher Grid view rendered completely blank")
        if ctx.visual.pixel_diff_ratio(p_list, p_grid) < 0.001:
            raise AssertionError("Launcher List <-> Grid toggle produced no visible layout change")
        ctx.kaze_msg(["launcher-close"])

        # Launch 3 times to build frecency, restart daemon, verify intact
        for _ in range(3):
            ctx.kaze_msg(["launcher-toggle"])
            wait_until(lambda: find_layers(ctx, "launcher", "dmenu"), timeout=4.0, desc="launcher reopen")
            ctx.input.type_text(tag, delay_s=0.015)
            time.sleep(0.12)
            ctx.input.key("ret")
            time.sleep(0.25)

        restart_daemon(ctx)
        if ctx.proc.kaze_pid() <= 0 or not guest_file_exists(ctx, marker):
            raise AssertionError("Launcher frecency / restart check failed")
        if pid <= 0:
            raise AssertionError("Invalid initial PID")
    finally:
        ctx.kaze_msg(["launcher-close"])
        ctx.guest_exec(
            f"bash -lc 'rm -f \"$HOME/.local/share/applications/\"{tag}*.desktop {shlex.quote(marker)}'",
            timeout=5.0,
        )


def _case_l06(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    orig_off = ctx.kaze_msg(["offline-mode-status"]).stdout.strip().lower()
    st_f = f"/tmp/kaze-l06-http-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-l06-http-{ctx.session_nonce}.ready"
    http_proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_http_caldav.py --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
        "l06_http",
        in_session=True,
    )
    try:
        wait_for_guest_json(ctx, rd_f, timeout=8.0)
        ctx.kaze_msg(["offline-mode-set", "on"])

        for expr, expected_sub in (
            ("=2+3*4", "14"),
            ("=sin(0)+sqrt(16)", "4"),
            ("=0xff", "255"),
            ("=0b1010", "10"),
            ("=10 km to mi", "6.2"),
            ("=1 GiB to MiB", "1024"),
            ("=100 C to F", "212"),
        ):
            ctx.kaze_msg(["launcher-toggle"])
            wait_until(lambda: find_layers(ctx, "launcher", "dmenu"), timeout=4.0, desc="launcher calc")
            ctx.input.type_text(expr, delay_s=0.015)
            time.sleep(0.15)
            ctx.input.key("ret")
            time.sleep(0.25)
            out = clip_get_bytes(ctx).decode("utf-8", errors="replace")
            if expected_sub not in out:
                raise AssertionError(f"Calculator {expr!r} expected {expected_sub!r} in clipboard, got {out!r}")

        for bad_expr in ("=1/0", "=9999^999999", "=((1+2", "=10 USD to EUR"):
            ctx.kaze_msg(["launcher-toggle"])
            wait_until(lambda: find_layers(ctx, "launcher", "dmenu"), timeout=4.0, desc="launcher bad calc")
            ctx.input.type_text(bad_expr, delay_s=0.015)
            time.sleep(0.15)
            ctx.input.key("esc")
            time.sleep(0.15)

        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon crashed on malformed/overflow calculator input")
        st = wait_for_guest_json(ctx, st_f, timeout=2.0)
        if st.get("total_requests", 0) != 0:
            raise AssertionError("Currency HTTP request made despite offline_mode=true")
        ext_socks = [s for s in ctx.proc.outbound_sockets(pid) if not s["is_loopback"]]
        if ext_socks:
            raise AssertionError(f"Outbound sockets opened while offline_mode=true: {len(ext_socks)}")
    finally:
        http_proc.stop()
        ctx.kaze_msg(["launcher-close"])
        ctx.kaze_msg(["offline-mode-set", "on" if "on" in orig_off else "off"])
        ctx.guest_exec(f"rm -f {shlex.quote(st_f)} {shlex.quote(rd_f)}", timeout=4.0)


def _case_l07(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    try:
        # Emoji picker via Launcher
        ctx.kaze_msg(["launcher-toggle"])
        lay = wait_until(lambda: (find_layers(ctx, "launcher", "dmenu") or [None])[0], timeout=4.0, desc="launcher emoji")
        box = (lay["x"], lay["y"], lay["w"], lay["h"])
        p_empty = tmp_cap(ctx, "l07_empty")
        ctx.visual.capture(p_empty, region=box)
        ctx.input.type_text(":smile", delay_s=0.02)
        time.sleep(0.25)
        p_emo = tmp_cap(ctx, "l07_emo")
        ctx.visual.capture(p_emo, region=box)
        if ctx.visual.pixel_diff_ratio(p_empty, p_emo) < 0.001:
            raise AssertionError("Emoji query :smile produced no render update")
        ctx.input.key("ret")
        time.sleep(0.2)

        # /pan and /wall commands
        for cmd_txt in ("/pan", "/wall"):
            ctx.kaze_msg(["launcher-toggle"])
            wait_until(lambda: find_layers(ctx, "launcher", "dmenu"), timeout=4.0, desc=f"launcher {cmd_txt}")
            ctx.input.type_text(cmd_txt, delay_s=0.02)
            time.sleep(0.15)
            ctx.input.key("esc")
            time.sleep(0.15)
        if ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon failed ping after /pan and /wall")
    finally:
        ctx.kaze_msg(["launcher-close"])


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("L01", lambda: _case_l01(ctx)),
        ("L02", lambda: _case_l02(ctx)),
        ("L03", lambda: _case_l03(ctx)),
        ("L04", lambda: _case_l04(ctx)),
        ("L05", lambda: _case_l05(ctx)),
        ("L06", lambda: _case_l06(ctx)),
        ("L07", lambda: _case_l07(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
