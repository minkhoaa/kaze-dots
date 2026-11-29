"""Suite J (5A) — 2-Layer Config, Secrets, Event Hooks, Offline & AccountsService (J01..J06)."""

from __future__ import annotations

import json
import shlex
import time

from harness import FIXTURES_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    IsolatedDaemon,
    MockDBusDaemon,
    clip_set_bytes,
    ensure_daemon,
    find_layers,
    guest_file_exists,
    guest_sha256,
    inspect_json,
    read_guest_file,
    require_cli_contract,
    restart_daemon,
    stop_daemon_service,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
    write_guest_file,
)

SUITE_ID = "J"
GROUP = "wave1"
CASE_IDS = [f"J{i:02d}" for i in range(1, 7)]

CFG_PATH = "~/.config/kaze-shell/config.toml"
SET_PATH = "~/.local/state/kaze/settings.toml"


def _case_j01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["config-set", "config-unset", "offline-mode-status"])
    snap = ctx.snapshot_config()
    c_cfg = ctx.tag("j01cfg")
    c_set = ctx.tag("j01set")
    try:
        # Layer 0 default: offline_mode == false
        write_guest_file(ctx, CFG_PATH, f"# {c_cfg}\n")
        write_guest_file(ctx, SET_PATH, f"# {c_set}\n")
        ctx.kaze_msg(["reload"])
        if "off" not in ctx.kaze_msg(["offline-mode-status"]).stdout.lower():
            raise AssertionError("Default offline_mode expected off")

        # Layer 1 (config.toml) overrides defaults
        write_guest_file(ctx, CFG_PATH, f"# {c_cfg}\noffline_mode = true\n")
        sha_cfg = guest_sha256(ctx, CFG_PATH)
        ctx.kaze_msg(["reload"])
        if "on" not in ctx.kaze_msg(["offline-mode-status"]).stdout.lower():
            raise AssertionError("config.toml offline_mode=true did not override defaults")

        # Layer 2 (settings.toml) overrides config.toml via config-set without touching config.toml or comments
        if ctx.kaze_msg(["config-set", "offline_mode", "false"]).rc != 0:
            raise AssertionError("config-set offline_mode false failed")
        wait_until(
            lambda: "off" in ctx.kaze_msg(["offline-mode-status"]).stdout.lower(),
            timeout=4.0,
            desc="settings.toml override offline_mode=false",
        )
        if guest_sha256(ctx, CFG_PATH) != sha_cfg:
            raise AssertionError("config.toml SHA-256 changed during settings.toml override")
        if c_set not in read_guest_file(ctx, SET_PATH):
            raise AssertionError("settings.toml comment lost during config-set")

        # config-unset falls back to config.toml
        if ctx.kaze_msg(["config-unset", "offline_mode"]).rc != 0:
            raise AssertionError("config-unset offline_mode failed")
        wait_until(
            lambda: "on" in ctx.kaze_msg(["offline-mode-status"]).stdout.lower(),
            timeout=4.0,
            desc="config-unset falls back to config.toml",
        )
        if guest_sha256(ctx, CFG_PATH) != sha_cfg:
            raise AssertionError("config.toml SHA-256 changed during config-unset")
        if c_set not in read_guest_file(ctx, SET_PATH):
            raise AssertionError("settings.toml comment lost during config-unset")
    finally:
        ctx.restore_config(snap)


