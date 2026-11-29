#!/usr/bin/env python3
"""Independent host-side self-test for Plan 1 harness, 8 mocks, oracles, plugins, and fixtures."""

from __future__ import annotations

import json
import os
from pathlib import Path
import selectors
import shutil
import signal
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import threading
import tomllib
import time
import urllib.error
import urllib.request

BLIND_ROOT = Path(__file__).resolve().parent.parent
HARNESS_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(BLIND_ROOT))
sys.path.insert(0, str(HARNESS_DIR))

from harness import FIXTURES_DIR, PLUGINS_DIR  # noqa: E402
from harness.dbus_wire import DBusConnection, DBusError, DBusMessage, InterfaceSpec, MethodSpec, ObjPath, Variant, unwrap  # noqa: E402
from harness.framework import EXPECTED_SUITES, SUITE_MODULES, SuiteContext  # noqa: E402
from harness.mock_input import MockInput  # noqa: E402
from harness.oracle_proc import binary_audit, check_memfd_stable, proc_metrics, sample_idle, scan_disk_for_secrets  # noqa: E402
from harness.oracle_visual import (  # noqa: E402
    assert_blue_not_swapped,
    assert_green_not_swapped,
    assert_red_not_swapped,
    blur_destroyed_detail,
    decode_png,
    encode_png_rgb,
    image_dimensions,
    mean_saturation,
    tofu_check,
    wcag_contrast,
)
from report import generate_report, redact_text  # noqa: E402


def wait_for_file(path: Path, timeout: float = 5.0) -> dict:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if path.is_file() and path.stat().st_size > 0:
            try:
                return json.loads(path.read_text(encoding="utf-8"))
            except json.JSONDecodeError:
                pass
        time.sleep(0.03)
    raise TimeoutError(f"Timed out waiting for ready/state file: {path}")


def wait_until(pred, timeout: float = 5.0, desc: str = "condition") -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if pred():
            return
        time.sleep(0.03)
    raise TimeoutError(f"Timed out waiting for {desc}")


class SpawnTracker:
    def __init__(self) -> None:
        self.procs: list[subprocess.Popen] = []

    def spawn(self, argv: list[str], env: dict[str, str] | None = None) -> subprocess.Popen:
        p = subprocess.Popen(
            argv,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=env,
        )
        self.procs.append(p)
        return p

    def stop_proc(self, p: subprocess.Popen, timeout: float = 4.0) -> None:
        if p.poll() is None:
            p.terminate()
            try:
                p.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait(timeout=2.0)

    def assert_zero_leftovers(self) -> None:
        alive = [p.pid for p in self.procs if p.poll() is None]
        if alive:
            raise AssertionError(f"Leftover child PIDs still alive: {alive}")
        for p in self.procs:
            if Path(f"/proc/{p.pid}").exists():
                raise AssertionError(f"/proc/{p.pid} still exists")


def start_private_dbus(tmp: Path, tracker: SpawnTracker) -> tuple[str, subprocess.Popen]:
    sock_path = tmp / "dbus_session.sock"
    cfg = tmp / "dbus.conf"
    cfg.write_text(
        f"""<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={sock_path}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
    <allow user="*"/>
  </policy>
</busconfig>
""",
        encoding="utf-8",
    )
    proc = tracker.spawn(["dbus-daemon", "--nofork", f"--config-file={cfg}"])
    wait_until(lambda: sock_path.exists(), timeout=5.0, desc="private dbus-daemon socket")
    return f"unix:path={sock_path}", proc


def test_mock_secrets(bus_env: dict[str, str], tmp: Path, tracker: SpawnTracker) -> None:
    state_f = tmp / "secrets_state.json"
    ready_f = tmp / "secrets_ready.json"
    ctrl_f = tmp / "secrets_ctrl.json"
    proc = tracker.spawn(
        [
            sys.executable, str(HARNESS_DIR / "mock_secrets.py"),
            "--mode", "unlocked",
            "--state-file", str(state_f),
            "--ready-file", str(ready_f),
            "--control-file", str(ctrl_f),
        ],
        env=bus_env,
    )
    try:
        wait_for_file(ready_f)
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = bus_env["DBUS_SESSION_BUS_ADDRESS"]
        c = DBusConnection("session")
        try:
            _, sess_path = c.call_method(
                "org.freedesktop.secrets", "/org/freedesktop/secrets", "org.freedesktop.Secret.Service",
                "OpenSession", "sv", ("plain", Variant("s", "")),
            )
            item_path, _ = c.call_method(
                "org.freedesktop.secrets", "/org/freedesktop/secrets/aliases/default", "org.freedesktop.Secret.Collection",
                "CreateItem", "a{sv}(oayays)b",
                (
                    {"org.freedesktop.Secret.Item.Label": Variant("s", "TestItem"),
                     "org.freedesktop.Secret.Item.Attributes": Variant("a{ss}", {"k": "v"})},
                    (ObjPath(str(sess_path)), b"", b"super-secret-value", "text/plain"),
                    True,
                ),
            )
            secrets_map = c.call_method(
                "org.freedesktop.secrets", "/org/freedesktop/secrets", "org.freedesktop.Secret.Service",
                "GetSecrets", "aoo", ([ObjPath(str(item_path))], ObjPath(str(sess_path))),
            )[0]
            assert secrets_map[ObjPath(str(item_path))][2] == b"super-secret-value"
            unlocked, _ = c.call_method(
                "org.freedesktop.secrets", "/org/freedesktop/secrets", "org.freedesktop.Secret.Service",
                "Unlock", "ao", ([ObjPath(str(item_path))],),
            )
            assert len(unlocked) == 1

            ctrl_f.write_text(json.dumps({"cmd": "set_mode", "mode": "locked"}), encoding="utf-8")
            wait_until(lambda: json.loads(state_f.read_text()).get("locked") is True, desc="secrets locked mode")
            try:
                c.call_method(
                    "org.freedesktop.secrets", "/org/freedesktop/secrets", "org.freedesktop.Secret.Service",
                    "GetSecrets", "aoo", ([ObjPath(str(item_path))], ObjPath(str(sess_path))),
                )
                raise AssertionError("Expected IsLocked error")
            except DBusError as err:
                assert "IsLocked" in err.error_name
            st = json.loads(state_f.read_text())
            assert st["counts"]["CreateItem"] == 1
            assert st["counts"]["GetSecrets"] == 1
            assert st["counts"]["Unlock"] == 1
            assert "super-secret-value" not in state_f.read_text()
        finally:
            c.close()
    finally:
        tracker.stop_proc(proc)
        assert proc.returncode == 0


