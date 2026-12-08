#!/usr/bin/env python3

from __future__ import annotations

from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from stage_5l import capture_ppm, inspect as hypr_inspect, msg as hypr_msg
from stage_5l import read_fd_counts, read_pss_kib, require, run as guest_run, until


NIRI = """
workspace "alpha" { }
workspace "beta" { }
layout { gaps 6; }
"""
SWAY = """
focus_follows_mouse no
font monospace 10
workspace 1
"""
LABWC = """
<labwc_config>
  <desktops><names><name>alpha</name><name>beta</name></names><popupTime>0</popupTime></desktops>
</labwc_config>
"""
MANGO = """
animations=0
xwayland_persistence=0
tag_rule=id:1,no_hide:1
tag_rule=id:2,no_hide:1
"""


def child(stack, env, logfile, *args):
    out = stack.enter_context(logfile.open("wb"))
    proc = subprocess.Popen(args, env=env, stdout=out, stderr=subprocess.STDOUT)

    def stop():
        if proc.poll() is None:
            proc.terminate()
        try:
            proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=3)

    stack.callback(stop)
    return proc


def run(env, *args):
    proc = subprocess.run(args, env=env, capture_output=True, text=True, timeout=8)
    require(proc.returncode == 0, f"{' '.join(args)}: {proc.stderr.strip() or proc.stdout.strip()}")
    return proc.stdout.strip()