def _case_j02(ctx: SuiteContext) -> None:
    pid1 = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    sym_target = f"/tmp/kaze-j02-cfg-{ctx.session_nonce}.toml"
    try:
        write_guest_file(ctx, SET_PATH, "offline_mode = false\n")
        ino0 = ctx.guest_exec("bash -lc 'stat -c %i \"$HOME/.local/state/kaze/settings.toml\"'", timeout=5.0).stdout.strip()
        ctx.kaze_msg(["config-set", "offline_mode", "true"])
        ino1 = ctx.guest_exec("bash -lc 'stat -c %i \"$HOME/.local/state/kaze/settings.toml\"'", timeout=5.0).stdout.strip()
        if ino0 == ino1:
            raise AssertionError(f"Atomic save did not replace inode ({ino0} == {ino1})")

        tmps = ctx.guest_exec(
            "bash -lc 'find \"$HOME/.local/state/kaze\" \"$HOME/.config/kaze-shell\" -name \"*.tmp*\" 2>/dev/null | wc -l'",
            timeout=5.0,
        ).stdout.strip()
        if int(tmps or "0") != 0:
            raise AssertionError(f"Atomic save left {tmps} .tmp files")

        # Symlinked config.toml
        write_guest_file(ctx, sym_target, "offline_mode = false\n")
        ctx.guest_exec(f"bash -lc 'ln -sf {shlex.quote(sym_target)} \"$HOME/.config/kaze-shell/config.toml\"'", timeout=5.0, check=True)
        ctx.kaze_msg(["reload"])
        if ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon failed reload with symlinked config.toml")

        # Broken TOML, 0-byte, and deleted settings.toml
        for payload in ("[broken_toml\nkey = ", "", None):
            if payload is None:
                ctx.guest_exec("bash -lc 'rm -f \"$HOME/.local/state/kaze/settings.toml\"'", timeout=5.0)
            else:
                write_guest_file(ctx, SET_PATH, payload)
            ctx.kaze_msg(["reload"])
            if ctx.proc.kaze_pid() != pid1 or ctx.kaze_msg(["ping"]).rc != 0:
                raise AssertionError("Daemon crashed on malformed/empty/missing settings.toml")
    finally:
        ctx.guest_exec(f"rm -f {shlex.quote(sym_target)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_j03(ctx: SuiteContext) -> None:
    require_cli_contract(ctx, ["validate", "--strict", "--json"], key="config_help", subcmd=["config", "--help"])
    clean_f = f"/tmp/kaze-j03-clean-{ctx.session_nonce}.toml"
    warn_f = f"/tmp/kaze-j03-warn-{ctx.session_nonce}.toml"
    bad_f = f"/tmp/kaze-j03-bad-{ctx.session_nonce}.toml"
    try:
        write_guest_file(ctx, clean_f, "offline_mode = false\n")
        write_guest_file(ctx, warn_f, "unknown_blind_warning_key_xyz = 123\n")
        write_guest_file(ctx, bad_f, '[accessibility]\nfont_scale = "not_a_number"\n')

        r_clean = ctx.kaze(["config", "validate", clean_f], timeout=8.0)
        if r_clean.rc != 0:
            raise AssertionError(f"Clean config validate expected 0, got {r_clean.rc}: {r_clean.stderr}")

        r_warn = ctx.kaze(["config", "validate", warn_f], timeout=8.0)
        if r_warn.rc != 0:
            raise AssertionError(f"Warning-only validate without --strict expected 0, got {r_warn.rc}")

        r_strict = ctx.kaze(["config", "validate", "--strict", warn_f], timeout=8.0)
        if r_strict.rc != 1:
            raise AssertionError(f"Warning-only validate with --strict expected 1, got {r_strict.rc}")

        r_bad = ctx.kaze(["config", "validate", bad_f], timeout=8.0)
        if r_bad.rc != 1:
            raise AssertionError(f"Wrong-type validate expected 1, got {r_bad.rc}")

        r_json = ctx.kaze(["config", "validate", "--json", warn_f], timeout=8.0)
        try:
            parsed = json.loads(r_json.stdout)
        except json.JSONDecodeError as exc:
            raise AssertionError(f"config validate --json invalid JSON: {exc}") from exc
        if not isinstance(parsed, dict):
            raise AssertionError("config validate --json did not return a JSON object")

        r_flag = ctx.kaze(["config", "validate", "--nonexistent-flag-xyz", clean_f], timeout=8.0)
        if r_flag.rc != 2:
            raise AssertionError(f"Invalid validate flag expected 2, got {r_flag.rc}")
    finally:
        ctx.guest_exec(f"rm -f {shlex.quote(clean_f)} {shlex.quote(warn_f)} {shlex.quote(bad_f)}", timeout=4.0)


def _case_j04(ctx: SuiteContext) -> None:
    st_f = f"/tmp/kaze-j04-sec-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-j04-sec-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-j04-sec-{ctx.session_nonce}.ctrl"
    sek = ctx.tag("j04sek")

    bus = MockDBusDaemon(ctx, "j04", bus_type="session")
    stop_daemon_service(ctx)
    proc = None
    iso = None
    try:
        bus_addr = bus.start()
        proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_secrets.py --mode unlocked "
            f"--state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
            "j04_secrets",
            in_session=True,
            env=bus.env(),
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        iso = IsolatedDaemon(ctx, "j04", custom_session_bus=bus_addr)
        iso.start()
        scan_dirs = [f"{iso.state}/kaze", f"{iso.cache}/kaze", f"{iso.cfg}/kaze-shell"]

        clip_set_bytes(ctx, sek.encode("utf-8"))
        time.sleep(0.5)

        scan1 = ctx.proc.scan_disk_for_secrets(scan_dirs, [sek])
        if not scan1["clean"]:
            raise AssertionError(f"Secret leaked or master.key mode wrong with unlocked secret service: {scan1}")

        # Switch to locked/absent -> check master.key 0600, reject 0644, survive corrupt/truncated AEAD
        proc.stop()
        proc = None
        iso.stop(cleanup=False)
        iso.start()
        fb_tok = ctx.tag("j04fallback")
        clip_set_bytes(ctx, fb_tok.encode("utf-8"))
        wait_until(
            lambda: fb_tok in iso.msg(["clipboard-list"]).stdout,
            timeout=3.0,
            desc="fallback master.key persisted clipboard item",
        )

        scan2 = ctx.proc.scan_disk_for_secrets(scan_dirs, [sek, fb_tok])
        if not scan2["clean"]:
            raise AssertionError(f"master.key permission or secret leak violation: {scan2}")

        # Test master.key 0644 rejection & corrupt/truncated AEAD resilience
        mk_res = ctx.guest_exec(
            f"bash -lc 'find {shlex.quote(iso.state)} {shlex.quote(iso.cfg)} -name master.key 2>/dev/null | head -n1'",
            timeout=5.0,
        )
        mk_path = mk_res.stdout.strip()
        if not mk_path:
            raise AssertionError("Expected fallback master.key file when Secret Service unavailable")
        ctx.guest_exec(f"chmod 0644 {shlex.quote(mk_path)}", timeout=4.0, check=True)
        iso.stop(cleanup=False)
        iso.start()
        if iso.msg(["ping"]).rc != 0:
            raise AssertionError("Daemon panicked when master.key had unsafe 0644 permissions")
        mode_after = ctx.guest_exec(f"stat -c %a {shlex.quote(mk_path)}", timeout=4.0).stdout.strip()
        log_after = iso.proc.read_log().lower() if iso.proc else ""
        clip_after = iso.msg(["clipboard-list"]).stdout
        tightened = mode_after == "600"
        warned = any(w in log_after for w in ("master.key", "permission", "0644", "644", "insecure", "unsafe", "reject", "refus"))
        refused_decrypt = fb_tok not in clip_after
        if not (tightened or warned or refused_decrypt):
            raise AssertionError(
                f"Daemon silently accepted 0644 master.key without tightening to 0600, warning, or refusing decrypt (mode={mode_after})"
            )

        # Corrupt 16 bytes & truncate any encrypted state blob
        corrupt_py = f"""
import os
from pathlib import Path
base = Path({iso.state!r}) / "kaze"
if base.exists():
    for f in base.rglob("*"):
        if f.is_file() and f.name != "master.key" and f.stat().st_size >= 32:
            b = bytearray(f.read_bytes())
            for i in range(min(16, len(b))):
                b[i] ^= 0xFF
            f.write_bytes(bytes(b[:max(8, len(b) // 2)]))
"""
        ctx.in_session(f"python3 -c {shlex.quote(corrupt_py)}", timeout=6.0)
        iso.stop(cleanup=False)
        pid_after = iso.start()
        if pid_after <= 0 or iso.msg(["ping"]).rc != 0:
            raise AssertionError("Daemon panicked on corrupted/truncated AEAD file")
    finally:
        if iso:
            iso.stop(cleanup=True)
        if proc:
            proc.stop()
        bus.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)}", timeout=8.0)
        ensure_daemon(ctx)


