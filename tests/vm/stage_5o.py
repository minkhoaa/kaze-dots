#!/usr/bin/env python3
"""Drive compositor adapters in the disposable Arch overlay."""
from __future__ import annotations

from contextlib import ExitStack
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
from stage_5l import capture_ppm, inspect as hypr_inspect, msg as hypr_msg
from stage_5l import read_fd_counts, read_pss_kib, require, run as guest_run, until


NIRI = '''
workspace "alpha" { }
workspace "beta" { }
layout { gaps 6; }
'''
SWAY = '''
focus_follows_mouse no
font monospace 10
workspace 1
'''
LABWC = '''
<labwc_config>
  <desktops><names><name>alpha</name><name>beta</name></names><popupTime>0</popupTime></desktops>
</labwc_config>
'''
MANGO = '''
animations=0
xwayland_persistence=0
tag_rule=id:1,no_hide:1
tag_rule=id:2,no_hide:1
'''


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


def umbriel_listener(stack, path):
    listener = stack.enter_context(socket.socket(socket.AF_UNIX))
    listener.bind(str(path))
    listener.listen()
    listener.settimeout(8)
    return listener


def send_overview(listener, opened):
    conn, _ = listener.accept()
    conn.settimeout(2)
    line = conn.makefile('rb')
    try:
        req = json.loads(line.readline(4096))
        require(req == {"cmd": "subscribe", "events": ["overview", "keyboard_layout"]}, f"bad Umbriel subscription: {req}")
        conn.sendall(json.dumps({"event": "overview", "data": {"open": opened}}).encode() + b"\n")
        return conn
    except Exception:
        conn.close()
        raise
    finally:
        line.close()


def check_umbriel(stack, listener, path, inspect):
    def overview(expected):
        status = inspect()
        if not status or status["compositor"]["socket_connected"] != expected or status["overview_backdrop"] != expected:
            return None
        caps = status["compositor"]["capabilities"]
        require(status["compositor"]["detected"] == "umbriel", "Umbriel socket not detected")
        require(caps["window_focus"] and caps["window_close"], "Wayland toplevel fallback unavailable")
        require(caps["overview_events"] == expected, "native capabilities did not follow connection")
        return status["pid"]

    with send_overview(listener, True):
        pid = until(lambda: overview(True), "first Umbriel overview not dispatched")
        listener.close()
        path.unlink()
    until(lambda: overview(False) == pid, "native EOF did not leave a working Wayland shell")
    with send_overview(umbriel_listener(stack, path), True):
        until(lambda: overview(True) == pid, "failed to resubscribe without replacing the daemon")
    print("    mock Umbriel: native EOF → Wayland fallback → fresh subscription PASS")


