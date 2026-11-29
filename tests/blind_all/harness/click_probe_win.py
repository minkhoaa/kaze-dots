#!/usr/bin/env python3
"""Pure-Python Wayland client window for click-through & pixel verification (0 GTK/Qt/XWayland)."""

from __future__ import annotations

import argparse
import array
import json
import mmap
import os
from pathlib import Path
import selectors
import signal
import socket
import struct
import time

BUTTON_NAMES = {
    272: "left",
    273: "right",
    274: "middle",
}


def _pack_str(s: str) -> bytes:
    raw = s.encode("utf-8") + b"\x00"
    pad = (-len(raw)) % 4
    return struct.pack("<I", len(raw)) + raw + (b"\x00" * pad)


def _unpack_str(buf: bytes, pos: int) -> tuple[str, int]:
    (slen,) = struct.unpack_from("<I", buf, pos)
    pos += 4
    s = buf[pos : pos + max(0, slen - 1)].decode("utf-8", errors="replace")
    pad = (-slen) % 4
    return s, pos + slen + pad


def _parse_hex_argb(color: str) -> bytes:
    c = color.lstrip("#")
    if len(c) != 6:
        raise ValueError(f"Expected #RRGGBB, got {color}")
    r, g, b = int(c[0:2], 16), int(c[2:4], 16), int(c[4:6], 16)
    # WL_SHM_FORMAT_ARGB8888 little-endian byte order: B, G, R, A
    return bytes((b, g, r, 0xFF))


