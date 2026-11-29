"""Suite I — Isolated apply.sh & rollback.sh (I01)."""

from __future__ import annotations

import json
import shlex

from harness.framework import CaseResult, SuiteContext

SUITE_ID = "I"
GROUP = "m1"
CASE_IDS = ["I01"]


def _case_i01(ctx: SuiteContext) -> None:
    nonce_txt = ctx.tag("i01pre")
    fake_home = f"/tmp/kaze-blind-home-{ctx.session_nonce}"
    repo_abs = ctx.guest_exec(f"bash -lc 'realpath {ctx.guest_repo}'", timeout=5.0, check=True).stdout.strip()
    try:
        setup_py = f"""
import hashlib, json, os
from pathlib import Path

fh = Path({fake_home!r})
if fh.exists():
    import shutil
    shutil.rmtree(fh)
files = {{
    fh / ".config/hypr/hyprland.conf": "# pre-existing " + {nonce_txt!r} + "\\n",
    fh / ".config/hypr/user.lua": "-- pre-existing " + {nonce_txt!r} + "\\nreturn {{}}\\n",
    fh / ".config/kaze-shell/config.toml": "# pre-existing " + {nonce_txt!r} + "\\n",
    fh / ".config/systemd/user/custom-pre.service": "[Unit]\\nDescription=" + {nonce_txt!r} + "\\n",
}}
hashes = {{}}
for p, body in files.items():
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(body, encoding="utf-8")
    hashes[str(p)] = hashlib.sha256(p.read_bytes()).hexdigest()
print(json.dumps(hashes))
"""
        r_setup = ctx.guest_exec(f"python3 -c {shlex.quote(setup_py)}", timeout=10.0, check=True)
        orig_hashes = json.loads(r_setup.stdout)

        fake_rt = f"{fake_home}/.rt"
        fake_bin = f"{fake_home}/bin"
        stub_setup = (
            f"mkdir -p {shlex.quote(fake_rt)} {shlex.quote(fake_bin)} && "
            f"chmod 700 {shlex.quote(fake_rt)} && "
            f"cat > {shlex.quote(fake_bin)}/systemctl <<'EOF'\n"
            "#!/bin/sh\n"
            "case \" $* \" in\n"
            "  *\" is-active \"*|*\" is-enabled \"*) exit 3 ;;\n"
            "esac\n"
            "exit 0\n"
            "EOF\n"
            f"chmod +x {shlex.quote(fake_bin)}/systemctl"
        )
        ctx.guest_exec(stub_setup, timeout=5.0, check=True)
        host_path = ctx.guest_exec("printf %s \"$PATH\"", timeout=4.0).stdout.strip() or "/usr/local/bin:/usr/bin:/bin"
        env = {
            "HOME": fake_home,
            "PATH": f"{fake_bin}:{host_path}",
            "XDG_RUNTIME_DIR": fake_rt,
            "XDG_CONFIG_HOME": f"{fake_home}/.config",
            "XDG_DATA_HOME": f"{fake_home}/.local/share",
            "XDG_STATE_HOME": f"{fake_home}/.local/state",
            "XDG_CACHE_HOME": f"{fake_home}/.cache",
        }
        unset_live = "-u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u DBUS_SESSION_BUS_ADDRESS"
        r_apply = ctx.guest_exec(
            f"env {unset_live} bash {shlex.quote(repo_abs)}/scripts/apply.sh --yes",
            timeout=60.0,
            env=env,
        )
        if r_apply.rc != 0:
            raise AssertionError(f"apply.sh --yes failed rc={r_apply.rc}: {r_apply.stderr.strip()}")

        chk_apply = ctx.guest_exec(
            f"bash -lc 'broken=$(find {shlex.quote(fake_home)} -xtype l | wc -l); "
            f"test -e {shlex.quote(fake_home)}/.config/kaze-shell/config.toml && "
            f"test -e {shlex.quote(fake_home)}/.config/systemd/user/kaze-session.target && "
            f"test -e {shlex.quote(fake_home)}/.config/systemd/user/kaze-shell.service && "
            f"echo \"$broken\"'",
            timeout=10.0,
        )
        if chk_apply.rc != 0:
            raise AssertionError("apply.sh --yes did not deploy required kaze-shell / systemd unit files")
        if int(chk_apply.stdout.strip() or "0") != 0:
            raise AssertionError(f"apply.sh left {chk_apply.stdout.strip()} broken symlinks")

        # Locate rollback script (either repo scripts/rollback.sh or generated inside fake_home)
        rb_find = ctx.guest_exec(
            f"bash -lc 'if [ -x {shlex.quote(repo_abs)}/scripts/rollback.sh ]; then echo {shlex.quote(repo_abs)}/scripts/rollback.sh; "
            f"else find {shlex.quote(fake_home)} -name rollback.sh -type f | head -n1; fi'",
            timeout=5.0,
        )
        rb_script = rb_find.stdout.strip()
        if not rb_script:
            raise AssertionError("rollback.sh not found for I01")

        r_rb = ctx.guest_exec(f"env {unset_live} bash {shlex.quote(rb_script)} --yes", timeout=60.0, env=env)
        if r_rb.rc != 0:
            raise AssertionError(f"rollback.sh --yes failed rc={r_rb.rc}: {r_rb.stderr.strip()}")

        verify_py = f"""
import hashlib, json
from pathlib import Path
orig = {orig_hashes!r}
mismatches = []
for p_str, expected in orig.items():
    p = Path(p_str)
    if not p.is_file():
        mismatches.append(f"missing:{{p.name}}")
    else:
        got = hashlib.sha256(p.read_bytes()).hexdigest()
        if got != expected:
            mismatches.append(f"sha_mismatch:{{p.name}}")
broken = [str(p) for p in Path({fake_home!r}).rglob("*") if p.is_symlink() and not p.exists()]
print(json.dumps({{"mismatches": mismatches, "broken_symlinks": len(broken)}}))
"""
        r_ver = ctx.guest_exec(f"python3 -c {shlex.quote(verify_py)}", timeout=10.0, check=True)
        vout = json.loads(r_ver.stdout)
        if vout["mismatches"]:
            raise AssertionError(f"rollback.sh failed restoring original files: {vout['mismatches']}")
        if vout["broken_symlinks"] != 0:
            raise AssertionError(f"rollback.sh left {vout['broken_symlinks']} orphan symlinks")
    finally:
        ctx.guest_exec(f"rm -rf {shlex.quote(fake_home)}", timeout=8.0)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    return [ctx.run_case("I01", lambda: _case_i01(ctx))]
