#!/usr/bin/env python3
"""Minimal pure-Python D-Bus wire protocol (AF_UNIX, SASL EXTERNAL, SCM_RIGHTS).

Supports little/big-endian unmarshaling, little-endian marshaling, UNIX FD passing,
Introspectable, Peer, Properties, ObjectManager, signals, and concurrent method calls.
"""

from __future__ import annotations

import array
from dataclasses import dataclass, field
import os
import selectors
import socket
import struct
import time
from typing import Any, Callable
import xml.sax.saxutils as xmlutil

TYPE_ALIGN = {
    "y": 1, "b": 4, "n": 2, "q": 2, "i": 4, "u": 4, "h": 4,
    "x": 8, "t": 8, "d": 8, "s": 4, "o": 4, "g": 1, "v": 1,
    "a": 4, "(": 8, "{": 8,
}

BASIC_FMT = {
    "y": "B", "b": "I", "n": "h", "q": "H", "i": "i", "u": "I",
    "h": "I", "x": "q", "t": "Q", "d": "d",
}

MSG_METHOD_CALL = 1
MSG_METHOD_RETURN = 2
MSG_ERROR = 3
MSG_SIGNAL = 4

HDR_PATH = 1
HDR_INTERFACE = 2
HDR_MEMBER = 3
HDR_ERROR_NAME = 4
HDR_REPLY_SERIAL = 5
HDR_DESTINATION = 6
HDR_SENDER = 7
HDR_SIGNATURE = 8
HDR_UNIX_FDS = 9


class ObjPath(str):
    """Explicit D-Bus object path ('o')."""


class Signature(str):
    """Explicit D-Bus signature ('g')."""


class UnixFd(int):
    """Explicit D-Bus UNIX file descriptor ('h')."""


@dataclass
class Variant:
    """Explicit D-Bus variant ('v')."""

    sig: str
    value: Any


class DBusError(RuntimeError):
    """D-Bus remote error."""

    def __init__(self, error_name: str, message: str = "") -> None:
        super().__init__(f"{error_name}: {message}" if message else error_name)
        self.error_name = error_name
        self.message = message


def split_signatures(sig: str) -> list[str]:
    """Split a D-Bus signature string into complete single-type tokens."""
    out: list[str] = []
    i = 0
    n = len(sig)
    while i < n:
        start = i
        ch = sig[i]
        if ch == "a":
            i += 1
            if sig[i] in "({":
                close = ")" if sig[i] == "(" else "}"
                open_ch = sig[i]
                depth = 0
                while i < n:
                    if sig[i] == open_ch:
                        depth += 1
                    elif sig[i] == close:
                        depth -= 1
                        if depth == 0:
                            i += 1
                            break
                    i += 1
            else:
                rest = split_signatures(sig[i:])
                i += len(rest[0])
        elif ch in "({":
            close = ")" if ch == "(" else "}"
            depth = 0
            while i < n:
                if sig[i] == ch:
                    depth += 1
                elif sig[i] == close:
                    depth -= 1
                    if depth == 0:
                        i += 1
                        break
                i += 1
        else:
            i += 1
        out.append(sig[start:i])
    return out


def align_of(single_sig: str) -> int:
    return TYPE_ALIGN[single_sig[0]]


def _pad_buf(buf: bytearray, align: int) -> None:
    rem = len(buf) % align
    if rem:
        buf.extend(b"\x00" * (align - rem))


def _align_pos(pos: int, align: int) -> int:
    rem = pos % align
    return pos + (align - rem) if rem else pos