def check_dwl():
    with tempfile.TemporaryDirectory(prefix="kaze-5o-dwl-") as root, ExitStack() as stack:
        base = Path(root)
        for name in ("config", "state", "cache", "data", "run"):
            (base / name).mkdir(mode=0o700)
        config = base / "shell.toml"
        config.write_text('''[bar]
enabled = false
[canvas]
enabled = false
[theming]
templates = []
''')
        display = base / "run/wayland-test"
        mock_log = base / "dwl.log"
        server = child(stack, os.environ, mock_log, "python3", "-B", str(Path(__file__).with_name("dwl_fixture.py")), str(display))
        until(display.is_socket, "dwl mock socket missing")
        env = dict(os.environ, XDG_CURRENT_DESKTOP="dwl", HYPRLAND_INSTANCE_SIGNATURE="",
                   XDG_RUNTIME_DIR=str(display.parent), WAYLAND_DISPLAY=display.name,
                   XDG_CONFIG_HOME=str(base / "config"), XDG_STATE_HOME=str(base / "state"),
                   XDG_CACHE_HOME=str(base / "cache"), XDG_DATA_HOME=str(base / "data"))
        log = base / "shell.log"
        shell = child(stack, env, log, "dbus-run-session", "--", "kaze-shell", "daemon", "--config", str(config))

        def inspect():
            if server.poll() is not None or shell.poll() is not None:
                raise RuntimeError(mock_log.read_text(errors="replace") + log.read_text(errors="replace"))
            proc = subprocess.run(["kaze-shell", "inspect"], env=env, capture_output=True, text=True, timeout=2)
            return json.loads(proc.stdout) if proc.returncode == 0 else {}

        def snapshot():
            status = inspect()
            return status if len(status.get("workspaces", [])) == 2 else None

        status = until(snapshot, "dwl tags never arrived")
        caps = status["compositor"]["capabilities"]
        require(status["compositor"]["detected"] == "dwl" and caps["workspaces"], "missing patched dwl protocol")
        require(not caps["window_focus"] and not caps["window_close"], "unsupported dwl actions advertised")
        first, second = status["workspaces"]
        require(status["active_workspace_id"] == first["id"] and second["urgent"] and second["windows"] == 2,
                "bad active tag, urgency or occupancy")
        run(env, "kaze-shell", "msg", "workspace-switch", str(second["id"]))
        until(lambda: inspect()["active_workspace_id"] == second["id"], "set_tags did not activate tag 2")
    print("    mock dwl: active tag, urgency, occupancy and set_tags PASS")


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
        shell_config = base / "shell.toml"
        shell_config.write_text('''[theming]
templates = []
[wallpaper]
path = "color:#1A2B3C"
transition = "none"
[dock]
enabled = true
hide_mode = "never"
pinned_apps = []
[switcher]
hold_mode = false
''')
        env = dict(os.environ)
        parent_display = Path(env["WAYLAND_DISPLAY"])
        if not parent_display.is_absolute():
            parent_display = Path(env["XDG_RUNTIME_DIR"]) / parent_display
        for name in ("NIRI_SOCKET", "SWAYSOCK", "SCROLLSOCK", "UMBRIEL_SOCKET", "HYPRLAND_INSTANCE_SIGNATURE", "DISPLAY"):
            env.pop(name, None)
        env.update(XDG_RUNTIME_DIR=str(runtime), WAYLAND_DISPLAY=str(parent_display),
                   XDG_CONFIG_HOME=str(base / "config"), XDG_STATE_HOME=str(base / "state"),
                   XDG_CACHE_HOME=str(base / "cache"), XDG_DATA_HOME=str(base / "data"),
                   XDG_CURRENT_DESKTOP=backend, WLR_BACKENDS="wayland",
                   WLR_RENDERER="gles2" if kind == "mango" else "pixman", LABWC_UPDATE_ACTIVATION_ENV="0",
                   WLR_RENDERER_ALLOW_SOFTWARE="1", WLR_WL_OUTPUTS="1", WAYLAND_DEBUG="0")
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
                    ipc = next((p for p in runtime.glob("niri.*.sock" if kind == "niri" else "sway-ipc.*.sock") if p.is_socket()), None)
                    return (display, ipc) if display and (ipc or kind in ("labwc", "mango")) else None

                display, ipc_path = until(sockets, f"nested {kind} never exposed sockets", timeout=12)
                env["WAYLAND_DISPLAY"] = str(display)
                if backend == "umbriel":
                    mock_path = runtime / 'umbriel.sock'
                    listener = umbriel_listener(stack, mock_path)
                    env["UMBRIEL_SOCKET"] = str(mock_path)
                elif ipc_path:
                    env["NIRI_SOCKET" if kind == "niri" else "SWAYSOCK"] = str(ipc_path)
                    if backend == "scroll":
                        env["SCROLLSOCK"] = str(ipc_path)
                shell = child(stack, env, shell_log, "dbus-run-session", "--", "kaze-shell", "daemon", "--config", str(shell_config))

                def inspect():
                    if shell.poll() is not None:
                        raise RuntimeError(f"nested {kind} shell exited {shell.returncode}")
                    proc = subprocess.run(["kaze-shell", "inspect"], env=env, capture_output=True, text=True, timeout=2)
                    return json.loads(proc.stdout) if proc.returncode == 0 else {}

                if backend == "umbriel":
                    check_umbriel(stack, listener, mock_path, inspect)
                    return

                def msg(*args):
                    return run(env, "kaze-shell", "msg", *args)

                def ready():
                    status = inspect()
                    layout = status.get("compositor", {})
                    if not status.get("workspaces") or layout.get("socket_connected") != (ipc_path is not None):
                        return None
                    require(layout["detected"] == backend, f"wrong compositor {layout}")
                    return status

                status = until(ready, f"no {kind} workspace snapshot", timeout=10)
                caps = status["compositor"]["capabilities"]
                require(all(caps[name] for name in ("workspaces", "toplevels", "window_focus", "window_close")), str(caps))
                require(not caps["dynamic_layout_rules"], "non-Hypr compositor advertises Hypr geometry")
                require(caps["overview_events"] == (kind == "niri"), "incorrect overview capability")
                pid = status["pid"]

                if kind == "sway":
                    child(stack, env, base / "keep.log", "foot", "--app-id=kaze-5o-anchor", "-e", "sleep", "60")
                    until(lambda: any(w["app_id"] == "kaze-5o-anchor" for w in inspect()["windows"]), "Sway did not place the anchor window")
                    run(env, "swaymsg", "workspace", "2")
                def workspace_pair():
                    rows = inspect()["workspaces"]
                    first = next((ws for ws in rows if ws["name"] in ("alpha", "1")), None)
                    if first is None:
                        return None
                    second = next((ws for ws in rows if ws["name"] in ("beta", "2")), None)
                    return (first, second) if second else None

                try:
                    first, second = until(workspace_pair, "workspace pair missing")
                except RuntimeError:
                    print(f"    {kind} advertised workspaces: {inspect()['workspaces']}")
                    raise
                if kind != "sway":
                    msg("workspace-switch", str(second["id"]))
                    until(lambda: inspect()["active_workspace_id"] == second["id"], f"{kind} workspace did not switch")
                msg("workspace-switch", str(first["id"]))
                until(lambda: inspect()["active_workspace_id"] == first["id"], f"{kind} workspace did not switch")

                for name in ("first", "second"):
                    child(stack, env, base / f"{name}.log", "foot", f"--app-id=kaze-5o-{name}", "-e", "sleep", "60")
                def window_ids():
                    rows = {w["app_id"]: w["address"] for w in inspect()["windows"]}
                    return rows if {"kaze-5o-first", "kaze-5o-second"} <= rows.keys() else None

                ids = until(window_ids, "test windows missing from inventory")
                first_addr = ids["kaze-5o-first"]
                msg("window-focus", first_addr)
                until(lambda: inspect()["active_window_address"] == first_addr, f"{kind} focus did not update")

                def center_pixels():
                    return subprocess.check_output(["grim", "-g", "890,500 100x60", "-t", "ppm", "-"], env=env, timeout=5)

                background = center_pixels()
                msg("switcher-open")
                until(lambda: "kaze-switcher" in inspect()["namespaces"] and center_pixels() != background,
                      "switcher was not painted")
                require(any(n.startswith("kaze-dock-") for n in inspect()["namespaces"]), "dock surface missing")
                run(env, "grim", f"/tmp/shot-5o-{backend}.png")
                msg("switcher-cancel")
                msg("window-close", first_addr)
                until(lambda: all(w["address"] != first_addr for w in inspect()["windows"]), f"{kind} close did not update")
                msg("layout-set", "island")
                require(inspect()["layout_preset"] == "island" and inspect()["pid"] == pid, "logical layout did not degrade safely")
                if kind == "niri":
                    run(env, "niri", "msg", "action", "toggle-overview")
                    until(lambda: "kaze-overview-backdrop" in inspect()["namespaces"], "Niri overview did not map the backdrop")
                    run(env, "niri", "msg", "action", "toggle-overview")
                    until(lambda: not inspect()["overview_backdrop"], "Niri overview backdrop did not close")
                print(f"    {backend} via {kind}: workspace, focus, close, dock and switcher PASS")
        except Exception:
            for file in (log, shell_log, base / "first.log", base / "second.log"):
                if file.exists():
                    print(f"--- {file.name} ---\n{file.read_text(errors='replace')[-3500:]}")
            raise


