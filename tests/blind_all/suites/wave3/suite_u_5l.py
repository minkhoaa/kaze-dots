"""Suite U (5L) — Wallpaper 12 FX, Overview Backdrop, App Theming & Firefox Host (U01..U06)."""

from __future__ import annotations

import json
from pathlib import Path
import re
import shlex
import time
from typing import Any

from harness import FIXTURES_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    _gq,
    create_headless_output,
    ensure_daemon,
    find_layers,
    guest_file_exists,
    inspect_json,
    launch_probe,
    read_guest_file,
    remove_headless_output,
    require_cli_contract,
    restart_daemon,
    tmp_cap,
    wait_until,
    write_guest_file,
)

SUITE_ID = "U"
GROUP = "wave3"
CASE_IDS = [f"U{i:02d}" for i in range(1, 7)]

SET_PATH = "~/.local/state/kaze/settings.toml"
TPL_DIR = "~/.config/kaze-shell/templates"
FX_12 = ("fade", "wipe", "disc", "stripes", "zoom", "honeycomb", "vortex", "pixel", "diamond", "golden", "melt", "crt")


def _case_u01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    g_dir = f"/tmp/kaze-u01-{ctx.session_nonce}"
    try:
        ctx.guest_exec(f"mkdir -p {shlex.quote(g_dir)}", timeout=4.0, check=True)
        for ext in ("png", "jpg", "webp", "avif", "heif"):
            ctx.push_file(FIXTURES_DIR / "images" / f"red_e61919.{ext}", f"{g_dir}/red.{ext}")
        ctx.push_file(FIXTURES_DIR / "images" / "blue_1919e6.png", f"{g_dir}/blue.png")
        ctx.push_file(FIXTURES_DIR / "images" / "stripes.png", f"{g_dir}/stripes.png")
        ctx.push_file(FIXTURES_DIR / "images" / "truncated_100b.png", f"{g_dir}/trunc.png")

        ctx.kaze_msg(["bar-hide"])
        time.sleep(0.3)
        desk_box = (120, 120, 1680, 840)

        # Solid colors #E61919 and #1A2B3C (channel-swap guard)
        ctx.kaze_msg(["wallpaper-set", "color:#E61919"])
        time.sleep(0.4)
        p_red = tmp_cap(ctx, "u01_col_red")
        ctx.visual.capture(p_red)
        ctx.visual.assert_red_not_swapped(p_red, box=desk_box)

        ctx.kaze_msg(["wallpaper-set", "color:#1A2B3C"])
        time.sleep(0.4)
        p_hex = tmp_cap(ctx, "u01_col_hex")
        ctx.visual.capture(p_hex)
        mr, mg, mb = ctx.visual.mean_rgb(p_hex, box=desk_box)
        if not (abs(mr - 26) < 18 and abs(mg - 43) < 18 and abs(mb - 60) < 18 and mb > mr):
            raise AssertionError(f"color:#1A2B3C RGB mismatch/swapped: ({mr:.1f}, {mg:.1f}, {mb:.1f})")

        # 5 formats (PNG, JPEG, WebP, AVIF, HEIF)
        for ext in ("png", "jpg", "webp", "avif", "heif"):
            r = ctx.kaze_msg(["wallpaper-set", f"{g_dir}/red.{ext}"], timeout=8.0)
            if r.rc != 0:
                raise AssertionError(f"wallpaper-set {ext} failed rc={r.rc}: {r.stderr.strip()}")
            time.sleep(0.35)
            cap = tmp_cap(ctx, f"u01_fmt_{ext}")
            ctx.visual.capture(cap)
            ctx.visual.assert_red_not_swapped(cap, box=desk_box)

        # 6 fill modes (fill, fit, stretch, center, tile, span)
        fill_shots: dict[str, str] = {}
        create_headless_output(ctx, "Virtual-2", "Virtual-2,1280x720@60,1920x0,1")
        for mode in ("fill", "fit", "stretch", "center", "tile", "span"):
            ctx.kaze_msg(["config-set", "wallpaper.fill_mode", mode])
            ctx.kaze_msg(["wallpaper-set", f"{g_dir}/stripes.png"])
            time.sleep(0.35)
            cap = tmp_cap(ctx, f"u01_mode_{mode}")
            ctx.visual.capture(cap)
            if ctx.visual.variance(cap, box=desk_box) == 0.0:
                raise AssertionError(f"Wallpaper fill mode '{mode}' rendered blank")
            fill_shots[mode] = cap
        remove_headless_output(ctx, "Virtual-2")
        if ctx.visual.pixel_diff_ratio(fill_shots["center"], fill_shots["tile"], box=desk_box) < 0.01:
            raise AssertionError("Wallpaper fill modes 'center' and 'tile' produced identical desktop pixels")

        # Missing/truncated image preserves previous valid wallpaper
        ctx.kaze_msg(["wallpaper-set", f"{g_dir}/blue.png"])
        time.sleep(0.35)
        p_blue = tmp_cap(ctx, "u01_blue")
        ctx.visual.capture(p_blue)
        ctx.visual.assert_blue_not_swapped(p_blue, box=desk_box)

        ctx.kaze_msg(["wallpaper-set", f"{g_dir}/nonexistent.png"])
        ctx.kaze_msg(["wallpaper-set", f"{g_dir}/trunc.png"])
        time.sleep(0.35)
        p_after_err = tmp_cap(ctx, "u01_after_err")
        ctx.visual.capture(p_after_err)
        ctx.visual.assert_blue_not_swapped(p_after_err, box=desk_box)
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed on missing/truncated wallpaper")
    finally:
        ctx.kaze_msg(["wallpaper-clear"])
        remove_headless_output(ctx, "Virtual-2")
        ctx.kaze_msg(["bar-show"])
        ctx.guest_exec(f"rm -rf {shlex.quote(g_dir)}", timeout=5.0)
        ctx.restore_config(snap)