def _marshal_one(buf: bytearray, sig: str, val: Any, fds: list[int]) -> None:
    c = sig[0]
    if c in BASIC_FMT:
        _pad_buf(buf, TYPE_ALIGN[c])
        if c == "b":
            val = 1 if val else 0
        elif c == "h":
            fd_val = int(val)
            fds.append(fd_val)
            val = len(fds) - 1
        buf.extend(struct.pack("<" + BASIC_FMT[c], val))
    elif c in ("s", "o"):
        _pad_buf(buf, 4)
        raw = str(val).encode("utf-8")
        buf.extend(struct.pack("<I", len(raw)))
        buf.extend(raw)
        buf.append(0)
    elif c == "g":
        raw = str(val).encode("ascii")
        buf.append(len(raw))
        buf.extend(raw)
        buf.append(0)
    elif c == "v":
        if not isinstance(val, Variant):
            val = infer_variant(val)
        _marshal_one(buf, "g", val.sig, fds)
        _marshal_one(buf, val.sig, val.value, fds)
    elif c == "a":
        elem_sig = sig[1:]
        _pad_buf(buf, 4)
        len_pos = len(buf)
        buf.extend(b"\x00\x00\x00\x00")
        _pad_buf(buf, align_of(elem_sig))
        start_pos = len(buf)
        if elem_sig.startswith("{"):
            items = list(val.items()) if isinstance(val, dict) else list(val)
            for k, v in items:
                _marshal_one(buf, elem_sig, (k, v), fds)
        elif elem_sig == "y" and isinstance(val, (bytes, bytearray, memoryview)):
            buf.extend(val)
        else:
            for item in val:
                _marshal_one(buf, elem_sig, item, fds)
        struct.pack_into("<I", buf, len_pos, len(buf) - start_pos)
    elif c in ("(", "{"):
        _pad_buf(buf, 8)
        inner = sig[1:-1]
        parts = split_signatures(inner)
        for p_sig, p_val in zip(parts, val):
            _marshal_one(buf, p_sig, p_val, fds)
    else:
        raise ValueError(f"Unsupported D-Bus type: {sig}")


def infer_variant(val: Any) -> Variant:
    if isinstance(val, Variant):
        return val
    if isinstance(val, bool):
        return Variant("b", val)
    if isinstance(val, ObjPath):
        return Variant("o", str(val))
    if isinstance(val, Signature):
        return Variant("g", str(val))
    if isinstance(val, UnixFd):
        return Variant("h", int(val))
    if isinstance(val, int):
        return Variant("i" if -2**31 <= val < 2**31 else "x", val)
    if isinstance(val, float):
        return Variant("d", val)
    if isinstance(val, str):
        return Variant("s", val)
    if isinstance(val, (bytes, bytearray)):
        return Variant("ay", bytes(val))
    if isinstance(val, dict):
        return Variant("a{sv}", val)
    if isinstance(val, list):
        if not val:
            return Variant("av", [])
        if all(isinstance(x, str) for x in val):
            return Variant("as", val)
        return Variant("av", [infer_variant(x) for x in val])
    raise TypeError(f"Cannot infer D-Bus Variant signature for {type(val).__name__}")


def marshal_body(sig: str, args: tuple[Any, ...] | list[Any]) -> tuple[bytes, list[int]]:
    buf = bytearray()
    fds: list[int] = []
    parts = split_signatures(sig)
    if len(parts) != len(args):
        raise ValueError(f"Signature {sig!r} expects {len(parts)} args, got {len(args)}")
    for p_sig, arg in zip(parts, args):
        _marshal_one(buf, p_sig, arg, fds)
    return bytes(buf), fds


