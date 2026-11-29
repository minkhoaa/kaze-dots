"""Suite V (5M) — Comprehensive Settings GUI (V01..V04)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    _gq,
    clip_set_bytes,
    ensure_daemon,
    find_bar_layer,
    find_diff_bbox,
    find_diff_clusters_y,
    guest_file_exists,
    guest_sha256,
    hypr_clients,
    read_guest_file,
    require_cli_contract,
    restart_daemon,
    tmp_cap,
    wait_until,
    write_guest_file,
)

SUITE_ID = "V"
GROUP = "wave3"
CASE_IDS = [f"V{i:02d}" for i in range(1, 5)]

CFG_PATH = "~/.config/kaze-shell/config.toml"
SET_PATH = "~/.local/state/kaze/settings.toml"
TPL_DIR = "~/.config/kaze-shell/templates"


def _settings_client(ctx: SuiteContext) -> dict | None:
    return next(
        (c for c in hypr_clients(ctx) if (c.get("class") or c.get("initialClass")) == "kaze-settings"),
        None,
    )


def _close_settings(ctx: SuiteContext) -> None:
    if _settings_client(ctx):
        ctx.kaze_msg(["settings-toggle"])
        time.sleep(0.2)
    if _settings_client(ctx):
        ctx.input.key("esc")
        time.sleep(0.2)


def _locate_row_control(ctx: SuiteContext, box: tuple[int, int, int, int], query: str) -> tuple[int, int, int, int]:
    """Filter Settings via Ctrl+F and return `(x, y, w, h)` of the matching setting row."""
    ctx.input.combo("ctrl", "f")
    time.sleep(0.15)
    ctx.input.combo("ctrl", "a")
    ctx.input.type_text("__nomatch_v01__", delay_s=0.015)
    time.sleep(0.25)
    p_none = tmp_cap(ctx, "v_none")
    ctx.visual.capture(p_none)

    ctx.input.combo("ctrl", "a")
    ctx.input.type_text(query, delay_s=0.015)
    time.sleep(0.25)
    p_hit = tmp_cap(ctx, "v_hit")
    ctx.visual.capture(p_hit)

    list_box = (box[0] + 240, box[1] + 90, max(100, box[2] - 255), max(100, box[3] - 130))
    clusters = find_diff_clusters_y(p_none, p_hit, box=list_box, threshold=8, min_gap=6)
    if not clusters:
        return (list_box[0], list_box[1] + 20, list_box[2], 48)
    return max(clusters, key=lambda c: c[2] * c[3])


def _case_v01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["settings-open", "settings-toggle"])
    snap = ctx.snapshot_config()
    c_cfg = ctx.tag("v01cfg")
    c_set = ctx.tag("v01set")
    try:
        write_guest_file(ctx, CFG_PATH, f"# {c_cfg}\noffline_mode = false\n")
        write_guest_file(ctx, SET_PATH, f"# {c_set}\n[accessibility]\nfont_scale = 1.25\n")
        sha_cfg = guest_sha256(ctx, CFG_PATH)
        ctx.kaze_msg(["reload"])

        ctx.kaze_msg(["settings-open"])
        cli = wait_until(lambda: _settings_client(ctx), timeout=5.0, desc="kaze-settings xdg_toplevel mapped")
        box = (cli["at"][0], cli["at"][1], cli["size"][0], cli["size"][1])
        cap = tmp_cap(ctx, "v01_gui")
        ctx.visual.capture(cap, region=box)
        if ctx.visual.variance(cap) == 0.0:
            raise AssertionError("Settings GUI rendered blank")
        ctx.save_evidence(cap, "settings_gui.png")

        # Locate `accessibility / font_scale` row via search, then click its per-row [Reset] button on the right
        row = _locate_row_control(ctx, box, "font_scale")
        reset_x = box[0] + box[2] - 60
        reset_y = row[1] + row[3] // 2
        ctx.input.click(reset_x, reset_y, button="left")
        time.sleep(0.45)
        if guest_sha256(ctx, CFG_PATH) != sha_cfg:
            raise AssertionError("config.toml SHA-256 mutated by Settings GUI")
        saved_set = read_guest_file(ctx, SET_PATH)
        if c_set not in saved_set:
            raise AssertionError("Settings GUI stripped comment from settings.toml (toml_edit preservation failed)")
        if "font_scale" in saved_set:
            raise AssertionError("Reset to Default did not remove font_scale override from settings.toml")
    finally:
        _close_settings(ctx)
        ctx.restore_config(snap)


def _case_v02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    watch_out = f"/tmp/kaze-v02-watch-{ctx.session_nonce}.json"
    try:
        write_guest_file(ctx, SET_PATH, "[accessibility]\nfont_scale = 1.0\n")
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["settings-open", "appearance"])
        cli = wait_until(lambda: _settings_client(ctx), timeout=5.0, desc="Settings open for slider coalesce")
        box = (cli["at"][0], cli["at"][1], cli["size"][0], cli["size"][1])
        row = _locate_row_control(ctx, box, "font_scale")

        watch_py = f"""
