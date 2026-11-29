#!/usr/bin/env python3
"""Mock MPRIS D-Bus player tracking PlayPause/Next/Previous and every `Position` read."""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import sys
import time
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from harness import ControlWatcher, install_stop_flag, write_json_atomic  # noqa: E402
from harness.dbus_wire import (  # noqa: E402
    DBusConnection,
    DBusError,
    DBusMessage,
    InterfaceSpec,
    MethodSpec,
    ObjPath,
    PropSpec,
    Variant,
    unwrap,
)

MPRIS_PATH = "/org/mpris/MediaPlayer2"
IFACE_ROOT = "org.mpris.MediaPlayer2"
IFACE_PLAYER = "org.mpris.MediaPlayer2.Player"


class MockMprisPlayer:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.bus_name = args.bus_name
        self.conn = DBusConnection(bus=args.bus)
        self.conn.request_name(self.bus_name)
        self.control = ControlWatcher(args.control_file)
        self.status = args.status
        self.title = args.title
        self.artist = args.artist
        self.album = args.album
        self.position_us = 12_000_000
        self.last_pos_tick = time.monotonic()
        self.state: dict[str, Any] = {
            "pid": os.getpid(),
            "bus_name": self.bus_name,
            "playback_status": self.status,
            "title": self.title,
            "counts": {
                "PlayPause": 0,
                "Play": 0,
                "Pause": 0,
                "Stop": 0,
                "Next": 0,
                "Previous": 0,
                "position_get": 0,
                "get_all": 0,
            },
            "position_read_timestamps": [],
            "events": [],
        }
        self._export()
        self._flush_state()

    def _current_position(self) -> int:
        now = time.monotonic()
        if self.status == "Playing":
            self.position_us += int((now - self.last_pos_tick) * 1_000_000)
        self.last_pos_tick = now
        return self.position_us

    def _metadata_dict(self) -> dict[str, Variant]:
        return {
            "mpris:trackid": Variant("o", ObjPath("/org/mpris/MediaPlayer2/track/1")),
            "mpris:length": Variant("x", 180_000_000),
            "xesam:title": Variant("s", self.title),
            "xesam:artist": Variant("as", [self.artist]),
            "xesam:album": Variant("s", self.album),
        }

    def _flush_state(self) -> None:
        self.state["playback_status"] = self.status
        self.state["title"] = self.title
        write_json_atomic(self.args.state_file, self.state)

    def _export(self) -> None:
        self.conn.export_interface(
            MPRIS_PATH,
            InterfaceSpec(
                name=IFACE_ROOT,
                methods={"Raise": MethodSpec("", "", lambda _m: None), "Quit": MethodSpec("", "", lambda _m: None)},
                properties={
                    "CanQuit": PropSpec("b", False),
                    "CanRaise": PropSpec("b", False),
                    "HasTrackList": PropSpec("b", False),
                    "Identity": PropSpec("s", "Kaze Blind Mock Player"),
                    "DesktopEntry": PropSpec("s", "kaze-mock-player"),
                    "SupportedUriSchemes": PropSpec("as", ["file", "https"]),
                    "SupportedMimeTypes": PropSpec("as", ["audio/mpeg"]),
                },
            ),
        )
        self.conn.export_interface(
            MPRIS_PATH,
            InterfaceSpec(
                name=IFACE_PLAYER,
                methods={
                    "Next": MethodSpec("", "", lambda _m: self._action("Next")),
                    "Previous": MethodSpec("", "", lambda _m: self._action("Previous")),
                    "Pause": MethodSpec("", "", lambda _m: self._set_status("Paused", "Pause")),
                    "PlayPause": MethodSpec("", "", lambda _m: self._play_pause()),
                    "Stop": MethodSpec("", "", lambda _m: self._set_status("Stopped", "Stop")),
                    "Play": MethodSpec("", "", lambda _m: self._set_status("Playing", "Play")),
                    "Seek": MethodSpec("x", "", self._seek),
                    "SetPosition": MethodSpec("ox", "", self._set_position),
                },
                properties={
                    "PlaybackStatus": PropSpec("s", self.status),
                    "LoopStatus": PropSpec("s", "None", writable=True),
                    "Rate": PropSpec("d", 1.0, writable=True),
                    "Shuffle": PropSpec("b", False, writable=True),
                    "Metadata": PropSpec("a{sv}", self._metadata_dict()),
                    "Volume": PropSpec("d", 1.0, writable=True),
                    "Position": PropSpec("x", self.position_us),
                    "MinimumRate": PropSpec("d", 1.0),
                    "MaximumRate": PropSpec("d", 1.0),
                    "CanGoNext": PropSpec("b", True),
                    "CanGoPrevious": PropSpec("b", True),
                    "CanPlay": PropSpec("b", True),
                    "CanPause": PropSpec("b", True),
                    "CanSeek": PropSpec("b", True),
                    "CanControl": PropSpec("b", True),
                },
            ),
        )
        # Override Properties on MPRIS_PATH to accurately count every Position read!
        self.conn.export_interface(
            MPRIS_PATH,
            InterfaceSpec(
                name="org.freedesktop.DBus.Properties",
                methods={
                    "Get": MethodSpec("ss", "v", self._prop_get),
                    "GetAll": MethodSpec("s", "a{sv}", self._prop_get_all),
                    "Set": MethodSpec("ssv", "", self._prop_set),
                },
            ),
        )

    def _prop_get(self, msg: DBusMessage) -> Variant:
        iface, prop = str(msg.args[0]), str(msg.args[1])
        spec = self.conn.objects[MPRIS_PATH].get(iface)
        if not spec or prop not in spec.properties:
            raise DBusError("org.freedesktop.DBus.Error.UnknownProperty", f"{iface}.{prop}")
        if iface == IFACE_PLAYER and prop == "Position":
            val = self._current_position()
            spec.properties["Position"].value = val
            self.state["counts"]["position_get"] += 1
            self.state["position_read_timestamps"].append(time.time())
            if len(self.state["position_read_timestamps"]) > 200:
                self.state["position_read_timestamps"] = self.state["position_read_timestamps"][-200:]
            self._flush_state()
            return Variant("x", val)
        p = spec.properties[prop]
        return Variant(p.sig, p.value)

    def _prop_get_all(self, msg: DBusMessage) -> dict[str, Variant]:
        iface = str(msg.args[0])
        spec = self.conn.objects[MPRIS_PATH].get(iface)
        if not spec:
            raise DBusError("org.freedesktop.DBus.Error.UnknownInterface", iface)
        if iface == IFACE_PLAYER:
            spec.properties["Position"].value = self._current_position()
            self.state["counts"]["get_all"] += 1
            self._flush_state()
        return {k: Variant(p.sig, p.value) for k, p in spec.properties.items()}

    def _prop_set(self, msg: DBusMessage) -> None:
        iface, prop, val = str(msg.args[0]), str(msg.args[1]), msg.args[2]
        spec = self.conn.objects[MPRIS_PATH].get(iface)
        if not spec or prop not in spec.properties:
            raise DBusError("org.freedesktop.DBus.Error.UnknownProperty", f"{iface}.{prop}")
        p = spec.properties[prop]
        if not p.writable:
            raise DBusError("org.freedesktop.DBus.Error.PropertyReadOnly", prop)
        p.value = unwrap(val)

    def _sync_player_props(self, keys: list[str]) -> None:
        spec = self.conn.objects[MPRIS_PATH][IFACE_PLAYER]
        spec.properties["PlaybackStatus"].value = self.status
        spec.properties["Metadata"].value = self._metadata_dict()
        spec.properties["Position"].value = self._current_position()
        changed = {k: Variant(spec.properties[k].sig, spec.properties[k].value) for k in keys}
        self.conn.emit_properties_changed(MPRIS_PATH, IFACE_PLAYER, changed)
        self._flush_state()

    def _set_status(self, new_status: str, op: str) -> None:
        self._current_position()
        self.status = new_status
        self.state["counts"][op] += 1
        self.state["events"].append({"op": op, "status": new_status, "ts": time.time()})
        self._sync_player_props(["PlaybackStatus"])

    def _play_pause(self) -> None:
        nxt = "Paused" if self.status == "Playing" else "Playing"
        self._set_status(nxt, "PlayPause")

    def _action(self, op: str) -> None:
        self.state["counts"][op] += 1
        self.position_us = 0
        self.last_pos_tick = time.monotonic()
        self.state["events"].append({"op": op, "ts": time.time()})
        self._sync_player_props(["Metadata"])

    def _seek(self, msg: DBusMessage) -> None:
        self.position_us = max(0, self._current_position() + int(msg.args[0]))

    def _set_position(self, msg: DBusMessage) -> None:
        self.position_us = max(0, int(msg.args[1]))
        self.last_pos_tick = time.monotonic()

    def _apply_controls(self) -> None:
        for cmd in self.control.poll():
            op = cmd.get("cmd")
            if op == "set_metadata":
                if "title" in cmd:
                    self.title = str(cmd["title"])
                if "artist" in cmd:
                    self.artist = str(cmd["artist"])
                if "album" in cmd:
                    self.album = str(cmd["album"])
                self._sync_player_props(["Metadata"])
            elif op == "set_status":
                self._set_status(str(cmd.get("status", "Paused")), "Play" if cmd.get("status") == "Playing" else "Pause")

    def serve(self) -> int:
        stop = install_stop_flag()
        write_json_atomic(self.args.ready_file, {"pid": os.getpid(), "bus_name": self.bus_name})
        try:
            while not stop.is_set():
                self.conn.pump(0.02)
                self._apply_controls()
        finally:
            self.conn.close()
        return 0


def main() -> int:
    p = argparse.ArgumentParser(description="Mock MPRIS D-Bus player")
    p.add_argument("--bus", default="session")
    p.add_argument("--bus-name", default="org.mpris.MediaPlayer2.kaze_blind_mock")
    p.add_argument("--title", default="Mock Track")
    p.add_argument("--artist", default="Mock Artist")
    p.add_argument("--album", default="Mock Album")
    p.add_argument("--status", choices=("Playing", "Paused", "Stopped"), default="Playing")
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    p.add_argument("--control-file", default="")
    return MockMprisPlayer(p.parse_args()).serve()


if __name__ == "__main__":
    raise SystemExit(main())