def _unmarshal_one(data: bytes, pos: int, sig: str, fds: list[int], endian: str) -> tuple[Any, int]:
    c = sig[0]
    if c in BASIC_FMT:
        pos = _align_pos(pos, TYPE_ALIGN[c])
        fmt = endian + BASIC_FMT[c]
        size = struct.calcsize(fmt)
        (val,) = struct.unpack_from(fmt, data, pos)
        pos += size
        if c == "b":
            return bool(val), pos
        if c == "h":
            return UnixFd(fds[val] if 0 <= val < len(fds) else -1), pos
        return val, pos
    if c in ("s", "o"):
        pos = _align_pos(pos, 4)
        (slen,) = struct.unpack_from(endian + "I", data, pos)
        pos += 4
        raw = data[pos : pos + slen].decode("utf-8", errors="replace")
        pos += slen + 1
        return (ObjPath(raw) if c == "o" else raw), pos
    if c == "g":
        slen = data[pos]
        pos += 1
        raw = data[pos : pos + slen].decode("ascii", errors="replace")
        pos += slen + 1
        return Signature(raw), pos
    if c == "v":
        vsig, pos = _unmarshal_one(data, pos, "g", fds, endian)
        vval, pos = _unmarshal_one(data, pos, str(vsig), fds, endian)
        return Variant(str(vsig), vval), pos
    if c == "a":
        elem_sig = sig[1:]
        pos = _align_pos(pos, 4)
        (byte_len,) = struct.unpack_from(endian + "I", data, pos)
        pos += 4
        pos = _align_pos(pos, align_of(elem_sig))
        end = pos + byte_len
        if elem_sig == "y":
            return data[pos:end], end
        if elem_sig.startswith("{"):
            out_dict: dict[Any, Any] = {}
            while pos < end:
                kv, pos = _unmarshal_one(data, pos, elem_sig, fds, endian)
                out_dict[kv[0]] = kv[1]
            return out_dict, end
        out_list: list[Any] = []
        while pos < end:
            item, pos = _unmarshal_one(data, pos, elem_sig, fds, endian)
            out_list.append(item)
        return out_list, end
    if c in ("(", "{"):
        pos = _align_pos(pos, 8)
        parts = split_signatures(sig[1:-1])
        vals = []
        for p_sig in parts:
            v, pos = _unmarshal_one(data, pos, p_sig, fds, endian)
            vals.append(v)
        return tuple(vals), pos
    raise ValueError(f"Unsupported D-Bus type: {sig}")


def unmarshal_body(sig: str, data: bytes, fds: list[int], endian: str = "<") -> list[Any]:
    if not sig:
        return []
    pos = 0
    out: list[Any] = []
    for p_sig in split_signatures(sig):
        val, pos = _unmarshal_one(data, pos, p_sig, fds, endian)
        out.append(val)
    return out


def unwrap(val: Any) -> Any:
    """Recursively unwrap Variant wrappers into plain Python values."""
    if isinstance(val, Variant):
        return unwrap(val.value)
    if isinstance(val, dict):
        return {unwrap(k): unwrap(v) for k, v in val.items()}
    if isinstance(val, list):
        return [unwrap(x) for x in val]
    if isinstance(val, tuple):
        return tuple(unwrap(x) for x in val)
    return val


@dataclass
class DBusMessage:
    msg_type: int
    flags: int
    serial: int
    headers: dict[int, Any]
    args: list[Any]
    fds: list[int] = field(default_factory=list)

    @property
    def path(self) -> str:
        return str(self.headers.get(HDR_PATH, ""))

    @property
    def interface(self) -> str:
        return str(self.headers.get(HDR_INTERFACE, ""))

    @property
    def member(self) -> str:
        return str(self.headers.get(HDR_MEMBER, ""))

    @property
    def error_name(self) -> str:
        return str(self.headers.get(HDR_ERROR_NAME, ""))

    @property
    def reply_serial(self) -> int:
        return int(self.headers.get(HDR_REPLY_SERIAL, 0))

    @property
    def destination(self) -> str:
        return str(self.headers.get(HDR_DESTINATION, ""))

    @property
    def sender(self) -> str:
        return str(self.headers.get(HDR_SENDER, ""))

    @property
    def signature(self) -> str:
        return str(self.headers.get(HDR_SIGNATURE, ""))


@dataclass
class MethodSpec:
    in_sig: str
    out_sig: str
    handler: Callable[[DBusMessage], Any]
    async_reply: bool = False


@dataclass
class PropSpec:
    sig: str
    value: Any
    writable: bool = False
    on_set: Callable[[Any], None] | None = None


@dataclass
class SignalSpec:
    sig: str


@dataclass
class InterfaceSpec:
    name: str
    methods: dict[str, MethodSpec] = field(default_factory=dict)
    properties: dict[str, PropSpec] = field(default_factory=dict)
    signals: dict[str, SignalSpec] = field(default_factory=dict)


