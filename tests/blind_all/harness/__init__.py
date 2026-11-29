"""Blind verification harness package and shared lightweight runtime helpers."""

from __future__ import annotations

import json
import os
from pathlib import Path
import signal
import threading
from typing import Any

BLIND_ROOT = Path(__file__).resolve().parent.parent
HARNESS_DIR = Path(__file__).resolve().parent
ARTIFACTS_DIR = BLIND_ROOT / "artifacts"
SCREENSHOTS_DIR = ARTIFACTS_DIR / "screenshots"
FIXTURES_DIR = HARNESS_DIR / "fixtures"
PLUGINS_DIR = HARNESS_DIR / "malicious_plugins"


def write_json_atomic(path: str | Path | None, data: Any) -> None:
    """Atomically write JSON to `path` if provided."""
    if not path:
        return
    target = Path(path)
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(f".{target.name}.{os.getpid()}.{threading.get_ident()}.tmp")
    tmp.write_text(json.dumps(data, indent=2, sort_keys=True), encoding="utf-8")
    os.replace(tmp, target)


class ControlWatcher:
    """Poll a JSON-lines or JSON command file by sequence/offset without repeating commands."""

    def __init__(self, path: str | Path | None) -> None:
        self.path = Path(path) if path else None
        self._offset = 0
        self._last_single_raw = ""

    def poll(self) -> list[dict[str, Any]]:
        if not self.path or not self.path.exists():
            return []
        try:
            raw = self.path.read_text(encoding="utf-8")
        except OSError:
            return []
        if not raw.strip():
            return []
        # Support either single JSON object overwrite or JSONL append
        stripped = raw.strip()
        if stripped.startswith("{") and stripped.endswith("}") and "\n" not in stripped:
            if stripped == self._last_single_raw:
                return []
            self._last_single_raw = stripped
            self._offset = len(raw)
            try:
                obj = json.loads(stripped)
                return [obj] if isinstance(obj, dict) else []
            except json.JSONDecodeError:
                return []
        if len(raw) < self._offset:
            self._offset = 0
        chunk = raw[self._offset :]
        self._offset = len(raw)
        cmds: list[dict[str, Any]] = []
        for line in chunk.splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
                if isinstance(obj, dict):
                    cmds.append(obj)
            except json.JSONDecodeError:
                pass
        return cmds


def install_stop_flag() -> threading.Event:
    """Register SIGTERM/SIGINT handlers setting a returned `threading.Event`."""
    stop = threading.Event()

    def _handler(_sig: int, _frame: object) -> None:
        stop.set()

    signal.signal(signal.SIGTERM, _handler)
    signal.signal(signal.SIGINT, _handler)
    return stop


__all__ = [
    "BLIND_ROOT",
    "HARNESS_DIR",
    "ARTIFACTS_DIR",
    "SCREENSHOTS_DIR",
    "FIXTURES_DIR",
    "PLUGINS_DIR",
    "write_json_atomic",
    "ControlWatcher",
    "install_stop_flag",
]
