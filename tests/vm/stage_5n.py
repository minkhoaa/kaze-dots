#!/usr/bin/env python3
"""Black-box plugin and greetd checks inside the disposable overlay only."""
from __future__ import annotations

import json
import os
from pathlib import Path
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import time
import tomllib

from stage_5l import inspect, msg, require, run, until, read_stat, read_pss_kib

SAMPLE = """
local title = 'SAMPLE'
return {
    bar_widget = function() return {text=title, icon='calendar', color='#21e380'} end,
    desktop_widget = {text='Sample desktop'},
    panel = {text='Sample panel'},
    cc_shortcut = {text='Sample shortcut'},
    launcher_provider = function(query) return {{text=query, tooltip='Sample plugin', action='set'}} end,
    background_service = function() end,
    on_action = function(name, args) if name == 'set' then title = args[1] end end,
}
"""
ROOT = Path("/tmp/kaze-stage-5n")


def install(root: Path, plugin: str, code: str, points='"bar_widget"', permissions="", prefix=None):
    source = root / plugin
    source.mkdir()
    (source / "plugin.toml").write_text(
        f'id = "{plugin}"\nversion = "1"\napi_version = 1\nentry = "entry.luau"\n'
        f'extension_points = [{points}]\npermissions = [{permissions}]\n'
        + (f'prefix = "{prefix}"\n' if prefix else "")
    )
    (source / "entry.luau").write_text(code)
    run("kaze-shell", "plugin", "install", str(source))


def row(plugin):
    return next((row for row in inspect()["plugins"] if row["id"] == plugin), {})


def plugins():
    pid = inspect()["pid"]
    proc = Path(f"/proc/{pid}")
    original_threads = len(list((proc / "task").iterdir()))
    with tempfile.TemporaryDirectory(prefix="kaze-stage-5n-plugins-") as tmp:
        root = Path(tmp)
        install(root, "sample", SAMPLE, points=", ".join(f'"{point}"' for point in (
            "bar_widget", "desktop_widget", "panel", "cc_shortcut", "launcher_provider", "background_service",
        )), prefix="/sample")
        run("kaze-shell", "plugin", "enable", "sample")
        until(lambda: row("sample").get("state") == "running", "sample plugin never ran")
        require(len(list((proc / "task").iterdir())) == original_threads + 1, "expected exactly one VM thread")
        require(any(name.startswith("kaze-canvas-") for name in inspect()["namespaces"]), "missing plugin desktop card")
        msg("launcher-open", "/sample result")
        until(lambda: subprocess.run(["kaze-shell", "msg", "launcher-accept"], capture_output=True).returncode == 0,
              "plugin launcher result did not activate")
        msg("cc-open", "home")
        until(lambda: "kaze-cc" in inspect()["namespaces"] and inspect()["animating_surfaces"] == 0,
              "plugin panel did not settle")
        run("grim", "-o", "Virtual-1", "/tmp/shot-5n-plugin.png")
        msg("cc-close")

        cases = {
            "loop": ("while true do end", "budget", False),
            "heap": ("local x = table.create(4000000); return {}", "memory", False),
            "noexec": ("kaze.exec('/usr/bin/true'); return {}", "denied", False),
            "nohttp": ("kaze.http('https://example.invalid'); return {}", "offline", True),
        }
        msg("offline-mode-set", "on")
        for name, (code, reason, http) in cases.items():
            install(root, name, code, permissions='"http"' if http else "")
            start = time.monotonic()
            run("kaze-shell", "plugin", "enable", name, *(["--grant", "http"] if http else []))
            fault = until(lambda: (reason in row(name).get("reason", "")), f"{name} did not fault", 0.25)
            require(fault and row(name)["state"] == "faulted", f"{name} status is not faulted")
            elapsed = (time.monotonic() - start) * 1000
            print(f"    {name} blocked in {elapsed:.1f} ms")
            require(elapsed < 100, f"{name} fault exceeded 100 ms")
            require(inspect()["pid"] == pid and msg("ping") == "pong", "plugin disrupted shell IPC")
            require(row("sample")["state"] == "running", "clean plugin was disrupted")
            run("kaze-shell", "plugin", "remove", name)
        msg("offline-mode-set", "off")
        deployed = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "kaze/plugins/sample/entry.luau"
        deployed.write_text(SAMPLE.replace("Sample desktop", "Reloaded desktop"))
        time.sleep(0.15)
        require(row("sample")["state"] == "running", "hot reload stopped the sample")
        msg("launcher-open", "/sample result")
        start = time.monotonic()
        run("kaze-shell", "plugin", "disable", "sample")
        until(lambda: row("sample").get("state") == "disabled" and
              not any(n.startswith("kaze-canvas-") for n in inspect()["namespaces"]), "plugin UI not removed", 0.3)
        require(time.monotonic() - start < .3, "plugin still visible after 300 ms")
        reply = subprocess.run(["kaze-shell", "msg", "launcher-accept"], capture_output=True)
        require(reply.returncode != 0, "disabled provider is still active")
        msg("launcher-close")
        until(lambda: len(list((proc / "task").iterdir())) == original_threads, "VM worker did not park")
        run("kaze-shell", "plugin", "remove", "sample")
        def overlays_released():
            status = inspect()
            return status["animating_surfaces"] == 0 and not {"kaze-cc", "kaze-launcher"}.intersection(status["namespaces"])
        until(overlays_released, "closed overlay retained its layer or frame clock", 0.75)
        print(f"    plugin resources after disable: {read_pss_kib(pid)} KiB PSS; {original_threads} threads")
        before, ticks = read_stat(pid)
        began = time.monotonic()
        time.sleep(6)
        after, end_ticks = read_stat(pid)
        cpu = 100 * (end_ticks - ticks) / os.sysconf("SC_CLK_TCK") / (time.monotonic() - began)
        require(before == after and cpu <= 0.20, f"post-plugin idle CPU {cpu:.3f}%")


