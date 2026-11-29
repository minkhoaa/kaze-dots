#!/usr/bin/env python3
"""Mock D-Bus StatusNotifierItem + com.canonical.dbusmenu with 3 test profiles."""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import sys
import time
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from harness import install_stop_flag, write_json_atomic  # noqa: E402
from harness.dbus_wire import (  # noqa: E402
    DBusConnection,
    DBusMessage,
    InterfaceSpec,
    MethodSpec,
    ObjPath,
    PropSpec,
    SignalSpec,
    Variant,
)

SNI_PATH = "/StatusNotifierItem"
MENU_PATH = "/MenuBar"
SNI_IFACE = "org.kde.StatusNotifierItem"
MENU_IFACE = "com.canonical.dbusmenu"


def _green_argb32_pixmap(size: int = 16) -> list[tuple[int, int, int, bytes]]:
    # Network byte order ARGB32 for #19E619: A=0xFF, R=0x19, G=0xE6, B=0x19
    pixel = b"\xff\x19\xe6\x19"
    return [(size, size, pixel * (size * size))]


class MockSniClient:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.bus_name = args.bus_name or f"org.kde.StatusNotifierItem-{os.getpid()}-1"
        self.conn = DBusConnection(bus=args.bus)
        self.conn.request_name(self.bus_name)
        self.profile = args.profile
        self.state: dict[str, Any] = {
            "pid": os.getpid(),
            "bus_name": self.bus_name,
            "profile": self.profile,
            "counts": {
                "Activate": 0,
                "SecondaryActivate": 0,
                "ContextMenu": 0,
                "Scroll": 0,
                "MenuEvent": 0,
            },
            "events": [],
        }
        self._export()
        if args.register and self.conn.name_has_owner("org.kde.StatusNotifierWatcher"):
            try:
                self.conn.call_method(
                    "org.kde.StatusNotifierWatcher",
                    "/StatusNotifierWatcher",
                    "org.kde.StatusNotifierWatcher",
                    "RegisterStatusNotifierItem",
                    "s",
                    (self.bus_name,),
                )
            except Exception as exc:
                self.state["register_error"] = str(exc)
        self._flush_state()

    def _flush_state(self) -> None:
        write_json_atomic(self.args.state_file, self.state)

    def _log(self, op: str, count_key: str | None = None, **details: Any) -> None:
        if count_key:
            self.state["counts"][count_key] += 1
        self.state["events"].append({"op": op, "ts": time.time(), **details})
        self._flush_state()

    def _export(self) -> None:
        icon_name = ""
        icon_pixmap: list[tuple[int, int, bytes]] = []
        if self.profile == "kde_pixmap":
            icon_pixmap = _green_argb32_pixmap(16)
        elif self.profile == "appindicator_name":
            icon_name = self.args.icon_name
        elif self.profile == "corrupt_pixmap":
            icon_pixmap = [(-16, -16, b"\x00\x01\x02"), (32, 32, b"\xff\x00")]

        self.conn.export_interface(
            SNI_PATH,
            InterfaceSpec(
                name=SNI_IFACE,
                methods={
                    "Activate": MethodSpec("ii", "", lambda m: self._log("Activate", "Activate", x=m.args[0], y=m.args[1])),
                    "SecondaryActivate": MethodSpec("ii", "", lambda m: self._log("SecondaryActivate", "SecondaryActivate", x=m.args[0], y=m.args[1])),
                    "ContextMenu": MethodSpec("ii", "", lambda m: self._log("ContextMenu", "ContextMenu", x=m.args[0], y=m.args[1])),
                    "Scroll": MethodSpec("is", "", lambda m: self._log("Scroll", "Scroll", delta=m.args[0], orientation=m.args[1])),
                },
                properties={
                    "Category": PropSpec("s", "ApplicationStatus"),
                    "Id": PropSpec("s", f"kaze-mock-sni-{self.profile}"),
                    "Title": PropSpec("s", f"Mock SNI ({self.profile})"),
                    "Status": PropSpec("s", "Active"),
                    "WindowId": PropSpec("u", 0),
                    "IconName": PropSpec("s", icon_name),
                    "IconPixmap": PropSpec("a(iiay)", icon_pixmap),
                    "OverlayIconName": PropSpec("s", ""),
                    "OverlayIconPixmap": PropSpec("a(iiay)", []),
                    "AttentionIconName": PropSpec("s", ""),
                    "AttentionIconPixmap": PropSpec("a(iiay)", []),
                    "ToolTip": PropSpec("(sa(iiay)ss)", ("", [], f"Mock SNI ({self.profile})", "")),
                    "ItemIsMenu": PropSpec("b", False),
                    "Menu": PropSpec("o", ObjPath(MENU_PATH)),
                },
                signals={
                    "NewTitle": SignalSpec(""),
                    "NewIcon": SignalSpec(""),
                    "NewStatus": SignalSpec("s"),
                },
            ),
        )

        self.conn.export_interface(
            MENU_PATH,
            InterfaceSpec(
                name=MENU_IFACE,
                methods={
                    "GetLayout": MethodSpec("iias", "u(ia{sv}av)", self._get_layout),
                    "GetGroupProperties": MethodSpec("aias", "a(ia{sv})", self._get_group_props),
                    "GetProperty": MethodSpec("is", "v", self._get_prop),
                    "Event": MethodSpec("isvu", "", self._menu_event),
                    "EventGroup": MethodSpec("a(isvu)", "ai", self._menu_event_group),
                    "AboutToShow": MethodSpec("i", "b", lambda _m: False),
                },
                properties={
                    "Version": PropSpec("u", 3),
                    "TextDirection": PropSpec("s", "ltr"),
                    "Status": PropSpec("s", "normal"),
                    "IconThemePath": PropSpec("as", []),
                },
                signals={"LayoutUpdated": SignalSpec("ui")},
            ),
        )

    def _menu_items(self) -> dict[int, dict[str, Variant]]:
        return {
            0: {"children-display": Variant("s", "submenu")},
            1: {"label": Variant("s", "Mock Action 1"), "enabled": Variant("b", True), "visible": Variant("b", True)},
            2: {"label": Variant("s", "Mock Action 2"), "enabled": Variant("b", True), "visible": Variant("b", True)},
        }

    def _get_layout(self, _msg: DBusMessage) -> tuple[int, tuple[int, dict[str, Variant], list[Variant]]]:
        items = self._menu_items()
        children = [
            Variant("(ia{sv}av)", (1, items[1], [])),
            Variant("(ia{sv}av)", (2, items[2], [])),
        ]
        return (1, (0, items[0], children))

    def _get_group_props(self, msg: DBusMessage) -> list[tuple[int, dict[str, Variant]]]:
        items = self._menu_items()
        req_ids = [int(i) for i in msg.args[0]] or list(items)
        return [(i, items[i]) for i in req_ids if i in items]

    def _get_prop(self, msg: DBusMessage) -> Variant:
        item_id, name = int(msg.args[0]), str(msg.args[1])
        return self._menu_items().get(item_id, {}).get(name, Variant("s", ""))

    def _menu_event(self, msg: DBusMessage) -> None:
        item_id, event_id, _, ts = int(msg.args[0]), str(msg.args[1]), msg.args[2], int(msg.args[3])
        self._log("MenuEvent", "MenuEvent", id=item_id, event_id=event_id, client_ts=ts)

    def _menu_event_group(self, msg: DBusMessage) -> list[int]:
        for item_id, event_id, _, ts in msg.args[0]:
            self._log("MenuEvent", "MenuEvent", id=int(item_id), event_id=str(event_id), client_ts=int(ts))
        return []

    def serve(self) -> int:
        stop = install_stop_flag()
        write_json_atomic(
            self.args.ready_file,
            {"pid": os.getpid(), "bus_name": self.bus_name, "profile": self.profile},
        )
        try:
            while not stop.is_set():
                self.conn.pump(0.03)
        finally:
            self.conn.close()
        return 0


def main() -> int:
    p = argparse.ArgumentParser(description="Mock SNI + com.canonical.dbusmenu D-Bus service")
    p.add_argument("--bus", default="session")
    p.add_argument("--bus-name", default="")
    p.add_argument("--profile", choices=("kde_pixmap", "appindicator_name", "corrupt_pixmap"), default="kde_pixmap")
    p.add_argument("--icon-name", default="audio-volume-high")
    p.add_argument("--register", action="store_true")
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    return MockSniClient(p.parse_args()).serve()


if __name__ == "__main__":
    raise SystemExit(main())