def check_hypr_previews(pid):
    require(hypr_inspect()["compositor"]["capabilities"]["window_preview"], "no Hyprland toplevel capture")
    hypr_msg("config-set", "switcher.hold_mode", "false")
    guest_run("hyprctl", "eval", '''
hl.window_rule({
    match = { class = "^kaze-5o-preview$" },
    float = true,
    move = "80 120",
    size = "640 360",
})
''')
    with tempfile.TemporaryDirectory(prefix="kaze-5o-hypr-") as root, ExitStack() as stack:
        child(stack, os.environ, Path(root) / "foot.log", "foot", "--app-id=kaze-5o-preview",
              "--override=colors-dark.background=ee239f", "--override=colors-light.background=ee239f",
              "--override=colors-dark.alpha=1", "--override=colors-light.alpha=1", "-e", "sleep", "60")
        until(lambda: any(w["app_id"] == "kaze-5o-preview" for w in hypr_inspect()["windows"]), "preview client did not map")
        preview_region = (892, 505, 128, 48)
        color = (238, 35, 159)
        light_hover = tuple(round(0.92 * c + 0.08 * 255) for c in color)
        dark_hover = tuple(round(0.92 * c) for c in color)

        def magenta_count(region, colors):
            rgb = capture_ppm(region=region).data
            return sum(any(max(abs(rgb[i + k] - v) for k, v in enumerate(rgb_color)) <= 3
                           for rgb_color in colors) for i in range(0, len(rgb), 3))

        until(lambda: magenta_count((240, 240, 128, 48), (color,)) > 1000, "Foot did not paint the preview fixture color")
        preview_colors = (color, light_hover, dark_hover)
        require(magenta_count(preview_region, preview_colors) == 0, "preview fixture overlaps the switcher sample")
        pss, memfd = read_pss_kib(pid), read_fd_counts(pid)[1]
        for index in range(3):
            hypr_msg("switcher-open", "layout=grid")
            until(lambda: "kaze-switcher" in hypr_inspect()["namespaces"], "Hyprland switcher did not map")
            try:
                until(lambda: magenta_count(preview_region, preview_colors) > 1000, "no exported window pixels in the switcher tile")
            except RuntimeError:
                print(guest_run("hyprctl", "layers"))
                pixel = tuple(capture_ppm(region=preview_region).data[:3])
                print(f"    preview pixel {pixel}; matching pixels {magenta_count(preview_region, preview_colors)}")
                print((Path(root) / "foot.log").read_text(errors="replace")[-2500:])
                raise
            if not index:
                guest_run("grim", "-o", "Virtual-1", "/tmp/shot-5o-preview.png")
            hypr_msg("switcher-cancel")
            until(lambda: "kaze-switcher" not in hypr_inspect()["namespaces"], "Hyprland switcher did not close")
            until(lambda: read_fd_counts(pid)[1] == memfd, "toplevel capture left SHM attached")
        print(f"    Hyprland previews: PSS {pss}→{read_pss_kib(pid)} KiB; memfd {memfd}→{read_fd_counts(pid)[1]}")


