#!/usr/bin/env python3
"""Mock D-Bus `org.freedesktop.PolicyKit1` Authority supporting concurrent cookies & CancelAuthentication."""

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
    MSG_ERROR,
    DBusConnection,
    DBusError,
    DBusMessage,
    InterfaceSpec,
    MethodSpec,
    PropSpec,
    Variant,
    unwrap,
)

SERVICE_NAME = "org.freedesktop.PolicyKit1"
AUTH_PATH = "/org/freedesktop/PolicyKit1/Authority"
AUTH_IFACE = "org.freedesktop.PolicyKit1.Authority"
AGENT_IFACE = "org.freedesktop.PolicyKit1.AuthenticationAgent"


class MockPolkitAuthority:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.conn = DBusConnection(bus=args.bus)
        self.conn.request_name(SERVICE_NAME)
        self.control = ControlWatcher(args.control_file)
        self.agents: list[dict[str, Any]] = []
        self.pending_cookies: dict[str, dict[str, Any]] = {}
        self.state: dict[str, Any] = {
            "pid": os.getpid(),
            "bus_name": SERVICE_NAME,
            "agents": [],
            "auth_requests": [],
            "agent_responses": [],
            "cancellations": [],
        }
        self._export()
        self._flush_state()

    def _flush_state(self) -> None:
        self.state["agents"] = [dict(a) for a in self.agents]
        write_json_atomic(self.args.state_file, self.state)

    def _export(self) -> None:
        self.conn.export_interface(
            AUTH_PATH,
            InterfaceSpec(
                name=AUTH_IFACE,
                methods={
                    "RegisterAuthenticationAgent": MethodSpec("(sa{sv})ss", "", self._register_agent),
                    "RegisterAuthenticationAgentWithOptions": MethodSpec("(sa{sv})ssa{sv}", "", self._register_agent_opts),
                    "UnregisterAuthenticationAgent": MethodSpec("(sa{sv})s", "", self._unregister_agent),
                    "AuthenticationAgentResponse2": MethodSpec("us(sa{sv})", "", self._agent_response2),
                    "AuthenticationAgentResponse": MethodSpec("s(sa{sv})", "", self._agent_response1),
                },
                properties={
                    "BackendName": PropSpec("s", "mock-polkit"),
                    "BackendVersion": PropSpec("s", "0.1"),
                    "BackendFeatures": PropSpec("u", 1),
                },
            ),
        )

    def _register_agent(self, msg: DBusMessage) -> None:
        subj, locale, obj_path = msg.args[0], str(msg.args[1]), str(msg.args[2])
        self._add_agent(msg.sender, subj, locale, obj_path)

    def _register_agent_opts(self, msg: DBusMessage) -> None:
        subj, locale, obj_path = msg.args[0], str(msg.args[1]), str(msg.args[2])
        self._add_agent(msg.sender, subj, locale, obj_path)

    def _add_agent(self, sender: str, subj: Any, locale: str, obj_path: str) -> None:
        entry = {
            "sender": sender,
            "subject_kind": str(subj[0]),
            "locale": locale,
            "object_path": obj_path,
            "registered_ts": time.time(),
        }
        self.agents = [a for a in self.agents if not (a["sender"] == sender and a["object_path"] == obj_path)]
        self.agents.append(entry)
        self._flush_state()

    def _unregister_agent(self, msg: DBusMessage) -> None:
        obj_path = str(msg.args[1])
        self.agents = [a for a in self.agents if not (a["sender"] == msg.sender and a["object_path"] == obj_path)]
        self._flush_state()

    def _record_response(self, cookie: str, uid: int, identity: Any) -> None:
        self.state["agent_responses"].append({
            "cookie": cookie,
            "uid": uid,
            "identity_kind": str(identity[0]),
            "ts": time.time(),
        })
        req = self.pending_cookies.get(cookie)
        if req is not None:
            req["responded"] = True
            req["response_ts"] = time.time()
        self._flush_state()

    def _agent_response2(self, msg: DBusMessage) -> None:
        uid, cookie, identity = int(msg.args[0]), str(msg.args[1]), msg.args[2]
        if cookie not in self.pending_cookies:
            raise DBusError("org.freedesktop.PolicyKit1.Error.Failed", f"Unknown cookie {cookie}")
        self._record_response(cookie, uid, identity)

    def _agent_response1(self, msg: DBusMessage) -> None:
        cookie, identity = str(msg.args[0]), msg.args[1]
        if cookie not in self.pending_cookies:
            raise DBusError("org.freedesktop.PolicyKit1.Error.Failed", f"Unknown cookie {cookie}")
        self._record_response(cookie, os.getuid(), identity)

    def begin_auth(
        self,
        cookie: str,
        action_id: str = "org.freedesktop.policykit.exec",
        message: str = "Authentication is required",
        icon_name: str = "dialog-password",
        details: dict[str, str] | None = None,
        identities: list[tuple[str, dict[str, Any]]] | None = None,
    ) -> None:
        if not self.agents:
            raise RuntimeError("No registered Polkit AuthenticationAgent")
        agent = self.agents[-1]
        idents = identities or [
            ("unix-user", {"uid": Variant("u", os.getuid())}),
            ("unix-user", {"uid": Variant("u", 0)}),
        ]
        norm_idents: list[tuple[str, dict[str, Variant]]] = []
        for kind, props in idents:
            norm_idents.append((
                str(kind),
                {str(k): (v if isinstance(v, Variant) else Variant("u", int(v))) for k, v in props.items()},
            ))

        entry: dict[str, Any] = {
            "cookie": cookie,
            "action_id": action_id,
            "start_ts": time.time(),
            "responded": False,
            "status": "pending",
            "exit_code": None,
            "error_name": "",
        }
        self.pending_cookies[cookie] = entry
        self.state["auth_requests"].append(entry)
        self._flush_state()

        def on_reply(reply: DBusMessage) -> None:
            entry["end_ts"] = time.time()
            if reply.msg_type == MSG_ERROR:
                entry["error_name"] = reply.error_name
                if "Dismissed" in reply.error_name or "Cancelled" in reply.error_name:
                    entry["status"] = "dismissed"
                    entry["exit_code"] = 126
                else:
                    entry["status"] = "error"
                    entry["exit_code"] = 1
            else:
                entry["status"] = "completed" if entry["responded"] else "returned_without_response"
                entry["exit_code"] = 0 if entry["responded"] else 1
            self._flush_state()

        self.conn.call_method_async(
            agent["sender"],
            agent["object_path"],
            AGENT_IFACE,
            "BeginAuthentication",
            "sssa{ss}sa(sa{sv})",
            (action_id, message, icon_name, details or {"polkit.message": message}, cookie, norm_idents),
            callback=on_reply,
        )

    def cancel_auth(self, cookie: str) -> None:
        if not self.agents:
            return
        agent = self.agents[-1]
        self.state["cancellations"].append({"cookie": cookie, "ts": time.time()})
        if cookie in self.pending_cookies:
            self.pending_cookies[cookie]["status"] = "cancelled"
        self._flush_state()
        self.conn.call_method_async(
            agent["sender"],
            agent["object_path"],
            AGENT_IFACE,
            "CancelAuthentication",
            "s",
            (cookie,),
            callback=lambda _reply: None,
        )

    def _apply_controls(self) -> None:
        for cmd in self.control.poll():
            op = cmd.get("cmd")
            if op == "begin":
                self.begin_auth(
                    cookie=str(cmd.get("cookie", f"cookie-{int(time.time() * 1000)}")),
                    action_id=str(cmd.get("action_id", "org.freedesktop.policykit.exec")),
                    message=str(cmd.get("message", "Authentication required")),
                    icon_name=str(cmd.get("icon_name", "dialog-password")),
                    details=unwrap(cmd.get("details")) if cmd.get("details") else None,
                    identities=cmd.get("identities"),
                )
            elif op == "cancel":
                self.cancel_auth(str(cmd["cookie"]))

    def serve(self) -> int:
        stop = install_stop_flag()
        write_json_atomic(self.args.ready_file, {"pid": os.getpid(), "bus_name": SERVICE_NAME})
        try:
            while not stop.is_set():
                self.conn.pump(0.02)
                self._apply_controls()
        finally:
            self.conn.close()
        return 0


def main() -> int:
    p = argparse.ArgumentParser(description="Mock PolicyKit1 Authority D-Bus server")
    p.add_argument("--bus", default="session")
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    p.add_argument("--control-file", default="")
    return MockPolkitAuthority(p.parse_args()).serve()


if __name__ == "__main__":
    raise SystemExit(main())
