#!/usr/bin/env python3
import argparse
from array import array
import asyncio
from collections import Counter, defaultdict
import csv
import errno
from itertools import cycle
import json
import math
import os
from pathlib import Path
import random
import re
import selectors
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import wave
import zlib


GUEST_OUT = Path("/tmp/kaze-brutal")
COLUMNS = (
    "ts_ms", "stage", "pid", "alive", "cpu_pct", "pss_mib", "rss_mib",
    "fd_count", "memfd_count", "threads", "vol_cs_s", "invol_cs_s",
    "layer_count", "child_procs", "start_ticks", "restarts", "socket_backlog_drops",
)
OUTCOMES = (
    "ok", "expected_backpressure", "timeout", "broken_pipe", "connection_reset", "other_err",
)
GROUPS = (
    "ping_under_storm", "cc", "launcher", "clipboard", "notify", "switcher",
    "settings", "wallpaper", "dmenu", "config_reload", "other",
)
TABS = (
    "home", "network", "bluetooth", "audio", "notifications",
)
EFFECTS = (
    "fade", "wipe", "disc", "stripes", "zoom", "honeycomb", "vortex",
    "pixel", "diamond", "golden", "melt", "crt",
)
HERD = (
    *(("panel-open", "control-center", tab) for tab in TABS),
    ("panel-toggle", "control-center"), ("panel-toggle", "launcher"),
    ("panel-open", "launcher", "/brutal sample"), ("panel-toggle", "clipboard"), ("bar-hide",),
    ("bar-show",), ("bar-toggle",), ("dock-toggle",),
    ("island-activity", "record", '{"active":true}'),
    ("island-activity", "display", '{"mode":"present","ws":1,"output":"Virtual-1"}'),
    ("island-clear", "all"), ("island-toggle",),
    ("panel-open", "switcher"), ("window-switcher", "next"), ("window-switcher", "prev"), ("panel-close",),
    ("panel-toggle", "session"), ("settings-open",), ("settings-toggle",),
    ("desktop-widgets-toggle-edit",), ("layout-next",),
    ("theme-mode-toggle",), ("notification-dnd-toggle",),
    *(("osd-show", kind) for kind in ("volume", "brightness", "keyboard-layout", "mic")),
    ("status",), ("config-reload",),
)
TOGGLES = (
    (("panel-open", "control-center", "home"), ("panel-close",)),
    (("panel-open", "launcher"), ("panel-close",)),
    (("panel-toggle", "clipboard"), ("panel-close",)),
    (("settings-open",), ("settings-close",)),
    (("panel-toggle", "session"), ("panel-close",)),
    (("panel-open", "switcher"), ("panel-close",)),
)
CLOSE = (
    ("panel-close",), ("settings-close",), ("desktop-widgets-exit",),
    ("dock-hide",), ("island-clear", "all"),
    ("notification-dnd-set", "off"), ("notification-clear-active",),
    ("clipboard-clear",), ("bar-show",),
)
PLUGIN_IDS = ("brutal/ok", "brutal/noisy")
PERSISTENT_LAYERS = {
    "kaze-bar",
    "kaze-wallpaper",
    "kaze-dock",
    "kaze-hot-corner",
    "kaze-screen-corners",
    "kaze-desktop-widgets",
}
BUILTIN_PALETTES = ("Kanagawa", "Tokyo-Night", "Catppuccin", "Dracula", "Nord")
APP_ID = "kaze-brutal-probe"
READ_LIMIT = 2 * 1024 * 1024
TICK = 0.25
QUIET_TAIL = 8
DRAIN_LIMIT = 5
STREAM_START_LIMIT = 20
SECRET_MIME = "x-kde-passwordManagerHint"
STREAMS = frozenset(("ipc", "dbus", "clipboard", "audio", "windows", "outputs", "config"))
FIXTURE_NAMES = (
    "wallpaper-0.png", "wallpaper-1.png", "tone.wav", "clipboard.txt", "clipboard-0.png", "clipboard-1.png",
)
CLOCK_TICKS = os.sysconf("SC_CLK_TCK")
REJECTION = re.compile(
    r"incomplete IPC command|IPC command too large|backend services busy|screenshot already in progress|"
    r"too many pending IPC|reader (?:byte )?limit|queue is full|\bbusy\b|backpressure|superseded|cancelled",
    re.I,
)
BACKLOG_REJECTION = re.compile(r"too many pending IPC|reader (?:byte )?limit|queue is full|backend services busy", re.I)
FAULT = re.compile(
    r"\bpanick?ed\b|\b(?:wayland .*?)?protocol error\b|\bSIG(?:ABRT|SEGV)\b|"
    r"status=(?:6/ABRT|11/SEGV)|segmentation fault|Wayland connection failed|Main process exited",
    re.I,
)
SECONDARY_CAPTURE_PROTOCOL = re.compile(
    r"ext_foreign_toplevel_image_capture_source_manager_v1|zwlr_screencopy_manager_v1|secondary Wayland screencopy",
    re.I,
)
SHELL_OR_COMPOSITOR_CORE = re.compile(r"/kaze-shell\b|/Hyprland\b", re.I)
NOTIFICATION = (
    "Ti\u1ebfng Vi\u1ec7t \u0111a d\u00f2ng\n"
    "\u65e5\u672c\u8a9e\u30c6\u30b9\u30c8\u4e2d\u6587\n"
    "\U0001f525\U0001f680\u26a1\n"
    "\u0645\u0631\u062d\u0628\u0627 \u05e9\u05dc\u05d5\u05dd"
)
HYPR_ERRORS = (OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError)
PLUGINS = {
    "brutal/ok": (
        "Brutal OK",
        'return {}\n',
    ),
    "brutal/noisy": (
        "Brutal Noisy",
        'return {}\n',
    ),
}


def run(*args, timeout=2, check=True):
    return subprocess.run(args, capture_output=True, text=True, timeout=timeout, check=check)


async def command(*args, **kwargs):
    child = asyncio.create_task(asyncio.to_thread(run, *args, **kwargs))
    try:
        return await asyncio.shield(child)
    except asyncio.CancelledError:
        await asyncio.gather(child, return_exceptions=True)
        raise


def hypr_json(*args):
    return json.loads(run("hyprctl", "-j", *args, timeout=1).stdout)


def layer_names(timeout=1):
    path = Path(os.environ["XDG_RUNTIME_DIR"]) / "hypr" / os.environ["HYPRLAND_INSTANCE_SIGNATURE"] / ".socket.sock"
    deadline = time.monotonic() + timeout
    payload = bytearray()
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
        conn.settimeout(timeout)
        conn.connect(str(path))
        conn.sendall(b"j/layers")
        conn.shutdown(socket.SHUT_WR)
        while len(payload) <= READ_LIMIT:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("Hyprland layer query timed out")
            conn.settimeout(remaining)
            chunk = conn.recv(65536)
            if not chunk:
                break
            payload.extend(chunk)
    if len(payload) > READ_LIMIT:
        raise ValueError("Hyprland layer reply exceeded the read limit")
    return sorted(
        layer["namespace"]
        for output in json.loads(payload).values()
        for level in output["levels"].values()
        for layer in level
    )


def clients():
    return hypr_json("clients")


def is_client(client, app_id):
    return client.get("mapped", True) and app_id in (client.get("class"), client.get("initialClass"))


def service():
    info = run("systemctl", "--user", "show", "kaze-shell.service",
               "-p", "MainPID", "-p", "NRestarts").stdout
    values = dict(line.split("=", 1) for line in info.splitlines())
    return int(values["MainPID"]), int(values["NRestarts"])


def stat_fields(path):
    return (path / "stat").read_text(errors="surrogateescape").rsplit(")", 1)[1].split()


def child_count(proc, pid):
    count = 0
    for candidate in proc.iterdir():
        if candidate.name.isdecimal():
            try:
                count += int(stat_fields(candidate)[1]) == pid
            except (FileNotFoundError, ProcessLookupError):
                continue
    return count


def ipc_connections(path):
    count = 0
    name = str(path)
    with Path("/proc/net/unix").open(errors="surrogateescape") as stream:
        for line in stream:
            fields = line.rstrip("\n").split(maxsplit=7)
            if len(fields) == 8 and fields[5] in {"02", "03"} and fields[7] == name:
                count += 1
    return count


def proc_metrics(pid):
    path = Path("/proc") / str(pid)
    fields = stat_fields(path)
    if fields[0] == "Z":
        raise ProcessLookupError(f"daemon {pid} is a zombie")
    memory = (path / "smaps_rollup").read_text().splitlines()
    size = {line.split()[0]: int(line.split()[1]) / 1024
            for line in memory if line.startswith(("Pss:", "Rss:"))}
    fd_count = memfds = capture_memfds = 0
    for fd in (path / "fd").iterdir():
        try:
            destination = os.readlink(fd)
        except (FileNotFoundError, ProcessLookupError):
            continue
        fd_count += 1
        memfds += destination.startswith(("/memfd:", "memfd:"))
        capture_memfds += destination.startswith(("/memfd:kaze-screencopy", "memfd:kaze-screencopy"))

    switches = {}
    capture_threads = 0
    for task in (path / "task").iterdir():
        try:
            status = (task / "status").read_text()
            identity = (task.name, int(stat_fields(task)[19]))
        except (FileNotFoundError, ProcessLookupError):
            continue
        capture_threads += status.splitlines()[0].split()[-1] == "kaze-screencopy"
        counts = {line.split(":")[0]: int(line.split()[-1]) for line in status.splitlines()
                  if line.startswith(("voluntary_ctxt_switches:", "nonvoluntary_ctxt_switches:"))}
        switches[identity] = (counts["voluntary_ctxt_switches"], counts["nonvoluntary_ctxt_switches"])
    return {
        "pid": pid, "start_ticks": int(fields[19]), "cpu_ticks": int(fields[11]) + int(fields[12]),
        "pss_mib": size["Pss:"], "rss_mib": size["Rss:"], "fd_count": fd_count,
        "memfd_count": memfds, "threads": int(fields[17]),
        "child_procs": child_count(path.parent, pid), "switches": switches,
        "screencopy_memfds": capture_memfds, "screencopy_threads": capture_threads,
    }


def switch_rates(old, new, before, elapsed):
    if (len(old["switches"]) != old["threads"] or len(new["switches"]) != new["threads"]
            or old["switches"].keys() - new["switches"].keys()):
        return {}
    total = [0, 0]
    for task, counts in new["switches"].items():
        prior = old["switches"].get(task)
        if prior is None:
            if task[1] < int(before * CLOCK_TICKS):
                return {}
            prior = (0, 0)
        for index, (current, previous) in enumerate(zip(counts, prior)):
            if current < previous:
                return {}
            total[index] += current - previous
    return {"vol_cs_s": total[0] / elapsed, "invol_cs_s": total[1] / elapsed}


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def schedule(quick):
    durations = (20, 20, 15) if quick else (180, 240, 180)
    cycles, load, settle = (2, 15, 15) if quick else (5, 45, 15)
    return [
        *((f"stage{i}", duration, workers, stalls, 0) for i, (duration, workers, stalls) in
          enumerate(zip(durations, (64, 128, 256), (16, 16, 32)), 1)),
        *((f"stage4_{i}", load, 128, 16, settle) for i in range(1, cycles + 1)),
    ]


def snapshot():
    pid, restarts = service()
    if not pid:
        raise RuntimeError("kaze-shell.service has no MainPID")
    metrics = proc_metrics(pid)
    metrics.pop("switches")
    return dict(metrics, restarts=restarts, when=time.monotonic())