def test_mock_power_bt(bus_env: dict[str, str], tmp: Path, tracker: SpawnTracker) -> None:
    state_f = tmp / "power_state.json"
    ready_f = tmp / "power_ready.json"
    ctrl_f = tmp / "power_ctrl.json"
    sysfs_d = tmp / "sysfs_power"
    proc = tracker.spawn(
        [
            sys.executable, str(HARNESS_DIR / "mock_power_bt.py"),
            "--state-file", str(state_f),
            "--ready-file", str(ready_f),
            "--control-file", str(ctrl_f),
            "--sysfs-dir", str(sysfs_d),
            "--can-hibernate", "no",
        ],
        env=bus_env,
    )
    try:
        wait_for_file(ready_f)
        assert (sysfs_d / "BAT0" / "charge_control_end_threshold").read_text().strip() == "80"
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = bus_env["DBUS_SESSION_BUS_ADDRESS"]
        c = DBusConnection("session")
        try:
            devs = c.call_method("org.freedesktop.UPower", "/org/freedesktop/UPower", "org.freedesktop.UPower", "EnumerateDevices")[0]
            assert len(devs) == 4
            cookie = c.call_method(
                "org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles",
                "org.freedesktop.UPower.PowerProfiles", "HoldProfile", "sss", ("performance", "test", "kaze-test"),
            )[0]
            assert int(cookie) == 1
            c.call_method("org.bluez", "/org/bluez/hci0", "org.bluez.Adapter1", "StartDiscovery")
            c.call_method("org.bluez", "/org/bluez/hci0", "org.bluez.Adapter1", "StopDiscovery")
            assert c.call_method("org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "CanHibernate")[0] == "no"
            c.call_method("org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "SetRebootToFirmwareSetup", "b", (True,))
            inh_fd = int(c.call_method(
                "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager",
                "Inhibit", "ssss", ("sleep", "kaze-shell", "lock before sleep", "delay"),
            )[0])
            assert inh_fd >= 0
            ctrl_f.write_text(json.dumps({"cmd": "prepare_for_sleep", "start": True}) + "\n", encoding="utf-8")
            time.sleep(0.05)
            os.close(inh_fd)
            wait_until(
                lambda: len(json.loads(state_f.read_text())["inhibitors"]) == 1
                and json.loads(state_f.read_text())["inhibitors"][0]["released_ts"] is not None,
                desc="login1 Inhibit FD release",
            )
            st = json.loads(state_f.read_text())
            assert [e["discovering"] for e in st["bt_discovery_events"]] == [True, False]
            assert any(call["op"] == "SetRebootToFirmwareSetup" for call in st["login1_calls"])
            c.call_method(
                "org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles",
                "org.freedesktop.UPower.PowerProfiles", "ReleaseProfile", "u", (int(cookie),),
            )
            c.call_method(
                "org.freedesktop.UPower", "/org/freedesktop/UPower",
                "org.freedesktop.DBus.Properties", "Get", "ss", ("org.freedesktop.UPower", "OnBattery"),
            )
            st_after = json.loads(state_f.read_text())
            assert st_after["read_counts"]["upower"] >= 2
        finally:
            c.close()
    finally:
        tracker.stop_proc(proc)
        assert proc.returncode == 0


def test_mock_http_caldav(tmp: Path, tracker: SpawnTracker) -> None:
    state_f = tmp / "http_state.json"
    ready_f = tmp / "http_ready.json"
    ctrl_f = tmp / "http_ctrl.json"
    proc = tracker.spawn([
        sys.executable, str(HARNESS_DIR / "mock_http_caldav.py"),
        "--state-file", str(state_f),
        "--ready-file", str(ready_f),
        "--control-file", str(ctrl_f),
    ])
    try:
        info = wait_for_file(ready_f, timeout=8.0)
        with urllib.request.urlopen(f"{info['http_url']}/v1/forecast", timeout=5) as r:
            assert r.status == 200 and "current" in json.loads(r.read())
        with urllib.request.urlopen(f"{info['http_url']}/v1/currency", timeout=5) as r:
            assert r.status == 200 and "VND" in json.loads(r.read())["rates"]
        with urllib.request.urlopen(f"{info['http_url']}/calendar.ics", timeout=5) as r:
            ics = r.read().decode("utf-8")
            assert "RRULE:" in ics and "VALARM" in ics

        # CalDAV mTLS success with client cert & failure without
        ctx_ok = ssl.create_default_context(cafile=info["ca_cert"])
        ctx_ok.load_cert_chain(info["client_cert"], info["client_key"])
        req = urllib.request.Request(f"{info['mtls_url']}/caldav/", method="PROPFIND")
        with urllib.request.urlopen(req, context=ctx_ok, timeout=5) as r:
            assert r.status == 207 and "calendar-data" in r.read().decode("utf-8")

        ctx_bad = ssl.create_default_context(cafile=info["ca_cert"])
        try:
            urllib.request.urlopen(f"{info['mtls_url']}/caldav/", context=ctx_bad, timeout=5)
            raise AssertionError("Expected mTLS failure without client cert")
        except (urllib.error.URLError, ssl.SSLError):
            pass

        # OAuth token + calendar events
        tok_req = urllib.request.Request(f"{info['http_url']}/oauth/token", data=b"grant_type=refresh_token", method="POST")
        with urllib.request.urlopen(tok_req, timeout=5) as r:
            tok = json.loads(r.read())["access_token"]
        ev_req = urllib.request.Request(f"{info['http_url']}/calendar/v3/events", headers={"Authorization": f"Bearer {tok}"})
        with urllib.request.urlopen(ev_req, timeout=5) as r:
            assert json.loads(r.read())["items"][0]["summary"] == "Mock OAuth Calendar Event"

        # Dynamic HTTP 500 control
        ctrl_f.write_text(json.dumps({"cmd": "set_mode", "mode": "http500"}), encoding="utf-8")
        time.sleep(0.15)
        try:
            urllib.request.urlopen(f"{info['http_url']}/v1/forecast", timeout=5)
            raise AssertionError("Expected HTTP 500")
        except urllib.error.HTTPError as e:
            assert e.code == 500

        st = json.loads(state_f.read_text())
        assert st["route_counts"]["/v1/forecast"] >= 2
        assert st["route_counts"]["/caldav/"] >= 1
    finally:
        tracker.stop_proc(proc)
        assert proc.returncode == 0


def test_mock_polkit(bus_env: dict[str, str], tmp: Path, tracker: SpawnTracker) -> None:
    state_f = tmp / "polkit_state.json"
    ready_f = tmp / "polkit_ready.json"
    ctrl_f = tmp / "polkit_ctrl.json"
    proc = tracker.spawn(
        [
            sys.executable, str(HARNESS_DIR / "mock_polkit_helper.py"),
            "--state-file", str(state_f),
            "--ready-file", str(ready_f),
            "--control-file", str(ctrl_f),
        ],
        env=bus_env,
    )
    try:
        wait_for_file(ready_f)
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = bus_env["DBUS_SESSION_BUS_ADDRESS"]
        agent = DBusConnection("session")
        seen_begins: list[str] = []
        seen_cancels: list[str] = []
        pending_replies: dict[str, DBusMessage] = {}
        try:
            def on_begin(msg: DBusMessage) -> None:
                cookie = str(msg.args[4])
                seen_begins.append(cookie)
                pending_replies[cookie] = msg
                if cookie == "ck-1":
                    agent.call_method_async(
                        "org.freedesktop.PolicyKit1", "/org/freedesktop/PolicyKit1/Authority",
                        "org.freedesktop.PolicyKit1.Authority", "AuthenticationAgentResponse2",
                        "us(sa{sv})", (os.getuid(), cookie, ("unix-user", {"uid": Variant("u", os.getuid())})),
                    )
                    agent._reply(msg, "", ())

            def on_cancel(msg: DBusMessage) -> None:
                cookie = str(msg.args[0])
                seen_cancels.append(cookie)
                orig = pending_replies.get(cookie)
                if orig:
                    agent._reply_error(orig, "org.freedesktop.PolicyKit1.Error.Cancelled", "Cancelled")

            agent.export_interface(
                "/org/kaze/TestPolkitAgent",
                InterfaceSpec(
                    name="org.freedesktop.PolicyKit1.AuthenticationAgent",
                    methods={
                        "BeginAuthentication": MethodSpec("sssa{ss}sa(sa{sv})", "", on_begin, async_reply=True),
                        "CancelAuthentication": MethodSpec("s", "", on_cancel),
                    },
                ),
            )
            agent.call_method(
                "org.freedesktop.PolicyKit1", "/org/freedesktop/PolicyKit1/Authority",
                "org.freedesktop.PolicyKit1.Authority", "RegisterAuthenticationAgent",
                "(sa{sv})ss", (("unix-session", {"session-id": Variant("s", "1")}), "en_US.UTF-8", "/org/kaze/TestPolkitAgent"),
            )
            ctrl_f.write_text(
                json.dumps({"cmd": "begin", "cookie": "ck-1"}) + "\n"
                + json.dumps({"cmd": "begin", "cookie": "ck-2"}) + "\n",
                encoding="utf-8",
            )
            deadline = time.monotonic() + 4.0
            while len(seen_begins) < 2 and time.monotonic() < deadline:
                agent.pump(0.02)
            assert seen_begins == ["ck-1", "ck-2"]
            with ctrl_f.open("a", encoding="utf-8") as fh:
                fh.write(json.dumps({"cmd": "cancel", "cookie": "ck-2"}) + "\n")
            deadline = time.monotonic() + 4.0
            while not seen_cancels and time.monotonic() < deadline:
                agent.pump(0.02)
            assert seen_cancels == ["ck-2"]
            wait_until(
                lambda: len(json.loads(state_f.read_text())["agent_responses"]) == 1
                and len(json.loads(state_f.read_text())["cancellations"]) == 1,
                desc="polkit state updates",
            )
        finally:
            agent.close()
    finally:
        tracker.stop_proc(proc)
        assert proc.returncode == 0


def test_mock_greetd(tmp: Path, tracker: SpawnTracker) -> None:
    sock = tmp / "greetd.sock"
    state_f = tmp / "greetd_state.json"
    ready_f = tmp / "greetd_ready.json"
    proc = tracker.spawn([
        sys.executable, str(HARNESS_DIR / "mock_greetd.py"),
        "--socket", str(sock),
        "--password", "hunter2",
        "--state-file", str(state_f),
        "--ready-file", str(ready_f),
    ])
    try:
        wait_for_file(ready_f)

        def rpc(conn: socket.socket, obj: dict) -> dict:
            raw = json.dumps(obj).encode("utf-8")
            conn.sendall(struct.pack("=I", len(raw)) + raw)
            hdr = conn.recv(4)
            (ln,) = struct.unpack("=I", hdr)
            return json.loads(conn.recv(ln).decode("utf-8"))

        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
            conn.connect(str(sock))
            r1 = rpc(conn, {"type": "create_session", "username": "bench"})
            assert r1["type"] == "auth_message"
            r2 = rpc(conn, {"type": "post_auth_message_response", "response": "wrong"})
            assert r2["type"] == "error"
            r3 = rpc(conn, {"type": "create_session", "username": "bench"})
            assert r3["type"] == "auth_message"
            r4 = rpc(conn, {"type": "post_auth_message_response", "response": "hunter2"})
            assert r4["type"] == "success"
            r5 = rpc(conn, {"type": "start_session", "cmd": ["Hyprland"], "env": []})
            assert r5["type"] == "success"
        st_txt = state_f.read_text()
        assert "hunter2" not in st_txt
        st = json.loads(st_txt)
        assert [a["matched"] for a in st["auth_attempts"]] == [False, True]
        assert len(st["started_sessions"]) == 1
    finally:
        tracker.stop_proc(proc)
        assert proc.returncode == 0


def test_mock_wm_ipc(tmp: Path, tracker: SpawnTracker) -> None:
    # 1. Niri
    niri_sock = tmp / "niri.sock"
    niri_state = tmp / "niri_state.json"
    niri_ready = tmp / "niri_ready.json"
    niri_ctrl = tmp / "niri_ctrl.json"
    p_niri = tracker.spawn([
        sys.executable, str(HARNESS_DIR / "mock_wm_ipc.py"),
        "--wm", "niri", "--socket", str(niri_sock),
        "--state-file", str(niri_state), "--ready-file", str(niri_ready), "--control-file", str(niri_ctrl),
    ])
    try:
        wait_for_file(niri_ready)
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as c:
            c.settimeout(3)
            c.connect(str(niri_sock))
            f = c.makefile("rwb")
            f.write(b'"Workspaces"\n')
            f.flush()
            resp = json.loads(f.readline())
            assert "Ok" in resp and "Workspaces" in resp["Ok"]
            f.write(b'"EventStream"\n')
            f.flush()
            assert json.loads(f.readline())["Ok"] == "Handled"
            assert "WorkspacesChanged" in json.loads(f.readline())
            assert "WindowsChanged" in json.loads(f.readline())
            niri_ctrl.write_text(json.dumps({"cmd": "overview", "is_open": True}) + "\n", encoding="utf-8")
            ev = json.loads(f.readline())
            assert ev["OverviewOpenedOrClosed"]["is_open"] is True
    finally:
        tracker.stop_proc(p_niri)
        assert p_niri.returncode == 0

    # 2. Sway / Scroll
    for wm in ("sway", "scroll"):
        wsock = tmp / f"{wm}.sock"
        wstate = tmp / f"{wm}_state.json"
        wready = tmp / f"{wm}_ready.json"
        pw = tracker.spawn([
            sys.executable, str(HARNESS_DIR / "mock_wm_ipc.py"),
            "--wm", wm, "--socket", str(wsock), "--state-file", str(wstate), "--ready-file", str(wready),
        ])
        try:
            wait_for_file(wready)
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as c:
                c.settimeout(3)
                c.connect(str(wsock))
                c.sendall(b"i3-ipc" + struct.pack("<II", 0, 7))
                hdr = c.recv(14)
                assert hdr[:6] == b"i3-ipc"
                plen, mtype = struct.unpack("<II", hdr[6:])
                assert mtype == 7
                ver = json.loads(c.recv(plen).decode("utf-8"))
                assert wm in ver["human_readable"]
        finally:
            tracker.stop_proc(pw)
            assert pw.returncode == 0

    # 3. Chaos mode
    csock = tmp / "chaos.sock"
    cstate = tmp / "chaos_state.json"
    cready = tmp / "chaos_ready.json"
    pc = tracker.spawn([
        sys.executable, str(HARNESS_DIR / "mock_wm_ipc.py"),
        "--wm", "chaos", "--down-secs", "0.25", "--socket", str(csock),
        "--state-file", str(cstate), "--ready-file", str(cready),
    ])
    try:
        wait_for_file(cready)
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as c:
            c.settimeout(2)
            c.connect(str(csock))
            junk = bytearray()
            while True:
                part = c.recv(4096)
                if not part:
                    break
                junk.extend(part)
            assert b"corrupt_json" in junk
        wait_until(
            lambda: cstate.is_file() and json.loads(cstate.read_text()).get("chaos_phase") == "ready" and csock.exists(),
            timeout=3.0,
            desc="chaos socket rebind",
        )
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as c:
            c.settimeout(2)
            c.connect(str(csock))
            c.sendall(b"i3-ipc" + struct.pack("<II", 0, 7))
            hdr = c.recv(14)
            plen, _ = struct.unpack("<II", hdr[6:])
            assert "sway" in c.recv(plen).decode("utf-8")
        st = json.loads(cstate.read_text())
        assert st["chaos_drops"] >= 1 and st["reconnects"] >= 1
    finally:
        tracker.stop_proc(pc)
        assert pc.returncode == 0


def test_mock_mpris(bus_env: dict[str, str], tmp: Path, tracker: SpawnTracker) -> None:
    state_f = tmp / "mpris_state.json"
    ready_f = tmp / "mpris_ready.json"
    inj_title = "Track-$(touch /tmp/pwned);echo"
    proc = tracker.spawn(
        [
            sys.executable, str(HARNESS_DIR / "mock_mpris.py"),
            "--title", inj_title,
            "--state-file", str(state_f),
            "--ready-file", str(ready_f),
        ],
        env=bus_env,
    )
    try:
        wait_for_file(ready_f)
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = bus_env["DBUS_SESSION_BUS_ADDRESS"]
        c = DBusConnection("session")
        try:
            meta = unwrap(c.call_method(
                "org.mpris.MediaPlayer2.kaze_blind_mock", "/org/mpris/MediaPlayer2",
                "org.freedesktop.DBus.Properties", "Get", "ss", ("org.mpris.MediaPlayer2.Player", "Metadata"),
            )[0])
            assert meta["xesam:title"] == inj_title
            c.call_method(
                "org.mpris.MediaPlayer2.kaze_blind_mock", "/org/mpris/MediaPlayer2",
                "org.freedesktop.DBus.Properties", "Get", "ss", ("org.mpris.MediaPlayer2.Player", "Position"),
            )
            c.call_method(
                "org.mpris.MediaPlayer2.kaze_blind_mock", "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player", "PlayPause",
            )
            c.call_method(
                "org.mpris.MediaPlayer2.kaze_blind_mock", "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player", "Next",
            )
            st = json.loads(state_f.read_text())
            assert st["counts"]["position_get"] == 1
            assert st["counts"]["PlayPause"] == 1
            assert st["counts"]["Next"] == 1
            assert st["playback_status"] == "Paused"
        finally:
            c.close()
    finally:
        tracker.stop_proc(proc)
        assert proc.returncode == 0


def test_mock_sni(bus_env: dict[str, str], tmp: Path, tracker: SpawnTracker) -> None:
    os.environ["DBUS_SESSION_BUS_ADDRESS"] = bus_env["DBUS_SESSION_BUS_ADDRESS"]
    for profile in ("kde_pixmap", "appindicator_name", "corrupt_pixmap"):
        state_f = tmp / f"sni_{profile}_state.json"
        ready_f = tmp / f"sni_{profile}_ready.json"
        bname = f"org.kde.StatusNotifierItem.test_{profile}"
        proc = tracker.spawn(
            [
                sys.executable, str(HARNESS_DIR / "mock_sni.py"),
                "--profile", profile, "--bus-name", bname,
                "--state-file", str(state_f), "--ready-file", str(ready_f),
            ],
            env=bus_env,
        )
        try:
            wait_for_file(ready_f)
            c = DBusConnection("session")
            try:
                pix = unwrap(c.call_method(
                    bname, "/StatusNotifierItem", "org.freedesktop.DBus.Properties",
                    "Get", "ss", ("org.kde.StatusNotifierItem", "IconPixmap"),
                )[0])
                iname = unwrap(c.call_method(
                    bname, "/StatusNotifierItem", "org.freedesktop.DBus.Properties",
                    "Get", "ss", ("org.kde.StatusNotifierItem", "IconName"),
                )[0])
                if profile == "kde_pixmap":
                    assert pix[0][0] == 16 and pix[0][1] == 16 and pix[0][2][:4] == b"\xff\x19\xe6\x19"
                elif profile == "appindicator_name":
                    assert iname == "audio-volume-high"
                else:
                    assert pix[0][0] == -16
                c.call_method(bname, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "Activate", "ii", (12, 34))
                c.call_method(bname, "/MenuBar", "com.canonical.dbusmenu", "Event", "isvu", (1, "clicked", Variant("s", ""), 1))
                st = json.loads(state_f.read_text())
                assert st["counts"]["Activate"] == 1 and st["counts"]["MenuEvent"] == 1
            finally:
                c.close()
        finally:
            tracker.stop_proc(proc)
            assert proc.returncode == 0


def test_click_probe_and_mock_input(tmp: Path, tracker: SpawnTracker) -> None:
    # 1. Wayland click_probe_win.py test via minimal fake Wayland server socket
    wl_sock = tmp / "wayland-mock"
    log_jsonl = tmp / "click_probe.jsonl"
    ready_f = tmp / "click_ready.json"
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(str(wl_sock))
    srv.listen(1)
    done_ev = threading.Event()

    def pack_wl_str(s: str) -> bytes:
        raw = s.encode("utf-8") + b"\x00"
        return struct.pack("<I", len(raw)) + raw + (b"\x00" * ((-len(raw)) % 4))

    def send_wl(conn: socket.socket, oid: int, op: int, body: bytes = b"") -> None:
        conn.sendall(struct.pack("<II", oid, ((8 + len(body)) << 16) | op) + body)

    def wl_server() -> None:
        conn, _ = srv.accept()
        conn.settimeout(3.0)
        buf = bytearray()
        reg_id = seat_id = ptr_id = xdg_surf_id = top_id = 0
        configured = False
        pointer_sent = False
        try:
            while not done_ev.is_set():
                try:
                    data, ancdata, _, _ = conn.recvmsg(4096, socket.CMSG_SPACE(16))
                except socket.timeout:
                    continue
                for level, ctype, cdata in ancdata:
                    if level == socket.SOL_SOCKET and ctype == socket.SCM_RIGHTS:
                        import array
                        arr = array.array("i")
                        arr.frombytes(cdata[: len(cdata) - (len(cdata) % arr.itemsize)])
                        for rfd in arr:
                            os.close(rfd)
                if not data:
                    break
                buf.extend(data)
                while len(buf) >= 8:
                    oid, sz_op = struct.unpack_from("<II", buf, 0)
                    sz = sz_op >> 16
                    op = sz_op & 0xFFFF
                    if len(buf) < sz:
                        break
                    body = bytes(buf[8:sz])
                    del buf[:sz]
                    if oid == 1 and op == 1:  # get_registry
                        (reg_id,) = struct.unpack("<I", body)
                        for idx, (ifc, ver) in enumerate((("wl_compositor", 4), ("wl_shm", 1), ("xdg_wm_base", 2), ("wl_seat", 5)), 1):
                            send_wl(conn, reg_id, 0, struct.pack("<I", idx) + pack_wl_str(ifc) + struct.pack("<I", ver))
                    elif oid == 1 and op == 0:  # sync
                        (cb_id,) = struct.unpack("<I", body)
                        send_wl(conn, cb_id, 0, struct.pack("<I", 1))
                    elif oid == reg_id and op == 0:  # bind
                        (gname,) = struct.unpack_from("<I", body, 0)
                        if gname == 4:
                            (sln,) = struct.unpack_from("<I", body, 4)
                            off = 8 + sln + ((-sln) % 4)
                            _, seat_id = struct.unpack_from("<II", body, off)
                            send_wl(conn, seat_id, 0, struct.pack("<I", 1))  # pointer cap
                    elif oid == seat_id and op == 0:  # get_pointer
                        (ptr_id,) = struct.unpack("<I", body)
                    elif op == 2 and xdg_surf_id == 0 and len(body) == 8:  # get_xdg_surface
                        xdg_surf_id, _ = struct.unpack("<II", body)
                    elif oid == xdg_surf_id and op == 1:  # get_toplevel
                        (top_id,) = struct.unpack("<I", body)
                    elif op == 6 and len(body) == 0 and xdg_surf_id and top_id and not configured:  # initial commit
                        configured = True
                        send_wl(conn, top_id, 0, struct.pack("<iiI", 320, 240, 0))
                        send_wl(conn, xdg_surf_id, 0, struct.pack("<I", 77))
                if configured and ptr_id and not pointer_sent:
                    pointer_sent = True
                    send_wl(conn, ptr_id, 0, struct.pack("<IIII", 1, 0, int(42.5 * 256), int(17.25 * 256)))
                    send_wl(conn, ptr_id, 3, struct.pack("<IIII", 2, 100, 272, 1))
        finally:
            conn.close()

    wt = threading.Thread(target=wl_server, daemon=True)
    wt.start()
    env_wl = {**os.environ, "XDG_RUNTIME_DIR": str(tmp), "WAYLAND_DISPLAY": "wayland-mock"}
    p_wl = tracker.spawn(
        [
            sys.executable, str(HARNESS_DIR / "click_probe_win.py"),
            "--width", "320", "--height", "240", "--color", "#E61919",
            "--log", str(log_jsonl), "--ready-file", str(ready_f),
        ],
        env=env_wl,
    )
    try:
        rinfo = wait_for_file(ready_f)
        assert rinfo["width"] == 320 and rinfo["height"] == 240
        wait_until(lambda: log_jsonl.is_file() and len(log_jsonl.read_text().splitlines()) >= 1, desc="click probe JSONL")
        ev = json.loads(log_jsonl.read_text().splitlines()[0])
        assert ev["x"] == 42.5 and ev["y"] == 17.25 and ev["button_name"] == "left" and ev["state"] == "pressed"
    finally:
        tracker.stop_proc(p_wl)
        done_ev.set()
        srv.close()
        err_txt = p_wl.stderr.read() if p_wl.stderr else ""
        assert p_wl.returncode == 0, f"click_probe_win rc={p_wl.returncode} stderr={err_txt!r}"

    # 2. MockInput against minimal QMP mock socket
    qmp_sock = tmp / "qmp.sock"
    qmp_events: list[dict] = []
    qsrv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    qsrv.bind(str(qmp_sock))
    qsrv.listen(4)
    qstop = threading.Event()

    def qmp_server() -> None:
        qsrv.settimeout(0.2)
        while not qstop.is_set():
            try:
                c, _ = qsrv.accept()
            except socket.timeout:
                continue
            with c, c.makefile("rwb") as f:
                f.write(b'{"QMP":{"version":{}}}\n')
                f.flush()
                while True:
                    ln = f.readline()
                    if not ln:
                        break
                    cmd = json.loads(ln)
                    if cmd.get("execute") == "input-send-event":
                        qmp_events.extend(cmd["arguments"]["events"])
                    f.write(b'{"return":{}}\n')
                    f.flush()

    qt = threading.Thread(target=qmp_server, daemon=True)
    qt.start()
    try:
        mi = MockInput(qmp_sock)
        mi.key(["ctrl", "shift_l", "a"], hold_s=0.01)
        mi.combo("alt", "xf86audioplay", hold_s=0.01)
        mi.type_text("A!", delay_s=0.005)
        mi.click(100, 200, button="right", hold_s=0.01)
        mi.drag(10, 10, 30, 30, steps=2, duration=0.02, modifiers=["shift_l"])
        mi.scroll(50, 50, steps=2, direction="up", modifiers=["shift_l"])
        qcodes = [e["data"]["key"]["data"] for e in qmp_events if e["type"] == "key"]
        btns = [e["data"]["button"] for e in qmp_events if e["type"] == "btn"]
        assert "shift" in qcodes and "audioplay" in qcodes
        assert "right" in btns and "wheel-up" in btns
    finally:
        qstop.set()
        qt.join(timeout=2.0)
        qsrv.close()


def test_oracles(tmp: Path) -> None:
    # 1. oracle_proc
    m = proc_metrics(os.getpid())
    assert m["pid"] == os.getpid() and m["threads"] >= 1 and m["pss_kib"] > 0
    idle = sample_idle(os.getpid(), 0.15)
    assert idle["dt"] >= 0.1 and "cpu_pct" in idle
    assert check_memfd_stable({"memfd_count": 2}, {"memfd_count": 3})[0] is True
    assert check_memfd_stable({"memfd_count": 2}, {"memfd_count": 5})[0] is False
    audit = binary_audit("/bin/sh")
    assert audit["passed"] is True

    scan_dir = tmp / "scan_root"
    scan_dir.mkdir()
    secret_tok = "sek-boundary-998877"
    # Place needle right across the 256 KiB chunk boundary!
    blob = (b"X" * (256 * 1024 - 5)) + secret_tok.encode("utf-8") + (b"Y" * 100)
    (scan_dir / "leak.bin").write_bytes(blob)
    mk = scan_dir / "master.key"
    mk.write_bytes(b"0" * 32)
    os.chmod(mk, 0o644)
    res_bad = scan_disk_for_secrets([str(scan_dir)], [secret_tok])
    assert res_bad["clean"] is False
    assert len(res_bad["matches"]) == 1 and res_bad["matches"][0]["offset"] == 256 * 1024 - 5
    assert len(res_bad["mode_violations"]) == 1 and res_bad["mode_violations"][0]["mode"] == "0o644"
    assert secret_tok not in json.dumps(res_bad)
    (scan_dir / "leak.bin").unlink()
    os.chmod(mk, 0o600)
    res_ok = scan_disk_for_secrets([str(scan_dir)], [secret_tok])
    assert res_ok["clean"] is True

    # 2. oracle_visual (test pure stdlib PNG decoder + swap checks + tofu + wcag + blur)
    red = tmp / "red.png"
    blue = tmp / "blue.png"
    green = tmp / "green.png"
    blank = tmp / "blank.png"
    tofu = tmp / "tofu.png"
    stripes = tmp / "stripes.png"
    blurred = tmp / "blurred.png"
    pixelated = tmp / "pixelated.png"
    dimmed = tmp / "dimmed.png"

    w, h = 64, 64
    encode_png_rgb(red, w, h, [(0xE6, 0x19, 0x19)] * (w * h))
    encode_png_rgb(blue, w, h, [(0x19, 0x19, 0xE6)] * (w * h))
    encode_png_rgb(green, w, h, [(0x19, 0xE6, 0x19)] * (w * h))
    encode_png_rgb(blank, w, h, [(20, 20, 20)] * (w * h))
    # Distinct rendered vs tofu patterns
    tofu_px = [(240, 240, 240) if ((x // 8 + y // 8) % 2 == 0) else (20, 20, 20) for y in range(h) for x in range(w)]
    encode_png_rgb(tofu, w, h, tofu_px)

    dw, dh, dec_px = decode_png(red, force_stdlib=True)
    assert (dw, dh) == (w, h) and dec_px[0] == (0xE6, 0x19, 0x19)
    assert_red_not_swapped(red)
    assert_blue_not_swapped(blue)
    assert_green_not_swapped(green)
    for bad_fn, bad_img in ((assert_red_not_swapped, blue), (assert_blue_not_swapped, red), (assert_green_not_swapped, red)):
        try:
            bad_fn(bad_img)
            raise AssertionError("Expected channel swap assertion")
        except AssertionError:
            pass

    stripe_px = [(255, 255, 255) if ((x // 2) % 2 == 0) else (0, 0, 0) for _y in range(h) for x in range(w)]
    encode_png_rgb(stripes, w, h, stripe_px)
    # Real box blur (radius 3)
    blur_px = []
    for y in range(h):
        for x in range(w):
            vals = [stripe_px[y * w + min(w - 1, max(0, x + dx))][0] for dx in range(-3, 4)]
            v = round(sum(vals) / len(vals))
            blur_px.append((v, v, v))
    encode_png_rgb(blurred, w, h, blur_px)
    # Real 12x12 pixelation
    pix_px = [stripe_px[(y // 12 * 12) * w + (x // 12 * 12)] for y in range(h) for x in range(w)]
    encode_png_rgb(pixelated, w, h, pix_px)
    # Fake 50% dim overlay (NOT blur!)
    dim_px = [(round(p[0] * 0.5 + 64), round(p[1] * 0.5 + 64), round(p[2] * 0.5 + 64)) for p in stripe_px]
    encode_png_rgb(dimmed, w, h, dim_px)

    assert tofu_check(stripes, blank, tofu)[0] is True
    assert tofu_check(blank, blank, tofu)[0] is False
    assert tofu_check(tofu, blank, tofu)[0] is False
    assert round(wcag_contrast((0, 0, 0), (255, 255, 255)), 1) == 21.0
    assert blur_destroyed_detail(stripes, blurred)[0] is True
    assert blur_destroyed_detail(stripes, pixelated)[0] is True
    assert blur_destroyed_detail(stripes, stripes)[0] is False
    assert blur_destroyed_detail(stripes, dimmed)[0] is False
    assert mean_saturation(blank) == 0.0 and mean_saturation(red) > 0.8


def test_framework_and_report(tmp: Path) -> None:
    assert len(EXPECTED_SUITES) == 26
    assert len(SUITE_MODULES) == 26
    all_cases = [c for _, cs in EXPECTED_SUITES.values() for c in cs]
    assert len(all_cases) == 130 and len(set(all_cases)) == 130

    ctx = SuiteContext(
        vmdir=tmp,
        secrets_file=tmp / "priv_secrets.json",
        artifacts_dir=tmp / "art",
    )
    assert not ctx.tmp_captures_dir.is_relative_to(ctx.artifacts_dir)
    assert not ctx.results_jsonl.is_relative_to(ctx.artifacts_dir)
    assert not (ctx.artifacts_dir / "_tmp_captures").exists()
    assert not (ctx.artifacts_dir / "results.jsonl").exists()
    ctx.close()
    ctx = SuiteContext(
        vmdir=tmp,
        results_jsonl=tmp / "res.jsonl",
        secrets_file=tmp / "priv_secrets.json",
        artifacts_dir=tmp / "art",
    )
    tag = ctx.tag("notify")
    assert ctx.session_nonce in tag
    ctx.current_suite_id = "A"

    def bad_case() -> None:
        raise RuntimeError(
            f"Leak test secret={tag} nonce={ctx.session_nonce} path=tests/blind_all/suites/m1/suite_a.py\n"
            "Traceback (most recent call last):\n"
            '  File "/home/user/tests/blind_all/harness/framework.py", line 10, in run\n'
            "    assert False"
        )

    res = ctx.run_case("A01", bad_case)
    assert res.passed is False
    assert tag not in res.oracle_symptom and ctx.session_nonce not in res.oracle_symptom
    assert "tests/blind_all" not in res.oracle_symptom
    assert "Traceback" not in res.oracle_symptom

    rep_path = tmp / "blind-report.md"
    summary = generate_report(
        [{"case_id": "A01", "suite_id": "A", "passed": False, "oracle_symptom": res.oracle_symptom},
         {"case_id": "A02", "suite_id": "A", "passed": True, "oracle_symptom": ""}],
        out_path=rep_path,
        secrets=ctx.secrets,
        screenshots_dir=tmp / "art" / "screenshots",
        required_screenshots=["preset_omarchy.png"],
    )
    ctx.close()
    txt = rep_path.read_text(encoding="utf-8")
    assert summary["failed"] == 1 and summary["passed"] == 1
    assert "SKIP" not in txt.upper()
    assert tag not in txt and ctx.session_nonce not in txt and "tests/blind_all" not in txt
    assert "Observed Oracle Symptom" in txt
    assert redact_text("secret " + tag, ctx.secrets) == "secret [REDACTED]"

    # Multi-VM queue pop, comma --suite selection, QEMU argv rewrite, and multi-shard canonical merge
    from harness.framework import _pop_queue_suite, select_suite_ids
    from harness.vm_pool import rewrite_qemu_argv
    from report import load_jsonl_results

    assert select_suite_ids(suite="Z1,A,B,A") == ["Z1", "A", "B"]
    qf = tmp / "queue.txt"
    qf.write_text("B\nA\n", encoding="utf-8")
    assert _pop_queue_suite(qf) == "B"
    assert _pop_queue_suite(qf) == "A"
    assert _pop_queue_suite(qf) is None

    tpl = {
        "staged_dir": str(tmp / "staged"),
        "staged_dir_raw": str(tmp / "staged"),
        "argv": [
            "qemu-system-x86_64", "-name", "shell-bench-vm", "-daemonize",
            "-pidfile", str(tmp / "staged/vm.pid"),
            "-smp", "4", "-m", "6G",
            "-drive", f"file={tmp}/staged/arch-bench.qcow2",
            "-qmp", f"unix:{tmp}/staged/qmp.sock,server,nowait",
            "-netdev", "user,id=n0,hostfwd=tcp:127.0.0.1:22222-:22",
        ],
    }
    rw = rewrite_qemu_argv(
        tpl,
        worker_dir=str(tmp / "w3"),
        worker_name="kaze-blind-w3",
        ssh_port=22225,
        vcpus=2,
        mem_mib=2304,
    )
    assert "-daemonize" not in rw and "-pidfile" not in rw
    assert rw[rw.index("-name") + 1] == "kaze-blind-w3"
    assert rw[rw.index("-smp") + 1] == "2"
    assert rw[rw.index("-m") + 1] == "2304M"
    assert any("127.0.0.1:22225-:22" in a for a in rw)
    assert all(str(tmp / "staged") not in a for a in rw)

    s1, s2 = tmp / "w1.jsonl", tmp / "w2.jsonl"
    s1.write_text(json.dumps({"case_id": "Z201", "suite_id": "Z2", "passed": True, "oracle_symptom": ""}) + "\n")
    s2.write_text(json.dumps({"case_id": "A01", "suite_id": "A", "passed": True, "oracle_symptom": ""}) + "\n")
    merged_rows = load_jsonl_results([s1, s2])
    m_rep = tmp / "merged.md"
    m_sum = generate_report(merged_rows, out_path=m_rep, screenshots_dir=tmp / "art" / "screenshots", required_screenshots=[])
    m_txt = m_rep.read_text(encoding="utf-8")
    assert m_sum["total"] == 2 and m_txt.index("| A |") < m_txt.index("| Z2 |")


def test_plugins_and_fixtures(tmp: Path) -> None:
    expected_plugins = (
        "infinite_loop",
        "oom_bomb",
        "illegal_exec",
        "offline_http",
        "crash_3x",
        "clean_6pt_plugin",
    )
    for name in expected_plugins:
        pdir = PLUGINS_DIR / name
        manifest = tomllib.loads((pdir / "plugin.toml").read_text(encoding="utf-8"))
        assert manifest["api_version"] == 1
        assert (pdir / manifest["entry"]).is_file()
        assert manifest["entry"].endswith(".luau")
        if name == "clean_6pt_plugin":
            assert len(manifest["extension_points"]) == 6

    # Probe public `kaze-shell plugin install` CLI if release binary exists
    repo_bin = BLIND_ROOT.parent.parent / "kaze-shell" / "target" / "release" / "kaze-shell"
    if repo_bin.is_file() and os.access(repo_bin, os.X_OK):
        fake_home = tmp / "fake_home"
        fake_home.mkdir()
        env = {
            **os.environ,
            "HOME": str(fake_home),
            "XDG_DATA_HOME": str(fake_home / "data"),
            "XDG_CONFIG_HOME": str(fake_home / "cfg"),
            "XDG_STATE_HOME": str(fake_home / "state"),
        }
        for name in expected_plugins:
            r = subprocess.run([str(repo_bin), "plugin", "install", str(PLUGINS_DIR / name)], env=env, capture_output=True, text=True, timeout=10)
            assert r.returncode == 0, f"kaze-shell plugin install failed for {name}: {r.stderr}"

    # Verify all fixtures exist & match format constraints
    img_dir = FIXTURES_DIR / "images"
    for base in ("red_e61919", "blue_1919e6", "green_19e619", "stripes"):
        for ext in ("png", "jpg", "webp", "avif", "heif"):
            fp = img_dir / f"{base}.{ext}"
            assert fp.is_file() and fp.stat().st_size > 0, f"Missing fixture {fp}"
    assert (img_dir / "truncated_100b.png").stat().st_size == 100
    if not (img_dir / "oversized_15mib.png").is_file():
        subprocess.run([sys.executable, str(FIXTURES_DIR / "build_fixtures.py")], check=True, timeout=30)
    assert (img_dir / "oversized_15mib.png").stat().st_size > 15 * 1024 * 1024
    image_dimensions(img_dir / "oversized_15mib.png")

    assert_red_not_swapped(img_dir / "red_e61919.png")
    assert_blue_not_swapped(img_dir / "blue_1919e6.png")
    assert_green_not_swapped(img_dir / "green_19e619.png")

    assert "Việt" in (FIXTURES_DIR / "unicode_bidi.txt").read_text(encoding="utf-8")
    assert (FIXTURES_DIR / "tofu_ref.txt").read_text(encoding="utf-8").strip() == "\uFFFD" * 18
    ics = (FIXTURES_DIR / "sample_rrule_valarm.ics").read_text(encoding="utf-8")
    assert "RRULE:" in ics and "VALARM" in ics
    for df in ("valid.desktop", "nodisplay.desktop", "hidden.desktop", "terminal.desktop", "missing_tryexec.desktop", "malformed.desktop"):
        assert (FIXTURES_DIR / "desktop" / df).is_file(), f"Missing desktop fixture {df}"


def main() -> int:
    tracker = SpawnTracker()
    with tempfile.TemporaryDirectory(prefix="kaze-blind-selftest-") as td:
        tmp = Path(td)
        bus_addr, bus_proc = start_private_dbus(tmp, tracker)
        bus_env = {**os.environ, "DBUS_SESSION_BUS_ADDRESS": bus_addr}
        try:
            steps = [
                ("mock_secrets", lambda: test_mock_secrets(bus_env, tmp, tracker)),
                ("mock_power_bt", lambda: test_mock_power_bt(bus_env, tmp, tracker)),
                ("mock_http_caldav", lambda: test_mock_http_caldav(tmp, tracker)),
                ("mock_polkit_helper", lambda: test_mock_polkit(bus_env, tmp, tracker)),
                ("mock_greetd", lambda: test_mock_greetd(tmp, tracker)),
                ("mock_wm_ipc", lambda: test_mock_wm_ipc(tmp, tracker)),
                ("mock_mpris", lambda: test_mock_mpris(bus_env, tmp, tracker)),
                ("mock_sni", lambda: test_mock_sni(bus_env, tmp, tracker)),
                ("click_probe_win + mock_input", lambda: test_click_probe_and_mock_input(tmp, tracker)),
                ("oracle_proc + oracle_visual", lambda: test_oracles(tmp)),
                ("framework + report", lambda: test_framework_and_report(tmp)),
                ("plugins + fixtures", lambda: test_plugins_and_fixtures(tmp)),
            ]
            for label, fn in steps:
                t0 = time.monotonic()
                fn()
                print(f"[PASS] {label} ({time.monotonic() - t0:.2f}s)")
        finally:
            tracker.stop_proc(bus_proc)
        tracker.assert_zero_leftovers()
    print("SELF_TEST PASS: 100% (0 leftover processes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