def sync_assets():
    ROOT.mkdir(mode=0o755, exist_ok=True)
    cache = ROOT / "cache"
    config = ROOT / "config.toml"
    secret = "DONT_EXPORT_5N_FIXTURE"
    (ROOT / "master.key").write_text(secret)
    (ROOT / "clipboard.json").write_text(secret)
    (ROOT / "notifications").write_text(secret)
    config.write_text(f'[general]\nlocale = "vi"\n[wallpaper]\npath = "color:#1A2B3C"\n[calendar]\ncaldav_urls = ["{secret}"]\n')
    run("env", "LC_ALL=vi_VN.UTF-8", "kaze-shell", "greeter-sync", "--config", str(config), "--target", str(cache))
    bundle = tomllib.loads((cache / "greeter.toml").read_text())
    require(bundle["locale"] == "en", "greeter must use English regardless of legacy config and system locale")
    require(bundle["colors"] and bundle["font"] and bundle["wallpaper"] and bundle["avatar"], "greeter bundle incomplete")
    sidecar = "greeter-design-v1.toml"
    require({entry.name for entry in cache.iterdir()} == {"greeter.toml", sidecar, bundle["wallpaper"], bundle["avatar"]}, "unexpected public paths")
    presentation = (cache / sidecar).read_bytes()
    require(len(presentation) <= 4096, "greeter presentation exceeds its byte budget")
    design = tomllib.loads(presentation.decode())["presentation"]
    require(design["version"] == 1 and design["mode"] in {"dark", "light"}, "invalid presentation snapshot")
    require(set(design) <= {"version", "mode", "preset", "high_contrast", "seed", "design"}, "unexpected presentation fields")
    for entry in cache.iterdir():
        require(stat.S_IMODE(entry.stat().st_mode) == 0o644, "greeter asset permissions incorrect")
        require(secret.encode() not in entry.read_bytes(), "private fixture data in greeter bundle")
    print("    greeter public bundle: manifest, bounded design sidecar and two 0644 images")


def recv_frame(conn):
    def exact(size):
        data = bytearray()
        while len(data) < size:
            chunk = conn.recv(size - len(data))
            require(bool(chunk), "greeter disconnected")
            data.extend(chunk)
        return data
    size = struct.unpack("=I", exact(4))[0]
    require(0 < size <= 65536, "greetd request is not a bounded native-endian frame")
    return json.loads(exact(size))


def send_frame(conn, **body):
    data = json.dumps(body).encode()
    conn.sendall(struct.pack("=I", len(data)) + data)


def greeter():
    sessions = ROOT / "sessions"
    sessions.mkdir(exist_ok=True)
    for index in (1, 2):
        (sessions / f"session-{index}.desktop").write_text(
            f'[Desktop Entry]\nType=Application\nName=Session {index}\nExec=/usr/bin/true --session-{index}\n'
        )
    address = ROOT / "greetd.sock"
    with socket.socket(socket.AF_UNIX) as server:
        server.bind(str(address))
        server.listen(1)
        server.settimeout(12)
        env = dict(os.environ, GREETD_SOCK=str(address))
        with subprocess.Popen(["kaze-shell", "greeter", "--cache", str(ROOT / "cache"),
                               "--sessions", str(sessions)], env=env) as client:
            try:
                conn, _ = server.accept()
                with conn:
                    conn.settimeout(12)
                    for attempt, answer in enumerate(("wrong", "right"), 1):
                        require(recv_frame(conn) == {"type": "create_session", "username": "bench"}, "wrong greetd account")
                        send_frame(conn, type="auth_message", auth_message_type="secret", auth_message="Password:")
                        (ROOT / f"prompt-{attempt}").touch()
                        require(recv_frame(conn) == {"type": "post_auth_message_response", "response": answer}, "bad mock password reply")
                        if attempt == 1:
                            send_frame(conn, type="auth_message", auth_message_type="error", auth_message="Incorrect password; please retry")
                            require(recv_frame(conn) == {"type": "post_auth_message_response", "response": None}, "PAM error not acknowledged")
                            send_frame(conn, type="error", error_type="auth_error", description="Authentication failed")
                            require(recv_frame(conn) == {"type": "cancel_session"}, "wrong login session not cancelled")
                            send_frame(conn, type="success")
                    send_frame(conn, type="success")
                    result = recv_frame(conn)
                    require(result == {"type": "start_session", "cmd": ["/usr/bin/true", "--session-2"], "env": []}, f"unexpected session request: {result}")
                    send_frame(conn, type="success")
                require(client.wait(timeout=5) == 0, "greeter did not exit cleanly")
            finally:
                if client.poll() is None:
                    client.terminate()
    print("    greetd wrong-password prompt, retry, selected session and clean exit")


if __name__ == "__main__":
    if sys.argv[1] == "greeter":
        greeter()
    else:
        plugins()
        sync_assets()