class Telemetry:
    def __init__(self, out, baseline, drops, *, append=False):
        self.out = out
        self.baseline = baseline
        self.drops = drops
        self.stop = threading.Event()
        self.stage = "setup"
        self.errors = set()
        self.samples = []
        self.append = append
        self.worker = threading.Thread(target=self.sample, name="brutal-telemetry")

    def __enter__(self):
        self.worker.start()
        return self

    def __exit__(self, *exc):
        self.stop.set()
        self.worker.join()

    def sample(self):
        due = time.monotonic()
        previous = None
        last_drops = 0
        try:
            path = self.out / "telemetry.csv"
            with path.open("a" if self.append else "w", newline="", encoding="ascii") as stream:
                writer = csv.DictWriter(stream, COLUMNS)
                if not self.append or stream.tell() == 0:
                    writer.writeheader()
                while True:
                    now = time.monotonic()
                    count = self.drops()
                    stopped = self.stop.is_set()
                    if stopped and count == last_drops:
                        break
                    row = {
                        "ts_ms": round(1000 * (now - self.baseline["when"])),
                        "stage": self.stage, "pid": 0, "alive": 0,
                        "socket_backlog_drops": count - last_drops,
                    }
                    last_drops = count
                    interval_start = now
                    try:
                        pid, restarts = service()
                        row.update(pid=pid, restarts=restarts)
                        if not pid:
                            raise ProcessLookupError("service has no MainPID")
                        metrics = proc_metrics(pid)
                        row["alive"] = 1
                        row.update({key: metrics[key] for key in COLUMNS if key in metrics})
                        if previous:
                            before, old = previous
                            if (old["pid"], old["start_ticks"]) == (pid, metrics["start_ticks"]):
                                elapsed = now - before
                                interval_start = before
                                ticks = metrics["cpu_ticks"] - old["cpu_ticks"]
                                row["cpu_pct"] = 100 * ticks / CLOCK_TICKS / elapsed
                                row.update(switch_rates(old, metrics, before, elapsed))
                        previous = (now, metrics)
                    except (FileNotFoundError, ProcessLookupError):
                        previous = None
                    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as exc:
                        self.errors.add(f"/proc telemetry: {exc}")
                        previous = None
                    try:
                        row["layer_count"] = len(layer_names(timeout=.05))
                    except (ValueError, KeyError, OSError):
                        pass
                    self.samples.append((now, interval_start, row))
                    writer.writerow({key: round(value, 6) if isinstance(value, float) else value
                                     for key, value in row.items()})
                    stream.flush()
                    if stopped:
                        break
                    due += TICK
                    current = time.monotonic()
                    if due < current:
                        due += math.ceil((current - due) / TICK) * TICK
                    self.stop.wait(max(0, due - current))
        except Exception as exc:
            self.errors.add(f"telemetry writer: {exc}")

    def rates(self, stage, start, end):
        samples = [
            (now - before, row) for now, before, row in self.samples.copy()
            if before >= start and now <= end and row["stage"] == stage
        ]
        rates = {}
        for name in ("cpu_pct", "vol_cs_s", "invol_cs_s"):
            seconds = total = 0
            for dt, row in samples:
                if name in row:
                    seconds += dt
                    total += dt * row[name]
            rates[name] = total / seconds if seconds else None
            if name == "cpu_pct":
                rates["sampled_seconds"] = seconds
            elif name == "vol_cs_s":
                rates["cs_sampled_seconds"] = seconds
        return rates


def request(cmd, *args):
    wire_cmd = "status" if cmd == "ping" else cmd
    return " ".join((wire_cmd, *(str(arg) for arg in args))).encode("utf-8")


def response_indicates_error(text):
    if text.startswith("error:"):
        return True
    try:
        value = json.loads(text)
    except ValueError:
        return False
    return isinstance(value, dict) and (
        value.get("ok") is False
        or value.get("error") is not None
        or value.get("status") == "error"
    )


def group_for(cmd):
    if cmd in {"panel-open", "panel-toggle", "panel-close"}:
        return "cc"
    if cmd == "window-switcher":
        return "switcher"
    if cmd.startswith("notification-"):
        return "notify"
    if cmd.startswith(("config-", "color-scheme-", "theme-", "layout-", "plugins")):
        return "config_reload"
    prefix = cmd.partition("-")[0]
    if prefix in {"cc", "launcher", "clipboard", "notify", "switcher", "settings", "wallpaper", "dmenu"}:
        return prefix
    return "other"


def classify_exception(exc):
    if isinstance(exc, TimeoutError) or getattr(exc, "errno", None) == errno.ETIMEDOUT:
        return "timeout"
    if isinstance(exc, BrokenPipeError):
        return "broken_pipe"
    if isinstance(exc, ConnectionResetError):
        return "connection_reset"
    if getattr(exc, "errno", None) in {errno.EAGAIN, errno.ENOBUFS}:
        return "expected_backpressure"
    return "other_err"


class IPC:
    def __init__(self):
        display = os.environ.get("WAYLAND_DISPLAY") or "wayland-0"
        runtime = Path(os.environ["XDG_RUNTIME_DIR"])
        self.path = runtime / f"kaze-{display}.sock"
        self.dmenu_path = runtime / f"kaze-dmenu-{display}.sock"
        self.latencies = {name: array("d") for name in GROUPS}
        self.counts = defaultdict(Counter)
        self.errors = defaultdict(lambda: defaultdict(Counter))
        self.drops = 0
        self.active_stage = None
        self.command_counts = defaultdict(Counter)

    def record(self, stage, cmd, group, started, outcome, detail, measured, dropped=False):
        self.drops += dropped
        self.command_counts[stage][cmd] += 1
        if measured:
            self.latencies[group].append((time.monotonic() - started) * 1000)
            self.counts[group][outcome] += 1
            if outcome != "ok":
                self.errors[group][outcome][detail] += 1

    async def frame(self, stage, cmd, frame, *, group=None, timeout=1.25, hold=0):
        started = time.monotonic()
        measured = stage == self.active_stage
        writer = None
        conn = None
        reply = None
        connected = False
        dropped = False
        detail = ""
        try:
            async with asyncio.timeout(timeout):
                conn = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                conn.setblocking(False)
                conn.connect(str(self.path))
                connected = True
                reader, writer = await asyncio.open_unix_connection(sock=conn, limit=READ_LIMIT)
                conn = None
                writer.write(frame)
                if hold:
                    await asyncio.sleep(hold)
                else:
                    writer.write_eof()
                raw = await reader.read(READ_LIMIT + 1)
                if len(raw) > READ_LIMIT:
                    raise ValueError("IPC reply exceeded read limit")
                if not raw and cmd != "clipboard-text":
                    raise BrokenPipeError("daemon closed IPC without a complete reply")
                text = raw.decode("utf-8")
                if response_indicates_error(text):
                    detail = text.removeprefix("error:").strip()
                    reply = {"ok": False, "message": detail}
                    if REJECTION.search(detail) or (hold and "incomplete IPC command" in detail):
                        outcome = "expected_backpressure"
                        dropped = bool(BACKLOG_REJECTION.search(detail))
                    else:
                        outcome = "other_err"
                elif cmd in ("status", "ping"):
                    parsed = json.loads(text)
                    if not isinstance(parsed, dict):
                        raise ValueError("invalid IPC status reply")
                    reply = {"ok": True, "data": parsed}
                    outcome = "ok"
                else:
                    reply = {"ok": True, "data": text.strip()}
                    outcome = "ok"
        except asyncio.CancelledError:
            self.record(stage, cmd, group or group_for(cmd), started, "other_err", "client interrupted", measured)
            raise
        except (OSError, ValueError) as exc:
            outcome = classify_exception(exc)
            detail = str(exc) or type(exc).__name__
            dropped = not connected and getattr(exc, "errno", None) == errno.EAGAIN
        finally:
            if writer:
                writer.transport.abort()
            if conn:
                conn.close()
        self.record(stage, cmd, group or group_for(cmd), started, outcome, detail, measured, dropped)
        return outcome, reply

    async def dmenu_frame(self, stage, frame, *, timeout=5):
        started = time.monotonic()
        measured = stage == self.active_stage
        writer = None
        conn = None
        reply = None
        connected = False
        dropped = False
        detail = ""
        try:
            async with asyncio.timeout(timeout):
                conn = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                conn.setblocking(False)
                conn.connect(str(self.dmenu_path))
                connected = True
                reader, writer = await asyncio.open_unix_connection(sock=conn, limit=READ_LIMIT)
                conn = None
                writer.write(frame)
                writer.write_eof()
                raw = await reader.read(READ_LIMIT + 1)
                if raw:
                    reply = {"ok": True, "data": raw.decode("utf-8", errors="replace").strip()}
                    outcome = "ok"
                else:
                    reply = {"ok": False, "message": "cancelled"}
                    outcome = "expected_backpressure"
                    detail = "cancelled"
        except asyncio.CancelledError:
            self.record(stage, "dmenu", "dmenu", started, "other_err", "client interrupted", measured)
            raise
        except (OSError, ValueError) as exc:
            if connected and isinstance(exc, BrokenPipeError) and exc.errno == errno.EPIPE:
                outcome = "expected_backpressure"
            else:
                outcome = classify_exception(exc)
            detail = str(exc) or type(exc).__name__
            dropped = not connected and getattr(exc, "errno", None) == errno.EAGAIN
        finally:
            if writer:
                writer.transport.abort()
            if conn:
                conn.close()
        self.record(stage, "dmenu", "dmenu", started, outcome, detail, measured, dropped)
        return outcome, reply

    async def call(self, stage, cmd, *args, **kwargs):
        return await self.frame(stage, cmd, request(cmd, *args), **kwargs)

    def summary(self):
        result = {}
        for name in GROUPS:
            values = sorted(self.latencies[name])
            n = len(values)
            percentiles = {label: values[math.ceil(n * pct) - 1] if n else None
                           for label, pct in (("p50", .5), ("p95", .95), ("p99", .99),
                                              ("p99.9", .999), ("max", 1))}
            result[name] = {
                "count": n, "latency_ms": percentiles,
                "outcomes": {status: self.counts[name][status] for status in OUTCOMES},
                "errors": self.errors[name],
            }
        return result


def png(path, width, height, row, level=1):
    def chunk(tag, data):
        return (struct.pack("!I", len(data)) + tag + data +
                struct.pack("!I", zlib.crc32(data, zlib.crc32(tag))))

    compressor = zlib.compressobj(level)
    image = bytearray()
    for y in range(height):
        image.extend(compressor.compress(b"\0" + row(y)))
    image.extend(compressor.flush())
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n" +
        chunk(b"IHDR", struct.pack("!IIBBBBB", width, height, 8, 2, 0, 0, 0)) +
        chunk(b"IDAT", image) + chunk(b"IEND", b"")
    )