def probe(kind, backend=None):
    backend = backend or kind
    print(f"    Starting nested {kind}" + (f" as {backend} fixture" if backend != kind else ""))
    with tempfile.TemporaryDirectory(prefix=f"kaze-stage-5o-{backend}-") as root:
        base = Path(root)
        runtime = base / "runtime"
        runtime.mkdir(mode=0o700)
        for name in ("config", "state", "cache", "data"):
            (base / name).mkdir(mode=0o700)
        path = base / ("rc.xml" if kind == "labwc" else "compositor.conf")
        path.write_text({"niri": NIRI, "sway": SWAY, "labwc": LABWC, "mango": MANGO}[kind])
        cfg_dir = base / "config/kaze-shell"
        cfg_dir.mkdir(parents=True, exist_ok=True)
        (cfg_dir / "config.toml").write_text(
            "[shell]\nsetup_wizard_enabled = false\n\n"
            '[wallpaper]\nenabled = true\n\n[wallpaper.default]\npath = "color:#1A2B3C"\n\n'
            "[dock]\nenabled = true\n"
        )
        env = dict(os.environ)
        parent_display = Path(env["WAYLAND_DISPLAY"])
        if not parent_display.is_absolute():
            parent_display = Path(env["XDG_RUNTIME_DIR"]) / parent_display
        for name in (
            "NIRI_SOCKET",
            "SWAYSOCK",
            "SCROLLSOCK",
            "UMBRIEL_SOCKET",
            "HYPRLAND_INSTANCE_SIGNATURE",
            "DISPLAY",
        ):
            env.pop(name, None)
        env.update(
            XDG_RUNTIME_DIR=str(runtime),
            WAYLAND_DISPLAY=str(parent_display),
            XDG_CONFIG_HOME=str(base / "config"),
            XDG_STATE_HOME=str(base / "state"),
            XDG_CACHE_HOME=str(base / "cache"),
            XDG_DATA_HOME=str(base / "data"),
            XDG_CURRENT_DESKTOP=backend,
            WLR_BACKENDS="wayland",
            WLR_RENDERER="gles2" if kind == "mango" else "pixman",
            LABWC_UPDATE_ACTIVATION_ENV="0",
            WLR_RENDERER_ALLOW_SOFTWARE="1",
            WLR_WL_OUTPUTS="1",
            WAYLAND_DEBUG="0",
        )
        cmd = [kind, "-c" if kind == "mango" else "--config", str(path)]
        if kind == "sway":
            cmd.insert(1, "--unsupported-gpu")
        log = base / "compositor.log"
        shell_log = base / "shell.log"
        try:
            with ExitStack() as stack:
                compositor = child(stack, env, log, *cmd)

                def sockets():
                    if compositor.poll() is not None:
                        raise RuntimeError(f"nested {kind} exited {compositor.returncode}")
                    display = next((p for p in runtime.glob("wayland-*") if p.is_socket()), None)
                    ipc = next(
                        (
                            p
                            for p in runtime.glob(
                                "niri.*.sock" if kind == "niri" else "sway-ipc.*.sock"
                            )
                            if p.is_socket()
                        ),
                        None,
                    )
                    return (display, ipc) if display and (ipc or kind in ("labwc", "mango")) else None

                display, ipc_path = until(sockets, f"nested {kind} never exposed sockets", timeout=12)
                env["WAYLAND_DISPLAY"] = display.name
                if ipc_path:
                    env["NIRI_SOCKET" if kind == "niri" else "SWAYSOCK"] = str(ipc_path)
                    if backend == "scroll":
                        env["SCROLLSOCK"] = str(ipc_path)
                shell = child(stack, env, shell_log, "dbus-run-session", "--", "kaze-shell", "daemon")

                def inspect():
                    if shell.poll() is not None:
                        raise RuntimeError(f"nested {kind} shell exited {shell.returncode}")
                    proc = subprocess.run(
                        ["kaze-shell", "inspect"],
                        env=env,
                        capture_output=True,
                        text=True,
                        timeout=2,
                    )
                    return json.loads(proc.stdout) if proc.returncode == 0 else {}

                def msg(*args):
                    return run(env, "kaze-shell", "msg", *args)

                def ready():
                    status = inspect()
                    if not status:
                        return None
                    ns = status.get("namespaces", [])
                    if not any(n == "kaze-bar" or n.startswith("kaze-bar:") for n in ns):
                        return None
                    return status

                status = until(ready, f"nested {kind} shell never mapped bar", timeout=10)
                pid = status["pid"]
                expected_detected = "sway" if backend == "scroll" else backend
                require(
                    status["compositor"]["detected"] == expected_detected,
                    f"{backend}: expected detected compositor {expected_detected!r}, got {status['compositor']!r}",
                )
                require(
                    status.get("activePanelId") != "setup-wizard",
                    f"{backend}: setup wizard hijacked kaze-panel",
                )
                require(msg("ping") == "pong", f"{kind} ping failed")
                require(
                    any(n == "kaze-dock" or n.startswith("kaze-dock:") for n in status["namespaces"]),
                    f"{kind} dock surface missing: {status['namespaces']}",
                )
                msg("panel-open", "control-center", "home")
                until(
                    lambda: "kaze-panel" in inspect()["namespaces"]
                    and inspect().get("activePanelId") == "control-center",
                    f"{kind} control-center did not open",
                )
                time.sleep(0.25)
                run(env, "grim", f"/tmp/shot-5o-{backend}.png")
                msg("panel-close")
                until(lambda: "kaze-panel" not in inspect()["namespaces"], f"{kind} panel did not close")
                require(inspect()["pid"] == pid, f"{kind} daemon PID changed")
                print(f"    {backend} via {kind}: bar, dock, control-center and IPC PASS")
        except Exception:
            for file in (log, shell_log):
                if file.exists():
                    print(f"--- {file.name} ---\n{file.read_text(errors='replace')[-3500:]}")
            raise