import json, os, tomllib, time
from pathlib import Path
p = Path(os.environ.get("XDG_STATE_HOME", os.path.expanduser("~/.local/state"))) / "kaze/settings.toml"
seen = set()
bad_toml = 0
t_end = time.monotonic() + 2.0
while time.monotonic() < t_end:
    try:
        st = p.stat()
        key = (st.st_ino, st.st_mtime_ns, st.st_size)
        if key not in seen:
            seen.add(key)
            raw = p.read_text(encoding="utf-8")
            tomllib.loads(raw)
    except tomllib.TOMLDecodeError:
        bad_toml += 1
    except OSError:
        pass
    time.sleep(0.01)
Path({watch_out!r}).write_text(json.dumps({{"writes": len(seen), "bad_toml": bad_toml}}))
"""
        wproc = ctx.start_guest_bg(f"python3 -c {shlex.quote(watch_py)}", "v02_watch", in_session=True)
        time.sleep(0.15)
        # Drag slider control in `font_scale` row 50 steps across 1.0s
        sx = box[0] + int(box[2] * 0.58)
        sy = row[1] + row[3] // 2
        ctx.input.drag(sx, sy, sx + 180, sy, steps=50, duration=1.0)
        wait_until(lambda: not wproc.is_alive(), timeout=5.0, desc="slider watcher finished")
        wstat = json.loads(read_guest_file(ctx, watch_out))
        if wstat["bad_toml"] != 0:
            raise AssertionError(f"Settings slider produced {wstat['bad_toml']} truncated/invalid TOML reads")
        if wstat["writes"] > 10:
            raise AssertionError(f"50-step slider was not coalesced (writes={wstat['writes']} > 10)")

        # IPC config change updates live open Settings GUI
        p0 = tmp_cap(ctx, "v02_before_ipc")
        ctx.visual.capture(p0, region=box)
        ctx.kaze_msg(["config-set", "accessibility.high_contrast", "true"])
        ctx.kaze_msg(["config-set", "accessibility.font_scale", "1.5"])
        time.sleep(0.45)
        p1 = tmp_cap(ctx, "v02_after_ipc")
        ctx.visual.capture(p1, region=box)
        if ctx.visual.pixel_diff_ratio(p0, p1) < 0.0003:
            raise AssertionError("IPC config-set did not live-update open Settings GUI")
    finally:
        _close_settings(ctx)
        ctx.guest_exec(f"rm -f {shlex.quote(watch_out)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_v03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    try:
        # 1. Navigate 12 pages
        pages = ("general", "appearance", "bar", "dock", "island", "notifications", "launcher", "wallpaper", "theme", "plugins", "canvas", "lockscreen")
        page_shots: list[str] = []
        for idx, pg in enumerate(pages):
            if ctx.kaze_msg(["settings-open", pg]).rc != 0:
                raise AssertionError(f"settings-open {pg!r} failed")
            cli = wait_until(lambda: _settings_client(ctx), timeout=5.0, desc=f"settings page {pg}")
            time.sleep(0.15)
            cap = tmp_cap(ctx, f"v03_pg_{idx}")
            ctx.visual.capture(cap, region=(cli["at"][0], cli["at"][1], cli["size"][0], cli["size"][1]))
            if ctx.visual.variance(cap) == 0.0:
                raise AssertionError(f"Settings page '{pg}' rendered blank")
            page_shots.append(cap)
        if ctx.visual.pixel_diff_ratio(page_shots[0], page_shots[-1]) < 0.0005:
            raise AssertionError("Settings pages did not switch across 12 pages")

        # 2. Search in EN and VI
        cli = _settings_client(ctx)
        assert cli is not None
        box = (cli["at"][0], cli["at"][1], cli["size"][0], cli["size"][1])
        ctx.input.combo("ctrl", "f")
        time.sleep(0.15)
        ctx.input.type_text("clock", delay_s=0.02)
        time.sleep(0.25)
        p_en = tmp_cap(ctx, "v03_search_en")
        ctx.visual.capture(p_en, region=box)

        ctx.input.combo("ctrl", "a")
        clip_set_bytes(ctx, "âm thanh".encode("utf-8"))
        ctx.input.combo("ctrl", "v")
        time.sleep(0.25)
        p_vi = tmp_cap(ctx, "v03_search_vi")
        ctx.visual.capture(p_vi, region=box)
        if ctx.visual.pixel_diff_ratio(p_en, p_vi) < 0.0002:
            raise AssertionError("Settings search EN vs VI produced identical output")

        # 3. Deep-link settings-open widget:<id> + save evidence
        ctx.kaze_msg(["settings-open", "widget:clock"])
        time.sleep(0.35)
        cli = wait_until(lambda: _settings_client(ctx), timeout=4.0, desc="settings deep-link open")
        p_dl = tmp_cap(ctx, "v03_deeplink")
        ctx.visual.capture(p_dl, region=(cli["at"][0], cli["at"][1], cli["size"][0], cli["size"][1]))
        ctx.save_evidence(p_dl, "settings_search_deeplink.png")
        _close_settings(ctx)

        # 4. Middle-click from bar opens Settings
        bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="bar for middle-click")
        ctx.input.click(bar["x"] + bar["w"] // 2, bar["y"] + bar["h"] // 2, button="middle")
        wait_until(lambda: _settings_client(ctx), timeout=4.0, desc="bar middle-click opened Settings")
    finally:
        _close_settings(ctx)


def _case_v04(ctx: SuiteContext) -> None:
    snap = ctx.snapshot_config()
    pid = restart_daemon(ctx)
    hdir = f"/tmp/kaze-v04-{ctx.session_nonce}"
    cache_dir = ctx.in_session('printf %s "${XDG_CACHE_HOME:-$HOME/.cache}"', timeout=5.0, check=True).stdout.strip()
    out_dir = f"{cache_dir}/kaze-v04-{ctx.session_nonce}"
    tpl_id = f"v04-fail-{ctx.session_nonce}"
    tpl_path = f"{TPL_DIR}/{tpl_id}.toml"
    retry_log = f"{hdir}/retry.log"
    try:
        # 1. Reset any prior template status and capture baseline Settings view without warnings
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["theme-apply"])
        time.sleep(0.3)
        ctx.kaze_msg(["settings-open", "theme"])
        cli0 = wait_until(lambda: _settings_client(ctx), timeout=5.0, desc="Settings clean baseline open")
        box0 = (cli0["at"][0], cli0["at"][1], cli0["size"][0], cli0["size"][1])
        time.sleep(0.25)
        p_clean = tmp_cap(ctx, "v04_clean")
        ctx.visual.capture(p_clean, region=box0)
        _close_settings(ctx)
        wait_until(lambda: _settings_client(ctx) is None, timeout=4.0, desc="Settings baseline closed")

        # 2. Configure real failing post_hook template + deprecated key
        ctx.guest_exec(
            f"mkdir -p {shlex.quote(hdir)} {shlex.quote(out_dir)} && "
            f"printf '#!/bin/sh\\necho 1 >> {shlex.quote(retry_log)}\\nexit 1\\n' > {shlex.quote(hdir)}/fail.sh && "
            f"chmod +x {shlex.quote(hdir)}/fail.sh",
            timeout=6.0,
            check=True,
        )
        tpl_body = (
            f"output_path = {json.dumps(out_dir + '/out.txt')}\n"
            f'body = "primary={{{{primary.hex}}}}\\n"\n'
            f"post_hook = {json.dumps(hdir + '/fail.sh')}\n"
        )
        write_guest_file(ctx, tpl_path, tpl_body)
        cfg = f"""
