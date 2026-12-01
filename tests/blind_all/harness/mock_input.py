#!/usr/bin/env python3
"""Host-side QEMU QMP input driver (`input-send-event`) for blind VM interaction."""

from __future__ import annotations

from contextlib import contextmanager
import json
import os
from pathlib import Path
import socket
import time
from typing import Any, Iterable, Iterator

QCODE_ALIASES: dict[str, str] = {
    "shift_l": "shift",
    "lshift": "shift",
    "ctrl_l": "ctrl",
    "lctrl": "ctrl",
    "alt_l": "alt",
    "lalt": "alt",
    "super_l": "meta_l",
    "super_r": "meta_r",
    "enter": "ret",
    "return": "ret",
    "escape": "esc",
    "space": "spc",
    " ": "spc",
    "del": "delete",
    "xf86audioplay": "audioplay",
    "xf86audionext": "audionext",
    "xf86audioprev": "audioprev",
    "xf86audiostop": "audiostop",
    "xf86audiomute": "audiomute",
    "xf86audioraisevolume": "volumeup",
    "xf86audiolowervolume": "volumedown",
}

CHAR_TO_QCODE: dict[str, tuple[str, bool]] = {
    **{c: (c, False) for c in "abcdefghijklmnopqrstuvwxyz0123456789"},
    **{c.upper(): (c, True) for c in "abcdefghijklmnopqrstuvwxyz"},
    " ": ("spc", False),
    "\n": ("ret", False),
    "\t": ("tab", False),
    "-": ("minus", False), "_": ("minus", True),
    "=": ("equal", False), "+": ("equal", True),
    "[": ("bracket_left", False), "{": ("bracket_left", True),
    "]": ("bracket_right", False), "}": ("bracket_right", True),
    ";": ("semicolon", False), ":": ("semicolon", True),
    "'": ("apostrophe", False), '"': ("apostrophe", True),
    "`": ("grave_accent", False), "~": ("grave_accent", True),
    "\\": ("backslash", False), "|": ("backslash", True),
    ",": ("comma", False), "<": ("comma", True),
    ".": ("dot", False), ">": ("dot", True),
    "/": ("slash", False), "?": ("slash", True),
    "!": ("1", True), "@": ("2", True), "#": ("3", True),
    "$": ("4", True), "%": ("5", True), "^": ("6", True),
    "&": ("7", True), "*": ("8", True), "(": ("9", True),
    ")": ("0", True),
}

VALID_QCODES = {
    "shift", "shift_r", "alt", "alt_r", "ctrl", "ctrl_r", "menu", "esc",
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "0",
    "minus", "equal", "backspace", "tab", "q", "w", "e", "r", "t", "y", "u", "i", "o", "p",
    "bracket_left", "bracket_right", "ret", "a", "s", "d", "f", "g", "h", "j", "k", "l",
    "semicolon", "apostrophe", "grave_accent", "backslash", "z", "x", "c", "v", "b", "n", "m",
    "comma", "dot", "slash", "asterisk", "spc", "caps_lock",
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
    "home", "pgup", "pgdn", "end", "left", "up", "down", "right", "insert", "delete",
    "meta_l", "meta_r", "compose", "pause", "print",
    "audioplay", "audionext", "audioprev", "audiostop", "audiomute", "volumeup", "volumedown",
}


def resolve_qcode(name: str) -> str:
    low = name.lower()
    mapped = QCODE_ALIASES.get(low, low)
    if mapped not in VALID_QCODES:
        raise ValueError(f"Unsupported QKeyCode: {name!r}")
    return mapped


