#!/usr/bin/env python3
"""Mock `greetd` IPC server (4-byte native-endian uint32 length + UTF-8 JSON)."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import selectors
import socket
import struct
import sys
import time
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from harness import ControlWatcher, install_stop_flag, write_json_atomic  # noqa: E402


class MockGreetdServer:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.sock_path = Path(args.socket)
        self.sock_path.parent.mkdir(parents=True, exist_ok=True)
        if self.sock_path.exists():
            self.sock_path.unlink()
        self.srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.srv.bind(str(self.sock_path))
        self.srv.listen(8)
        self.srv.setblocking(False)
        self.control = ControlWatcher(args.control_file)
        self.drop_midway = args.drop_midway
        self.auth_mode = args.auth_mode
        self.password = args.password
        self.state: dict[str, Any] = {
            "pid": os.getpid(),
            "socket": str(self.sock_path),
            "sessions_created": [],
            "auth_attempts": [],
            "started_sessions": [],
            "cancelled_count": 0,
            "drops_count": 0,
        }
        self._flush_state()

    def _flush_state(self) -> None:
        write_json_atomic(self.args.state_file, self.state)

    @staticmethod
    def _recv_exact(conn: socket.socket, n: int) -> bytes | None:
        buf = bytearray()
        while len(buf) < n:
            chunk = conn.recv(n - len(buf))
            if not chunk:
                return None if not buf else bytes(buf)
            buf.extend(chunk)
        return bytes(buf)

    def _read_msg(self, conn: socket.socket) -> dict[str, Any] | None:
        hdr = self._recv_exact(conn, 4)
        if not hdr or len(hdr) < 4:
            return None
        (length,) = struct.unpack("=I", hdr)
        if length > 1024 * 1024:
            raise ValueError(f"greetd frame too large: {length}")
        payload = self._recv_exact(conn, length)
        if not payload or len(payload) < length:
            return None
        return json.loads(payload.decode("utf-8"))

    @staticmethod
    def _send_msg(conn: socket.socket, obj: dict[str, Any]) -> None:
        raw = json.dumps(obj).encode("utf-8")
        conn.sendall(struct.pack("=I", len(raw)) + raw)

    def _handle_client(self, conn: socket.socket) -> None:
        conn.settimeout(5.0)
        authenticated = False
        username = ""
        try:
            while True:
                req = self._read_msg(conn)
                if req is None:
                    break
                rtype = req.get("type")
                if rtype == "create_session":
                    username = str(req.get("username", ""))
                    self.state["sessions_created"].append({"username": username, "ts": time.time()})
                    self._flush_state()
                    if self.drop_midway == "after_create":
                        self.state["drops_count"] += 1
                        self._flush_state()
                        break
                    if self.auth_mode == "immediate":
                        authenticated = True
                        self._send_msg(conn, {"type": "success"})
                    else:
                        authenticated = False
                        self._send_msg(
                            conn,
                            {
                                "type": "auth_message",
                                "auth_message_type": "secret",
                                "auth_message": "Password:",
                            },
                        )
                elif rtype == "post_auth_message_response":
                    resp_val = str(req.get("response", ""))
                    matched = resp_val == self.password
                    self.state["auth_attempts"].append({
                        "username": username,
                        "matched": matched,
                        "ts": time.time(),
                    })
                    self._flush_state()
                    if self.drop_midway == "after_post":
                        self.state["drops_count"] += 1
                        self._flush_state()
                        break
                    if matched:
                        authenticated = True
                        self._send_msg(conn, {"type": "success"})
                    else:
                        authenticated = False
                        self._send_msg(
                            conn,
                            {
                                "type": "error",
                                "error_type": "auth_error",
                                "description": "Authentication failed",
                            },
                        )
                elif rtype == "start_session":
                    if not authenticated:
                        self._send_msg(
                            conn,
                            {
                                "type": "error",
                                "error_type": "error",
                                "description": "Session not authenticated",
                            },
                        )
                        continue
                    self.state["started_sessions"].append({
                        "username": username,
                        "cmd": list(req.get("cmd", [])),
                        "env": list(req.get("env", [])),
                        "ts": time.time(),
                    })
                    self._flush_state()
                    self._send_msg(conn, {"type": "success"})
                elif rtype == "cancel_session":
                    authenticated = False
                    self.state["cancelled_count"] += 1
                    self._flush_state()
                    self._send_msg(conn, {"type": "success"})
                else:
                    self._send_msg(
                        conn,
                        {"type": "error", "error_type": "error", "description": f"Unknown request {rtype}"},
                    )
        finally:
            conn.close()

    def _apply_controls(self) -> None:
        for cmd in self.control.poll():
            if cmd.get("cmd") == "set_drop_midway":
                self.drop_midway = str(cmd.get("value", "none"))

    def serve(self) -> int:
        stop = install_stop_flag()
        sel = selectors.DefaultSelector()
        sel.register(self.srv, selectors.EVENT_READ)
        write_json_atomic(self.args.ready_file, {"pid": os.getpid(), "socket": str(self.sock_path)})
        try:
            while not stop.is_set():
                for _key, _mask in sel.select(timeout=0.05):
                    conn, _ = self.srv.accept()
                    self._handle_client(conn)
                self._apply_controls()
        finally:
            sel.close()
            self.srv.close()
            if self.sock_path.exists():
                self.sock_path.unlink()
        return 0


def main() -> int:
    p = argparse.ArgumentParser(description="Mock greetd IPC server")
    p.add_argument("--socket", required=True)
    p.add_argument("--password", default="secret")
    p.add_argument("--auth-mode", choices=("secret", "immediate"), default="secret")
    p.add_argument("--drop-midway", choices=("none", "after_create", "after_post"), default="none")
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    p.add_argument("--control-file", default="")
    return MockGreetdServer(p.parse_args()).serve()


if __name__ == "__main__":
    raise SystemExit(main())