deprecated_blind_key_v04 = true

[theming]
templates = ["gtk4", "{tpl_id}"]

[theming.firefox]
enabled = true
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["theme-apply"])
        wait_until(lambda: guest_file_exists(ctx, retry_log), timeout=5.0, desc="V04 failing post_hook executed")
        cnt0 = len([ln for ln in read_guest_file(ctx, retry_log).splitlines() if ln.strip()])
        if cnt0 < 1:
            raise AssertionError("Failing template post_hook did not record initial execution")

        # 3. Compare normal vs warning Settings view and click Retry button on Template Warning Banner
        ctx.kaze_msg(["settings-open", "theme"])
        cli = wait_until(lambda: _settings_client(ctx), timeout=5.0, desc="Settings open with warning banner")
        box = (cli["at"][0], cli["at"][1], cli["size"][0], cli["size"][1])
        time.sleep(0.3)
        p_warn = tmp_cap(ctx, "v04_warn")
        ctx.visual.capture(p_warn, region=box)
        if ctx.visual.variance(p_warn) == 0.0:
            raise AssertionError("Settings warning banner view rendered blank")
        if ctx.visual.pixel_diff_ratio(p_clean, p_warn) < 0.002:
            raise AssertionError("Template Warning Banner did not appear vs normal Settings view")

        # Exclude rounded-corner backdrop margin so async OOTB wallpaper settle never masks banner diff_box.
        interior_box = (24, 56, max(100, box[2] - 48), max(100, box[3] - 80))
        diff_box = find_diff_bbox(p_clean, p_warn, box=interior_box, threshold=10)
        if not diff_box:
            raise AssertionError("Could not locate Template Warning Banner diff box")
        # Retry button sits on the right side of the warning banner near the top of the diff region
        banner_mid_y = box[1] + diff_box[1] + min(22, max(10, diff_box[3] // 2))
        retry_x = box[0] + diff_box[0] + max(40, diff_box[2] - 48)
        ctx.input.click(retry_x, banner_mid_y, button="left")
        wait_until(
            lambda: len([ln for ln in read_guest_file(ctx, retry_log).splitlines() if ln.strip()]) > cnt0,
            timeout=4.0,
            desc="Retry button on warning banner re-executed fail.sh",
        )
        _close_settings(ctx)

        # 4. Restore clean config, then 10x open/close -> memfd + PSS <= baseline + 1.5 MiB
        ctx.guest_exec(f"bash -lc {shlex.quote('rm -f ' + _gq(tpl_path))}", timeout=4.0)
        ctx.restore_config(snap)
        pid = restart_daemon(ctx)
        time.sleep(0.5)
        m0 = ctx.proc.proc_metrics(pid)
        for _ in range(10):
            ctx.kaze_msg(["settings-open"])
            wait_until(lambda: _settings_client(ctx), timeout=4.0, desc="settings open cycle")
            _close_settings(ctx)
            wait_until(lambda: _settings_client(ctx) is None, timeout=4.0, desc="settings close cycle")

        time.sleep(1.0)
        m1 = ctx.proc.proc_metrics(pid)
        ok, msg = ctx.proc.check_memfd_stable(m0, m1, max_delta=1)
        if not ok:
            raise AssertionError(msg)
        if m1["pss_kib"] - m0["pss_kib"] > 1536:
            raise AssertionError(f"Settings leaked {m1['pss_kib'] - m0['pss_kib']} KiB PSS (> 1536 KiB)")
    finally:
        _close_settings(ctx)
        ctx.guest_exec(f"bash -lc {shlex.quote('rm -f ' + _gq(tpl_path))}", timeout=4.0)
        ctx.guest_exec(f"rm -rf {shlex.quote(hdir)} {shlex.quote(out_dir)}", timeout=5.0)
        ctx.restore_config(snap)
        ctx.kaze_msg(["theme-apply"])


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("V01", lambda: _case_v01(ctx)),
        ("V02", lambda: _case_v02(ctx)),
        ("V03", lambda: _case_v03(ctx)),
        ("V04", lambda: _case_v04(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