def fixtures(out, seed):
    rng = random.Random(seed)
    wall_a, wall_b, tone, clip_text, clip_a, clip_b = (out / name for name in FIXTURE_NAMES)
    walls = (wall_a, wall_b)
    for index, path in enumerate(walls):
        bands = [
            b"".join(bytes((red, green, blue)) * 120 for red, green, blue in
                     ((rng.randrange(30, 190), rng.randrange(35, 220), rng.randrange(40, 230))
                      for _ in range(32)))
            for _ in range(18)
        ]
        png(path, 3840, 2160, lambda y: bands[(y // 120 + index) % len(bands)])

    with wave.open(str(tone), "wb") as stream:
        stream.setparams((1, 2, 48000, 0, "NONE", "not compressed"))
        stream.writeframes(b"".join(struct.pack("<h", int(10000 * math.sin(2 * math.pi * 440 * i / 48000)))
                                    for i in range(48000)))

    clip_text.write_bytes((b"Brutal concurrent clipboard selection\n" * 6000)[:200 * 1024])
    clips = (clip_a, clip_b)
    for path, side in zip(clips, (440, 620)):
        png(path, side, side, lambda y: rng.randbytes(side * 3), level=0)
    return walls, tone, clip_text, clips


def dmenu_frames():
    frames = []
    for number in range(8):
        payload = "\n".join(f"{number}-{line:05d} " + "benchmark candidate " * 5
                            for line in range(10000))
        frame = (f"Brutal {number}\n" + payload).encode("utf-8")
        if not 512 * 1024 <= len(frame) < READ_LIMIT:
            raise RuntimeError("dmenu frame is outside the benchmark size range")
        frames.append(frame)
    return frames


def atomic_write(path, data, mode=0o600):
    path.parent.mkdir(parents=True, exist_ok=True)
    handle, name = tempfile.mkstemp(prefix=f".{path.name}.brutal-", dir=path.parent)
    try:
        with os.fdopen(handle, "wb") as stream:
            stream.write(data)
            os.fchmod(stream.fileno(), mode)
        os.replace(name, path)
    finally:
        Path(name).unlink(missing_ok=True)


class SavedFile:
    def __init__(self, path):
        self.path = path
        self.link = os.readlink(path) if path.is_symlink() else None
        self.data = path.read_bytes() if path.exists() else None
        self.mode = path.stat().st_mode & 0o777 if path.exists() else 0o600

    def restore(self):
        if self.link is not None:
            self.path.unlink(missing_ok=True)
            self.path.symlink_to(self.link)
        elif self.data is None:
            self.path.unlink(missing_ok=True)
        else:
            atomic_write(self.path, self.data, self.mode)


def visualizer_config(data):
    contents = data.decode("utf-8")
    match = re.search(r"(?m)^\[control_center\.media\][ \t]*(?:#[^\n]*)?$", contents)
    if not match:
        result = contents + "\n[control_center.media]\nshow_visualizer = true\n"
    else:
        following = re.search(r"(?m)^\s*\[", contents[match.end():])
        end = match.end() + following.start() if following else len(contents)
        section = contents[match.end():end]
        vis = re.compile(r"(?m)^[ \t]*show_visualizer[ \t]*=.*$")
        if vis.search(section):
            section = vis.sub("show_visualizer = true", section, count=1)
        else:
            section = "\nshow_visualizer = true" + section
        result = contents[:match.end()] + section + contents[end:]
    tomllib.loads(result)
    return result.encode("utf-8")


def dbus_fixtures(rate, ready):
    import dbus
    import dbus.mainloop.glib
    import dbus.service
    from gi.repository import GLib

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus(private=True)
    player_iface = "org.mpris.MediaPlayer2.Player"
    props_iface = "org.freedesktop.DBus.Properties"
    tray_iface = "org.kde.StatusNotifierItem"
    menu_iface = "com.canonical.dbusmenu"
    watcher_iface = "org.kde.StatusNotifierWatcher"
    notifications_iface = "org.freedesktop.Notifications"

    class Properties(dbus.service.Object):
        @dbus.service.method(props_iface, in_signature="ss", out_signature="v")
        def Get(self, iface, prop):
            return self.props[iface][prop]

        @dbus.service.method(props_iface, in_signature="s", out_signature="a{sv}")
        def GetAll(self, iface):
            return self.props.get(iface, {})

        @dbus.service.signal(props_iface, signature="sa{sv}as")
        def PropertiesChanged(self, iface, changed, invalidated):
            pass

    class Player(Properties):
        def __init__(self):
            super().__init__(bus, "/org/mpris/MediaPlayer2")
            self.step = 0
            self.props = {
                "org.mpris.MediaPlayer2": {"Identity": "Brutal media"},
                player_iface: {"Rate": dbus.Double(1), "CanSeek": dbus.Boolean(True),
                               "CanControl": dbus.Boolean(True)},
            }
            self.advance()

        def advance(self):
            self.step += 1
            track = self.step // 5
            changed = {
                "PlaybackStatus": "Paused" if track % 3 == 2 else "Playing",
                "Position": dbus.Int64(self.step * 100000),
                "Metadata": dbus.Dictionary({
                    "mpris:trackid": dbus.ObjectPath(f"/track/brutal{track}"),
                    "mpris:length": dbus.Int64(180000000),
                    "xesam:title": f"Brutal track {track}",
                    "xesam:artist": dbus.Array(["Benchmark"], signature="s"),
                }, signature="sv"),
            }
            self.props[player_iface].update(changed)
            self.PropertiesChanged(player_iface, changed, [])
            return True

        @dbus.service.method(player_iface)
        def PlayPause(self):
            self.advance()

        @dbus.service.method(player_iface)
        def Next(self):
            self.advance()

        @dbus.service.method(player_iface)
        def Previous(self):
            self.advance()

        @dbus.service.method(player_iface, in_signature="ox")
        def SetPosition(self, track, position):
            self.advance()

    class Item(Properties):
        def __init__(self, connection):
            super().__init__(connection, "/StatusNotifierItem")
            pixel = dbus.Struct((dbus.Int32(16), dbus.Int32(16),
                                 dbus.ByteArray(b"\xff\x64\x86\xc8" * 256)), signature="iiay")
            self.props = {tray_iface: {
                "Id": "brutal-tray", "Category": "ApplicationStatus", "Title": "Brutal tray",
                "Status": "Active", "IconName": "", "IconThemePath": "",
                "Menu": dbus.ObjectPath("/Menu"), "ItemIsMenu": dbus.Boolean(True),
                "IconPixmap": dbus.Array([pixel], signature="(iiay)"),
            }}

    class Menu(dbus.service.Object):
        def __init__(self, connection):
            super().__init__(connection, "/Menu")

        @dbus.service.method(menu_iface, in_signature="iias", out_signature="u(ia{sv}av)")
        def GetLayout(self, parent, depth, properties):
            item_props = dbus.Dictionary({
                "visible": dbus.Boolean(True),
                "enabled": dbus.Boolean(True),
                "label": dbus.String("Brutal item"),
            }, signature="sv")
            item = dbus.Struct((dbus.Int32(1), item_props, dbus.Array([], signature="v")), signature="ia{sv}av")
            root_props = dbus.Dictionary({"children-display": dbus.String("submenu")}, signature="sv")
            root = dbus.Struct((dbus.Int32(0), root_props, dbus.Array([item], signature="v")), signature="ia{sv}av")
            return dbus.UInt32(1), root

        @dbus.service.method(menu_iface, in_signature="i", out_signature="b")
        def AboutToShow(self, item):
            return False

        @dbus.service.method(menu_iface, in_signature="isvu")
        def Event(self, item, name, value, timestamp):
            pass

    counts = Counter()
    errors = defaultdict(Counter)
    tray_connection = None
    tray_objects = ()
    ids = [0] * 8
    sequence = 0
    notification_owner = None
    owner_epoch = 0

    def owner_changed(owner):
        nonlocal notification_owner, owner_epoch
        if owner != notification_owner:
            notification_owner = owner
            owner_epoch += 1
            ids[:] = [0] * len(ids)

    owner_watch = bus.watch_name_owner(notifications_iface, owner_changed)

    def remember(kind, error):
        counts[f"{kind}_error"] += 1
        name = error.get_dbus_name() if isinstance(error, dbus.DBusException) else None
        errors[kind][name or type(error).__name__] += 1

    def tray_churn():
        nonlocal tray_connection, tray_objects
        if tray_connection is not None:
            for obj in tray_objects:
                obj.remove_from_connection()
            tray_connection.close()
            tray_connection, tray_objects = None, ()
            counts["sni_unregistered"] += 1
            GLib.timeout_add(350, tray_churn)
        else:
            try:
                tray_connection = dbus.SessionBus(private=True)
                tray_objects = (Item(tray_connection), Menu(tray_connection))
                owner = bus.get_name_owner(watcher_iface)

                def registered():
                    counts["sni_registered"] += 1

                tray_connection.call_async(
                    owner, "/StatusNotifierWatcher", watcher_iface, "RegisterStatusNotifierItem",
                    "s", ("/StatusNotifierItem",), registered,
                    lambda error: remember("sni", error), timeout=.8,
                )
            except dbus.DBusException as exc:
                remember("sni", exc)
            GLib.timeout_add(1800, tray_churn)
        return False

    def notify():
        nonlocal sequence
        sequence += 1
        slot = sequence % len(ids)
        epoch = owner_epoch
        replace = ids[slot] if sequence % 5 else 0
        arguments = (
            "Brutal", dbus.UInt32(replace), "", f"Overload {sequence}", NOTIFICATION, [],
            {"urgency": dbus.Byte(2 if sequence % 4 == 0 else 1)}, dbus.Int32(1600),
        )

        def replied(notification_id):
            if epoch == owner_epoch:
                ids[slot] = notification_id
            counts["notify_ok"] += 1

        counts["notify_sent"] += 1
        try:
            bus.call_async(notifications_iface, "/org/freedesktop/Notifications",
                           notifications_iface, "Notify", "susssasa{sv}i", arguments, replied,
                           lambda error: remember("notify", error), timeout=.8)
        except dbus.DBusException as error:
            remember("notify", error)
        return True

    name = dbus.service.BusName("org.mpris.MediaPlayer2.kaze_brutal", bus)
    player = Player()
    loop = GLib.MainLoop()
    last_reply = last_update = 0

    def stop():
        loop.quit()
        return False

    def announce_ready():
        nonlocal last_reply, last_update
        if player.step > last_update and counts["notify_ok"] > last_reply and counts["sni_registered"]:
            ready.touch()
            last_reply, last_update = counts["notify_ok"], player.step
        return True

    GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGTERM, stop)
    GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGINT, stop)
    GLib.timeout_add(100, player.advance)
    GLib.timeout_add(round(1000 / rate), notify)
    GLib.timeout_add(250, announce_ready)
    tray_churn()
    try:
        loop.run()
    finally:
        counts["mpris_updates"] = player.step
        if tray_connection is not None:
            tray_connection.close()
        player.remove_from_connection()
        del name
        owner_watch.cancel()
        bus.close()
        print(json.dumps({"counts": dict(counts), "errors": errors}), flush=True)


def runtime_monitors_path():
    runtime = os.environ.get("XDG_RUNTIME_DIR", "")
    return Path(runtime) / "kaze" / "monitors.lua" if runtime.startswith("/") else None


def monitor_rule(scale):
    rule = (
        f'hl.monitor({{ output = "Virtual-1", mode = "1920x1080", '
        f'position = "0x0", scale = {scale} }})'
    )
    path = runtime_monitors_path()
    if path is not None:
        atomic_write(path, (rule + "\n").encode("utf-8"))
    hypr_action("eval", rule)


def hypr_action(*args):
    result = run("hyprctl", *args, timeout=1)
    output = result.stdout.strip()
    if output != "ok":
        raise RuntimeError(f"hyprctl {' '.join(args)}: {output or result.stderr.strip() or 'empty reply'}")
    return output


def window_move(address, x, y):
    window = json.dumps(f"address:{address}")
    hypr_action("eval",
                f'hl.dispatch(hl.dsp.window.float({{window = {window}, action = "on"}})); '
                f"hl.dispatch(hl.dsp.window.move({{ x = {x}, y = {y}, relative = false, window = {window} }}))")


def window_fullscreen(address):
    window = json.dumps(f"address:{address}")
    hypr_action("eval",
                f'hl.dispatch(hl.dsp.window.fullscreen({{ mode = "fullscreen", window = {window} }}))')


def output_state():
    return {monitor["name"]: monitor for monitor in hypr_json("monitors", "all")}


def restore_outputs():
    path = runtime_monitors_path()
    if path is not None:
        path.unlink(missing_ok=True)
    if "Virtual-2" in output_state():
        hypr_action("output", "remove", "Virtual-2")
    hypr_action("eval", 'hl.monitor({ output = "Virtual-1", mode = "1920x1080", position = "0x0", scale = 1.0 })')


def persistent_layer(name):
    return (
        not name.startswith("kaze-")
        or name.split(":", 1)[0] in PERSISTENT_LAYERS
    )


def exact_state(baseline):
    layers = layer_names()
    allowed = baseline.get("layers", [name for name in layers if persistent_layer(name)])
    remaining = Counter(layers) - Counter(allowed)
    overlays = sorted(remaining.elements())
    windows = clients()
    overlays.extend("kaze-settings" for client in windows if is_client(client, "kaze-settings"))
    monitor = output_state()
    pid1 = monitor.get("Virtual-1", {})
    geometry = (set(monitor) == {"Virtual-1"} and pid1.get("width") == 1920
                and pid1.get("height") == 1080 and abs(pid1.get("scale", 0) - 1) < .01
                and pid1.get("x") == pid1.get("y") == 0)
    return {
        "layers": layers, "zombie_layers": overlays, "geometry_restored": geometry,
        "fixture_windows": sum(is_client(client, APP_ID) for client in windows),
        "baseline_layers_restored": sorted(layers) == sorted(allowed),
    }


def start_process(*args, **kwargs):
    options = {"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL,
               "stderr": subprocess.DEVNULL, "start_new_session": True}
    options.update(kwargs)
    return subprocess.Popen(args, **options)


def stop_processes(processes, *, group=False, kill=False):
    processes = list(processes)
    for process in processes:
        if process.poll() is None:
            sig = signal.SIGKILL if kill else signal.SIGTERM
            try:
                if group:
                    os.killpg(process.pid, sig)
                else:
                    process.send_signal(sig)
            except ProcessLookupError:
                pass
    end = time.monotonic() + .5
    for process in processes:
        try:
            process.wait(timeout=max(.01, end - time.monotonic()))
        except subprocess.TimeoutExpired:
            try:
                if group:
                    os.killpg(process.pid, signal.SIGKILL)
                else:
                    process.kill()
            except ProcessLookupError:
                pass
            process.wait(timeout=1)


def marker(action, stage):
    print(f"@@BRUTAL_QMP:{action}:{stage}", flush=True)


class GuestSync:
    def __init__(self, stop):
        self.acks = asyncio.Queue(maxsize=1)
        self.stop = stop
        self.closed = False

    async def watch(self, reader):
        reason = "host acknowledgment channel closed"
        try:
            while line := await reader.readline():
                if not line.endswith(b"\n"):
                    raise ValueError("unterminated QMP acknowledgment")
                self.acks.put_nowait(line.rstrip(b"\r\n"))
        except (OSError, ValueError, asyncio.QueueFull) as exc:
            reason = f"invalid QMP acknowledgment channel: {type(exc).__name__}: {exc}"
        self.closed = True
        self.stop(reason)

    async def phase(self, action, stage):
        if self.closed and action != "OFF":
            raise RuntimeError("host acknowledgment channel closed")
        marker(action, stage)
        if self.closed:
            return
        try:
            response = await asyncio.wait_for(self.acks.get(), timeout=5)
        except TimeoutError as exc:
            raise RuntimeError(f"missing QMP acknowledgment for {action} {stage}") from exc
        if response != f"@@BRUTAL_ACK:{action}:{stage}".encode("ascii"):
            raise RuntimeError(f"unexpected QMP acknowledgment for {action} {stage}: {response!r}")


class Benchmark:
    def __init__(self, out, baseline, seed, quick, fixture_dir, sync):
        self.out = out
        self.baseline = baseline
        self.seed = seed
        self.quick = quick
        self.fixture_dir = fixture_dir
        self.sync = sync
        self.ready = set()
        self.active_streams = set()
        self.ipc = IPC()
        self.telemetry = Telemetry(out, baseline, lambda: self.ipc.drops)
        self.errors = []
        self.settles = []
        self.active_stages = []
        self.coverage = defaultdict(Counter)
        self.installed = []
        self.enabled = []
        self.stage_name = "setup"
        self.until = 0
        self.walls, self.tone, self.clip_text, self.clips = fixtures(out, seed)
        self.dmenu_frames = dmenu_frames()
        config = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
        state = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state"))
        self.config = SavedFile(config / "kaze-shell/config.toml")
        self.settings = SavedFile(state / "kaze-shell/settings.toml")
        self.layout = SavedFile(state / "kaze-shell/state.toml")
        self.visualizer = visualizer_config(self.config.data or b"")
        self.config_dirty = False
        self.palettes = list(BUILTIN_PALETTES)
        self.source_added = False

    def observe(self, stream):
        self.ready.add(stream)
        if self.telemetry.stage == self.stage_name and self.running():
            self.active_streams.add(stream)

    def running(self):
        return time.monotonic() < self.until

    async def pause(self, seconds):
        await asyncio.sleep(max(0, min(seconds, self.until - time.monotonic())))

    async def periodic(self, seconds, action):
        due = time.monotonic()
        while self.running():
            await action()
            due += seconds
            now = time.monotonic()
            if now > due:
                due += math.ceil((now - due) / seconds) * seconds
            await self.pause(max(0, due - now))

    async def ipc_call(self, *args, **kwargs):
        return await self.ipc.call(self.stage_name, *args, **kwargs)

    async def expect(self, *args, **kwargs):
        outcome, reply = await self.ipc_call(*args, **kwargs)
        if outcome != "ok":
            message = reply["message"] if reply else outcome
            raise RuntimeError(f"{' '.join(args)}: {message}")
        return reply.get("data")

    async def plugin_state(self, expected):
        deadline = time.monotonic() + 4
        while True:
            raw = await self.expect("plugins-list", timeout=.5)
            plugins = {}
            for line in (raw or "").splitlines():
                parts = line.split("\t")
                if len(parts) >= 2:
                    plugins[parts[0]] = parts[1]
            actual = {plugin: plugins.get(plugin) for plugin in expected}
            if actual == expected:
                return
            if time.monotonic() >= deadline:
                raise RuntimeError(f"benchmark plugin states: expected {expected}, got {actual}")
            await asyncio.sleep(.1)

    async def prepare(self):
        if not (await command("pactl", "get-default-sink")).stdout.strip():
            raise RuntimeError("PipeWire has no default playback sink")
        atomic_write(self.config.path, self.visualizer, self.config.mode)
        self.config_dirty = True
        await self.expect("config-reload")
        if not self.installed:
            source_root = self.fixture_dir / "plugins"
            source_root.mkdir(exist_ok=True)
            for plugin, (title, code) in PLUGINS.items():
                slug = plugin.split("/", 1)[-1]
                root = source_root / slug
                root.mkdir(exist_ok=True)
                (root / "entry.luau").write_text(code, encoding="ascii")
                (root / "plugin.toml").write_text(
                    f'id = "{plugin}"\nname = "{title}"\nversion = "0.1.0"\nplugin_api = 60\n\n'
                    f'[[widget]]\nid = "main"\nentry = "entry.luau"\n',
                    encoding="ascii",
                )
                self.installed.append(plugin)
            await command("kaze-shell", "plugin", "source", "add", "brutal", "path", str(source_root), timeout=4)
            self.source_added = True
        for plugin in self.installed:
            if plugin not in self.enabled:
                self.enabled.append(plugin)
            await command("kaze-shell", "plugin", "enable", plugin, timeout=4)
        await self.plugin_state(dict.fromkeys(PLUGIN_IDS, "enabled"))

    async def herd(self, seed):
        rng = random.Random(seed)
        deck = list(HERD)
        rng.shuffle(deck)
        for cmd in cycle(deck):
            if not self.running():
                return
            await self.ipc_call(*cmd)
            await self.pause(rng.uniform(.003, .012))

    async def ping_storm(self):
        tasks = set()

        async def probe():
            outcome, _ = await self.ipc_call("ping", group="ping_under_storm", timeout=.8)
            if outcome == "ok":
                self.observe("ipc")

        async def ping():
            task = asyncio.create_task(probe())
            tasks.add(task)
            task.add_done_callback(tasks.discard)

        try:
            await self.periodic(.02, ping)
        finally:
            await asyncio.gather(*tasks)

    async def stalled(self, count):
        while self.running() and self.until - time.monotonic() >= 1.2:
            await asyncio.gather(*(
                self.ipc.frame(self.stage_name, "partial_cmd", b"status",
                               timeout=1.65, hold=1.2)
                for _ in range(count)
            ))

    async def dmenu(self):
        while self.running() and self.until - time.monotonic() > .35:
            pending = {
                asyncio.create_task(self.ipc.dmenu_frame(self.stage_name, frame, timeout=5))
                for frame in self.dmenu_frames
            }
            while pending:
                done, pending = await asyncio.wait(pending, timeout=.14)
                if self.telemetry.stage == self.stage_name and self.running():
                    for task in done:
                        outcome, reply = task.result()
                        if outcome == "ok" or (reply and reply.get("message") == "cancelled"):
                            self.coverage[self.stage_name]["dmenu_admitted"] += 1
                if pending and self.running():
                    await self.ipc_call("panel-close", timeout=.35)
            await self.pause(.04)

    async def notify_clear(self):
        async def clear():
            await self.ipc_call("notification-clear-active")
        await self.periodic(2, clear)

    async def dbus_load(self, rate):
        stage = self.stage_name
        ready = self.fixture_dir / f"{stage}-dbus.ready"
        path = self.out / f"{stage}-dbus.log"
        last_update = 0
        with path.open("w", encoding="ascii") as log:
            process = start_process(sys.executable, "-u", __file__, "--dbus-fixtures", str(rate),
                                    "--ready-file", str(ready), stdout=log, stderr=subprocess.STDOUT)
            try:
                while self.running():
                    if process.poll() is not None:
                        raise RuntimeError(f"D-Bus fixture exited with {process.returncode}; see {path.name}")
                    try:
                        update = ready.stat().st_mtime_ns
                    except FileNotFoundError:
                        update = last_update
                    if update != last_update:
                        last_update = update
                        self.observe("dbus")
                    await self.pause(.1)
            finally:
                await asyncio.to_thread(stop_processes, (process,))
        summary = json.loads(path.read_text().splitlines()[-1])
        self.coverage[stage].update(summary["counts"])

    async def clipboard(self, rate, seed):
        rng = random.Random(seed)
        processes = []
        stats = self.coverage[self.stage_name]

        def copy(mime, source):
            with source.open("rb") as data:
                processes.append(start_process("wl-copy", "--foreground", "--type", mime, stdin=data))
            stats["clipboard_writes"] += 1

        async def verify_clipboard():
            copy(SECRET_MIME, self.clip_text)
            deadline = time.monotonic() + 2
            while self.running() and time.monotonic() < deadline:
                if processes[-1].poll() is not None:
                    raise RuntimeError("wl-copy exited before offering the sensitive MIME type")
                offer = await command("wl-paste", "--list-types", timeout=1, check=False)
                if offer.returncode == 0 and SECRET_MIME in offer.stdout.splitlines():
                    stats["clipboard_sensitive_verified"] += 1
                    self.ready.add("clipboard")
                    return
                await self.pause(.04)
            if self.running():
                raise RuntimeError("wl-copy did not offer the sensitive MIME type")

        async def kill_writer():
            with tempfile.TemporaryDirectory(prefix="clipboard-", dir=self.fixture_dir) as directory:
                process = start_process("wl-copy", "--foreground", "--type", "text/plain",
                                        stdin=subprocess.PIPE, env=os.environ | {"TMPDIR": directory})
                with process.stdin:
                    try:
                        payload = b"x" * 4096
                        process.stdin.write(payload)
                        process.stdin.flush()
                        deadline = time.monotonic() + .25
                        while self.running() and time.monotonic() < deadline:
                            if any(path.stat().st_size >= len(payload)
                                   for path in Path(directory).glob("wl-copy-buffer-*/*")):
                                break
                            await self.pause(.004)
                        else:
                            return
                    finally:
                        await asyncio.to_thread(stop_processes, (process,), group=True, kill=True)
                    stats["clipboard_killed"] += process.returncode == -signal.SIGKILL

        async def select():
            nonlocal processes
            live = []
            for process in processes:
                status = process.poll()
                if status is None:
                    live.append(process)
                elif status:
                    stats["clipboard_errors"] += 1
                else:
                    self.observe("clipboard")
            processes = live
            while len(processes) >= 6:
                oldest = processes.pop(0)
                await asyncio.to_thread(stop_processes, (oldest,), group=True, kill=True)
                self.observe("clipboard")
            kind = rng.randrange(6)
            if kind == 0:
                await kill_writer()
                return
            mime, source = ("text/plain", self.clip_text)
            if kind in (1, 2):
                mime, source = ("image/png", self.clips[kind - 1])
            elif kind == 3:
                mime = SECRET_MIME
            copy(mime, source)

        try:
            await verify_clipboard()
            await self.periodic(1 / rate, select)
        finally:
            await asyncio.to_thread(stop_processes, processes, group=True)

    async def tray_menu(self):
        async def churn():
            await self.ipc_call("panel-open", "notifications", timeout=.35)
            await self.pause(.065)
            if self.running():
                await self.ipc_call("panel-close", timeout=.35)
        await self.periodic(.3, churn)

    async def audio(self):
        process = None
        stats = self.coverage[self.stage_name]
        try:
            while self.running():
                process = start_process("pw-play", str(self.tone))
                while self.running() and process.poll() is None:
                    await self.pause(.022)
                if self.running():
                    if process.returncode != 0:
                        stats["audio_errors"] += 1
                        await self.pause(.25)
                    else:
                        stats["audio_loops"] += 1
                        self.observe("audio")
        finally:
            if process is not None:
                await asyncio.to_thread(stop_processes, (process,))

    async def windows(self, seed):
        rng = random.Random(seed)
        processes = []
        sequence = 0
        stats = self.coverage[self.stage_name]

        def launch():
            nonlocal sequence
            sequence += 1
            processes.append(start_process("foot", "-a", APP_ID, "-T", f"Brutal window {sequence}",
                                           "--", "sleep", "infinity"))
            stats["windows_started"] += 1

        try:
            for _ in range(14):
                launch()
            while self.running():
                processes[:] = [process for process in processes if process.poll() is None]
                if len(processes) < 13:
                    launch()
                if len(processes) < 16 and rng.randrange(5) == 0:
                    launch()
                try:
                    current = await asyncio.to_thread(clients)
                    mapped = [client for client in current if is_client(client, APP_ID)]
                    stats["peak_mapped_windows"] = max(len(mapped), stats["peak_mapped_windows"])
                    if len(mapped) >= 12:
                        self.observe("windows")
                    if mapped and self.running():
                        address = rng.choice(mapped)["address"]
                        action = rng.randrange(3)
                        if action == 0 and len(processes) > 12:
                            victim = processes.pop(rng.randrange(len(processes)))
                            await asyncio.to_thread(stop_processes, (victim,), group=True)
                            stats["windows_closed"] += 1
                        elif action == 1:
                            target = next((client["address"] for client in mapped
                                           if client.get("fullscreen", 0) == 0), None)
                            if target is not None:
                                await asyncio.to_thread(window_move, target, rng.randrange(80, 510),
                                                        rng.randrange(80, 340))
                                stats["window_moves"] += 1
                        else:
                            await asyncio.to_thread(window_fullscreen, address)
                            stats["fullscreen_toggles"] += 1
                        if self.running():
                            await self.ipc_call(*rng.choice((("panel-open", "switcher"), ("window-switcher", "next"),
                                                            ("window-switcher", "prev"))), timeout=.45)
                except HYPR_ERRORS as exc:
                    if not stats["window_errors"]:
                        print(f"{self.stage_name} window churn: {exc}", file=sys.stderr)
                    stats["window_errors"] += 1
                await self.pause(rng.uniform(.1, .3))
        finally:
            await asyncio.to_thread(stop_processes, processes, group=True)

    async def wallpapers(self):
        sequence = cycle(enumerate(EFFECTS))

        async def apply():
            index, effect = next(sequence)
            await self.ipc_call("config-set", "wallpaper.transition", json.dumps([effect]), timeout=.35)
            if self.running():
                await self.ipc_call("wallpaper-set", str(self.walls[index % len(self.walls)]), timeout=.45)
        await self.periodic(.25, apply)

    async def outputs(self, spike, seed):
        rng = random.Random(seed)
        scale = cycle((1.25, 1.5, 2.0, 1.0))
        stats = self.coverage[self.stage_name]
        while self.running():
            try:
                monitors = await asyncio.to_thread(output_state)
                if not self.running():
                    return
                verb = ("remove", "Virtual-2") if "Virtual-2" in monitors else ("create", "headless", "Virtual-2")
                await asyncio.to_thread(hypr_action, "output", *verb)
                after = await asyncio.to_thread(output_state)
                if ("Virtual-2" in after) != (verb[0] == "create"):
                    raise RuntimeError(f"Hyprland did not {verb[0]} Virtual-2")
                stats[f"output_{verb[0]}"] += 1
            except HYPR_ERRORS as exc:
                if not stats["output_errors"]:
                    print(f"{self.stage_name} output churn: {exc}", file=sys.stderr)
                stats["output_errors"] += 1
            if self.running():
                target = next(scale)
                try:
                    await asyncio.to_thread(monitor_rule, target)
                    scale_deadline = time.monotonic() + 1.5
                    matched = False
                    while time.monotonic() < scale_deadline:
                        current = await asyncio.to_thread(output_state)
                        if abs(current.get("Virtual-1", {}).get("scale", 0) - target) < .01:
                            matched = True
                            break
                        await self.pause(.05)
                    if not matched:
                        raise RuntimeError(f"Virtual-1 scale did not change to {target}")
                    if stats["output_create"] or stats["output_remove"]:
                        self.observe("outputs")
                    stats[f"scale_{target}"] += 1
                except HYPR_ERRORS as exc:
                    if not stats["scale_errors"]:
                        print(f"{self.stage_name} scale churn: {exc}", file=sys.stderr)
                    stats["scale_errors"] += 1
            await self.pause(rng.uniform(2, 3) if spike else rng.uniform(4, 6))

    async def settings_writes(self):
        settings = cycle((
            b'[bar.default]\nthickness = 41\n[dock]\nenabled = true\npinned = ["foot"]\n[notification]\nwidth = 338\n',
            b'[bar.default]\nthickness = 45\n[dock]\nenabled = true\npinned = ["foot"]\n[notification]\nwidth = 351\n',
        ))
        stats = self.coverage[self.stage_name]

        async def write():
            atomic_write(self.settings.path, next(settings))
            stats["settings_writes"] += 1
            self.observe("config")
        await self.periodic(.22, write)

    async def themes(self):
        palettes = cycle(self.palettes)

        async def update():
            outcome, _ = await self.ipc_call("color-scheme-set", "builtin", next(palettes), timeout=2.0)
            if outcome in ("ok", "expected_backpressure"):
                self.observe("config")
            if self.running():
                await self.ipc_call("theme-mode-toggle", timeout=2.0)
        await self.periodic(.2, update)

    async def reload_plugins(self):
        plugins = cycle(("brutal/noisy", "all"))

        async def reload():
            await self.ipc_call("plugins", "reload", next(plugins), timeout=2.0)
        await self.periodic(1.7, reload)

    async def toggles(self, seed):
        rng = random.Random(seed)
        for opened, closed in cycle(TOGGLES):
            if not self.running():
                return
            opening = asyncio.create_task(self.ipc_call(*opened, timeout=.3))
            try:
                await self.pause(rng.uniform(.005, .07))
                if self.running():
                    await self.ipc_call(*closed, timeout=.3)
            finally:
                await opening

    async def special_modes(self, seed):
        rng = random.Random(seed)
        choices = cycle((("color-pick",), ("screenshot-region",)))
        for special in choices:
            if self.until - time.monotonic() < .65:
                return
            opening = asyncio.create_task(self.ipc_call(*special, timeout=.45))
            try:
                await self.pause(rng.uniform(.03, .15))
                if self.running():
                    marker("ESC", self.stage_name)
            finally:
                await opening
            await self.pause(rng.uniform(.09, .2))

    async def load(self, name, duration, workers, stalls, spike, rng, *, measure_drain=False):
        self.stage_name = name
        self.telemetry.stage = f"{name}_starting"
        self.ready.clear()
        self.active_streams.clear()
        self.until = math.inf
        started = None
        tasks = []
        drain = None
        try:
            await self.sync.phase("ON", name)
            launch = time.monotonic()
            tasks = [
                asyncio.create_task(job) for job in (
                    *(self.herd(rng.getrandbits(64)) for _ in range(workers)),
                    self.ping_storm(), self.stalled(stalls), self.dmenu(), self.notify_clear(),
                    self.dbus_load(100 if spike else 50),
                    self.clipboard(30 if spike else 20, rng.getrandbits(64)),
                    self.tray_menu(), self.audio(), self.windows(rng.getrandbits(64)),
                    self.wallpapers(), self.outputs(spike, rng.getrandbits(64)),
                    self.settings_writes(), self.themes(), self.reload_plugins(),
                    self.toggles(rng.getrandbits(64)), self.special_modes(rng.getrandbits(64)),
                )
            ]
            while STREAMS - self.ready:
                for task in tasks:
                    if task.done():
                        task.result()
                if time.monotonic() - launch >= STREAM_START_LIMIT:
                    raise RuntimeError(f"streams failed to start: {', '.join(sorted(STREAMS - self.ready))}")
                await asyncio.sleep(.02)
            print(f"==> {name}: {duration}s, {workers} IPC workers, {stalls} partial clients", flush=True)
            started = time.monotonic()
            self.until = started + duration
            self.telemetry.stage = name
            self.ipc.active_stage = name
            done, _ = await asyncio.wait(tasks, timeout=duration, return_when=asyncio.FIRST_EXCEPTION)
            for task in done:
                task.result()
        finally:
            ended = time.monotonic()
            self.until = ended
            self.telemetry.stage = f"{name}_draining"
            self.ipc.active_stage = None
            drain_task = (asyncio.create_task(self.backlog_drain(self.telemetry.stage, ended))
                          if measure_drain and started is not None else None)
            try:
                await self.sync.phase("OFF", name)
            finally:
                results = await asyncio.gather(*tasks, return_exceptions=True)
                if drain_task is not None:
                    drain = await drain_task
                for result in results:
                    if isinstance(result, Exception):
                        self.errors.append(f"{name}: {type(result).__name__}: {result}")
                if started is not None:
                    self.active_stages.append({
                        "name": name, "planned_seconds": duration, "elapsed_seconds": ended - started,
                        "ipc_workers": workers, "partial_clients": stalls,
                        "ready_streams": sorted(self.ready),
                        "active_streams": sorted(self.active_streams),
                    })
        return drain

    async def clean(self, *, final):
        self.config_dirty = True
        errors = []

        async def attempt(label, action):
            try:
                return await action()
            except Exception as exc:
                errors.append(f"{label}: {exc}")
                return None

        for plugin in self.enabled.copy():
            if await attempt(f"disable {plugin}",
                             lambda p=plugin: command("kaze-shell", "plugin", "disable", p, timeout=4)):
                self.enabled.remove(plugin)
        if final and self.source_added:
            if await attempt("remove brutal plugin source",
                             lambda: command("kaze-shell", "plugin", "source", "remove", "brutal", timeout=4)):
                self.source_added = False
                self.installed.clear()
        await attempt("reload plugins", lambda: self.expect("plugins", "reload", "all"))
        expected = dict.fromkeys(PLUGIN_IDS, None if final else "disabled")
        await attempt("verify plugins stopped", lambda: self.plugin_state(expected))
        for saved in (self.config, self.settings, self.layout):
            await attempt(str(saved.path), lambda s=saved: asyncio.to_thread(s.restore))
        await attempt("restore outputs", lambda: asyncio.to_thread(restore_outputs))
        await attempt("restore config", lambda: self.expect("config-reload"))
        info = await attempt("read overlays", lambda: self.expect("status"))
        namespaces = info.get("namespaces", ()) if isinstance(info, dict) else ()
        if "kaze-settings" in namespaces or await attempt("query settings windows", lambda: asyncio.to_thread(
                lambda: any(is_client(client, "kaze-settings") for client in clients()))):
            await attempt("close settings", lambda: self.expect("settings-close"))
        if "kaze-panel" in namespaces or "kaze-panel-shield" in namespaces:
            await attempt("close panel", lambda: self.expect("panel-close"))
        for cmd in CLOSE:
            await attempt(cmd[0], lambda c=cmd: self.expect(*c, timeout=.45))
        if any(n == "kaze-wallpaper" or n.startswith("kaze-wallpaper:") for n in self.baseline["layers"]):
            async def restore_wallpaper():
                path = self.baseline["wallpaper_path"]
                await self.expect("wallpaper-set", path, timeout=4)
                info = await self.expect("status")
                if info.get("wallpaper_path") != path:
                    raise RuntimeError("restored wallpaper differs from T0")

            await attempt("restore baseline wallpaper", restore_wallpaper)

        async def wait_for_baseline_layers():
            deadline = time.monotonic() + 4
            while True:
                layers = await asyncio.to_thread(layer_names)
                if Counter(layers) == Counter(self.baseline["layers"]):
                    return
                if time.monotonic() >= deadline:
                    return
                await asyncio.sleep(.1)

        await attempt("wait for baseline layers", wait_for_baseline_layers)
        self.errors.extend(f"{self.stage_name} cleanup {error}" for error in errors)
        self.config_dirty = bool(errors)

    async def backlog_drain(self, stage, cut):
        deadline = cut + DRAIN_LIMIT
        consecutive = 0
        while time.monotonic() < deadline:
            started = time.monotonic()
            drops = self.ipc.drops
            outcome, _ = await self.ipc.call(stage, "ping", timeout=min(.22, max(0, deadline - started)))
            ping_elapsed = time.monotonic() - started
            try:
                sockets = await asyncio.to_thread(ipc_connections, self.ipc.path)
            except (OSError, ValueError, KeyError) as exc:
                self.errors.append(f"{stage} measurement: {exc}")
                return None
            responsive = outcome == "ok" and ping_elapsed <= .1
            if responsive and sockets <= 1 and self.ipc.drops == drops:
                consecutive += 1
                now = time.monotonic()
                if consecutive == 2 and now <= deadline:
                    return now - cut
            else:
                consecutive = 0
            await asyncio.sleep(min(.12, max(0, deadline - time.monotonic())))
        return None

    async def settle(self, cycle_number, drain, seconds, final):
        name = f"settle{cycle_number}"
        self.stage_name = name
        await self.clean(final=final)
        if self.config_dirty:
            raise RuntimeError("workload cleanup failed before settle")
        self.telemetry.stage = name
        deadline = time.monotonic() + seconds
        await asyncio.sleep(seconds)
        point = {"stage": name, "drain_s": drain, "metrics": {}, "state": {}}
        point.update(self.telemetry.rates(name, deadline - QUIET_TAIL, deadline))
        try:
            point["metrics"] = await asyncio.to_thread(snapshot)
            point["state"] = await asyncio.to_thread(exact_state, self.baseline)
        except (OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError) as exc:
            self.errors.append(f"{name} state measurement: {exc}")
        self.settles.append(point)
        print(f"==> {name}: {seconds}s settle, drain {drain if drain is not None else 'unverified'}", flush=True)

    async def run(self):
        rng = random.Random(self.seed)
        plan = schedule(self.quick)
        with self.telemetry:
            try:
                for name, duration, workers, stalls, settle in plan:
                    if not self.config_dirty:
                        self.stage_name = self.telemetry.stage = f"prepare_{name}"
                        await self.prepare()
                    drain = await self.load(name, duration, workers, stalls, name == "stage3", rng,
                                            measure_drain=bool(settle))
                    if settle:
                        await self.settle(len(self.settles) + 1, drain, settle, name == plan[-1][0])
            except (Exception, asyncio.CancelledError) as exc:
                self.errors.append(f"{self.stage_name}: {type(exc).__name__}: {exc}")
            finally:
                if self.config_dirty or self.installed or self.enabled or self.source_added:
                    self.stage_name = self.telemetry.stage = "final_cleanup"
                    await self.clean(final=True)

        self.errors.extend(sorted(self.telemetry.errors))
        write_json(self.out / "ipc_stats.json", {
            "groups": self.ipc.summary(), "commands": self.ipc.command_counts,
            "total_backlog_drops": self.ipc.drops,
        })
        write_json(self.out / "workload.json", {
            "seed": self.seed, "quick": self.quick, "stages": self.active_stages,
            "settles": self.settles, "errors": self.errors,
            "coverage": self.coverage,
        })
        for error in self.errors:
            print(error, file=sys.stderr)
        return int(bool(self.errors))


class QMP:
    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        try:
            self.socket.settimeout(1.5)
            self.socket.connect(str(path))
            self.wire = self.socket.makefile("rwb")
            try:
                if "QMP" not in json.loads(self.wire.readline()):
                    raise RuntimeError("invalid QMP greeting")
                self.execute("qmp_capabilities")
            except BaseException:
                self.wire.close()
                raise
        except BaseException:
            self.socket.close()
            raise

    def close(self):
        self.wire.close()
        self.socket.close()

    def execute(self, name, **arguments):
        frame = {"execute": name, "arguments": arguments}
        self.wire.write(json.dumps(frame).encode("ascii") + b"\n")
        self.wire.flush()
        while True:
            reply = json.loads(self.wire.readline())
            if "error" in reply:
                raise RuntimeError(f"QMP {name}: {reply['error']}")
            if "return" in reply:
                return reply["return"]

    def events(self, events):
        self.execute("input-send-event", events=events)


def button(name, down):
    return {"type": "btn", "data": {"button": name, "down": down}}


def key(name, down):
    return {"type": "key", "data": {"key": {"type": "qcode", "data": name}, "down": down}}


def move(x, y):
    return [{"type": "abs", "data": {"axis": axis, "value": value}}
            for axis, value in (("x", x), ("y", y))]


class HID:
    def __init__(self, qmp, seed):
        self.qmp = qmp
        self.rng = random.Random(seed)
        self.drag = 0
        self.drag_x = 0
        self.counts = defaultdict(Counter)
        self.stage = None

    def send(self, kind, events):
        self.qmp.events(events)
        self.counts[self.stage][kind] += 1

    def escape(self, kind="escape"):
        self.send(kind, [key("esc", True), key("esc", False)])

    def release(self):
        if self.drag:
            self.send("drag_release", [button("left", False)])
            self.drag = 0

    def tick(self):
        rng = self.rng
        if self.drag:
            remaining = self.drag - 1
            self.drag_x += rng.randrange(150, 800)
            events = move(self.drag_x, rng.randrange(25500, 30500))
            if not remaining:
                events.append(button("left", False))
            self.send("drag", events)
            self.drag = remaining
            return

        action = rng.randrange(10)
        if action < 4:
            self.send("motion", move(rng.randrange(32768), rng.randrange(32768)))
        elif action < 7:
            name = rng.choice(("left", "right", "middle", "wheel-up", "wheel-down"))
            events = move(rng.randrange(1000, 29500), rng.randrange(25700, 30800))
            self.send(name, events + [button(name, True), button(name, False)])
        elif action < 9:
            name = rng.choice(("up", "down", "tab", "esc", "a", "b"))
            self.send("key", [key(name, True), key(name, False)])
        else:
            self.drag_x = rng.randrange(1000, 24500)
            self.drag = 3
            self.send("drag", move(self.drag_x, rng.randrange(25700, 30800)) + [button("left", True)])


def relay_stream(ssh, hid, log, marks, plan):
    expected = iter((action, name, duration) for name, duration, *_ in plan
                    for action in ("ON", "OFF"))
    pending = b""
    due = 0
    expires = time.monotonic() + 45
    with selectors.DefaultSelector() as selector:
        selector.register(ssh.stdout, selectors.EVENT_READ)
        while True:
            now = time.monotonic()
            if now >= expires:
                raise RuntimeError(f"guest phase timed out ({hid.stage or 'between stages'})")
            timeout = max(0, min(due if hid.stage else expires, expires) - now)
            if selector.select(timeout):
                received = os.read(ssh.stdout.fileno(), 65536)
                if not received:
                    if pending:
                        log.write(pending.decode("utf-8", errors="replace"))
                    if next(expected, None) is not None:
                        raise RuntimeError(f"guest exited before all QMP phases completed ({hid.stage or 'idle'})")
                    return
                lines = (pending + received).split(b"\n")
                pending = lines.pop()
                for raw in lines:
                    line = raw.decode("utf-8", errors="replace").rstrip("\r")
                    log.write(line + "\n")
                    if not line.startswith("@@BRUTAL_QMP:"):
                        print(line, flush=True)
                        continue
                    _, action, stage = line.split(":", 2)
                    if action == "ESC" and hid.stage == stage:
                        hid.escape()
                        continue
                    phase = next(expected, None)
                    if phase is None or phase[:2] != (action, stage):
                        raise RuntimeError(f"unexpected QMP phase marker {line}")
                    if action == "ON":
                        hid.stage = stage
                        hid.tick()
                        due = time.monotonic() + hid.rng.uniform(.010, .025)
                        expires = time.monotonic() + phase[2] + STREAM_START_LIMIT + 10
                    else:
                        hid.release()
                        hid.escape("escape_at_stop")
                        hid.send("park", move(16384, 16384))
                        hid.stage = None
                        expires = time.monotonic() + 45
                    ack = f"@@BRUTAL_ACK:{action}:{stage}\n".encode("ascii")
                    if ssh.stdin.write(ack) != len(ack):
                        raise RuntimeError(f"guest ACK pipe blocked during {action} {stage}")
                    marks.append([action, stage])
            if hid.stage and time.monotonic() >= due:
                hid.tick()
                due = time.monotonic() + hid.rng.uniform(.010, .025)


def stop_relay(signum, _frame):
    raise KeyboardInterrupt(signal.Signals(signum).name)


def relay(sock, out, seed, quick, guest_command):
    errors = []
    marks = []
    hid = qmp = ssh = None
    signal.signal(signal.SIGTERM, stop_relay)
    with (out / "guest.log").open("w", encoding="utf-8", buffering=1) as log:
        try:
            qmp = QMP(sock)
            hid = HID(qmp, seed)
            ssh = start_process(*guest_command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, bufsize=0)
            os.set_blocking(ssh.stdin.fileno(), False)
            relay_stream(ssh, hid, log, marks, schedule(quick))
            status = ssh.wait(timeout=2)
            if status:
                raise RuntimeError(f"guest SSH exited with status {status}")
        except (KeyboardInterrupt, OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as exc:
            errors.append(str(exc) or "relay interrupted")
            print(f"QMP: {errors[-1]}", file=sys.stderr)
        finally:
            if ssh is not None:
                ssh.stdin.close()
                ssh.stdin = None
            if hid is not None and hid.stage:
                try:
                    hid.release()
                except (OSError, ValueError, RuntimeError) as exc:
                    errors.append(f"release: {exc}")
            if qmp is not None:
                qmp.close()
            if ssh is not None:
                try:
                    remaining, _ = ssh.communicate(timeout=15)
                    log.write(remaining.decode("utf-8", errors="replace"))
                except subprocess.TimeoutExpired as exc:
                    errors.append("guest SSH did not exit after closing the ACK channel")
                    if exc.output:
                        log.write(exc.output.decode("utf-8", errors="replace"))
                    stop_processes((ssh,), group=True)
                finally:
                    ssh.stdout.close()
            write_json(out / "qmp.json", {
                "markers": marks, "events": hid.counts if hid else {}, "errors": errors,
            })
    return int(bool(errors))


def require_guest():
    if (os.getuid() == 0 or Path.home() != Path("/home/bench")
            or not (Path.home() / "kaze-dots/.brutal-overlay").is_file()
            or run("systemd-detect-virt", "--vm").stdout.strip() not in {"qemu", "kvm"}):
        raise RuntimeError("guest workload requires the staged Arch KVM overlay")
    GUEST_OUT.mkdir(mode=0o700, exist_ok=True)
    if GUEST_OUT.is_symlink() or GUEST_OUT.stat().st_uid != os.getuid():
        raise RuntimeError("unsafe guest artifact directory")
    runtime = os.environ["XDG_RUNTIME_DIR"]
    os.environ.setdefault("DBUS_SESSION_BUS_ADDRESS", f"unix:path={runtime}/bus")


def take_snapshot(phase):
    require_guest()
    if phase == "T0":
        data = snapshot()
        data["state"] = exact_state({})
        data["layers"] = data["state"]["layers"]
        if any(n == "kaze-wallpaper" or n.startswith("kaze-wallpaper:") for n in data["layers"]):
            wallpaper = run("kaze-shell", "msg", "wallpaper-get").stdout.rstrip("\n")
            if not wallpaper or wallpaper == "none":
                raise RuntimeError("T0 wallpaper is mapped but its source is unknown")
            data["wallpaper_path"] = wallpaper
        write_json(GUEST_OUT / "t0_baseline.json", data)
        return 0

    baseline = json.loads((GUEST_OUT / "t0_baseline.json").read_text())
    telemetry = Telemetry(GUEST_OUT, baseline, lambda: 0, append=True)
    telemetry.stage = "T2"
    with telemetry:
        start = time.monotonic()
        time.sleep(QUIET_TAIL)
        rates = telemetry.rates("T2", start, time.monotonic())
    data = snapshot()
    data["state"] = exact_state(baseline)
    data["quiet"] = rates
    data["telemetry_errors"] = sorted(telemetry.errors)
    write_json(GUEST_OUT / "t2_final.json", data)
    return int(bool(telemetry.errors))


async def run_guest(args):
    require_guest()
    baseline = json.loads((GUEST_OUT / "t0_baseline.json").read_text())
    task = asyncio.current_task()
    loop = asyncio.get_running_loop()
    stopping = False

    def stop(reason):
        nonlocal stopping
        if not stopping:
            stopping = True
            task.cancel(reason)

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        loop.add_signal_handler(sig, stop, sig.name)
    sync = GuestSync(stop)
    reader = asyncio.StreamReader()
    transport, _ = await loop.connect_read_pipe(lambda: asyncio.StreamReaderProtocol(reader), sys.stdin.buffer)
    watcher = asyncio.create_task(sync.watch(reader))
    try:
        with tempfile.TemporaryDirectory(prefix=".fixtures-", dir=GUEST_OUT) as directory:
            try:
                bench = Benchmark(GUEST_OUT, baseline, args.seed, args.quick, Path(directory), sync)
                return await bench.run()
            finally:
                for name in FIXTURE_NAMES:
                    (GUEST_OUT / name).unlink(missing_ok=True)
    finally:
        watcher.cancel()
        await asyncio.gather(watcher, return_exceptions=True)
        transport.close()


def final_report(out):
    checks = []
    artifact_errors = []

    def check(name, passed, detail):
        checks.append((name, bool(passed), detail))

    def read(name):
        try:
            return (out / name).read_text(encoding="utf-8", errors="replace")
        except OSError as exc:
            artifact_errors.append(f"{name}: {exc}")
            return ""

    def load(name):
        contents = read(name)
        if not contents:
            return {}
        try:
            return json.loads(contents)
        except ValueError as exc:
            artifact_errors.append(f"{name}: {exc}")
            return {}

    def metric(value):
        if value is None:
            return "unmeasured"
        return f"{value:.3f}" if isinstance(value, float) else str(value)

    def table(headers, rows):
        return [
            "| " + " | ".join(headers) + " |",
            "| " + " | ".join("---" for _ in headers) + " |",
            *("| " + " | ".join(str(value).replace("|", r"\|").replace("\n", " ") for value in row) +
              " |" for row in rows),
        ]

    def link(name):
        return f" [{name}]({name})"
    observed_idle = {}
    for phase in ("T0", "T2"):
        prefix = phase.lower() + "_sampler"
        status = read(prefix + ".status").strip()
        output = read(prefix + ".txt")
        issues = [line for line in output.splitlines() if line.startswith("FAIL:")]
        passed = status == "0" and f"PASS: {phase}" in output.splitlines()
        check(f"{phase} idle sampler", passed,
              (f"exit {status or 'unmeasured'}" + (f", {len(issues)} reported issues" if issues else "") +
               link(prefix + ".txt")))
        shell = re.search(
            r"^shell\s+(\d+)\s+kaze-shell\s+kaze-shell\.service\s+([0-9.]+) MiB\s+"
            r"([0-9.]+)%\s+([0-9.]+) CS/s \((\d+) threads\)$", output, re.M,
        )
        portal_free = re.search(r"^Summary: .*live portals=none$", output, re.M) is not None
        if shell:
            pid, pss, cpu, switches, threads = map(float, shell.groups())
            observed_idle[phase] = (int(pid), pss, cpu, switches, int(threads), portal_free)
    check("Cold guest boot", read("boot.status").strip() == "0", "SSH startup under 20s")
    infra = read("infra.status").strip()
    check("Guest and artifact collection", infra == "0", f"exit {infra or 'unmeasured'}")

    base = load("t0_baseline.json")
    final = load("t2_final.json")
    work = load("workload.json")
    qmp = load("qmp.json")
    ipc = load("ipc_stats.json")
    records = csv.reader(read("telemetry.csv").splitlines())
    header = next(records, ())
    values = list(records)
    schema = tuple(header) == COLUMNS and bool(values) and all(
        len(row) == len(COLUMNS) and row[3] in {"0", "1"} and row[-1].isascii() and row[-1].isdecimal()
        for row in values
    )
    rows = [dict(zip(COLUMNS, row)) for row in values] if schema else []
    alive = [row for row in rows if row["alive"] == "1"]
    has_wallpaper = any(
        n == "kaze-wallpaper" or n.startswith("kaze-wallpaper:")
        for n in base.get("layers", ())
    )
    pss_limit = 80.0 if has_wallpaper else 65.0
    for phase, data in (("T0", base), ("T2", final)):
        measured = observed_idle.get(phase)
        valid = False
        if measured:
            pid, pss, cpu, switches, threads, portal_free = measured
            valid = (
                pid == data.get("pid") and pss <= pss_limit and cpu <= 0.20 and switches <= 5.0
                and threads == data.get("threads") and threads <= 7 and portal_free
                and data.get("pss_mib", math.inf) <= pss_limit
                and data.get("screencopy_threads") == data.get("screencopy_memfds") == 0
            )
        check(f"{phase} strict idle budget", valid,
              str(measured) if measured else "unmeasured")

    daemon_log = read("daemon.log")
    hypr_log = read("hyprland.log")
    coredumps = read("coredump.txt")
    daemon_all_faults = [line for line in daemon_log.splitlines() if FAULT.search(line)]
    secondary_capture_faults = [
        line for line in daemon_all_faults
        if SECONDARY_CAPTURE_PROTOCOL.search(line) and "Wayland connection failed" not in line
    ]
    daemon_faults = [line for line in daemon_all_faults if line not in secondary_capture_faults]
    hypr_faults = [line for line in hypr_log.splitlines() if FAULT.search(line)]
    death_pattern = re.compile(r"main process exited|failed with result|scheduled restart job", re.I)
    service_failures = [line for line in daemon_log.splitlines() if death_pattern.search(line)]
    exits = sum("main process exited" in line.lower() for line in service_failures)
    dead = len(rows) - len(alive)
    matched = (base.get("pid") and base.get("pid") == final.get("pid") and
               base.get("start_ticks") == final.get("start_ticks"))
    restarts = final.get("restarts")
    changed = sum(row["pid"] != str(base.get("pid")) or
                  row["start_ticks"] != str(base.get("start_ticks")) or
                  row["restarts"] != "0" for row in alive)
    check("Daemon identity and stability",
          matched and base.get("restarts") == restarts == 0 and not dead and not changed
          and not service_failures and schema,
          f"PID {metric(base.get('pid'))} to {metric(final.get('pid'))}, "
          f"{metric(restarts)} restarts, {exits} main-process exits, {dead} dead samples, "
          f"{changed} samples with changed daemon identity or restart count")
    check("Daemon journal", bool(daemon_log.strip()) and "-- No entries --" not in daemon_log and not daemon_faults,
          f"{len(daemon_faults)} primary fault lines, {len(secondary_capture_faults)} survived secondary capture protocol errors"
          + link("daemon.log"))
    check("Hyprland log", bool(hypr_log.strip()) and "-- No entries --" not in hypr_log and not hypr_faults,
          f"{len(hypr_faults)} fault lines" + link("hyprland.log"))
    no_cores = coredumps.strip() in {"No coredumps found.", "No coredumps found"}
    core_lines = [line for line in coredumps.splitlines() if re.search(r"\b\d{4}-\d\d-\d\d\b", line)]
    shell_cores = [line for line in core_lines if SHELL_OR_COMPOSITOR_CORE.search(line)]
    fixture_cores = [line for line in core_lines if line not in shell_cores]
    cores_readable = no_cores or bool(core_lines)
    check("Shell and compositor coredumps", cores_readable and not shell_cores,
          (f"0 shell/Hyprland, {len(fixture_cores)} third-party fixture" if cores_readable and not shell_cores
           else str(len(shell_cores)) if shell_cores else "unmeasured") + link("coredump.txt"))

    stages = work.get("stages", [])
    settles = work.get("settles", [])
    plan = schedule(work.get("quick"))
    names = [name for name, *_ in plan]
    storms = {entry["name"]: entry for entry in stages}
    check("Stage completion", list(storms) == names and len(settles) == len(names) - 3 and
          all(set(storms[name].get("ready_streams", ())) == STREAMS and
              storms[name]["elapsed_seconds"] >= duration - .15 and
              storms[name]["planned_seconds"] == duration and storms[name]["ipc_workers"] == workers and
              storms[name]["partial_clients"] == stalls for name, duration, workers, stalls, _ in plan),
          f"{len(stages)}/{len(names)} active windows, {len(settles)}/{len(names) - 3} settles")
    errors = work.get("errors", []) + final.get("telemetry_errors", []) + qmp.get("errors", [])
    check("Workload and telemetry errors", bool(work and final and schema) and not errors,
          f"{len(errors)} recorded errors" + link("workload.json"))
    expected_marks = [[action, name] for name in names for action in ("ON", "OFF")]
    hid = qmp.get("events", {})
    hid_events = ("motion", "left", "middle", "right", "wheel-up", "wheel-down", "drag", "key", "escape")
    check("HID phase synchronization", qmp.get("markers") == expected_marks and
          all(all(hid.get(name, {}).get(event, 0) > 0 for event in hid_events) for name in names),
          f"{len(qmp.get('markers', []))} acknowledged phase markers" + link("qmp.json"))

    coverage = work.get("coverage", {})
    counts = ipc.get("commands", {})
    groups = ipc.get("groups", {})
    workload_rows = []
    coverage_ok = []
    for name in names:
        info = coverage.get(name, {})
        count = counts.get(name, {})
        duration = storms.get(name, {}).get("planned_seconds", 0)
        sends = info.get("notify_sent", 0)
        copies = info.get("clipboard_writes", 0) + info.get("clipboard_killed", 0)
        coverage_ok.append(
            duration > 0 and set(storms[name].get("ready_streams", ())) == STREAMS and
            set(storms[name].get("active_streams", ())) == STREAMS and
            all(count.get(cmd[0], 0) > 0 for cmd in HERD) and
            all(count.get(cmd, 0) > 0 for cmd in
                ("ping", "partial_cmd", "dmenu", "config-set", "wallpaper-set",
                 "color-scheme-set", "plugins", "color-pick", "screenshot-region")) and
            info.get("dmenu_admitted", 0) > 0 and
            sends > 0 and info.get("notify_ok", 0) > 0 and copies > 0 and
            info.get("clipboard_killed", 0) > 0 and info.get("mpris_updates", 0) > 1 and
            info.get("clipboard_sensitive_verified", 0) > 0 and not info.get("clipboard_errors", 0) and
            info.get("sni_registered", 0) > 0 and info.get("sni_unregistered", 0) > 0 and
            info.get("audio_loops", 0) > 0 and not info.get("audio_errors", 0) and
            info.get("peak_mapped_windows", 0) >= 12 and
            info.get("window_moves", 0) > 0 and info.get("fullscreen_toggles", 0) > 0 and
            info.get("output_create", 0) > 0 and info.get("output_remove", 0) > 0 and
            any(info.get(f"scale_{scale}", 0) > 0 for scale in (1.25, 1.5, 2.0)) and
            info.get("settings_writes", 0) > 0
        )
        workload_rows.append((
            name, sends, info.get("notify_ok", 0), copies, info.get("clipboard_killed", 0),
            info.get("mpris_updates", 0), info.get("sni_registered", 0),
            info.get("audio_loops", 0), info.get("peak_mapped_windows", 0), count.get("ping", 0),
        ))
    check("All six streams exercised", all(coverage_ok),
          f"{sum(coverage_ok)}/{len(names)} windows with all guest workload families active")
    dmenu = groups.get("dmenu", {}).get("outcomes", {})
    bad_dmenu = sum(dmenu.get(name, 0) for name in OUTCOMES[2:])
    check("Dmenu replies and cancellations", bool(dmenu and sum(dmenu.values())) and not bad_dmenu,
          f"{bad_dmenu} incomplete or unexpected results across {sum(dmenu.values())} clients")

    for entry in [{"stage": "T0", "metrics": base, "state": base.get("state", {})},
                  *settles, {"stage": "T2", "metrics": final, "state": final.get("state", {}),
                             **final.get("quiet", {})}]:
        name = entry["stage"]
        state = entry["state"]
        child = entry["metrics"].get("child_procs")
        overlays = state.get("zombie_layers")
        threads = entry["metrics"].get("threads")
        clean = (child == 0 and overlays == [] and state.get("geometry_restored")
                 and state.get("baseline_layers_restored") and state.get("fixture_windows") == 0
                 and threads is not None and threads == base.get("threads"))
        check(f"{name} cleanup", clean,
              f"{metric(child)} child processes, {metric(len(overlays) if overlays is not None else None)} "
              f"extra layers or settings windows, {metric(state.get('fixture_windows'))} foot windows, "
              f"output geometry {metric(state.get('geometry_restored'))}, "
              f"threads {metric(threads)} vs T0 {metric(base.get('threads'))}")
        if "drain_s" in entry:
            drain = entry["drain_s"]
            check(f"{name} backlog drain", drain is not None and drain <= DRAIN_LIMIT, f"{metric(drain)} s")
        if name == "T0":
            continue
        cpu = entry.get("cpu_pct")
        switches = entry.get("vol_cs_s")
        seconds = entry.get("sampled_seconds", 0)
        cs_seconds = entry.get("cs_sampled_seconds", 0)
        check(f"{name} quiet tail",
              min(seconds, cs_seconds) >= QUIET_TAIL - 2 * TICK - .3 and
              cpu is not None and switches is not None and
              cpu <= .20 and switches <= 5,
              f"{metric(seconds)} s CPU and {metric(cs_seconds)} s CS sampled, "
              f"{metric(cpu)}% CPU, {metric(switches)} voluntary CS/s")

    leak_rows = []
    for name, before, after in (
        ("T2 vs T0", base, final),
        ("Final vs first settle", settles[0]["metrics"] if settles else {},
         settles[-1]["metrics"] if len(settles) > 1 else {}),
    ):
        delta = {key: after[key] - before[key] if key in before and key in after else None
                 for key in ("pss_mib", "fd_count", "memfd_count", "threads")}
        passed = (None not in delta.values() and delta["pss_mib"] <= 4 and delta["fd_count"] <= 2 and
                  delta["memfd_count"] == delta["threads"] == 0)
        leak_rows.append((name, *(metric(value) for value in delta.values()), "PASS" if passed else "FAIL"))
        check(name + " leak limits", passed,
              ", ".join(f"{key} {metric(value)}" for key, value in delta.items()))

    peaks = []
    for key in ("pss_mib", "rss_mib", "fd_count", "memfd_count", "cpu_pct", "child_procs"):
        values = [float(row[key]) for row in alive if row.get(key)]
        peaks.append((f"peak_{key}", metric(max(values) if values else None)))
    peaks.append(("total_backlog_drops", metric(ipc.get("total_backlog_drops"))))
    if schema and "total_backlog_drops" in ipc:
        by_sample = sum(int(row["socket_backlog_drops"]) for row in rows)
        check("Backlog counter reconciliation", by_sample == ipc["total_backlog_drops"],
              f"{by_sample} sample deltas, {ipc['total_backlog_drops']} classified drops")
    else:
        check("Backlog counter reconciliation", False, "unmeasured")

    latency = []
    for name in GROUPS:
        info = groups.get(name, {})
        latency.append((name, info.get("count", 0),
                        *(metric(info.get("latency_ms", {}).get(key))
                          for key in ("p50", "p95", "p99", "p99.9", "max")),
                        *(info.get("outcomes", {}).get(key, 0) for key in OUTCOMES)))

    check("Required artifacts readable", not artifact_errors,
          f"{len(artifact_errors)} missing or unreadable artifacts")
    passed = all(result for _, result, _ in checks)
    report = [
        "# Brutal Concurrent Overload Benchmark",
        "",
        f"**Verdict {'PASS' if passed else 'FAIL'}**",
        "",
        f"Arch KVM guest with 4 vCPUs and 8 GiB RAM. Seed {metric(work.get('seed'))}. "
        f"Schedule {'quick' if work.get('quick') else 'full'}.",
        "",
        *table(("Check", "Result", "Evidence"),
               ((name, "PASS" if result else "FAIL", detail) for name, result, detail in checks)),
        "",
        "## Peak daemon resources",
        "",
        *table(("Metric", "Value"), peaks),
        "",
        "## Retained resources",
        "",
        *table(("Comparison", "PSS MiB", "FDs", "Memfds", "Threads", "Result"), leak_rows),
        "",
        "## Workload coverage",
        "",
        "Totals include startup and drain; coverage also requires progress during each timed window.",
        "",
        *table(("Stage", "Notify attempts", "Notify replies", "Clipboard attempts", "Writers killed mid-input",
                "MPRIS updates", "SNI registrations", "Audio plays", "Peak foot windows", "Ping probes"),
               workload_rows),
        "",
        "## IPC latency and outcomes",
        "",
        "IPC latency covers calls started in timed windows, in milliseconds using nearest-rank percentiles. "
        "Full Unix listen queues and explicit IPC queue rejections contribute to backlog drops. "
        "Protocol cancellations and intentionally stalled reader expiry are tracked as expected backpressure.",
        "",
        *table(("Group", "Requests", "p50", "p95", "p99", "p99.9", "max", *OUTCOMES), latency),
        "",
        "Drain is measured from the load cut, before the 15-second settle. It requires two "
        "responsive pings, a stable drop counter and at most one queued or connected server IPC socket. "
        "T2 rates use a separate eight-second sample after the repository idle sampler.",
        "",
        "## Artifacts",
        "",
        *("-" + link(file) for file in
          ("t0_sampler.txt", "t2_sampler.txt", "t0_baseline.json", "t2_final.json", "telemetry.csv",
           "ipc_stats.json", "workload.json", "qmp.json", "guest.log", "daemon.log", "hyprland.log",
           "coredump.txt")),
    ]
    findings = [*artifact_errors, *errors, *daemon_faults, *hypr_faults, *service_failures, *core_lines]
    if findings:
        report.extend(("", "## Recorded findings", "",
                       *("- " + item.replace("\n", " ") for item in findings[:40])))
    (out / "report.md").write_text("\n".join(report) + "\n", encoding="utf-8")
    print(f"{'PASS' if passed else 'FAIL'} {out / 'report.md'}")
    return passed


def main():
    parser = argparse.ArgumentParser(description="Run or report the isolated kaze-shell overload benchmark")
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--guest", action="store_true")
    action.add_argument("--snapshot", choices=("T0", "T2"))
    action.add_argument("--qmp-sock", type=Path)
    action.add_argument("--dbus-fixtures", type=int, choices=(50, 100))
    action.add_argument("--finalize", type=Path)
    parser.add_argument("--ssh", nargs=argparse.REMAINDER)
    parser.add_argument("--ready-file", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--quick", action="store_true")
    parser.add_argument("--fail-on-verdict", action="store_true")
    args = parser.parse_args()

    if args.finalize:
        passed = final_report(args.finalize)
        return int(args.fail_on_verdict and not passed)
    if args.qmp_sock:
        if not args.ssh or args.out is None:
            parser.error("--qmp-sock requires --out and --ssh COMMAND ...")
        return relay(args.qmp_sock, args.out, args.seed, args.quick, args.ssh)
    if args.snapshot:
        return take_snapshot(args.snapshot)
    if args.dbus_fixtures:
        require_guest()
        if args.ready_file is None:
            parser.error("--dbus-fixtures requires --ready-file")
        dbus_fixtures(args.dbus_fixtures, args.ready_file)
        return 0
    return asyncio.run(run_guest(args))


if __name__ == "__main__":
    sys.exit(main())