class WaylandClickProbe:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.bgra = _parse_hex_argb(args.color)
        self.log_path = Path(args.log)
        self.log_path.parent.mkdir(parents=True, exist_ok=True)
        self.log_fp = self.log_path.open("a", encoding="utf-8")

        disp = os.environ.get("WAYLAND_DISPLAY", "wayland-0")
        if os.path.isabs(disp):
            sock_path = disp
        else:
            rt = os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
            sock_path = os.path.join(rt, disp)

        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(sock_path)
        self.sock.setblocking(False)
        self.rx_buf = bytearray()
        self.next_id = 2
        self.globals: dict[str, tuple[int, int]] = {}
        self.ids: dict[str, int] = {}
        self.sync_done: set[int] = set()
        self.pending_width = args.width
        self.pending_height = args.height
        self.cur_x = 0.0
        self.cur_y = 0.0
        self.mapped = False
        self.ready_written = False
        self.running = True
        self._shm_resources: list[tuple[int, int, int]] = []  # (pool_id, buf_id, fd)

    def alloc_id(self) -> int:
        oid = self.next_id
        self.next_id += 1
        return oid

    def send_req(self, obj_id: int, opcode: int, payload: bytes = b"", fds: list[int] | None = None) -> None:
        total = 8 + len(payload)
        pkt = struct.pack("<II", obj_id, (total << 16) | opcode) + payload
        cmsg = []
        if fds:
            cmsg = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", fds))]
        sent = 0
        view = memoryview(pkt)
        first = True
        while sent < len(pkt):
            try:
                n = self.sock.sendmsg([view[sent:]], cmsg if first else [])
            except BlockingIOError:
                sel = selectors.DefaultSelector()
                sel.register(self.sock.fileno(), selectors.EVENT_WRITE)
                sel.select(timeout=2.0)
                sel.close()
                continue
            sent += n
            first = False

    def _create_and_attach_buffer(self, width: int, height: int) -> None:
        stride = width * 4
        size = stride * height
        fd = os.memfd_create("kaze-click-probe", 0)
        os.ftruncate(fd, size)
        with mmap.mmap(fd, size) as mm:
            row = self.bgra * width
            for y in range(height):
                off = y * stride
                mm[off : off + stride] = row

        pool_id = self.alloc_id()
        buf_id = self.alloc_id()
        self.send_req(self.ids["wl_shm"], 0, struct.pack("<Ii", pool_id, size), fds=[fd])
        self.send_req(pool_id, 0, struct.pack("<IiiiiI", buf_id, 0, width, height, stride, 0))
        self.send_req(self.ids["wl_surface"], 1, struct.pack("<Iii", buf_id, 0, 0))
        self.send_req(self.ids["wl_surface"], 2, struct.pack("<iiii", 0, 0, width, height))
        self.send_req(self.ids["wl_surface"], 6)
        self._shm_resources.append((pool_id, buf_id, fd))
        os.close(fd)

    def _write_ready(self) -> None:
        if self.ready_written or not self.args.ready_file:
            return
        rf = Path(self.args.ready_file)
        rf.parent.mkdir(parents=True, exist_ok=True)
        tmp = rf.with_suffix(".tmp")
        tmp.write_text(json.dumps({
            "pid": os.getpid(),
            "width": self.pending_width,
            "height": self.pending_height,
            "app_id": self.args.app_id,
            "title": self.args.title,
        }))
        os.replace(tmp, rf)
        self.ready_written = True

    def _log_event(self, payload: dict) -> None:
        self.log_fp.write(json.dumps(payload) + "\n")
        self.log_fp.flush()

    def _handle_event(self, obj_id: int, opcode: int, body: bytes) -> None:
        if obj_id == 1:
            if opcode == 0:  # wl_display::error
                err_obj, code = struct.unpack_from("<II", body, 0)
                msg, _ = _unpack_str(body, 8)
                raise RuntimeError(f"Wayland protocol error obj={err_obj} code={code}: {msg}")
        elif obj_id == self.ids.get("wl_registry"):
            if opcode == 0:  # global
                name, pos = struct.unpack_from("<I", body, 0)[0], 4
                iface, pos = _unpack_str(body, pos)
                (ver,) = struct.unpack_from("<I", body, pos)
                self.globals[iface] = (name, ver)
        elif obj_id in self.sync_done or obj_id == self.ids.get("init_cb") or obj_id == self.ids.get("map_cb"):
            if opcode == 0:
                self.sync_done.add(obj_id)
                if obj_id == self.ids.get("map_cb"):
                    self._write_ready()
        elif obj_id == self.ids.get("wl_seat"):
            if opcode == 0:  # capabilities
                (caps,) = struct.unpack_from("<I", body, 0)
                if (caps & 1) and "wl_pointer" not in self.ids:
                    pid = self.alloc_id()
                    self.ids["wl_pointer"] = pid
                    self.send_req(self.ids["wl_seat"], 0, struct.pack("<I", pid))
        elif obj_id == self.ids.get("wl_pointer"):
            if opcode == 0:  # enter(serial, surface, x, y)
                _, _, fx, fy = struct.unpack_from("<IIii", body, 0)
                self.cur_x = fx / 256.0
                self.cur_y = fy / 256.0
            elif opcode == 2:  # motion(time, x, y)
                _, fx, fy = struct.unpack_from("<Iii", body, 0)
                self.cur_x = fx / 256.0
                self.cur_y = fy / 256.0
            elif opcode == 3:  # button(serial, time, button, state)
                _, ts_ms, btn, state = struct.unpack_from("<IIII", body, 0)
                self._log_event({
                    "event": "button",
                    "ts": time.time(),
                    "wl_time": ts_ms,
                    "x": round(self.cur_x, 2),
                    "y": round(self.cur_y, 2),
                    "button": btn,
                    "button_name": BUTTON_NAMES.get(btn, str(btn)),
                    "state": "pressed" if state == 1 else "released",
                })
        elif obj_id == self.ids.get("xdg_wm_base"):
            if opcode == 0:  # ping
                (serial,) = struct.unpack_from("<I", body, 0)
                self.send_req(self.ids["xdg_wm_base"], 3, struct.pack("<I", serial))
        elif obj_id == self.ids.get("xdg_toplevel"):
            if opcode == 0:  # configure(width, height, states)
                w, h = struct.unpack_from("<ii", body, 0)
                if w > 0 and h > 0:
                    self.pending_width = w
                    self.pending_height = h
            elif opcode == 1:  # close
                self.running = False
        elif obj_id == self.ids.get("xdg_surface"):
            if opcode == 0:  # configure(serial)
                (serial,) = struct.unpack_from("<I", body, 0)
                self.send_req(self.ids["xdg_surface"], 4, struct.pack("<I", serial))
                self._create_and_attach_buffer(self.pending_width, self.pending_height)
                if not self.mapped:
                    self.mapped = True
                    mcb = self.alloc_id()
                    self.ids["map_cb"] = mcb
                    self.send_req(1, 0, struct.pack("<I", mcb))

    def _pump_once(self, sel: selectors.DefaultSelector, timeout: float = 0.05) -> None:
        for _ in sel.select(timeout=timeout):
            try:
                chunk = self.sock.recv(65536)
            except BlockingIOError:
                break
            if not chunk:
                self.running = False
                return
            self.rx_buf.extend(chunk)
            while len(self.rx_buf) >= 8:
                obj_id, size_op = struct.unpack_from("<II", self.rx_buf, 0)
                size = size_op >> 16
                opcode = size_op & 0xFFFF
                if size < 8 or len(self.rx_buf) < size:
                    break
                body = bytes(self.rx_buf[8:size])
                del self.rx_buf[:size]
                self._handle_event(obj_id, opcode, body)

    def run(self) -> int:
        sel = selectors.DefaultSelector()
        sel.register(self.sock.fileno(), selectors.EVENT_READ)
        try:
            reg_id = self.alloc_id()
            cb_id = self.alloc_id()
            self.ids["wl_registry"] = reg_id
            self.ids["init_cb"] = cb_id
            self.send_req(1, 1, struct.pack("<I", reg_id))
            self.send_req(1, 0, struct.pack("<I", cb_id))

            deadline = time.monotonic() + 5.0
            while cb_id not in self.sync_done and self.running and time.monotonic() < deadline:
                self._pump_once(sel, 0.05)

            for req_iface, cap_ver in (("wl_compositor", 4), ("wl_shm", 1), ("xdg_wm_base", 2), ("wl_seat", 5)):
                if req_iface not in self.globals:
                    raise RuntimeError(f"Missing Wayland global: {req_iface}")
                gname, gver = self.globals[req_iface]
                nid = self.alloc_id()
                self.ids[req_iface] = nid
                self.send_req(reg_id, 0, struct.pack("<I", gname) + _pack_str(req_iface) + struct.pack("<II", min(gver, cap_ver), nid))

            surf_id = self.alloc_id()
            xdg_surf_id = self.alloc_id()
            top_id = self.alloc_id()
            self.ids["wl_surface"] = surf_id
            self.ids["xdg_surface"] = xdg_surf_id
            self.ids["xdg_toplevel"] = top_id

            self.send_req(self.ids["wl_compositor"], 0, struct.pack("<I", surf_id))
            self.send_req(self.ids["xdg_wm_base"], 2, struct.pack("<II", xdg_surf_id, surf_id))
            self.send_req(xdg_surf_id, 1, struct.pack("<I", top_id))
            self.send_req(top_id, 2, _pack_str(self.args.title))
            self.send_req(top_id, 3, _pack_str(self.args.app_id))
            if self.args.fullscreen:
                self.send_req(top_id, 11, struct.pack("<I", 0))
            self.send_req(surf_id, 6)

            while self.running:
                self._pump_once(sel, 0.05)
        finally:
            sel.close()
            try:
                self.sock.close()
            except OSError:
                pass
            self.log_fp.close()
        return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Pure-Python Wayland click-probe window")
    parser.add_argument("--width", type=int, default=400)
    parser.add_argument("--height", type=int, default=300)
    parser.add_argument("--color", default="#E61919")
    parser.add_argument("--app-id", default="kaze-click-probe")
    parser.add_argument("--title", default="Kaze Click Probe")
    parser.add_argument("--log", required=True)
    parser.add_argument("--ready-file", default="")
    parser.add_argument("--fullscreen", action="store_true")
    args = parser.parse_args()

    probe = WaylandClickProbe(args)

    def _stop(_sig: int, _frm: object) -> None:
        probe.running = False

    signal.signal(signal.SIGTERM, _stop)
    signal.signal(signal.SIGINT, _stop)
    return probe.run()


if __name__ == "__main__":
    raise SystemExit(main())