def _case_j05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    m0 = ctx.proc.proc_metrics(pid)
    snap = ctx.snapshot_config()
    hdir = f"/tmp/kaze-j05-{ctx.session_nonce}"
    log_f = f"{hdir}/events.jsonl"
    hang_pid_f = f"{hdir}/hang.pid"
    rec_log = f"{hdir}/rec.log"
    tag = ctx.tag("j05hook")
    try:
        setup = f"""
mkdir -p {shlex.quote(hdir)}
cat > {shlex.quote(hdir)}/ok.sh <<'EOF'
#!/usr/bin/env python3
import json, os
data = {{k: v for k, v in os.environ.items() if k.startswith("KAZE_HOOK_")}}
data["marker"] = {tag!r}
with open({log_f!r}, "a") as fh:
    fh.write(json.dumps(data) + "\\n")
EOF
cat > {shlex.quote(hdir)}/fail.sh <<'EOF'
#!/bin/sh
exit 1
EOF
cat > {shlex.quote(hdir)}/after.sh <<'EOF'
#!/usr/bin/env python3
import json
with open({log_f!r}, "a") as fh:
    fh.write(json.dumps({{"after_fail": True}}) + "\\n")
EOF
cat > {shlex.quote(hdir)}/hang.sh <<'EOF'
#!/bin/sh
echo $$ > {shlex.quote(hang_pid_f)}
exec sleep 60
EOF
cat > {shlex.quote(hdir)}/rec.sh <<'EOF'
#!/bin/sh
echo "${{KAZE_HOOK_DEPTH:-0}}" >> {shlex.quote(rec_log)}
kaze-shell msg dnd-toggle >/dev/null 2>&1 || true
EOF
chmod +x {shlex.quote(hdir)}/*.sh
"""
        ctx.guest_exec(f"bash -lc {shlex.quote(setup)}", timeout=10.0, check=True)

        # Configure hooks in settings.toml
        toml_hooks = (
            f"[hooks]\n"
            f'on_dnd_change = ["{hdir}/fail.sh", "{hdir}/ok.sh", "{hdir}/after.sh"]\n'
            f'on_layout_change = ["{hdir}/hang.sh"]\n'
        )
        write_guest_file(ctx, SET_PATH, toml_hooks)
        ctx.kaze_msg(["reload"])

        # Trigger failing + ok + after hooks
        ctx.kaze_msg(["dnd-toggle"])
        wait_until(lambda: guest_file_exists(ctx, log_f), timeout=4.0, desc="hook log written")
        time.sleep(0.3)
        lines = [json.loads(l) for l in read_guest_file(ctx, log_f).splitlines() if l.strip()]
        if not any(d.get("marker") == tag and "KAZE_HOOK_EVENT" in d for d in lines):
            raise AssertionError("Hook did not receive expected KAZE_HOOK_* environment variables")
        if not any(d.get("after_fail") is True for d in lines):
            raise AssertionError("Hook exit 1 blocked subsequent hooks")

        # Hanging hook killed on timeout with 0 zombies
        ctx.kaze_msg(["layout-next"])
        wait_until(lambda: guest_file_exists(ctx, hang_pid_f), timeout=4.0, desc="hanging hook started")
        hpid = int(read_guest_file(ctx, hang_pid_f).strip())
        wait_until(
            lambda: ctx.guest_exec(f"kill -0 {hpid} 2>/dev/null", timeout=3.0).rc != 0,
            timeout=15.0,
            desc="hanging hook killed on timeout",
        )

        # 10x burst without FD leak
        write_guest_file(ctx, SET_PATH, f'[hooks]\non_dnd_change = ["{hdir}/ok.sh"]\n')
        ctx.kaze_msg(["reload"])
        for _ in range(10):
            ctx.kaze_msg(["dnd-toggle"])
        time.sleep(0.5)
        m1 = ctx.proc.proc_metrics(pid)
        if m1["fd_count"] > m0["fd_count"] + 3:
            raise AssertionError(f"FD leak during hook burst: {m0['fd_count']} -> {m1['fd_count']}")

        # Infinite recursion guard at KAZE_HOOK_DEPTH >= 3
        write_guest_file(ctx, SET_PATH, f'[hooks]\non_dnd_change = ["{hdir}/rec.sh"]\n')
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["dnd-toggle"])
        time.sleep(1.5)
        depths = [int(x.strip()) for x in read_guest_file(ctx, rec_log).splitlines() if x.strip().isdigit()]
        if not depths or max(depths) >= 4:
            raise AssertionError(f"Hook recursion guard failed, depths observed: {depths}")
    finally:
        ctx.kaze_msg(["dnd-off"])
        ctx.guest_exec(f"rm -rf {shlex.quote(hdir)}", timeout=5.0)
        ctx.restore_config(snap)


