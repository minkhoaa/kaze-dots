#!/usr/bin/env python3
"""Mock compositor WM IPC server (`niri`, `sway`, `scroll`, and `chaos`)."""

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

I3_MAGIC = b"i3-ipc"


class MockWmIpcServer:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.wm = args.wm
        self.sock_path = Path(args.socket)
        self.control = ControlWatcher(args.control_file)
        self.sel = selectors.DefaultSelector()
        self.srv: socket.socket | None = None
        self.clients: dict[int, dict[str, Any]] = {}
        self.overview_open = False
        self.active_ws = 1
        self.active_win = 101
        self.windows = [
            {"id": 101, "title": "Alacritty", "app_id": "Alacritty", "workspace_id": 1, "is_focused": True},
            {"id": 102, "title": "Firefox", "app_id": "firefox", "workspace_id": 2, "is_focused": False},
        ]
        self.workspaces = [
            {"id": 1, "idx": 1, "name": "1", "output": "Virtual-1", "is_active": True, "is_focused": True},
            {"id": 2, "idx": 2, "name": "2", "output": "Virtual-1", "is_active": False, "is_focused": False},
        ]
        self.state: dict[str, Any] = {
            "pid": os.getpid(),
            "wm": self.wm,
            "socket": str(self.sock_path),
            "requests": [],
            "commands": [],
            "chaos_drops": 0,
            "reconnects": 0,
            "overview_open": False,
        }
        self._chaos_phase = 0
        self._chaos_rebind_at = 0.0
        self._bind_socket()
        self._flush_state()

    def _bind_socket(self) -> None:
        self.sock_path.parent.mkdir(parents=True, exist_ok=True)
        if self.sock_path.exists():
            self.sock_path.unlink()
        self.srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.srv.bind(str(self.sock_path))
        self.srv.listen(16)
        self.srv.setblocking(False)
        self.sel.register(self.srv, selectors.EVENT_READ, data=("accept", None))

    def _unbind_socket(self) -> None:
        for fd in list(self.clients):
            self._drop_client(fd)
        if self.srv is not None:
            try:
                self.sel.unregister(self.srv)
            except Exception:
                pass
            try:
                self.srv.close()
            except OSError:
                pass
            self.srv = None
        if self.sock_path.exists():
            self.sock_path.unlink()

    def _flush_state(self) -> None:
        self.state["overview_open"] = self.overview_open
        self.state["active_ws"] = self.active_ws
        self.state["active_win"] = self.active_win
        write_json_atomic(self.args.state_file, self.state)

    def _drop_client(self, fd: int) -> None:
        info = self.clients.pop(fd, None)
        if not info:
            return
        try:
            self.sel.unregister(info["conn"])
        except Exception:
            pass
        try:
            info["conn"].close()
        except OSError:
            pass

    def _accept(self) -> None:
        assert self.srv is not None
        conn, _ = self.srv.accept()
        conn.setblocking(False)
        fd = conn.fileno()
        self.clients[fd] = {"conn": conn, "buf": bytearray(), "event_stream": False}
        if self.wm == "chaos" and self._chaos_phase == 0:
            # Phase 0 chaos: send corrupt JSON + huge i3-ipc length header then close and bounce socket!
            try:
                conn.sendall(b"{corrupt_json\n")
                conn.sendall(I3_MAGIC + struct.pack("<II", 0x7FFFFFFF, 4) + b"bad")
            except OSError:
                pass
            self.state["chaos_drops"] += 1
            self._drop_client(fd)
            self._unbind_socket()
            self._chaos_phase = 1
            self.state["chaos_phase"] = "down"
            self._flush_state()
            self._chaos_rebind_at = time.monotonic() + self.args.down_secs
            return
        if self.wm == "chaos" and self._chaos_phase >= 2:
            self.state["reconnects"] += 1
            self._flush_state()
        self.sel.register(conn, selectors.EVENT_READ, data=("client", fd))

    def _on_client_data(self, fd: int) -> None:
        info = self.clients.get(fd)
        if not info:
            return
        conn = info["conn"]
        try:
            chunk = conn.recv(65536)
        except BlockingIOError:
            return
        except OSError:
            self._drop_client(fd)
            return
        if not chunk:
            self._drop_client(fd)
            return
        info["buf"].extend(chunk)
        if self.wm == "niri" or (self.wm == "chaos" and not info["buf"].startswith(I3_MAGIC)):
            self._process_niri(fd, info)
        else:
            self._process_i3(fd, info)

    def _process_niri(self, fd: int, info: dict[str, Any]) -> None:
        conn = info["conn"]
        buf = info["buf"]
        while b"\n" in buf:
            idx = buf.index(b"\n")
            line = bytes(buf[:idx]).decode("utf-8", errors="replace").strip()
            del buf[: idx + 1]
            if not line:
                continue
            req = json.loads(line)
            self.state["requests"].append({"proto": "niri", "req": req, "ts": time.time()})
            if req == "Workspaces":
                reply: Any = {"Ok": {"Workspaces": self.workspaces}}
            elif req == "Windows":
                reply = {"Ok": {"Windows": self.windows}}
            elif req == "FocusedWindow":
                foc = next((w for w in self.windows if w["is_focused"]), None)
                reply = {"Ok": {"FocusedWindow": foc}}
            elif req == "Outputs":
                reply = {"Ok": {"Outputs": {"Virtual-1": {"name": "Virtual-1", "logical": {"x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0}}}}}
            elif req == "EventStream":
                info["event_stream"] = True
                reply = {"Ok": "Handled"}
                conn.sendall((json.dumps(reply) + "\n").encode("utf-8"))
                conn.sendall((json.dumps({"WorkspacesChanged": {"workspaces": self.workspaces}}) + "\n").encode("utf-8"))
                conn.sendall((json.dumps({"WindowsChanged": {"windows": self.windows}}) + "\n").encode("utf-8"))
                self._flush_state()
                continue
            elif isinstance(req, dict) and "Action" in req:
                act = req["Action"]
                self.state["commands"].append(act)
                if "ToggleOverview" in act:
                    self.overview_open = not self.overview_open
                    self._broadcast_niri({"OverviewOpenedOrClosed": {"is_open": self.overview_open}})
                elif "FocusWorkspace" in act:
                    ref = act["FocusWorkspace"].get("reference", {})
                    if "Index" in ref:
                        self.active_ws = int(ref["Index"])
                elif "FocusWindow" in act:
                    self.active_win = int(act["FocusWindow"].get("id", self.active_win))
                elif "CloseWindow" in act:
                    wid = int(act["CloseWindow"].get("id", -1))
                    self.windows = [w for w in self.windows if w["id"] != wid]
                reply = {"Ok": "Handled"}
            else:
                reply = {"Err": f"Unknown niri request: {req}"}
            conn.sendall((json.dumps(reply) + "\n").encode("utf-8"))
            self._flush_state()

    def _broadcast_niri(self, event: dict[str, Any]) -> None:
        raw = (json.dumps(event) + "\n").encode("utf-8")
        for info in list(self.clients.values()):
            if info["event_stream"]:
                try:
                    info["conn"].sendall(raw)
                except OSError:
                    pass

    @staticmethod
    def _send_i3(conn: socket.socket, msg_type: int, payload: Any) -> None:
        raw = json.dumps(payload).encode("utf-8")
        conn.sendall(I3_MAGIC + struct.pack("<II", len(raw), msg_type) + raw)

    def _process_i3(self, fd: int, info: dict[str, Any]) -> None:
        conn = info["conn"]
        buf = info["buf"]
        while len(buf) >= 14:
            if buf[:6] != I3_MAGIC:
                self._drop_client(fd)
                return
            plen, mtype = struct.unpack_from("<II", buf, 6)
            if plen > 16 * 1024 * 1024:
                self._drop_client(fd)
                return
            if len(buf) < 14 + plen:
                return
            payload = bytes(buf[14 : 14 + plen]).decode("utf-8", errors="replace")
            del buf[: 14 + plen]
            self.state["requests"].append({"proto": "i3-ipc", "type": mtype, "payload": payload, "ts": time.time()})

            if mtype == 7:  # GET_VERSION
                wm_label = "scroll" if self.wm == "scroll" else "sway"
                self._send_i3(conn, 7, {"major": 1, "minor": 10, "patch": 0, "human_readable": f"{wm_label} 1.10-mock"})
            elif mtype == 1:  # GET_WORKSPACES
                self._send_i3(conn, 1, [
                    {"id": w["id"], "num": w["idx"], "name": w["name"], "visible": w["is_active"], "focused": w["idx"] == self.active_ws, "output": w["output"], "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080}}
                    for w in self.workspaces
                ])
            elif mtype == 3:  # GET_OUTPUTS
                self._send_i3(conn, 3, [{"name": "Virtual-1", "active": True, "focused": True, "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080}, "scale": 1.0}])
            elif mtype == 4:  # GET_TREE
                self._send_i3(conn, 4, {
                    "id": 1,
                    "type": "root",
                    "nodes": [{
                        "id": 2,
                        "type": "output",
                        "name": "Virtual-1",
                        "nodes": [{
                            "id": 3,
                            "type": "workspace",
                            "num": self.active_ws,
                            "name": str(self.active_ws),
                            "nodes": [
                                {"id": w["id"], "type": "con", "name": w["title"], "app_id": w["app_id"], "focused": w["id"] == self.active_win}
                                for w in self.windows
                            ],
                        }],
                    }],
                })
            elif mtype == 0:  # RUN_COMMAND
                self.state["commands"].append(payload)
                if "kill" in payload:
                    self.windows = [w for w in self.windows if w["id"] != self.active_win]
                self._send_i3(conn, 0, [{"success": True}])
            elif mtype == 2:  # SUBSCRIBE
                info["event_stream"] = True
                self._send_i3(conn, 2, {"success": True})
            else:
                self._send_i3(conn, mtype, [])
            self._flush_state()

    def _apply_controls(self) -> None:
        for cmd in self.control.poll():
            op = cmd.get("cmd")
            if op == "overview":
                self.overview_open = bool(cmd.get("is_open", True))
                self._broadcast_niri({"OverviewOpenedOrClosed": {"is_open": self.overview_open}})
                self._flush_state()
            elif op == "focus_workspace":
                self.active_ws = int(cmd.get("idx", 1))
                for ws in self.workspaces:
                    ws["is_active"] = ws["idx"] == self.active_ws
                    ws["is_focused"] = ws["idx"] == self.active_ws
                self._broadcast_niri({"WorkspacesChanged": {"workspaces": self.workspaces}})
                self._flush_state()

    def serve(self) -> int:
        stop = install_stop_flag()
        write_json_atomic(self.args.ready_file, {"pid": os.getpid(), "wm": self.wm, "socket": str(self.sock_path)})
        try:
            while not stop.is_set():
                if self.wm == "chaos" and self._chaos_phase == 1 and time.monotonic() >= self._chaos_rebind_at:
                    self._bind_socket()
                    self._chaos_phase = 2
                    self.state["chaos_phase"] = "ready"
                    self._flush_state()
                for key, _mask in self.sel.select(timeout=0.03):
                    kind, fd = key.data
                    if kind == "accept":
                        self._accept()
                    else:
                        self._on_client_data(fd)
                self._apply_controls()
        finally:
            self._unbind_socket()
            self.sel.close()
        return 0


def main() -> int:
    p = argparse.ArgumentParser(description="Mock WM IPC server (niri/sway/scroll/chaos)")
    p.add_argument("--wm", choices=("niri", "sway", "scroll", "chaos"), required=True)
    p.add_argument("--socket", required=True)
    p.add_argument("--down-secs", type=float, default=1.0)
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    p.add_argument("--control-file", default="")
    return MockWmIpcServer(p.parse_args()).serve()


if __name__ == "__main__":
    raise SystemExit(main())
