"""Suite X (5O) — Multi-Compositor Backend Compatibility (X01..X05)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    IsolatedDaemon,
    ensure_daemon,
    hypr_activeworkspace,
    hypr_dispatch,
    inspect_json,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "X"
GROUP = "wave3"
CASE_IDS = [f"X{i:02d}" for i in range(1, 6)]


def _case_x01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    info = inspect_json(ctx)
    comp = info.get("compositor") or {}
    if comp.get("detected") != "hyprland":
        raise AssertionError(f"Expected compositor.detected == 'hyprland', got {comp!r}")
    caps = comp.get("capabilities") or {}
    if isinstance(caps, dict):
        false_caps = [k for k, v in caps.items() if v is False]
        if false_caps:
            raise AssertionError(f"Hyprland capabilities unexpectedly degraded: {false_caps}")

    orig_ws = int(hypr_activeworkspace(ctx).get("id", 1))
    try:
        ctx.kaze_msg(["workspace-switch", "2"])
        wait_until(lambda: hypr_activeworkspace(ctx).get("id") == 2, timeout=3.0, desc="Hyprland workspace-switch 2")
    finally:
        hypr_dispatch(ctx, "workspace", str(orig_ws), check=False, timeout=4.0)


def _case_x02(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    tmp_d = f"/tmp/kaze-x02-{ctx.session_nonce}"
    sock = f"{tmp_d}/niri.sock"
    st_f = f"{tmp_d}/state.json"
    rd_f = f"{tmp_d}/ready.json"
    ct_f = f"{tmp_d}/ctrl.json"
    wm = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_wm_ipc.py --wm niri "
        f"--socket {shlex.quote(sock)} --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
        "x02_niri",
        in_session=True,
    )
    iso = None
    try:
        wait_for_guest_json(ctx, rd_f, timeout=6.0)
        iso = IsolatedDaemon(
            ctx,
            "x02_niri",
            env_overrides={"NIRI_SOCKET": sock, "XDG_CURRENT_DESKTOP": "niri"},
            unset_vars=("HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK", "SCROLLSOCK"),
        )
        iso.start()
        info = iso.inspect()
        comp = info.get("compositor") or {}
        if comp.get("detected") != "niri":
            raise AssertionError(f"Expected compositor.detected == 'niri', got {comp!r}")

        # Verify workspace/window sync + Overview event toggles overview backdrop
        st = wait_for_guest_json(ctx, st_f, timeout=3.0)
        if not any(r.get("req") in ("Workspaces", "Windows", "EventStream") for r in st.get("requests", [])):
            raise AssertionError("kaze-shell did not query/subscribe to Niri IPC")

        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"overview\",\"is_open\":true}}' > {shlex.quote(ct_f)}", timeout=4.0)
        time.sleep(0.4)
        info_ov = json.dumps(iso.inspect()).lower()
        if "overview" not in info_ov and "backdrop" not in info_ov:
            raise AssertionError("Niri OverviewOpenedOrClosed(true) not reflected in inspect/overview backdrop state")
        ctx.guest_exec(f"printf '%s\\n' '{{\"cmd\":\"overview\",\"is_open\":false}}' >> {shlex.quote(ct_f)}", timeout=4.0)
        time.sleep(0.3)
    finally:
        if iso:
            iso.stop()
        wm.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)


def _case_x03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    for wm_name in ("sway", "scroll"):
        tmp_d = f"/tmp/kaze-x03-{wm_name}-{ctx.session_nonce}"
        sock = f"{tmp_d}/{wm_name}.sock"
        st_f = f"{tmp_d}/state.json"
        rd_f = f"{tmp_d}/ready.json"
        wm = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_wm_ipc.py --wm {wm_name} "
            f"--socket {shlex.quote(sock)} --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
            f"x03_{wm_name}",
            in_session=True,
        )
        iso = None
        try:
            wait_for_guest_json(ctx, rd_f, timeout=6.0)
            iso = IsolatedDaemon(
                ctx,
                f"x03_{wm_name}",
                env_overrides={"SWAYSOCK": sock, "XDG_CURRENT_DESKTOP": wm_name},
                unset_vars=("HYPRLAND_INSTANCE_SIGNATURE", "NIRI_SOCKET"),
            )
            pid = iso.start()
            info = iso.inspect()
            detected = str((info.get("compositor") or {}).get("detected", "")).lower()
            if detected != wm_name:
                raise AssertionError(f"Expected compositor.detected == {wm_name!r}, got {detected!r}")

            iso.msg(["window-focus", "102"])
            iso.msg(["window-close", "102"])
            # Hyprland-specific commands degrade gracefully without panic/crash
            iso.msg(["layout-set", "omarchy"])
            iso.msg(["bar-hide"])
            time.sleep(0.3)

            st = wait_for_guest_json(ctx, st_f, timeout=2.0)
            if not st.get("commands"):
                raise AssertionError(f"{wm_name} mock received 0 RUN_COMMAND actions for focus/close")
            if int(iso.inspect().get("pid") or pid) != pid or iso.msg(["ping"]).rc != 0:
                raise AssertionError(f"Daemon crashed under {wm_name} Hyprland-fallback commands")
        finally:
            if iso:
                iso.stop()
            wm.stop()
            ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)


def _case_x04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    for desk in ("labwc", "mango", "dwl", "umbriel", "generic"):
        iso = IsolatedDaemon(
            ctx,
            f"x04_{desk}",
            env_overrides={"XDG_CURRENT_DESKTOP": desk},
            unset_vars=("HYPRLAND_INSTANCE_SIGNATURE", "NIRI_SOCKET", "SWAYSOCK", "SCROLLSOCK", "WAYFIRE_CONFIG_FILE"),
        )
        try:
            pid = iso.start()
            info = iso.inspect()
            comp = info.get("compositor") or {}
            detected = str(comp.get("detected", "")).lower()
            if not detected or detected == "hyprland":
                raise AssertionError(f"Generic Wayland fallback ({desk}) falsely detected '{detected}'")
            if iso.msg(["ping"]).rc != 0 or pid <= 0:
                raise AssertionError(f"Generic Wayland fallback ({desk}) failed ping")
        finally:
            iso.stop()


def _case_x05(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    tmp_d = f"/tmp/kaze-x05-{ctx.session_nonce}"
    sock = f"{tmp_d}/chaos.sock"
    st_f = f"{tmp_d}/state.json"
    rd_f = f"{tmp_d}/ready.json"
    wm = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_wm_ipc.py --wm chaos --down-secs 1.0 "
        f"--socket {shlex.quote(sock)} --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
        "x05_chaos",
        in_session=True,
    )
    iso = None
    try:
        wait_for_guest_json(ctx, rd_f, timeout=6.0)
        iso = IsolatedDaemon(
            ctx,
            "x05_chaos",
            env_overrides={"SWAYSOCK": sock, "XDG_CURRENT_DESKTOP": "sway"},
            unset_vars=("HYPRLAND_INSTANCE_SIGNATURE", "NIRI_SOCKET"),
        )
        pid = iso.start()
        wait_until(
            lambda: (d := wait_for_guest_json(ctx, st_f, timeout=1.0)) and d.get("chaos_drops", 0) >= 1 and d.get("reconnects", 0) >= 1,
            timeout=8.0,
            desc="daemon reconnected after chaos drops and 1s socket down",
        )
        if iso.msg(["ping"]).rc != 0:
            raise AssertionError("Daemon failed ping after WM IPC socket chaos")
        m = ctx.proc.proc_metrics(pid)
        if m["pss_kib"] > 131072:
            raise AssertionError(f"Daemon PSS exploded ({m['pss_kib']} KiB) on 0x7FFFFFFF chaos frame")
    finally:
        if iso:
            iso.stop()
        wm.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(tmp_d)}", timeout=5.0)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("X01", lambda: _case_x01(ctx)),
        ("X02", lambda: _case_x02(ctx)),
        ("X03", lambda: _case_x03(ctx)),
        ("X04", lambda: _case_x04(ctx)),
        ("X05", lambda: _case_x05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