def check_share_output():
    require(guest_run("hyprctl", "output", "create", "headless", "kaze-share") == "ok", "could not create share output")
    try:
        until(lambda: "kaze-share" in hypr_inspect()["outputs"], "share output was not discovered")
        until(lambda: "kaze-bar-kaze-share" in hypr_inspect()["namespaces"], "share bar did not map")
        layers = json.loads(guest_run("hyprctl", "-j", "layers"))["kaze-share"]["levels"]
        namespaces = [layer["namespace"] for stack in layers.values() for layer in stack]
        require([ns for ns in namespaces if ns.startswith("kaze-")] == ["kaze-bar-kaze-share"],
                "share output must host only its bar")
    finally:
        guest_run("hyprctl", "output", "remove", "kaze-share")
    until(lambda: "kaze-share" not in hypr_inspect()["outputs"], "removed share output stayed in the snapshot")


def main():
    before = hypr_inspect()
    require(before["compositor"]["detected"] == "hyprland" and before["hypr_connected"], "Hyprland adapter not connected")
    require(before["compositor"]["capabilities"]["dynamic_layout_rules"], "lost Hyprland live rules")
    hypr_msg("layout-set", "island")
    require(hypr_inspect()["layout_preset"] == "island", "Hyprland preset did not apply")
    require(json.loads(guest_run("hyprctl", "-j", "getoption", "decoration:rounding"))["int"] == 12,
            "Hyprland layout geometry did not apply")
    hypr_msg("layout-set", before["layout_preset"])
    check_share_output()
    require(not guest_run("hyprctl", "configerrors"), "Hyprland config errors")
    guest_run("grim", "-o", "Virtual-1", "/tmp/shot-5o-hyprland.png")
    check_hypr_previews(before["pid"])
    for kind in ("niri", "sway", "labwc", "mango"):
        probe(kind)
    probe("sway", backend="scroll")
    probe("sway", backend="umbriel")
    check_dwl()
    require(hypr_inspect()["pid"] == before["pid"], "Hyprland session daemon PID changed")
    print("    [PASS] Stage 5O compositor matrix and IPC reconnect")


if __name__ == "__main__":
    main()