def _case_u02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["wallpaper-transition", "wallpaper-set"])
    snap = ctx.snapshot_config()
    m0 = ctx.proc.proc_metrics(pid)
    g_red = f"/tmp/kaze-u02-red-{ctx.session_nonce}.png"
    g_blue = f"/tmp/kaze-u02-blue-{ctx.session_nonce}.png"
    try:
        ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
        ctx.push_file(FIXTURES_DIR / "images" / "blue_1919e6.png", g_blue)
        ctx.kaze_msg(["bar-hide"])
        ctx.kaze_msg(["wallpaper-set", g_blue])
        time.sleep(0.4)

        for idx, fx in enumerate(FX_12):
            target_img = g_red if idx % 2 == 0 else g_blue
            if ctx.kaze_msg(["wallpaper-transition", fx]).rc != 0:
                raise AssertionError(f"wallpaper-transition {fx} failed")
            burst_dir = f"/tmp/kaze-u02-b-{idx}-{ctx.session_nonce}"
            burst_py = f"""
import json, os, subprocess, sys
sys.path.insert(0, os.path.expanduser("~/kaze-dots/tests/blind_all"))
from harness.oracle_visual import capture_burst
subprocess.Popen(["kaze-shell", "msg", "wallpaper-set", {target_img!r}], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
files = capture_burst({burst_dir!r}, count=10, interval_ms=40, region=(200, 200, 1520, 680))
print(json.dumps(files))
"""
            res = ctx.in_session(f"python3 -c {shlex.quote(burst_py)}", timeout=15.0, check=True)
            ldir = Path(ctx.tmp_captures_dir) / f"u02_{fx}_{ctx.session_nonce}"
            ldir.mkdir(parents=True, exist_ok=True)
            lfiles = []
            for fi, rf in enumerate(json.loads(res.stdout)):
                lp = str(ldir / f"f_{fi:02d}.png")
                ctx.pull_file(rf, lp)
                lfiles.append(lp)
            ctx.guest_exec(f"rm -rf {shlex.quote(burst_dir)}", timeout=4.0)

            moves = sum(
                1 for i in range(len(lfiles) - 1) if ctx.visual.pixel_diff_ratio(lfiles[i], lfiles[i + 1]) > 0.001
            )
            if moves < 3:
                raise AssertionError(f"Wallpaper FX '{fx}' produced only {moves} intermediate frames (< 3)")

            time.sleep(0.6)
            idle = ctx.proc.sample_idle(pid, 1.5)
            if idle["cpu_pct"] > 0.05:
                raise AssertionError(f"Wallpaper FX '{fx}' CPU remained {idle['cpu_pct']}% > 0.05% after 500ms")

        # Interrupt mid-transition at ~30% repeated 20x -> no RAM/memfd leak
        ctx.kaze_msg(["wallpaper-transition", "vortex"])
        for i in range(20):
            ctx.kaze_msg(["wallpaper-set", g_red if i % 2 == 0 else g_blue])
            time.sleep(0.14)
        time.sleep(1.2)
        m1 = ctx.proc.proc_metrics(pid)
        ok, msg = ctx.proc.check_memfd_stable(m0, m1, max_delta=2)
        if not ok:
            raise AssertionError(msg)
        if m1["pss_kib"] - m0["pss_kib"] > 4096:
            raise AssertionError(f"PSS leaked {m1['pss_kib'] - m0['pss_kib']} KiB after 20x interrupted FX")
    finally:
        ctx.kaze_msg(["wallpaper-clear"])
        ctx.kaze_msg(["bar-show"])
        ctx.guest_exec(f"rm -f {shlex.quote(g_red)} {shlex.quote(g_blue)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_u03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["overview-backdrop"])
    snap = ctx.snapshot_config()
    slide_dir = f"/tmp/kaze-u03-slides-{ctx.session_nonce}"
    probe = None
    lp = rp = ""
    try:
        ctx.guest_exec(f"mkdir -p {shlex.quote(slide_dir)}", timeout=4.0, check=True)
        ctx.push_file(FIXTURES_DIR / "images" / "stripes.png", f"{slide_dir}/01_stripes.png")
        ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", f"{slide_dir}/02_red.png")

        cfg = f"""
[wallpaper]
slideshow = true
interval_secs = 2
pause_on_fullscreen = true
directory = "{slide_dir}"
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["bar-hide"])
        ctx.kaze_msg(["wallpaper-set", f"{slide_dir}/01_stripes.png"])
        ctx.kaze_msg(["reload"])
        time.sleep(0.4)

        p_before = tmp_cap(ctx, "u03_before_fs")
        ctx.visual.capture(p_before, region=(200, 200, 1520, 680))

        # Fullscreen pauses slideshow
        probe, _, lp, rp = launch_probe(ctx, "#1919E6", f"kaze-u03-{ctx.session_nonce}", 1920, 1080, fullscreen=True)
        time.sleep(4.5)
        probe.stop()
        probe = None
        time.sleep(0.15)
        p_after_fs = tmp_cap(ctx, "u03_after_fs")
        ctx.visual.capture(p_after_fs, region=(200, 200, 1520, 680))
        if ctx.visual.pixel_diff_ratio(p_before, p_after_fs) > 0.002:
            raise AssertionError("Wallpaper slideshow advanced while fullscreen window was active")

        # Overview backdrop on / off releases buffer
        m0 = ctx.proc.proc_metrics(pid)
        ctx.kaze_msg(["wallpaper-set", f"{slide_dir}/01_stripes.png"])
        time.sleep(0.35)
        p_raw = tmp_cap(ctx, "u03_raw")
        ctx.visual.capture(p_raw, region=(300, 300, 256, 256))

        if ctx.kaze_msg(["overview-backdrop", "on"]).rc != 0:
            raise AssertionError("overview-backdrop on failed")
        time.sleep(0.5)
        p_bd = tmp_cap(ctx, "u03_bd")
        ctx.visual.capture(p_bd, region=(300, 300, 256, 256))
        if ctx.visual.pixel_diff_ratio(p_raw, p_bd) < 0.01:
            raise AssertionError("overview-backdrop on produced no visible backdrop change")

        if ctx.kaze_msg(["overview-backdrop", "off"]).rc != 0:
            raise AssertionError("overview-backdrop off failed")
        time.sleep(0.4)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        ctx.kaze_msg(["wallpaper-clear"])
        ctx.kaze_msg(["overview-backdrop", "off"])
        ctx.kaze_msg(["bar-show"])
        if probe:
            probe.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(slide_dir)} {shlex.quote(lp)} {shlex.quote(rp)}", timeout=4.0)
        ctx.restore_config(snap)


def _guest_cache_dir(ctx: SuiteContext) -> str:
    return ctx.in_session('printf %s "${XDG_CACHE_HOME:-$HOME/.cache}"', timeout=5.0, check=True).stdout.strip()


def _write_user_template(ctx: SuiteContext, tpl_id: str, **fields: Any) -> str:
    path = f"{TPL_DIR}/{tpl_id}.toml"
    body = "".join(f"{k} = {json.dumps(v)}\n" for k, v in fields.items())
    write_guest_file(ctx, path, body)
    return path


def _case_u04(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    cache_dir = _guest_cache_dir(ctx)
    out_dir = f"{cache_dir}/kaze-u04-{ctx.session_nonce}"
    g_red = f"/tmp/kaze-u04-red-{ctx.session_nonce}.png"
    pwn_in_tmp = f"/tmp/kaze-u04-pwned-{ctx.session_nonce}"
    t_main = f"u04-main-{ctx.session_nonce}"
    t_dyn = f"u04-dyn-{ctx.session_nonce}"
    t_trav_etc = f"u04-trav-etc-{ctx.session_nonce}"
    t_trav_tmp = f"u04-trav-tmp-{ctx.session_nonce}"
    created_tpls: list[str] = []
    try:
        ctx.guest_exec(f"mkdir -p {shlex.quote(out_dir)}", timeout=5.0, check=True)
        ctx.push_file(FIXTURES_DIR / "images" / "red_e61919.png", g_red)
        created_tpls.append(
            _write_user_template(
                ctx,
                t_main,
                output_path=f"{out_dir}/palette.txt",
                body=(
                    "primary={{primary.hex}}\n"
                    "on_primary={{on_primary.hex}}\n"
                    "surface={{surface.hex}}\n"
                    "on_surface={{on_surface.hex}}\n"
                    "primary_rgba={{primary.rgba(0.8)}}\n"
                    "outline={{outline.hex}}\n"
                    "surface_container={{surface_container_highest.hex_stripped}}\n"
                    "mode={{mode}}\n"
                ),
            )
        )
        created_tpls.append(
            _write_user_template(
                ctx,
                t_dyn,
                output_path_dynamic=f"{out_dir}/dyn-{{{{mode}}}}.css",
                body="/* {{mode}} */\n:root { --p: {{primary.hex}}; --s: {{surface.hex}}; }\n",
            )
        )
        created_tpls.append(
            _write_user_template(
                ctx,
                t_trav_etc,
                output_path="/tmp/../../../etc/pwned",
                body="pwn={{primary.hex}}\n",
            )
        )
        created_tpls.append(
            _write_user_template(
                ctx,
                t_trav_tmp,
                output_path=f"/tmp/../../../tmp/kaze-u04-pwned-{ctx.session_nonce}",
                body="pwn={{primary.hex}}\n",
            )
        )
        cfg = f"""
[theming]
templates = ["gtk4", "{t_main}", "{t_dyn}"]

[theming.firefox]
enabled = true
"""
        write_guest_file(ctx, SET_PATH, cfg)
        val_res = ctx.in_session(
            'kaze-shell config validate --strict "${XDG_STATE_HOME:-$HOME/.local/state}/kaze/settings.toml"',
            timeout=6.0,
        )
        if val_res.rc != 0:
            raise AssertionError(
                f"Public theming config failed strict validate: {val_res.stdout or val_res.stderr}"
            )
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["wallpaper-set", g_red])
        ctx.kaze_msg(["theme-set", "dynamic"])
        r_apply = ctx.kaze_msg(["theme-apply"])
        if r_apply.rc != 0:
            raise AssertionError(
                f"theme-apply failed with valid user template config rc={r_apply.rc}: {r_apply.stderr.strip() or r_apply.stdout.strip()}"
            )

        main_out = f"{out_dir}/palette.txt"
        wait_until(lambda: guest_file_exists(ctx, main_out), timeout=6.0, desc="U04 user template output_path written")
        wait_until(
            lambda: guest_file_exists(ctx, f"{out_dir}/dyn-dark.css") or guest_file_exists(ctx, f"{out_dir}/dyn-light.css"),
            timeout=5.0,
            desc="U04 output_path_dynamic written",
        )

        # Verify no unresolved {{...}} placeholders in user outputs or built-in theme outputs
        out_txt = read_guest_file(ctx, main_out)
        dyn_file = f"{out_dir}/dyn-dark.css" if guest_file_exists(ctx, f"{out_dir}/dyn-dark.css") else f"{out_dir}/dyn-light.css"
        dyn_txt = read_guest_file(ctx, dyn_file)
        if "{{" in out_txt or "}}" in out_txt or "{{" in dyn_txt or "}}" in dyn_txt:
            raise AssertionError(f"Unresolved template placeholder in user template output: {out_txt!r} / {dyn_txt!r}")

        scan_py = """
import json
from pathlib import Path
outs = []
for base in (Path.home() / ".local" / "state" / "kaze", Path.home() / ".config" / "gtk-4.0"):
    if base.exists():
        for p in base.rglob("*"):
            if p.is_file() and p.suffix in (".css", ".json", ".toml", ".conf") and p.stat().st_size < 262144:
                txt = p.read_text(encoding="utf-8", errors="replace")
                if "{{" in txt:
                    outs.append({"path": str(p), "unresolved": True})
print(json.dumps(outs))
"""
        unresolved = json.loads(ctx.in_session(f"python3 -c {shlex.quote(scan_py)}", timeout=6.0).stdout or "[]")
        if unresolved:
            raise AssertionError(f"Unresolved template placeholders in generated theme files: {unresolved}")

        # Mandatory WCAG >= 4.5:1 on on_primary/primary and on_surface/surface extracted from rendered output
        colors: dict[str, str] = {}
        for line in out_txt.splitlines():
            m = re.match(r"^(primary|on_primary|surface|on_surface)=(#[0-9a-fA-F]{6,8})$", line.strip())
            if m:
                colors[m.group(1)] = m.group(2)
        missing_cols = [k for k in ("primary", "on_primary", "surface", "on_surface") if k not in colors]
        if missing_cols:
            raise AssertionError(f"Failed to extract valid hex colors {missing_cols} from user template output: {out_txt!r}")
        for fg_k, bg_k in (("on_primary", "primary"), ("on_surface", "surface")):
            ratio = ctx.visual.wcag_contrast(colors[fg_k], colors[bg_k])
            if ratio < 4.5:
                raise AssertionError(f"Material palette {fg_k}/{bg_k} WCAG contrast {ratio:.2f} < 4.5 ({colors[fg_k]} vs {colors[bg_k]})")

        # Verify mode toggle regenerates dynamic path for the opposite mode
        other_dyn = f"{out_dir}/dyn-light.css" if dyn_file.endswith("dyn-dark.css") else f"{out_dir}/dyn-dark.css"
        if ctx.kaze_msg(["theme-mode-toggle"]).rc != 0:
            raise AssertionError("theme-mode-toggle failed")
        wait_until(lambda: guest_file_exists(ctx, other_dyn), timeout=5.0, desc="U04 dynamic path updated on mode toggle")

        # Verify path traversal blocked (apply with traversal templates added)
        cfg_trav = f"""
[theming]
templates = ["gtk4", "{t_main}", "{t_dyn}", "{t_trav_etc}", "{t_trav_tmp}"]

[theming.firefox]
enabled = true
"""
        write_guest_file(ctx, SET_PATH, cfg_trav)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["theme-apply"])
        time.sleep(0.3)
        if guest_file_exists(ctx, "/etc/pwned") or guest_file_exists(ctx, pwn_in_tmp):
            raise AssertionError("Security failure: User Template allowed path traversal outside safe root!")
        insp = inspect_json(ctx)
        statuses = {row["id"]: row for row in insp.get("template_status", []) if isinstance(row, dict) and "id" in row}
        if statuses.get(t_trav_etc, {}).get("ok") is True or statuses.get(t_trav_tmp, {}).get("ok") is True:
            raise AssertionError(f"Security failure: traversal template reported ok=true: {statuses}")
        if not statuses.get(t_main, {}).get("ok") or not statuses.get(t_dyn, {}).get("ok"):
            raise AssertionError(f"Valid user template status not ok: {statuses}")
        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon crashed handling user templates / traversal template")
    finally:
        ctx.kaze_msg(["wallpaper-clear"])
        for tp in created_tpls:
            ctx.guest_exec(f"bash -lc {shlex.quote('rm -f ' + _gq(tp))}", timeout=4.0)
        ctx.guest_exec(f"rm -rf {shlex.quote(out_dir)} {shlex.quote(g_red)} {shlex.quote(pwn_in_tmp)}", timeout=4.0)
        ctx.restore_config(snap)
        restart_daemon(ctx)


def _case_u05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    cache_dir = _guest_cache_dir(ctx)
    out_dir = f"{cache_dir}/kaze-u05-{ctx.session_nonce}"
    pwn_in_tmp = f"/tmp/kaze-u05-pwned-{ctx.session_nonce}"
    t_main = f"u05-main-{ctx.session_nonce}"
    t_hang = f"u05-hang-{ctx.session_nonce}"
    t_after = f"u05-after-{ctx.session_nonce}"
    t_trav = f"u05-trav-{ctx.session_nonce}"
    t_trav_tmp = f"u05-trav-tmp-{ctx.session_nonce}"

    main_out = f"{out_dir}/main.out"
    hang_out = f"{out_dir}/hang.out"
    after_out = f"{out_dir}/after.out"
    order_log = f"{out_dir}/order.log"
    attempts_log = f"{out_dir}/attempts.log"
    retry_flag = f"{out_dir}/retry.flag"
    undo_log = f"{out_dir}/undo.log"
    hang_pid_f = f"{out_dir}/hang.pid"
    hang_late = f"{out_dir}/hang.late"
    old_content = f"OLD-{ctx.session_nonce}\n"
    created_tpls: list[str] = []
    try:
        ctx.guest_exec(f"mkdir -p {shlex.quote(out_dir)}", timeout=5.0, check=True)
        write_guest_file(ctx, main_out, old_content)

        created_tpls.append(
            _write_user_template(
                ctx,
                t_main,
                output_path=main_out,
                body=f"NEW-{ctx.session_nonce} primary={{{{primary.hex}}}}\n",
                pre_hook=(
                    'cur=$(cat "$KAZE_THEME_OUTPUT" 2>/dev/null || echo MISSING); '
                    f'printf "pre:%s\\n" "$cur" >> {shlex.quote(order_log)}'
                ),
                post_hook=(
                    'cur=$(cat "$KAZE_THEME_OUTPUT" 2>/dev/null || echo MISSING); '
                    f'printf "post:%s\\n" "$cur" >> {shlex.quote(order_log)}; '
                    f'if [ ! -e {shlex.quote(retry_flag)} ]; then '
                    f'touch {shlex.quote(retry_flag)}; '
                    f'date +%s%3N >> {shlex.quote(attempts_log)}; exit 75; fi; '
                    f'date +%s%3N >> {shlex.quote(attempts_log)}; '
                    f'printf "post_ok\\n" >> {shlex.quote(order_log)}'
                ),
                undo_hook=f'printf "undo\\n" >> {shlex.quote(undo_log)}',
                retry=2,
            )
        )
        created_tpls.append(
            _write_user_template(
                ctx,
                t_hang,
                output_path=hang_out,
                body="hang={{primary.hex}}\n",
                post_hook=f"(echo $$ > {shlex.quote(hang_pid_f)}; sleep 10; echo survived > {shlex.quote(hang_late)}) & wait",
                timeout_ms=120,
            )
        )
        created_tpls.append(
            _write_user_template(
                ctx,
                t_after,
                output_path=after_out,
                body=f"AFTER-{ctx.session_nonce} surface={{{{surface.hex}}}}\n",
                post_hook=f'printf "after_done\\n" >> {shlex.quote(order_log)}',
            )
        )
        created_tpls.append(
            _write_user_template(
                ctx,
                t_trav,
                output_path="/tmp/../../../etc/pwned",
                body="bad={{primary.hex}}\n",
            )
        )
        created_tpls.append(
            _write_user_template(
                ctx,
                t_trav_tmp,
                output_path=f"/tmp/../../../tmp/kaze-u05-pwned-{ctx.session_nonce}",
                body="bad={{primary.hex}}\n",
            )
        )

        cfg = f"""
[theming]
templates = ["gtk4", "{t_main}", "{t_hang}", "{t_after}", "{t_trav}", "{t_trav_tmp}"]

[theming.firefox]
enabled = true
"""
        write_guest_file(ctx, SET_PATH, cfg)
        val_res = ctx.in_session(
            'kaze-shell config validate --strict "${XDG_STATE_HOME:-$HOME/.local/state}/kaze/settings.toml"',
            timeout=6.0,
        )
        if val_res.rc != 0:
            raise AssertionError(f"theming.templates failed strict validate: {val_res.stdout or val_res.stderr}")
        ctx.kaze_msg(["reload"])
        # Wait briefly in case reload auto-applied templates, then reset probes and explicitly test theme-apply
        time.sleep(0.6)
        write_guest_file(ctx, main_out, old_content)
        ctx.guest_exec(
            f"rm -f {shlex.quote(order_log)} {shlex.quote(attempts_log)} {shlex.quote(retry_flag)} "
            f"{shlex.quote(undo_log)} {shlex.quote(hang_pid_f)} {shlex.quote(hang_late)} {shlex.quote(after_out)}",
            timeout=5.0,
            check=True,
        )
        r_apply = ctx.kaze_msg(["theme-apply"])

        def _all_ran() -> dict[str, dict[str, Any]] | None:
            st = {row["id"]: row for row in inspect_json(ctx).get("template_status", []) if isinstance(row, dict) and "id" in row}
            if all(tid in st for tid in (t_main, t_hang, t_after)) and guest_file_exists(ctx, after_out):
                return st
            return None

        try:
            statuses = wait_until(_all_ran, timeout=8.0, desc="U05 template lifecycle + hooks completed")
        except AssertionError as exc:
            raise AssertionError(
                f"{exc} (theme-apply rc={r_apply.rc}: {r_apply.stderr.strip() or r_apply.stdout.strip()})"
            ) from exc

        # 1. Verify pre_hook -> output written -> post_hook order & retry-backoff
        order_lines = read_guest_file(ctx, order_log).splitlines()
        if not order_lines or not order_lines[0].startswith(f"pre:OLD-{ctx.session_nonce}"):
            raise AssertionError(f"pre_hook did not run before output file update: {order_lines!r}")
        if not any(ln.startswith(f"post:NEW-{ctx.session_nonce}") and "{{" not in ln for ln in order_lines):
            raise AssertionError(f"post_hook did not see rendered output file: {order_lines!r}")
        if "post_ok" not in order_lines or not statuses[t_main].get("ok"):
            raise AssertionError(f"Retryable post_hook did not recover on attempt 2: status={statuses[t_main]!r} order={order_lines!r}")
        att_ts = [int(x.strip()) for x in read_guest_file(ctx, attempts_log).splitlines() if x.strip().isdigit()]
        if len(att_ts) != 2 or (att_ts[1] - att_ts[0]) < 20:
            raise AssertionError(f"Expected 2 attempts with retry-backoff, got timestamps {att_ts!r}")

        # 2. Verify hanging hook timed out & killed without blocking template C
        if statuses[t_hang].get("ok") is not False:
            raise AssertionError(f"Hanging hook template unexpectedly reported ok: {statuses[t_hang]!r}")
        if not statuses[t_after].get("ok") or "after_done" not in order_lines:
            raise AssertionError(f"Timeout in template B blocked template C: status={statuses[t_after]!r} order={order_lines!r}")
        if guest_file_exists(ctx, hang_pid_f):
            hpid = int(read_guest_file(ctx, hang_pid_f).strip().splitlines()[0])
            wait_until(
                lambda: ctx.guest_exec(f"kill -0 {hpid} 2>/dev/null", timeout=3.0).rc != 0,
                timeout=3.0,
                desc="timed-out hook process killed",
            )
        time.sleep(0.6)
        if guest_file_exists(ctx, hang_late):
            raise AssertionError("Timed-out hook child survived and wrote late marker")

        # 3. Verify path traversal blocked
        if guest_file_exists(ctx, "/etc/pwned") or guest_file_exists(ctx, pwn_in_tmp):
            raise AssertionError("Security failure: user template allowed path traversal outside safe root!")

        # 4. Verify theme-undo restores prior content & runs undo_hook exactly once
        if ctx.kaze_msg(["theme-undo", t_main]).rc != 0:
            raise AssertionError("theme-undo failed")
        wait_until(lambda: guest_file_exists(ctx, undo_log), timeout=4.0, desc="undo_hook executed")
        if read_guest_file(ctx, main_out) != old_content:
            raise AssertionError(f"theme-undo did not restore prior file content (got {read_guest_file(ctx, main_out)!r})")
        ctx.kaze_msg(["theme-undo", t_main])
        time.sleep(0.3)
        undo_lines = [ln for ln in read_guest_file(ctx, undo_log).splitlines() if ln.strip()]
        if undo_lines != ["undo"]:
            raise AssertionError(f"undo_hook expected exactly once, observed {undo_lines!r}")

        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon PID changed or wedged during theming template lifecycle")
    finally:
        for tp in created_tpls:
            ctx.guest_exec(f"bash -lc {shlex.quote('rm -f ' + _gq(tp))}", timeout=4.0)
        ctx.guest_exec(f"rm -rf {shlex.quote(out_dir)} {shlex.quote(pwn_in_tmp)}", timeout=5.0)
        ctx.restore_config(snap)
        restart_daemon(ctx)


def _case_u06(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    # 1. Valid 4-byte LE + JSON + live push on theme change
    host_py = """
import json, os, select, struct, subprocess, sys, time

p = subprocess.Popen(
    ["kaze-shell", "firefox-native-host"],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
)
try:
    def send(obj):
        raw = json.dumps(obj).encode("utf-8")
        p.stdin.write(struct.pack("<I", len(raw)) + raw)
        p.stdin.flush()

    def recv(timeout=3.0):
        r, _, _ = select.select([p.stdout], [], [], timeout)
        if not r:
            return None
        hdr = p.stdout.read(4)
        if not hdr or len(hdr) < 4:
            return None
        (ln,) = struct.unpack("<I", hdr)
        if ln > 16 * 1024 * 1024:
            raise RuntimeError(f"Unexpected oversized frame {ln}")
        body = p.stdout.read(ln)
        return json.loads(body.decode("utf-8"))

    send({"type": "ping"})
    first = recv(3.0)
    subprocess.run(["kaze-shell", "msg", "theme-mode-toggle"], check=True, capture_output=True)
    pushed = recv(4.0)
    # Send junk length 0xFFFFFFFF -> must exit cleanly without OOM
    p.stdin.write(struct.pack("<I", 0xFFFFFFFF))
    p.stdin.flush()
    rc_junk = p.wait(timeout=4.0)
    print(json.dumps({"first": first is not None, "pushed": pushed is not None, "rc_junk": rc_junk}))
finally:
    if p.poll() is None:
        p.kill()
        p.wait()
"""
    res = ctx.in_session(f"python3 -c {shlex.quote(host_py)}", timeout=15.0)
    try:
        if res.rc != 0:
            raise AssertionError(f"firefox-native-host failed rc={res.rc}: {res.stderr.strip()}")
        out = json.loads(res.stdout)
        if not out.get("pushed"):
            raise AssertionError("firefox-native-host did not push theme frame on theme-mode-toggle")

        # 2. Immediate EOF exits cleanly
        eof_res = ctx.in_session("kaze-shell firefox-native-host < /dev/null", timeout=5.0)
        if eof_res.rc != 0:
            raise AssertionError(f"firefox-native-host EOF exit expected 0, got rc={eof_res.rc}")
    finally:
        ctx.kaze_msg(["theme-mode-toggle"])


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("U01", lambda: _case_u01(ctx)),
        ("U02", lambda: _case_u02(ctx)),
        ("U03", lambda: _case_u03(ctx)),
        ("U04", lambda: _case_u04(ctx)),
        ("U05", lambda: _case_u05(ctx)),
        ("U06", lambda: _case_u06(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