class MockInput:
    """QMP `input-send-event` client targeting `$VMDIR/qmp.sock` on a 1920x1080 output."""

    def __init__(
        self,
        qmp_sock: str | Path | None = None,
        width: int = 1920,
        height: int = 1080,
        origin_x: int = 0,
        origin_y: int = 0,
    ) -> None:
        if qmp_sock is None:
            vmdir = os.environ.get("KAZE_VM_DIR") or os.path.join(
                os.environ.get("XDG_DATA_HOME", os.path.expanduser("~/.local/share")),
                "shell-bench-vm",
            )
            qmp_sock = Path(vmdir) / "qmp.sock"
        self.qmp_sock = str(qmp_sock)
        self.origin_x = origin_x
        self.origin_y = origin_y
        self.width = width
        self.height = height

    @staticmethod
    def monitor_bounds(monitors: Iterable[dict[str, Any]]) -> tuple[int, int, int, int]:
        rects: list[tuple[int, int, int, int]] = []
        for mon in monitors:
            if mon.get("disabled"):
                continue
            scale = float(mon.get("scale", 1.0) or 1.0)
            if scale <= 0:
                scale = 1.0
            raw_w = float(mon.get("width", 0))
            raw_h = float(mon.get("height", 0))
            if int(mon.get("transform", 0) or 0) % 2 == 1:
                raw_w, raw_h = raw_h, raw_w
            w = round(raw_w / scale)
            h = round(raw_h / scale)
            if w <= 0 or h <= 0:
                continue
            x = int(mon.get("x", 0))
            y = int(mon.get("y", 0))
            rects.append((x, y, x + w, y + h))
        if not rects:
            raise ValueError("No enabled monitors found")
        min_x = min(r[0] for r in rects)
        min_y = min(r[1] for r in rects)
        max_x = max(r[2] for r in rects)
        max_y = max(r[3] for r in rects)
        return min_x, min_y, max_x - min_x, max_y - min_y

    @contextmanager
    def monitor_layout(self, monitors: Iterable[dict[str, Any]]) -> Iterator[None]:
        prev = (self.origin_x, self.origin_y, self.width, self.height)
        self.origin_x, self.origin_y, self.width, self.height = self.monitor_bounds(monitors)
        try:
            yield
        finally:
            self.origin_x, self.origin_y, self.width, self.height = prev

    def _with_wire(self, fn) -> None:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
            conn.settimeout(5.0)
            conn.connect(self.qmp_sock)
            with conn.makefile("rwb") as wire:
                greeting = json.loads(wire.readline())
                if "QMP" not in greeting:
                    raise RuntimeError("Socket is not a QEMU QMP monitor")

                def invoke(name: str, **arguments: object) -> None:
                    wire.write(json.dumps({"execute": name, "arguments": arguments}).encode("utf-8") + b"\n")
                    wire.flush()
                    while True:
                        reply = json.loads(wire.readline())
                        if "error" in reply:
                            raise RuntimeError(f"QMP error: {reply['error']}")
                        if "return" in reply:
                            return

                def send(*events: dict) -> None:
                    invoke("input-send-event", events=list(events))

                invoke("qmp_capabilities")
                fn(send)

    def _abs_events(self, x: int, y: int) -> list[dict]:
        rel_x = x - self.origin_x
        rel_y = y - self.origin_y
        if not (0 <= rel_x < self.width and 0 <= rel_y < self.height):
            raise ValueError(
                f"Coordinates ({x}, {y}) outside ({self.origin_x}, {self.origin_y})+{self.width}x{self.height}"
            )
        return [
            {"type": "abs", "data": {"axis": "x", "value": round(32767 * rel_x / max(1, self.width - 1))}},
            {"type": "abs", "data": {"axis": "y", "value": round(32767 * rel_y / max(1, self.height - 1))}},
        ]

    @staticmethod
    def _key_event(qcode: str, down: bool) -> dict:
        return {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": resolve_qcode(qcode)}}}

    def key(self, qcodes: str | Iterable[str], hold_s: float = 0.06) -> None:
        seq = [qcodes] if isinstance(qcodes, str) else list(qcodes)
        resolved = [resolve_qcode(k) for k in seq]

        def run(send) -> None:
            send(*(self._key_event(k, True) for k in resolved))
            time.sleep(hold_s)
            send(*(self._key_event(k, False) for k in reversed(resolved)))

        self._with_wire(run)

    def combo(self, *qcodes: str, hold_s: float = 0.06) -> None:
        self.key(list(qcodes), hold_s=hold_s)

    def type_text(self, text: str, delay_s: float = 0.03) -> None:
        def run(send) -> None:
            for ch in text:
                if ch not in CHAR_TO_QCODE:
                    raise ValueError(f"Cannot map character {ch!r} via QMP QKeyCode")
                qcode, need_shift = CHAR_TO_QCODE[ch]
                if need_shift:
                    send(self._key_event("shift", True), self._key_event(qcode, True))
                    time.sleep(max(0.01, delay_s * 0.5))
                    send(self._key_event(qcode, False), self._key_event("shift", False))
                else:
                    send(self._key_event(qcode, True))
                    time.sleep(max(0.01, delay_s * 0.5))
                    send(self._key_event(qcode, False))
                time.sleep(delay_s)

        self._with_wire(run)

    def move(self, x: int, y: int) -> None:
        self._with_wire(lambda send: send(*self._abs_events(x, y)))

    def click(self, x: int, y: int, button: str = "left", hold_s: float = 0.08) -> None:
        if button not in ("left", "middle", "right"):
            raise ValueError(f"Unsupported button: {button}")

        def run(send) -> None:
            send(*self._abs_events(x, y))
            time.sleep(0.05)
            send({"type": "btn", "data": {"down": True, "button": button}})
            time.sleep(hold_s)
            send({"type": "btn", "data": {"down": False, "button": button}})

        self._with_wire(run)

    def drag(
        self,
        x1: int,
        y1: int,
        x2: int,
        y2: int,
        steps: int = 12,
        duration: float = 0.25,
        button: str = "left",
        modifiers: Iterable[str] = (),
    ) -> None:
        mods = [resolve_qcode(m) for m in modifiers]
        steps = max(1, int(steps))

        def run(send) -> None:
            if mods:
                send(*(self._key_event(m, True) for m in mods))
            send(*self._abs_events(x1, y1))
            time.sleep(0.05)
            send({"type": "btn", "data": {"down": True, "button": button}})
            time.sleep(0.05)
            start = time.monotonic()
            for step in range(1, steps + 1):
                ratio = step / steps
                wait = start + ratio * duration - time.monotonic()
                if wait > 0:
                    time.sleep(wait)
                cx = round(x1 + ratio * (x2 - x1))
                cy = round(y1 + ratio * (y2 - y1))
                send(*self._abs_events(cx, cy))
            time.sleep(0.03)
            send({"type": "btn", "data": {"down": False, "button": button}})
            if mods:
                send(*(self._key_event(m, False) for m in reversed(mods)))

        self._with_wire(run)

    def scroll(
        self,
        x: int,
        y: int,
        steps: int = 3,
        direction: str = "up",
        modifiers: Iterable[str] = (),
    ) -> None:
        btn = {"up": "wheel-up", "down": "wheel-down"}.get(direction)
        if not btn:
            raise ValueError(f"Unsupported scroll direction: {direction}")
        mods = [resolve_qcode(m) for m in modifiers]

        def run(send) -> None:
            if mods:
                send(*(self._key_event(m, True) for m in mods))
            send(*self._abs_events(x, y))
            time.sleep(0.04)
            for _ in range(max(1, int(steps))):
                send({"type": "btn", "data": {"down": True, "button": btn}})
                send({"type": "btn", "data": {"down": False, "button": btn}})
                time.sleep(0.03)
            if mods:
                send(*(self._key_event(m, False) for m in reversed(mods)))

        self._with_wire(run)