def _parse_bus_address(addr: str) -> tuple[str, str]:
    first = addr.split(";", 1)[0]
    if not first.startswith("unix:"):
        raise ValueError(f"Unsupported D-Bus address: {addr}")
    params: dict[str, str] = {}
    for item in first[5:].split(","):
        if "=" in item:
            k, v = item.split("=", 1)
            params[k] = v
    if "path" in params:
        return ("path", params["path"])
    if "abstract" in params:
        return ("abstract", "\x00" + params["abstract"])
    if params.get("runtime") == "yes":
        rt = os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
        return ("path", os.path.join(rt, "bus"))
    raise ValueError(f"Cannot resolve unix bus address: {addr}")


def resolve_bus_address(bus: str = "session") -> str:
    if bus in ("session", "user"):
        addr = os.environ.get("DBUS_SESSION_BUS_ADDRESS")
        if addr:
            return addr
        rt = os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
        return f"unix:path={rt}/bus"
    if bus == "system":
        return os.environ.get("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/run/dbus/system_bus_socket")
    return bus


class DBusConnection:
    """Pure-Python D-Bus client & object server over AF_UNIX."""

    def __init__(self, bus: str = "session") -> None:
        self.address = resolve_bus_address(bus)
        kind, target = _parse_bus_address(self.address)
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(10.0)
        self.sock.connect(target if kind == "path" else target)
        self.unix_fd_enabled = False
        self._rx_buf = bytearray()
        self._rx_fds: list[int] = []
        self._serial = 0
        self.unique_name = ""
        self.objects: dict[str, dict[str, InterfaceSpec]] = {}
        self.signal_handlers: list[tuple[dict[str, str], Callable[[DBusMessage], None]]] = []
        self.on_prop_read: Callable[[str, str, str], None] | None = None
        self._pending: dict[int, Callable[[DBusMessage], None] | None] = {}
        self._pending_results: dict[int, DBusMessage] = {}
        self._extra_fds: dict[int, Callable[[int], None]] = {}
        self._selector = selectors.DefaultSelector()
        self._authenticate()
        self.sock.setblocking(False)
        self._selector.register(self.sock.fileno(), selectors.EVENT_READ, data="dbus")
        self.unique_name = self.hello()

    def close(self) -> None:
        for fd in list(self._extra_fds):
            try:
                self._selector.unregister(fd)
            except Exception:
                pass
            try:
                os.close(fd)
            except OSError:
                pass
        self._extra_fds.clear()
        for fd in self._rx_fds:
            try:
                os.close(fd)
            except OSError:
                pass
        self._rx_fds.clear()
        try:
            self._selector.unregister(self.sock.fileno())
        except Exception:
            pass
        try:
            self._selector.close()
        except Exception:
            pass
        try:
            self.sock.close()
        except OSError:
            pass

    def watch_fd(self, fd: int, callback: Callable[[int], None], events: int = selectors.EVENT_READ) -> None:
        self._extra_fds[fd] = callback
        self._selector.register(fd, events, data="extra")

    def unwatch_fd(self, fd: int, close_fd: bool = True) -> None:
        self._extra_fds.pop(fd, None)
        try:
            self._selector.unregister(fd)
        except Exception:
            pass
        if close_fd:
            try:
                os.close(fd)
            except OSError:
                pass

    def _readline_auth(self) -> str:
        while b"\r\n" not in self._rx_buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise EOFError("D-Bus closed during auth")
            self._rx_buf.extend(chunk)
        idx = self._rx_buf.index(b"\r\n")
        line = bytes(self._rx_buf[:idx]).decode("ascii", errors="replace")
        del self._rx_buf[: idx + 2]
        return line

    def _authenticate(self) -> None:
        uid_hex = str(os.geteuid()).encode("ascii").hex()
        self.sock.sendall(f"\x00AUTH EXTERNAL {uid_hex}\r\n".encode("ascii"))
        resp = self._readline_auth()
        if not resp.startswith("OK "):
            raise RuntimeError(f"D-Bus auth failed: {resp}")
        self.sock.sendall(b"NEGOTIATE_UNIX_FD\r\n")
        fd_resp = self._readline_auth()
        self.unix_fd_enabled = fd_resp.startswith("AGREE_UNIX_FD")
        self.sock.sendall(b"BEGIN\r\n")

    def _next_serial(self) -> int:
        self._serial += 1
        return self._serial

    def _send_raw(self, raw: bytes, fds: list[int]) -> None:
        sent = 0
        # Send FDs only on the first sendmsg call
        first = True
        view = memoryview(raw)
        while sent < len(raw):
            cmsg = []
            if first and fds:
                if not self.unix_fd_enabled:
                    raise RuntimeError("UNIX FD passing not negotiated on bus")
                cmsg = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", fds))]
            try:
                n = self.sock.sendmsg([view[sent:]], cmsg)
            except BlockingIOError:
                sel = selectors.DefaultSelector()
                sel.register(self.sock.fileno(), selectors.EVENT_WRITE)
                sel.select(timeout=5.0)
                sel.close()
                continue
            if n == 0:
                raise BrokenPipeError("D-Bus socket closed on send")
            sent += n
            first = False

    def send_message(
        self,
        msg_type: int,
        headers: dict[int, Variant],
        sig: str = "",
        args: tuple[Any, ...] | list[Any] = (),
        flags: int = 0,
    ) -> int:
        serial = self._next_serial()
        body_bytes, fds = marshal_body(sig, args) if sig else (b"", [])
        hdr_list: list[tuple[int, Variant]] = list(headers.items())
        if sig:
            hdr_list.append((HDR_SIGNATURE, Variant("g", Signature(sig))))
        if fds:
            hdr_list.append((HDR_UNIX_FDS, Variant("u", len(fds))))

        hdr_buf = bytearray()
        hdr_buf.extend(struct.pack("<BBBBII", ord("l"), msg_type, flags, 1, len(body_bytes), serial))
        _marshal_one(hdr_buf, "a(yv)", hdr_list, fds)
        _pad_buf(hdr_buf, 8)
        self._send_raw(bytes(hdr_buf) + body_bytes, fds)
        return serial

    def _fill_rx(self) -> bool:
        try:
            data, ancdata, _, _ = self.sock.recvmsg(65536, socket.CMSG_SPACE(32 * 4))
        except BlockingIOError:
            return False
        if not data:
            raise EOFError("D-Bus connection closed")
        self._rx_buf.extend(data)
        for level, ctype, cdata in ancdata:
            if level == socket.SOL_SOCKET and ctype == socket.SCM_RIGHTS:
                arr = array.array("i")
                arr.frombytes(cdata[: len(cdata) - (len(cdata) % arr.itemsize)])
                self._rx_fds.extend(arr)
        return True

    def _try_pop_message(self) -> DBusMessage | None:
        if len(self._rx_buf) < 16:
            return None
        endian = "<" if self._rx_buf[0] == ord("l") else ">"
        _, msg_type, flags, _, body_len, serial = struct.unpack_from(endian + "BBBBII", self._rx_buf, 0)
        (fields_len,) = struct.unpack_from(endian + "I", self._rx_buf, 12)
        hdr_end = _align_pos(16 + fields_len, 8)
        total_len = hdr_end + body_len
        if len(self._rx_buf) < total_len:
            return None

        raw_msg = bytes(self._rx_buf[:total_len])
        del self._rx_buf[:total_len]

        # Peek header fields starting at byte 12
        fields_list, _ = _unmarshal_one(raw_msg, 12, "a(yv)", [], endian)
        headers: dict[int, Any] = {}
        for k, v in fields_list:
            headers[k] = v.value if isinstance(v, Variant) else v
        num_fds = int(headers.get(HDR_UNIX_FDS, 0))
        msg_fds = self._rx_fds[:num_fds]
        del self._rx_fds[:num_fds]
        sig = str(headers.get(HDR_SIGNATURE, ""))
        args = unmarshal_body(sig, raw_msg[hdr_end:total_len], msg_fds, endian) if sig else []
        return DBusMessage(msg_type=msg_type, flags=flags, serial=serial, headers=headers, args=args, fds=msg_fds)

    def _close_msg_fds(self, msg: DBusMessage) -> None:
        for fd in msg.fds:
            if fd >= 0:
                try:
                    os.close(fd)
                except OSError:
                    pass

    def _build_introspect_xml(self, path: str) -> str:
        lines = ['<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"',
                 ' "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">',
                 "<node>"]
        ifaces = self.objects.get(path, {})
        for iface_name, spec in sorted(ifaces.items()):
            lines.append(f'  <interface name="{xmlutil.escape(iface_name)}">')
            for mname, m in sorted(spec.methods.items()):
                lines.append(f'    <method name="{xmlutil.escape(mname)}">')
                for t in split_signatures(m.in_sig):
                    lines.append(f'      <arg type="{xmlutil.escape(t)}" direction="in"/>')
                for t in split_signatures(m.out_sig):
                    lines.append(f'      <arg type="{xmlutil.escape(t)}" direction="out"/>')
                lines.append("    </method>")
            for pname, p in sorted(spec.properties.items()):
                acc = "readwrite" if p.writable else "read"
                lines.append(f'    <property name="{xmlutil.escape(pname)}" type="{xmlutil.escape(p.sig)}" access="{acc}"/>')
            for sname, s in sorted(spec.signals.items()):
                lines.append(f'    <signal name="{xmlutil.escape(sname)}">')
                for t in split_signatures(s.sig):
                    lines.append(f'      <arg type="{xmlutil.escape(t)}"/>')
                lines.append("    </signal>")
            lines.append("  </interface>")
        prefix = "/" if path == "/" else path + "/"
        children: set[str] = set()
        for obj_path in self.objects:
            if obj_path.startswith(prefix) and obj_path != path:
                child = obj_path[len(prefix):].split("/", 1)[0]
                if child:
                    children.add(child)
        for child in sorted(children):
            lines.append(f'  <node name="{xmlutil.escape(child)}"/>')
        lines.append("</node>")
        return "\n".join(lines)

    def _handle_builtin(self, msg: DBusMessage) -> tuple[str, tuple[Any, ...]] | None:
        iface = msg.interface
        member = msg.member
        path = msg.path
        if iface == "org.freedesktop.DBus.Peer":
            if member == "Ping":
                return ("", ())
            if member == "GetMachineId":
                return ("s", ("00000000000000000000000000000000",))
        if iface == "org.freedesktop.DBus.Introspectable" and member == "Introspect":
            return ("s", (self._build_introspect_xml(path),))
        if iface == "org.freedesktop.DBus.Properties":
            if path not in self.objects:
                raise DBusError("org.freedesktop.DBus.Error.UnknownObject", path)
            if member == "Get":
                target_iface, prop = str(msg.args[0]), str(msg.args[1])
                spec = self.objects[path].get(target_iface)
                if not spec or prop not in spec.properties:
                    raise DBusError("org.freedesktop.DBus.Error.UnknownProperty", f"{target_iface}.{prop}")
                if self.on_prop_read:
                    self.on_prop_read(path, target_iface, prop)
                p = spec.properties[prop]
                return ("v", (Variant(p.sig, p.value),))
            if member == "GetAll":
                target_iface = str(msg.args[0])
                spec = self.objects[path].get(target_iface)
                if not spec:
                    raise DBusError("org.freedesktop.DBus.Error.UnknownInterface", target_iface)
                if self.on_prop_read:
                    self.on_prop_read(path, target_iface, "*")
                res = {k: Variant(p.sig, p.value) for k, p in spec.properties.items()}
                return ("a{sv}", (res,))
            if member == "Set":
                target_iface, prop, val = str(msg.args[0]), str(msg.args[1]), msg.args[2]
                spec = self.objects[path].get(target_iface)
                if not spec or prop not in spec.properties:
                    raise DBusError("org.freedesktop.DBus.Error.UnknownProperty", f"{target_iface}.{prop}")
                p = spec.properties[prop]
                if not p.writable:
                    raise DBusError("org.freedesktop.DBus.Error.PropertyReadOnly", prop)
                new_val = unwrap(val)
                if p.on_set:
                    p.on_set(new_val)
                else:
                    p.value = new_val
                return ("", ())
        return None

    def _dispatch(self, msg: DBusMessage) -> None:
        if msg.msg_type in (MSG_METHOD_RETURN, MSG_ERROR):
            rserial = msg.reply_serial
            cb = self._pending.pop(rserial, None)
            if cb is not None:
                try:
                    cb(msg)
                finally:
                    self._close_msg_fds(msg)
            else:
                self._pending_results[rserial] = msg
            return

        if msg.msg_type == MSG_SIGNAL:
            try:
                for filt, handler in list(self.signal_handlers):
                    if filt.get("interface") and filt["interface"] != msg.interface:
                        continue
                    if filt.get("member") and filt["member"] != msg.member:
                        continue
                    if filt.get("path") and filt["path"] != msg.path:
                        continue
                    handler(msg)
            finally:
                self._close_msg_fds(msg)
            return

        if msg.msg_type == MSG_METHOD_CALL:
            try:
                ifaces = self.objects.get(msg.path)
                # Built-ins run first, but if an object overrides Properties (e.g. MPRIS Position logging), check custom handler first!
                custom = ifaces.get(msg.interface) if ifaces else None
                if custom and msg.member in custom.methods:
                    mspec = custom.methods[msg.member]
                    res = mspec.handler(msg)
                    if not mspec.async_reply and not (msg.flags & 0x01):
                        if mspec.out_sig == "":
                            out_args: tuple[Any, ...] = ()
                        elif isinstance(res, tuple) and len(split_signatures(mspec.out_sig)) > 1:
                            out_args = res
                        elif len(split_signatures(mspec.out_sig)) == 1:
                            out_args = (res,)
                        else:
                            out_args = tuple(res)
                        self._reply(msg, mspec.out_sig, out_args)
                    return

                builtin = self._handle_builtin(msg)
                if builtin is not None:
                    if not (msg.flags & 0x01):
                        self._reply(msg, builtin[0], builtin[1])
                    return

                if not ifaces:
                    raise DBusError("org.freedesktop.DBus.Error.UnknownObject", msg.path)
                if msg.interface and msg.interface not in ifaces:
                    raise DBusError("org.freedesktop.DBus.Error.UnknownInterface", msg.interface)
                # Fallback search by member if interface omitted
                found: MethodSpec | None = None
                if not msg.interface:
                    for ispec in ifaces.values():
                        if msg.member in ispec.methods:
                            found = ispec.methods[msg.member]
                            break
                if not found:
                    raise DBusError("org.freedesktop.DBus.Error.UnknownMethod", f"{msg.interface}.{msg.member}")
                res = found.handler(msg)
                if not (msg.flags & 0x01):
                    out_args = () if found.out_sig == "" else ((res,) if len(split_signatures(found.out_sig)) == 1 else tuple(res))
                    self._reply(msg, found.out_sig, out_args)
            except DBusError as exc:
                if not (msg.flags & 0x01):
                    self._reply_error(msg, exc.error_name, exc.message)
            except Exception as exc:
                if not (msg.flags & 0x01):
                    self._reply_error(msg, "org.freedesktop.DBus.Error.Failed", str(exc))
            finally:
                self._close_msg_fds(msg)

    def _reply(self, req: DBusMessage, sig: str, args: tuple[Any, ...]) -> None:
        hdrs: dict[int, Variant] = {HDR_REPLY_SERIAL: Variant("u", req.serial)}
        if req.sender:
            hdrs[HDR_DESTINATION] = Variant("s", req.sender)
        self.send_message(MSG_METHOD_RETURN, hdrs, sig, args)

    def _reply_error(self, req: DBusMessage, error_name: str, message: str) -> None:
        hdrs: dict[int, Variant] = {
            HDR_REPLY_SERIAL: Variant("u", req.serial),
            HDR_ERROR_NAME: Variant("s", error_name),
        }
        if req.sender:
            hdrs[HDR_DESTINATION] = Variant("s", req.sender)
        self.send_message(MSG_ERROR, hdrs, "s", (message,))

    def pump(self, timeout: float = 0.02) -> None:
        for key, mask in self._selector.select(timeout=timeout):
            if key.data == "dbus":
                while self._fill_rx():
                    pass
                while True:
                    msg = self._try_pop_message()
                    if msg is None:
                        break
                    self._dispatch(msg)
            elif key.data == "extra":
                cb = self._extra_fds.get(key.fd)
                if cb:
                    cb(key.fd)

    def call_method(
        self,
        dest: str,
        path: str,
        iface: str,
        member: str,
        sig: str = "",
        args: tuple[Any, ...] | list[Any] = (),
        timeout: float = 5.0,
    ) -> list[Any]:
        hdrs: dict[int, Variant] = {
            HDR_PATH: Variant("o", ObjPath(path)),
            HDR_INTERFACE: Variant("s", iface),
            HDR_MEMBER: Variant("s", member),
            HDR_DESTINATION: Variant("s", dest),
        }
        serial = self.send_message(MSG_METHOD_CALL, hdrs, sig, args)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if serial in self._pending_results:
                reply = self._pending_results.pop(serial)
                try:
                    if reply.msg_type == MSG_ERROR:
                        err_msg = str(reply.args[0]) if reply.args else ""
                        raise DBusError(reply.error_name, err_msg)
                    return reply.args
                finally:
                    # Caller gets FD ownership only if caller requested raw FDs; otherwise keep UnixFd ints valid until used?
                    # Wait: for call_method returning plain values, don't close UnixFd if caller needs it!
                    pass
            self.pump(timeout=min(0.02, max(0.001, deadline - time.monotonic())))
        raise TimeoutError(f"D-Bus call timeout: {dest} {path} {iface}.{member}")

    def call_method_async(
        self,
        dest: str,
        path: str,
        iface: str,
        member: str,
        sig: str = "",
        args: tuple[Any, ...] | list[Any] = (),
        callback: Callable[[DBusMessage], None] | None = None,
    ) -> int:
        hdrs: dict[int, Variant] = {
            HDR_PATH: Variant("o", ObjPath(path)),
            HDR_INTERFACE: Variant("s", iface),
            HDR_MEMBER: Variant("s", member),
            HDR_DESTINATION: Variant("s", dest),
        }
        serial = self.send_message(MSG_METHOD_CALL, hdrs, sig, args)
        if callback is not None:
            self._pending[serial] = callback
        return serial

    def emit_signal(
        self,
        path: str,
        iface: str,
        member: str,
        sig: str = "",
        args: tuple[Any, ...] | list[Any] = (),
        dest: str | None = None,
    ) -> None:
        hdrs: dict[int, Variant] = {
            HDR_PATH: Variant("o", ObjPath(path)),
            HDR_INTERFACE: Variant("s", iface),
            HDR_MEMBER: Variant("s", member),
        }
        if dest:
            hdrs[HDR_DESTINATION] = Variant("s", dest)
        self.send_message(MSG_SIGNAL, hdrs, sig, args)

    def emit_properties_changed(
        self,
        path: str,
        iface: str,
        changed: dict[str, Variant],
        invalidated: list[str] | tuple[str, ...] = (),
    ) -> None:
        self.emit_signal(
            path,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            "sa{sv}as",
            (iface, changed, list(invalidated)),
        )

    def export_interface(self, path: str, spec: InterfaceSpec) -> None:
        self.objects.setdefault(path, {})[spec.name] = spec

    def hello(self) -> str:
        res = self.call_method(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
        )
        return str(res[0])

    def request_name(self, name: str, flags: int = 4) -> int:
        # flags=4 -> DBUS_NAME_FLAG_DO_NOT_QUEUE
        res = self.call_method(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            "su",
            (name, flags),
        )
        code = int(res[0])
        if code not in (1, 4):
            raise RuntimeError(f"RequestName({name}) returned code {code}")
        return code

    def name_has_owner(self, name: str) -> bool:
        res = self.call_method(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            "s",
            (name,),
        )
        return bool(res[0])

    def add_match(self, rule: str) -> None:
        self.call_method(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "AddMatch",
            "s",
            (rule,),
        )
