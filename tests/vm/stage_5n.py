#!/usr/bin/env python3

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

ROOT = Path("/tmp/kaze-stage-5n")


def plugins():
    pid = inspect()["pid"]
    with tempfile.TemporaryDirectory(prefix="kaze-stage-5n-plugins-") as tmp:
        root = Path(tmp)
        good = root / "good"
        good.mkdir()
        (good / "plugin.toml").write_text(
            'id = "test/good"\nname = "Good"\nversion = "0.1.0"\nplugin_api = 60\n\n[[widget]]\nid = "meter"\nentry = "main.luau"\n'
        )
        (good / "main.luau").write_text("return {}\n")
        run("kaze-shell", "plugins", "lint", str(good))

        bad = root / "bad"
        bad.mkdir()
        (bad / "plugin.toml").write_text(
            'id = "test/bad"\nname = "Bad"\nversion = "0.1.0"\nplugin_api = 60\n\n[[widget]]\nid = "meter"\nentry = "missing.luau"\n'
        )
        bad_res = subprocess.run(
            ["kaze-shell", "plugins", "lint", str(bad)],
            capture_output=True,
            text=True,
            timeout=10,
        )
        require(bad_res.returncode != 0, "broken plugin manifest unexpectedly passed lint")
        require(
            "missing" in bad_res.stderr.lower() or "error" in bad_res.stderr.lower(),
            f"plugins lint hid error details: {bad_res.stdout!r} / {bad_res.stderr!r}",
        )

        fault_src = root / "fault-source"
        faulty = fault_src / "faulty"
        faulty.mkdir(parents=True)
        (faulty / "plugin.toml").write_text(
            'id = "test/faulty"\nname = "Faulty"\nversion = "0.1.0"\nplugin_api = 60\n\n[[widget]]\nid = "boom"\nentry = "main.luau"\n'
        )
        (faulty / "main.luau").write_text('error("stage-5n runtime fault")\n')

        loopy = fault_src / "loopy"
        loopy.mkdir(parents=True)
        (loopy / "plugin.toml").write_text(
            'id = "test/loopy"\nname = "Loopy"\nversion = "0.1.0"\nplugin_api = 60\n\n[[widget]]\nid = "spin"\nentry = "main.luau"\n'
        )
        (loopy / "main.luau").write_text("while true do end\n")

        source_added = False
        try:
            run("kaze-shell", "plugin", "source", "add", "stage5n", "path", str(fault_src))
            source_added = True
            run("kaze-shell", "plugin", "enable", "test/faulty")
            run("kaze-shell", "plugin", "enable", "test/loopy")
            listed = run("kaze-shell", "plugin", "list")
            require(
                "test/faulty" in listed and "test/loopy" in listed,
                f"staged faulty plugins missing from list: {listed!r}",
            )
            run("kaze-shell", "plugin", "reload", "all")
            require(
                inspect()["pid"] == pid and msg("ping") == "pong",
                "faulty plugin disrupted shell daemon or IPC",
            )

            msg("cc-open", "home")
            until(
                lambda: "kaze-panel" in inspect()["namespaces"]
                and inspect().get("activePanelId") == "control-center"
                and inspect()["animating_surfaces"] == 0,
                "control center did not settle with faulty plugins staged",
            )
            run("grim", "-o", "Virtual-1", "/tmp/shot-5n-plugin.png")
            msg("cc-close")
            until(
                lambda: "kaze-panel" not in inspect()["namespaces"]
                and inspect()["animating_surfaces"] == 0,
                "closed control center retained its layer or frame clock",
                1.5,
            )
        finally:
            for plug_id in ("test/faulty", "test/loopy"):
                subprocess.run(
                    ["kaze-shell", "plugin", "disable", plug_id],
                    capture_output=True,
                    text=True,
                    timeout=10,
                )
            if source_added:
                subprocess.run(
                    ["kaze-shell", "plugin", "source", "remove", "stage5n"],
                    capture_output=True,
                    text=True,
                    timeout=10,
                )
            subprocess.run(
                ["kaze-shell", "plugin", "reload", "all"],
                capture_output=True,
                text=True,
                timeout=10,
            )

        require(inspect()["pid"] == pid and msg("ping") == "pong", "plugin cleanup disrupted shell IPC")
        print(f"    plugin fault isolation + overlay cleanup: {read_pss_kib(pid)} KiB PSS")
        before, ticks = read_stat(pid)
        began = time.monotonic()
        time.sleep(5)
        after, end_ticks = read_stat(pid)
        cpu = 100 * (end_ticks - ticks) / os.sysconf("SC_CLK_TCK") / (time.monotonic() - began)
        require(before == after and cpu <= 0.20, f"post-plugin idle CPU {cpu:.3f}%")