def check_hypr_previews(pid):
    require(hypr_inspect()["compositor"]["capabilities"]["window_preview"], "no Hyprland toplevel capture")
    guest_run(
        "hyprctl",
        "eval",
        """
hl.window_rule({
    match = { class = "^kaze-5o-preview$" },
    float = true,
    move = "80 120",
    size = "640 360",
})
""",
    )
    with tempfile.TemporaryDirectory(prefix="kaze-5o-hypr-") as root, ExitStack() as stack:
        child(
            stack,
            os.environ,
            Path(root) / "foot.log",
            "foot",
            "--app-id=kaze-5o-preview",
            "--override=colors-dark.background=ee239f",
            "--override=colors-light.background=ee239f",
            "--override=colors-dark.alpha=1",
            "--override=colors-light.alpha=1",
            "-e",
            "sleep",
            "60",
        )
        until(
            lambda: any(w["app_id"] == "kaze-5o-preview" for w in hypr_inspect()["windows"]),
            "preview client did not map",
        )
        preview_region = (892, 505, 128, 48)
        color = (238, 35, 159)
        light_hover = tuple(round(0.92 * c + 0.08 * 255) for c in color)
        dark_hover = tuple(round(0.92 * c) for c in color)
        preview_colors = (color, light_hover, dark_hover)

        def magenta_count(region, colors):
            rgb = capture_ppm(region=region).data
            return sum(
                any(
                    max(abs(rgb[i + k] - v) for k, v in enumerate(rgb_color)) <= 4
                    for rgb_color in colors
                )
                for i in range(0, len(rgb), 3)
            )

        until(
            lambda: magenta_count((240, 240, 128, 48), (color,)) > 1000,
            "Foot did not paint the #ee239f preview fixture color",
        )
        require(
            magenta_count(preview_region, preview_colors) == 0,
            "preview fixture overlaps the centered switcher sample region",
        )
        pss, memfd = read_pss_kib(pid), read_fd_counts(pid)[1]
        for index in range(3):
            hypr_msg("panel-open", "switcher")
            until(
                lambda: "kaze-panel" in hypr_inspect()["namespaces"]
                and hypr_inspect().get("activePanelId") == "switcher",
                "Hyprland switcher did not map",
            )
            until(
                lambda: magenta_count(preview_region, preview_colors) > 1000,
                "no exported #ee239f window pixels in switcher preview card",
                timeout=4.0,
            )
            if not index:
                guest_run("grim", "-o", "Virtual-1", "/tmp/shot-5o-preview.png")
            hypr_msg("panel-close")
            until(
                lambda: "kaze-panel" not in hypr_inspect()["namespaces"],
                "Hyprland switcher did not close",
            )
        until(
            lambda: read_fd_counts(pid)[1] <= memfd + 2,
            f"switcher retained memfd descriptors ({memfd}->{read_fd_counts(pid)[1]})",
            timeout=3.0,
        )
        pss_after, memfd_after = read_pss_kib(pid), read_fd_counts(pid)[1]
        print(f"    Hyprland switcher: PSS {pss}->{pss_after} KiB; memfd {memfd}->{memfd_after}")
        require(
            pss_after - pss <= 8192,
            f"Hyprland switcher PSS grew by {pss_after - pss} KiB ({pss}->{pss_after})",
        )
        require(
            memfd_after <= memfd + 2,
            f"Hyprland switcher leaked memfds ({memfd}->{memfd_after})",
        )


def check_share_output():
    require(
        guest_run("hyprctl", "output", "create", "headless", "kaze-share") == "ok",
        "could not create share output",
    )
    try:
        until(lambda: "kaze-share" in hypr_inspect()["outputs"], "share output was not discovered")
        until(
            lambda: any(
                "kaze-share" in ns and ns.startswith("kaze-bar")
                for ns in hypr_inspect()["namespaces"]
            ),
            f"share bar did not map: {hypr_inspect()['namespaces']}",
        )
    finally:
        guest_run("hyprctl", "output", "remove", "kaze-share")
    until(
        lambda: "kaze-share" not in hypr_inspect()["outputs"],
        "removed share output stayed in the snapshot",
    )


def main():
    before = hypr_inspect()
    require(
        before["compositor"]["detected"] == "hyprland" and before["hypr_connected"],
        f"Hyprland adapter not connected: {before['compositor']}",
    )
    require(before["compositor"]["capabilities"]["dynamic_layout_rules"], "lost Hyprland live rules")
    first_preset = before["layout_preset"]
    hypr_msg("layout-next")
    require(hypr_inspect()["layout_preset"] != first_preset, "layout-next did not cycle preset")
    for _ in range(3):
        hypr_msg("layout-next")
    require(hypr_inspect()["layout_preset"] == first_preset, "layout-next did not wrap back")
    check_share_output()
    require(not guest_run("hyprctl", "configerrors"), "Hyprland config errors")
    guest_run("grim", "-o", "Virtual-1", "/tmp/shot-5o-hyprland.png")
    check_hypr_previews(before["pid"])
    for kind in ("niri", "sway", "labwc", "mango"):
        probe(kind)
    probe("sway", backend="scroll")
    require(hypr_inspect()["pid"] == before["pid"], "Hyprland session daemon PID changed")
    print("    [PASS] Stage 5O compositor matrix and Hyprland probes")


if __name__ == "__main__":
    main()
