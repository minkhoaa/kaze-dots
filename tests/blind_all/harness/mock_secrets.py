#!/usr/bin/env python3
"""Mock D-Bus Secret Service (`org.freedesktop.secrets`) supporting unlocked/locked modes."""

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
    SignalSpec,
    Variant,
    unwrap,
)

SERVICE_NAME = "org.freedesktop.secrets"
ROOT_PATH = "/org/freedesktop/secrets"
COL_DEFAULT = "/org/freedesktop/secrets/aliases/default"
COL_REAL = "/org/freedesktop/secrets/collection/default"
SESSION_PATH = "/org/freedesktop/secrets/session/s1"
PROMPT_PATH = "/org/freedesktop/secrets/prompt/p1"


class MockSecretsServer:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.mode = args.mode
        self.conn = DBusConnection(bus=args.bus)
        self.conn.request_name(SERVICE_NAME)
        self.control = ControlWatcher(args.control_file)
        self.items: dict[str, dict[str, Any]] = {}
        self.next_item_id = 1
        self.state: dict[str, Any] = {
            "pid": os.getpid(),
            "bus_name": SERVICE_NAME,
            "mode": self.mode,
            "counts": {
                "OpenSession": 0,
                "CreateItem": 0,
                "GetSecrets": 0,
                "GetSecret": 0,
                "Unlock": 0,
                "Lock": 0,
                "SearchItems": 0,
            },
            "events": [],
            "items": [],
        }
        self._export_objects()
        self._flush_state()

    def _is_locked(self) -> bool:
        return self.mode != "unlocked"

    def _flush_state(self) -> None:
        self.state["mode"] = self.mode
        self.state["locked"] = self._is_locked()
        self.state["items"] = [
            {"path": path, "label": info["label"], "attributes": info["attributes"]}
            for path, info in self.items.items()
        ]
        write_json_atomic(self.args.state_file, self.state)

    def _record(self, op: str, **details: Any) -> None:
        if op in self.state["counts"]:
            self.state["counts"][op] += 1
        self.state["events"].append({"op": op, "ts": time.time(), **details})
        if len(self.state["events"]) > 200:
            self.state["events"] = self.state["events"][-200:]
        self._flush_state()

    def _export_objects(self) -> None:
        svc_iface = InterfaceSpec(
            name="org.freedesktop.Secret.Service",
            methods={
                "OpenSession": MethodSpec("sv", "vo", self._open_session),
                "CreateCollection": MethodSpec("a{sv}s", "oo", self._create_collection),
                "SearchItems": MethodSpec("a{ss}", "aoao", self._search_items_svc),
                "Unlock": MethodSpec("ao", "aoo", self._unlock),
                "Lock": MethodSpec("ao", "aoo", self._lock),
                "GetSecrets": MethodSpec("aoo", "a{o(oayays)}", self._get_secrets),
                "ReadAlias": MethodSpec("s", "o", self._read_alias),
                "SetAlias": MethodSpec("so", "", self._set_alias),
            },
            properties={
                "Collections": PropSpec("ao", [ObjPath(COL_DEFAULT)]),
            },
        )
        self.conn.export_interface(ROOT_PATH, svc_iface)

        for col_path in (COL_DEFAULT, COL_REAL):
            col_iface = InterfaceSpec(
                name="org.freedesktop.Secret.Collection",
                methods={
                    "Delete": MethodSpec("", "o", lambda _m: ObjPath("/")),
                    "SearchItems": MethodSpec("a{ss}", "ao", self._search_items_col),
                    "CreateItem": MethodSpec("a{sv}(oayays)b", "oo", self._create_item),
                },
                properties={
                    "Items": PropSpec("ao", []),
                    "Label": PropSpec("s", "Login", writable=True),
                    "Locked": PropSpec("b", self._is_locked()),
                    "Created": PropSpec("t", 1),
                    "Modified": PropSpec("t", 1),
                },
            )
            self.conn.export_interface(col_path, col_iface)

        self.conn.export_interface(
            SESSION_PATH,
            InterfaceSpec(
                name="org.freedesktop.Secret.Session",
                methods={"Close": MethodSpec("", "", lambda _m: None)},
            ),
        )
        self.conn.export_interface(
            PROMPT_PATH,
            InterfaceSpec(
                name="org.freedesktop.Secret.Prompt",
                methods={
                    "Prompt": MethodSpec("s", "", self._prompt_exec),
                    "Dismiss": MethodSpec("", "", self._prompt_dismiss),
                },
                signals={"Completed": SignalSpec("bv")},
            ),
        )

    def _sync_collection_props(self) -> None:
        item_paths = [ObjPath(p) for p in self.items]
        locked = self._is_locked()
        for col_path in (COL_DEFAULT, COL_REAL):
            spec = self.conn.objects[col_path]["org.freedesktop.Secret.Collection"]
            spec.properties["Items"].value = item_paths
            spec.properties["Locked"].value = locked
            self.conn.emit_properties_changed(
                col_path,
                "org.freedesktop.Secret.Collection",
                {"Items": Variant("ao", item_paths), "Locked": Variant("b", locked)},
            )
        for item_path in self.items:
            spec = self.conn.objects[item_path]["org.freedesktop.Secret.Item"]
            spec.properties["Locked"].value = locked

    def _open_session(self, msg: DBusMessage) -> tuple[Variant, ObjPath]:
        algo = str(msg.args[0])
        if algo != "plain":
            raise DBusError("org.freedesktop.DBus.Error.NotSupported", f"Unsupported algorithm {algo}")
        self._record("OpenSession", algorithm=algo)
        return (Variant("s", ""), ObjPath(SESSION_PATH))

    def _create_collection(self, _msg: DBusMessage) -> tuple[ObjPath, ObjPath]:
        return (ObjPath(COL_DEFAULT), ObjPath("/"))

    def _matching_items(self, attrs: dict[str, str]) -> list[str]:
        out: list[str] = []
        for path, info in self.items.items():
            if all(info["attributes"].get(k) == v for k, v in attrs.items()):
                out.append(path)
        return out

    def _search_items_svc(self, msg: DBusMessage) -> tuple[list[ObjPath], list[ObjPath]]:
        attrs = {str(k): str(v) for k, v in msg.args[0].items()}
        matched = [ObjPath(p) for p in self._matching_items(attrs)]
        self._record("SearchItems", attributes=attrs, count=len(matched))
        if self._is_locked():
            return ([], matched)
        return (matched, [])

    def _search_items_col(self, msg: DBusMessage) -> list[ObjPath]:
        attrs = {str(k): str(v) for k, v in msg.args[0].items()}
        matched = [ObjPath(p) for p in self._matching_items(attrs)]
        self._record("SearchItems", attributes=attrs, count=len(matched))
        return matched

    def _create_item(self, msg: DBusMessage) -> tuple[ObjPath, ObjPath]:
        if self._is_locked():
            raise DBusError("org.freedesktop.Secret.Error.IsLocked", "Collection is locked")
        props = unwrap(msg.args[0])
        secret_tuple = msg.args[1]
        replace = bool(msg.args[2])
        label = str(props.get("org.freedesktop.Secret.Item.Label", "Item"))
        attrs = {str(k): str(v) for k, v in (props.get("org.freedesktop.Secret.Item.Attributes") or {}).items()}
        _, params, value, ctype = secret_tuple

        target_path = None
        if replace and attrs:
            existing = self._matching_items(attrs)
            if existing:
                target_path = existing[0]
        if target_path is None:
            target_path = f"{COL_REAL}/item{self.next_item_id}"
            self.next_item_id += 1

        self.items[target_path] = {
            "label": label,
            "attributes": attrs,
            "params": bytes(params),
            "value": bytes(value),
            "content_type": str(ctype),
        }
        self._export_item(target_path)
        self._sync_collection_props()
        self._record("CreateItem", path=target_path, label=label, attributes=attrs)
        return (ObjPath(target_path), ObjPath("/"))

    def _export_item(self, path: str) -> None:
        info = self.items[path]

        def get_secret(_m: DBusMessage) -> tuple[ObjPath, bytes, bytes, str]:
            if self._is_locked():
                raise DBusError("org.freedesktop.Secret.Error.IsLocked", "Item is locked")
            self._record("GetSecret", path=path, label=info["label"])
            return (ObjPath(SESSION_PATH), info["params"], info["value"], info["content_type"])

        def set_secret(m: DBusMessage) -> None:
            if self._is_locked():
                raise DBusError("org.freedesktop.Secret.Error.IsLocked", "Item is locked")
            _, params, value, ctype = m.args[0]
            info["params"] = bytes(params)
            info["value"] = bytes(value)
            info["content_type"] = str(ctype)

        def delete_item(_m: DBusMessage) -> ObjPath:
            self.items.pop(path, None)
            self.conn.objects.pop(path, None)
            self._sync_collection_props()
            return ObjPath("/")

        self.conn.export_interface(
            path,
            InterfaceSpec(
                name="org.freedesktop.Secret.Item",
                methods={
                    "GetSecret": MethodSpec("o", "(oayays)", get_secret),
                    "SetSecret": MethodSpec("(oayays)", "", set_secret),
                    "Delete": MethodSpec("", "o", delete_item),
                },
                properties={
                    "Locked": PropSpec("b", self._is_locked()),
                    "Attributes": PropSpec("a{ss}", info["attributes"], writable=True),
                    "Label": PropSpec("s", info["label"], writable=True),
                    "Created": PropSpec("t", 1),
                    "Modified": PropSpec("t", 1),
                },
            ),
        )

    def _get_secrets(self, msg: DBusMessage) -> dict[ObjPath, tuple[ObjPath, bytes, bytes, str]]:
        if self._is_locked():
            raise DBusError("org.freedesktop.Secret.Error.IsLocked", "Collection is locked")
        req_paths = [str(p) for p in msg.args[0]]
        out: dict[ObjPath, tuple[ObjPath, bytes, bytes, str]] = {}
        for p in req_paths:
            if p in self.items:
                info = self.items[p]
                out[ObjPath(p)] = (ObjPath(SESSION_PATH), info["params"], info["value"], info["content_type"])
        self._record("GetSecrets", requested=len(req_paths), returned=len(out))
        return out

    def _unlock(self, msg: DBusMessage) -> tuple[list[ObjPath], ObjPath]:
        objs = [ObjPath(str(p)) for p in msg.args[0]]
        self._record("Unlock", count=len(objs), mode=self.mode)
        if self.mode == "unlocked":
            return (objs, ObjPath("/"))
        return ([], ObjPath(PROMPT_PATH))

    def _lock(self, msg: DBusMessage) -> tuple[list[ObjPath], ObjPath]:
        objs = [ObjPath(str(p)) for p in msg.args[0]]
        self.mode = "locked"
        self._sync_collection_props()
        self._record("Lock", count=len(objs))
        return (objs, ObjPath("/"))

    def _read_alias(self, msg: DBusMessage) -> ObjPath:
        name = str(msg.args[0])
        return ObjPath(COL_DEFAULT if name == "default" else "/")

    def _set_alias(self, _msg: DBusMessage) -> None:
        return None

    def _prompt_exec(self, _msg: DBusMessage) -> None:
        if self.mode == "prompt_unlock":
            self.mode = "unlocked"
            self._sync_collection_props()
            self.conn.emit_signal(
                PROMPT_PATH,
                "org.freedesktop.Secret.Prompt",
                "Completed",
                "bv",
                (False, Variant("ao", [ObjPath(COL_DEFAULT)])),
            )
        else:
            self.conn.emit_signal(
                PROMPT_PATH,
                "org.freedesktop.Secret.Prompt",
                "Completed",
                "bv",
                (True, Variant("ao", [])),
            )

    def _prompt_dismiss(self, _msg: DBusMessage) -> None:
        self.conn.emit_signal(
            PROMPT_PATH,
            "org.freedesktop.Secret.Prompt",
            "Completed",
            "bv",
            (True, Variant("ao", [])),
        )

    def _apply_controls(self) -> None:
        for cmd in self.control.poll():
            if cmd.get("cmd") == "set_mode":
                self.mode = str(cmd.get("mode", "unlocked"))
                self._sync_collection_props()
                self._flush_state()

    def serve(self) -> int:
        stop = install_stop_flag()
        write_json_atomic(self.args.ready_file, {"pid": os.getpid(), "bus_name": SERVICE_NAME, "mode": self.mode})
        try:
            while not stop.is_set():
                self.conn.pump(0.03)
                self._apply_controls()
        finally:
            self.conn.close()
        return 0


def main() -> int:
    p = argparse.ArgumentParser(description="Mock org.freedesktop.secrets D-Bus service")
    p.add_argument("--bus", default="session")
    p.add_argument("--mode", choices=("unlocked", "locked", "prompt_unlock"), default="unlocked")
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    p.add_argument("--control-file", default="")
    return MockSecretsServer(p.parse_args()).serve()


if __name__ == "__main__":
    raise SystemExit(main())