def sync_assets():
    ROOT.mkdir(mode=0o755, exist_ok=True)
    cache = ROOT / "cache"
    secret = "DONT_EXPORT_5N_FIXTURE"
    state_dir = Path(os.environ.get("XDG_STATE_HOME") or (Path.home() / ".local/state")) / "kaze-shell"
    state_dir.mkdir(parents=True, exist_ok=True)
    state_secret = state_dir / "master.key"
    (ROOT / "master.key").write_text(secret)
    state_secret.write_text(secret)
    try:
        empty_res = subprocess.run(
            ["kaze-shell", "greeter-sync", "--target="],
            capture_output=True,
            text=True,
            timeout=10,
        )
        require(empty_res.returncode == 2, f"greeter-sync --target= returned {empty_res.returncode}")
        run("kaze-shell", "greeter-sync", "--target", str(cache))
        manifest_path = cache / "greeter.toml"
        require(manifest_path.is_file(), "greeter.toml missing")
        bundle = tomllib.loads(manifest_path.read_text())
        require(
            set(bundle.keys()) == {"theme", "wallpaper", "shell"},
            f"unexpected greeter.toml sections: {bundle}",
        )
        shell_bundle = bundle["shell"]
        panel_bundle = shell_bundle.get("panel") if isinstance(shell_bundle, dict) else None
        require(
            set(bundle["theme"].keys()) <= {"mode", "builtin"}
            and set(bundle["wallpaper"].keys()) == {"path"}
            and isinstance(shell_bundle, dict)
            and set(shell_bundle.keys())
            <= {
                "corner_radius_scale",
                "button_borders",
                "card_borders",
                "input_borders",
                "popup_borders",
                "panel",
            }
            and isinstance(panel_bundle, dict)
            and set(panel_bundle.keys()) <= {"borders"},
            f"unexpected greeter.toml keys: {bundle}",
        )
        for entry in cache.iterdir():
            require(stat.S_IMODE(entry.stat().st_mode) == 0o644, "greeter asset permissions incorrect")
            require(secret.encode() not in entry.read_bytes(), "private fixture data in greeter bundle")
        print("    greeter public bundle: 0644 manifest & zero secret leakage")
    finally:
        state_secret.unlink(missing_ok=True)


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
    ROOT.mkdir(mode=0o755, exist_ok=True)
    sessions = ROOT / "sessions"
    sessions.mkdir(exist_ok=True)
    for index in (1, 2):
        (sessions / f"session-{index}.desktop").write_text(
            f"[Desktop Entry]\nType=Application\nName=Session {index}\nExec=/usr/bin/true --session-{index}\n"
        )
    address = ROOT / "greetd.sock"
    if address.exists():
        address.unlink()
    for p in (ROOT / "prompt-1", ROOT / "prompt-2"):
        if p.exists():
            p.unlink()
    with socket.socket(socket.AF_UNIX) as server:
        server.bind(str(address))
        server.listen(4)
        server.settimeout(15)
        env = dict(os.environ, GREETD_SOCK=str(address))
        with subprocess.Popen(
            [
                "kaze-shell",
                "greeter",
                "--cache",
                str(ROOT / "cache"),
                "--sessions",
                str(sessions),
            ],
            env=env,
        ) as client:
            try:
                until(
                    lambda: "kaze-greeter" in run("hyprctl", "layers"),
                    "greeter layer did not map",
                    6.0,
                )
                (ROOT / "prompt-1").touch()
                conn1, _ = server.accept()
                with conn1:
                    conn1.settimeout(12)
                    require(
                        recv_frame(conn1) == {"type": "create_session", "username": "bench"},
                        "wrong greetd account on attempt 1",
                    )
                    send_frame(
                        conn1,
                        type="auth_message",
                        auth_message_type="secret",
                        auth_message="Password:",
                    )
                    require(
                        recv_frame(conn1)
                        == {"type": "post_auth_message_response", "response": "wrong"},
                        "bad mock password reply on attempt 1",
                    )
                    send_frame(
                        conn1,
                        type="error",
                        error_type="auth_error",
                        description="Authentication failed",
                    )
                    require(
                        recv_frame(conn1) == {"type": "cancel_session"},
                        "wrong login session not cancelled",
                    )
                    send_frame(conn1, type="success")

                time.sleep(0.3)
                (ROOT / "prompt-2").touch()
                conn2, _ = server.accept()
                with conn2:
                    conn2.settimeout(12)
                    require(
                        recv_frame(conn2) == {"type": "create_session", "username": "bench"},
                        "wrong greetd account on attempt 2",
                    )
                    send_frame(
                        conn2,
                        type="auth_message",
                        auth_message_type="secret",
                        auth_message="Password:",
                    )
                    require(
                        recv_frame(conn2)
                        == {"type": "post_auth_message_response", "response": "right"},
                        "bad mock password reply on attempt 2",
                    )
                    send_frame(conn2, type="success")
                    result = recv_frame(conn2)
                    require(
                        result.get("type") == "start_session"
                        and result.get("cmd") in (
                            ["/usr/bin/true", "--session-1"],
                            ["/usr/bin/true", "--session-2"],
                        ),
                        f"unexpected session request: {result}",
                    )
                    send_frame(conn2, type="success")
                require(client.wait(timeout=5) == 0, "greeter did not exit cleanly")
            finally:
                if client.poll() is None:
                    client.terminate()
    print("    greetd wrong-password prompt, retry, session start and clean exit")


if __name__ == "__main__":
    if sys.argv[1] == "greeter":
        greeter()
    else:
        plugins()
        sync_assets()