def _case_j06(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    require_cli_contract(ctx, ["offline-mode-status", "offline-mode-toggle", "offline-mode-set"])
    orig_off = ctx.kaze_msg(["offline-mode-status"]).stdout.strip().lower()
    face_bak = f"/tmp/kaze-j06-face-{ctx.session_nonce}"
    acct_bak = f"/tmp/kaze-j06-acct-{ctx.session_nonce}"
    green_local = FIXTURES_DIR / "images" / "green_19e619.png"
    blue_local = FIXTURES_DIR / "images" / "blue_1919e6.png"
    bad_local = FIXTURES_DIR / "images" / "truncated_100b.png"
    g_green = f"/tmp/kaze-j06-green-{ctx.session_nonce}.png"
    g_blue = f"/tmp/kaze-j06-blue-{ctx.session_nonce}.png"
    g_bad = f"/tmp/kaze-j06-bad-{ctx.session_nonce}.png"
    try:
        ctx.kaze_msg(["offline-mode-set", "on"])
        if "on" not in ctx.kaze_msg(["offline-mode-status"]).stdout.lower():
            raise AssertionError("offline-mode-set on failed")
        ctx.kaze_msg(["offline-mode-toggle"])
        if "off" not in ctx.kaze_msg(["offline-mode-status"]).stdout.lower():
            raise AssertionError("offline-mode-toggle failed to flip to off")

        ctx.push_file(green_local, g_green)
        ctx.push_file(blue_local, g_blue)
        ctx.push_file(bad_local, g_bad)

        user = ctx.guest_exec("id -un", timeout=4.0).stdout.strip()
        acct_icon = f"/var/lib/AccountsService/icons/{user}"
        ctx.guest_exec(f"bash -lc '[ -f \"$HOME/.face\" ] && cp -a \"$HOME/.face\" {shlex.quote(face_bak)} || true'", timeout=4.0)
        ctx.guest_exec(f"bash -lc '[ -f {shlex.quote(acct_icon)} ] && sudo -n cp -a {shlex.quote(acct_icon)} {shlex.quote(acct_bak)} || true'", timeout=4.0)

        # Tier 1: valid AccountsService icon
        ctx.guest_exec(f"sudo -n mkdir -p /var/lib/AccountsService/icons && sudo -n cp -f {shlex.quote(g_green)} {shlex.quote(acct_icon)} && rm -f ~/.face", timeout=5.0)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["cc-open"])
        time.sleep(0.4)
        p_t1 = tmp_cap(ctx, "j06_t1")
        ctx.visual.capture(p_t1)
        ctx.kaze_msg(["cc-close"])

        # Tier 2: corrupt AccountsService + valid ~/.face
        ctx.guest_exec(f"sudo -n cp -f {shlex.quote(g_bad)} {shlex.quote(acct_icon)} && cp -f {shlex.quote(g_blue)} ~/.face", timeout=5.0)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["cc-open"])
        time.sleep(0.4)
        p_t2 = tmp_cap(ctx, "j06_t2")
        ctx.visual.capture(p_t2)
        ctx.kaze_msg(["cc-close"])
        if ctx.visual.pixel_diff_ratio(p_t1, p_t2) < 0.0001:
            raise AssertionError("Avatar fallback did not change from AccountsService to ~/.face")

        # Tier 3: missing/corrupt both -> initials fallback
        ctx.guest_exec(f"sudo -n rm -f {shlex.quote(acct_icon)} && rm -f ~/.face", timeout=5.0)
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["cc-open"])
        time.sleep(0.4)
        p_t3 = tmp_cap(ctx, "j06_t3")
        ctx.visual.capture(p_t3)
        ctx.kaze_msg(["cc-close"])
        if ctx.visual.pixel_diff_ratio(p_t2, p_t3) < 0.0001 or ctx.visual.variance(p_t3) == 0.0:
            raise AssertionError("Avatar initials fallback did not render cleanly")
    finally:
        ctx.kaze_msg(["cc-close"])
        ctx.kaze_msg(["offline-mode-set", "on" if "on" in orig_off else "off"])
        ctx.guest_exec(
            f"bash -lc 'rm -f \"$HOME/.face\" {shlex.quote(g_green)} {shlex.quote(g_blue)} {shlex.quote(g_bad)}; "
            f"[ -f {shlex.quote(face_bak)} ] && mv -f {shlex.quote(face_bak)} \"$HOME/.face\" || true; "
            f"sudo -n rm -f /var/lib/AccountsService/icons/\"$(id -un)\"; "
            f"[ -f {shlex.quote(acct_bak)} ] && sudo -n mv -f {shlex.quote(acct_bak)} /var/lib/AccountsService/icons/\"$(id -un)\" || true'",
            timeout=8.0,
        )


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("J01", lambda: _case_j01(ctx)),
        ("J02", lambda: _case_j02(ctx)),
        ("J03", lambda: _case_j03(ctx)),
        ("J04", lambda: _case_j04(ctx)),
        ("J05", lambda: _case_j05(ctx)),
        ("J06", lambda: _case_j06(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
