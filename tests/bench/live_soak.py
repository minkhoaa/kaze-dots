#!/usr/bin/env python3
import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import csv
from dataclasses import dataclass
from functools import partial
from itertools import cycle
import json
import math
import os
from pathlib import Path
import random
import re
import shutil
import signal
import socket
import subprocess
import sys
import threading
import time


IPC_TIMEOUT = 2.5
PROBE_INTERVAL = 0.05
STALL_HOLD = 1.0
OVERLAY_CLOSE_GRACE = 0.3
SAMPLE_INTERVAL = 1.0
QUIET_TAIL = 8.0
MIN_PROBES_PER_STALL = 18
DURATIONS = {"quick": 90, "standard": 300, "soak": 1200}
TELEMETRY = (
    "timestamp_s", "phase", "pid", "alive", "cpu_pct", "pss_mib", "rss_mib",
    "fd_count", "memfd_count", "threads", "vol_cs_s", "invol_cs_s", "layer_count",
)
STATUSES = ("ok", "err", "timeout", "broken_pipe")
TABS = (
    "home", "network", "bluetooth", "audio", "notifications",
)
TOGGLES = (
    (("panel-open", "control-center", "home"), ("panel-close",)),
    (("panel-open", "launcher"), ("panel-close",)),
    (("panel-toggle", "clipboard"), ("panel-close",)),
    (("settings-open",), ("settings-close",)),
    (("panel-toggle", "session"), ("panel-close",)),
    (("panel-open", "switcher"), ("panel-close",)),
)
INVALID_FRAMES = (
    ("empty_command", b"   "),
    ("invalid_utf8", b"\xff\xfe"),
    ("unknown_command", b"nonexistent-bench-cmd"),
)
CLOSE_COMMANDS = (
    ("panel-close",), ("settings-close",), ("desktop-widgets-exit",),
    ("notification-clear-active",), ("island-clear", "all"),
    ("notification-dnd-set", "off"), ("caffeine-disable",),
    ("nightlight-disable",), ("dock-hide",), ("bar-show",),
)
PERSISTENT_LAYERS = {
    "kaze-bar",
    "kaze-wallpaper",
    "kaze-dock",
    "kaze-hot-corner",
    "kaze-screen-corners",
    "kaze-desktop-widgets",
}
LOG_PATTERN = re.compile(r"panicked|protocol error|SIGABRT|SIGSEGV|Broken pipe|leak", re.I)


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


def workloads(wallpaper):
    wallpaper_commands = [("wallpaper-set", color) for color in ("color:#1a1b26", "color:#24283b")]
    if wallpaper:
        wallpaper_commands.append(("wallpaper-set", str(wallpaper)))
    return (
        tuple((cmd, "control-center", tab) for cmd in ("panel-open", "panel-toggle") for tab in TABS)
        + (("panel-toggle", "control-center"), ("panel-close",)),
        (("panel-open", "launcher"), ("panel-toggle", "launcher"), ("panel-close",),
         ("panel-toggle", "clipboard"), ("clipboard-text",)),
        (("bar-hide",), ("bar-show",), ("bar-toggle",), ("dock-toggle",), ("dock-show",), ("dock-hide",)),
        (("island-activity", "display", '{"mode":"present","ws":1,"output":"HEADLESS-1"}'),
         ("island-activity", "record", '{"active":true}'),
         ("island-clear", "display"), ("island-toggle",)),
        (("dbus_notify", "1"), ("dbus_notify", "2"), ("notification-clear-active",), ("notification-list",),
         ("notification-dnd-toggle",), ("osd-show", "volume"), ("osd-show", "brightness"),
         ("osd-show", "keyboard-layout"), ("osd-show", "mic")),
        (("panel-open", "switcher"), ("window-switcher", "next"), ("window-switcher", "prev"), ("panel-close",),
         ("panel-toggle", "session"), ("settings-open",), ("settings-toggle",), ("desktop-widgets-toggle-edit",)),
        (("plugins-list",), ("layout-next",), ("theme-mode-toggle",), *wallpaper_commands,
         ("caffeine-enable",), ("caffeine-disable",), ("nightlight-toggle",), ("config-reload",), ("status",)),
    )


def schedule(mode, duration):
    a, b, c, mixed, d = "phase_a", "phase_b", "phase_c", "phase_b+c", "phase_d"
    if mode == "quick":
        settle = min(15, duration / 6)
        load = duration - settle
        return [(a, load * 0.4), (b, load * 0.4), (c, load * 0.2), (d, settle)]

    count = max(1, round(duration / 60))
    period = duration / count
    settle = min(15, period / 4)
    load = period - settle
    if count == 1:
        rotations = [(a, b, c)]
    elif count == 2:
        rotations = [(a,), (mixed,)]
    else:
        sequence = (a, b, c, a, mixed) if mode == "standard" else (a, b, c)
        rotations = [(sequence[i % len(sequence)],) for i in range(count)]
    phases = []
    for rotation in rotations:
        phases.extend((name, load / len(rotation)) for name in rotation)
        phases.append((d, settle))
    return phases


def shuffled_work(groups, rng):
    while True:
        decks = [list(group) for group in groups]
        for deck in decks:
            rng.shuffle(deck)
        while decks:
            rng.shuffle(decks)
            for deck in decks:
                yield deck.pop()
            decks = [deck for deck in decks if deck]


def percentile(ordered, fraction):
    if not ordered:
        return None
    return ordered[math.ceil(len(ordered) * fraction) - 1]


def summarize(samples):
    elapsed = sorted(duration for duration, _ in samples)
    statuses = Counter(status for _, status in samples)
    return {
        "count": len(samples), **{status: statuses[status] for status in STATUSES},
        "p50_ms": percentile(elapsed, 0.50),
        "p95_ms": percentile(elapsed, 0.95),
        "p99_ms": percentile(elapsed, 0.99),
        "max_ms": round(elapsed[-1], 3) if elapsed else None,
    }


@dataclass
class StallWindow:
    until: float
    probes: int = 0


class Measurements:
    def __init__(self):
        self.lock = threading.Lock()
        self.commands = defaultdict(list)
        self.buckets = defaultdict(list)
        self.examples = defaultdict(Counter)

    def add(self, command, buckets, started, status, detail="", *, stall=None):
        sample = ((time.monotonic() - started) * 1000, status)
        with self.lock:
            self.commands[command].append(sample)
            if stall is not None:
                stall.probes += 1
            for bucket in buckets:
                self.buckets[bucket].append(sample)
            if status != "ok" and detail:
                counts = self.examples[command]
                detail = detail[:240]
                if detail in counts or len(counts) < 5:
                    counts[detail] += 1

    def summary(self):
        commands = {}
        for command, samples in sorted(self.commands.items()):
            commands[command] = summarize(samples)
            if command in self.examples:
                commands[command]["error_examples"] = dict(self.examples[command])
        return {
            "per_command": commands,
            **{bucket: summarize(self.buckets[bucket]) for bucket in (
                "valid_overall", "adversarial", "ping_during_stall", "dbus_notify",
            )},
        }


def proc_stat(path, *, opener=None):
    with open(path, "rb", opener=opener) as stream:
        fields = stream.read().rsplit(b")", 1)[1].split()
    return fields[0], int(fields[19]), int(fields[11]) + int(fields[12])


class Target:
    def __init__(self, pid, stop):
        self.pid = pid
        self.path = Path("/proc") / str(pid)
        self.stop = stop
        self.lock = threading.Lock()
        self.start_time = None
        self.crashes = 0
        self.restarts = 0
        self.replacement = None

    def status(self):
        try:
            state, start, ticks = proc_stat(self.path / "stat")
        except (FileNotFoundError, ProcessLookupError):
            state, start, ticks = b"X", None, None
        with self.lock:
            if state in (b"Z", b"X", b"x"):
                self.crashes = 1
                self.stop.set()
            elif self.start_time is None:
                self.start_time = start
            elif self.start_time != start:
                self.restarts = 1
                self.replacement = self.pid
                self.stop.set()
            return None if self.crashes or self.restarts else ticks

    def check_peer(self, client):
        credentials = client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)
        peer = int.from_bytes(credentials[:4], byteorder=sys.byteorder, signed=True)
        if peer != self.pid:
            with self.lock:
                self.restarts = 1
                self.replacement = peer
                self.stop.set()
            raise ConnectionError(f"IPC peer PID changed from {self.pid} to {peer}")


def proc_values(path, names, *, opener=None):
    values = {}
    with open(path, encoding="ascii", errors="surrogateescape", opener=opener) as stream:
        for line in stream:
            key, _, value = line.partition(":")
            if key in names:
                values[key] = int(value.split()[0])
                if len(values) == len(names):
                    break
    return [values[name] for name in names]


def read_task_switches(path):
    switches = {}
    for task in (path / "task").iterdir():
        tid = int(task.name)
        try:
            task_fd = os.open(task, os.O_RDONLY | os.O_DIRECTORY)
            try:
                opener = partial(os.open, dir_fd=task_fd)
                _, task_start, _ = proc_stat("stat", opener=opener)
                switches[tid, task_start] = tuple(proc_values(
                    "status", ("voluntary_ctxt_switches", "nonvoluntary_ctxt_switches"), opener=opener,
                ))
            finally:
                os.close(task_fd)
        except (FileNotFoundError, ProcessLookupError):
            continue
    return switches


def fd_counts(path):
    fds = memfds = 0
    for fd in (path / "fd").iterdir():
        try:
            target = os.readlink(fd)
            fds += 1
            memfds += target.startswith("/memfd:")
        except (FileNotFoundError, ProcessLookupError):
            continue
    return fds, memfds


def hypr_json(command):
    result = subprocess.run(
        ["hyprctl", "-j", command], capture_output=True, text=True, check=True, timeout=2,
    )
    return json.loads(result.stdout)


def layer_names():
    return [
        layer["namespace"]
        for output in hypr_json("layers").values()
        for level in output["levels"].values()
        for layer in level
    ]


def settings_windows():
    return sum(
        client.get("mapped", True) and any(
            client.get(field) == "kaze-settings"
            for field in ("class", "initialClass")
        )
        for client in hypr_json("clients")
    )


def overlay_layers(names):
    return sorted(
        name for name in names
        if name.startswith("kaze-")
        and name.split(":", 1)[0] not in PERSISTENT_LAYERS
    )


@dataclass
class Sample:
    when: float
    since: float
    row: dict


class Sampler:
    def __init__(self, target, started, stop, writer, stream):
        self.target = target
        self.started = started
        self.stop = stop
        self.writer = writer
        self.stream = stream
        self.phase = "startup"
        self.samples = []
        self.error = None
        self.clock_ticks = os.sysconf("SC_CLK_TCK")
        self.previous = None

    def append(self, when, since, row):
        self.samples.append(Sample(when, since, row))
        self.writer.writerow({key: round(value, 6) if isinstance(value, float) else value
                              for key, value in row.items()})
        self.stream.flush()

    def sample(self):
        when = time.monotonic()
        row = dict(timestamp_s=when - self.started, phase=self.phase, pid=self.target.pid, alive=0)
        ticks = self.target.status()
        since = when
        if ticks is not None:
            path = self.target.path
            try:
                pss, rss = proc_values(path / "smaps_rollup", ("Pss", "Rss"))
                threads, = proc_values(path / "status", ("Threads",))
                switches = read_task_switches(path)
                fds, memfds = fd_counts(path)
            except (FileNotFoundError, ProcessLookupError):
                if self.target.status() is not None:
                    raise
            else:
                if self.target.status() is not None:
                    when = time.monotonic()
                    row["timestamp_s"] = when - self.started
                    row.update(alive=1, pss_mib=pss / 1024, rss_mib=rss / 1024,
                               fd_count=fds, memfd_count=memfds, threads=threads)
                    if self.previous:
                        since, previous_ticks, previous_switches = self.previous
                        dt = when - since
                        totals = [0, 0]
                        for tid, counts in switches.items():
                            for index in range(2):
                                before = previous_switches.get(tid, (0, 0))[index]
                                totals[index] += max(0, counts[index] - before)
                        row.update(cpu_pct=100 * (ticks - previous_ticks) / self.clock_ticks / dt,
                                   vol_cs_s=totals[0] / dt, invol_cs_s=totals[1] / dt)
                    self.previous = (when, ticks, switches)
                    try:
                        row["layer_count"] = len(layer_names())
                    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
                        self.append(when, since, row)
                        raise
        self.append(when, since, row)

    def run(self):
        due = time.monotonic()
        try:
            while not self.stop.is_set():
                self.sample()
                due += SAMPLE_INTERVAL
                now = time.monotonic()
                if now > due:
                    due += math.ceil(now - due)
                self.stop.wait(max(0, due - now))
        except Exception as exc:
            self.error = f"telemetry: {exc}"
            self.stop.set()


@dataclass
class Settle:
    start: float
    end: float
    quiet_since: float
    recheck: list
    overlays: list
    settings: int


class Benchmark:
    def __init__(self, args, target, stop, sampler):
        self.args = args
        self.target = target
        self.stop = stop
        self.sampler = sampler
        self.results = Measurements()
        self.settles = []
        self.rng = random.Random(args.seed)

    def connect(self, client):
        client.settimeout(IPC_TIMEOUT)
        client.connect(self.args.sock)
        self.target.check_peer(client)

    def ipc(self, label, frame, buckets, *, stall=None, expect_json=False):
        started = time.monotonic()
        if stall is not None and (started >= stall.until or self.stop.is_set()):
            return None
        detail = ""
        reply = None
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
                self.connect(client)
                client.sendall(frame)
                client.shutdown(socket.SHUT_WR)
                raw = bytearray()
                while len(raw) <= 2 * 1024 * 1024:
                    chunk = client.recv(65536)
                    if not chunk:
                        break
                    raw.extend(chunk)
            if len(raw) > 2 * 1024 * 1024:
                raise ValueError("IPC response exceeded read limit")
            if not raw and label != "clipboard-text":
                raise BrokenPipeError("IPC connection closed before a complete response")
            text = raw.decode("utf-8")
            if response_indicates_error(text):
                status = "err"
                detail = text.strip()
            elif expect_json:
                reply = json.loads(text)
                if not isinstance(reply, dict):
                    raise ValueError("invalid IPC status response")
                status = "ok"
            else:
                reply = text
                status = "ok"
        except TimeoutError as exc:
            status, detail = "timeout", str(exc)
        except (BrokenPipeError, ConnectionResetError) as exc:
            status, detail = "broken_pipe", str(exc)
        except (OSError, ValueError) as exc:
            status, detail = "err", str(exc)
        self.results.add(label, buckets, started, status, detail, stall=stall)
        return reply if status == "ok" else None

    def command(self, cmd, *args, stall=None):
        if cmd == "dbus_notify":
            self.notify(args[0])
            return None
        wire_cmd = "status" if cmd == "ping" else cmd
        frame = " ".join((wire_cmd, *(str(arg) for arg in args))).encode("utf-8")
        expect_json = wire_cmd == "status"
        if stall is not None:
            return self.ipc(
                "ping_during_stall",
                frame,
                ("valid_overall", "ping_during_stall"),
                stall=stall,
                expect_json=True,
            )
        return self.ipc(cmd, frame, ("valid_overall",), expect_json=expect_json)

    def notify(self, urgency):
        started = time.monotonic()
        bus_name = "org.freedesktop.Notifications"
        detail = ""
        try:
            result = subprocess.run(
                ["busctl", "--user", "--auto-start=no", "--timeout=2.5s", "call", bus_name,
                 "/org/freedesktop/Notifications", bus_name, "Notify", "susssasa{sv}i",
                 "kaze-bench", "0", "", f"Benchmark urgency {urgency}", "Concurrent load",
                 "0", "1", "urgency", "y", urgency, "5000"],
                capture_output=True, text=True, timeout=IPC_TIMEOUT,
            )
            status = "ok" if result.returncode == 0 else "err"
            detail = result.stderr.strip()
        except subprocess.TimeoutExpired as exc:
            status, detail = "timeout", str(exc)
        except OSError as exc:
            status, detail = "err", str(exc)
        self.results.add(f"dbus_notify_urgency_{urgency}", ("dbus_notify",), started, status, detail)

    def paced(self, deadline, rate, workers, requests, *, stalls=None, done=None):
        interval = 1 / rate
        due = time.monotonic()
        pending = set()
        wake = self.stop if done is None else done
        with ThreadPoolExecutor(max_workers=workers) as executor:
            while due < deadline and not self.stop.is_set():
                if wake.wait(max(0, due - time.monotonic())):
                    break
                now = time.monotonic()
                if now >= deadline:
                    break
                completed = {future for future in pending if future.done()}
                for future in completed:
                    future.result()
                pending.difference_update(completed)
                stall = stalls[-1] if stalls else None
                if len(pending) < workers and (stalls is None or (stall and now < stall.until)):
                    pending.add(executor.submit(self.command, *next(requests), stall=stall))
                due += interval
                if now > due:
                    due = now + interval
            for future in pending:
                future.result()

    def mixed_burst(self, deadline):
        requests = shuffled_work(workloads(self.args.wallpaper_fixture), self.rng)
        self.paced(deadline, self.args.rate, self.args.workers, requests)

    def toggle_worker(self, deadline, seed):
        rng = random.Random(seed)
        pairs = list(TOGGLES)
        while time.monotonic() < deadline and not self.stop.is_set():
            rng.shuffle(pairs)
            for pair in pairs:
                for command in pair:
                    delay = min(deadline - time.monotonic(), rng.uniform(0.015, 0.170))
                    if delay <= 0 or self.stop.wait(delay) or time.monotonic() >= deadline:
                        return
                    self.command(*command)

    def toggle_stress(self, deadline):
        seeds = [self.rng.getrandbits(64) for _ in range(self.args.workers)]
        with ThreadPoolExecutor(max_workers=self.args.workers) as executor:
            for _ in executor.map(self.toggle_worker, [deadline] * len(seeds), seeds):
                pass

    def hold_connections(self, count, stalls):
        connections = []
        with ExitStack() as stack:
            for _ in range(count):
                if self.stop.is_set():
                    break
                started = time.monotonic()
                client = stack.enter_context(socket.socket(socket.AF_UNIX, socket.SOCK_STREAM))
                try:
                    self.connect(client)
                except OSError as exc:
                    client.close()
                    status = "timeout" if isinstance(exc, TimeoutError) else "err"
                    self.results.add("stalled_connection", ("adversarial",), started, status, str(exc))
                else:
                    connections.append(started)
            window = StallWindow(time.monotonic() + STALL_HOLD)
            if len(connections) >= 2:
                stalls.append(window)
            interrupted = self.stop.wait(max(0, window.until - time.monotonic()))
        for started in connections:
            status = "err" if interrupted else "ok"
            self.results.add("stalled_connection", ("adversarial",), started, status)
        if len(connections) < 2 and not interrupted:
            raise RuntimeError(f"Phase C opened only {len(connections)} of {count} stalled connections")

    def invalid_requests(self, deadline):
        while not self.stop.is_set() and time.monotonic() < deadline:
            for label, frame in INVALID_FRAMES:
                if self.stop.is_set() or time.monotonic() >= deadline:
                    return
                self.ipc(label, frame, ("adversarial",))
            self.stop.wait(max(0, min(1.0, deadline - time.monotonic())))

    def adversarial(self, deadline, seed):
        rng = random.Random(seed)
        stalls = []
        done = threading.Event()
        with ThreadPoolExecutor(max_workers=2, thread_name_prefix="adversarial") as executor:
            probe = executor.submit(
                self.paced, math.inf, 1 / PROBE_INTERVAL, math.ceil(IPC_TIMEOUT / PROBE_INTERVAL) + 1,
                cycle((("ping",),)), stalls=stalls, done=done,
            )
            invalid = executor.submit(self.invalid_requests, deadline)
            try:
                if not self.stop.is_set():
                    self.hold_connections(rng.randint(2, 4), stalls)
                while not self.stop.is_set() and time.monotonic() + STALL_HOLD <= deadline:
                    self.hold_connections(rng.randint(2, 4), stalls)
            finally:
                done.set()
            probe.result()
            invalid.result()
        if not self.stop.is_set() and any(stall.probes < MIN_PROBES_PER_STALL for stall in stalls):
            raise RuntimeError("Phase C missed the minimum ping coverage for a stalled cohort")

    def settle(self, started, seconds):
        failures = []

        def checked(*command):
            if self.stop.is_set():
                return None
            reply = self.command(*command)
            if reply is None:
                failures.append(" ".join(command))
            return reply

        for cmd in CLOSE_COMMANDS:
            if self.stop.is_set():
                return
            checked(*cmd)
        reply = checked("status")
        if reply is not None:
            namespaces = reply.get("namespaces", [])
            if "kaze-panel" in namespaces or "kaze-panel-shield" in namespaces:
                checked("panel-close")
            if "kaze-settings" in namespaces:
                checked("settings-close")
        if failures:
            raise RuntimeError(f"settle cleanup failed: {', '.join(failures)}")
        if self.stop.wait(OVERLAY_CLOSE_GRACE):
            return
        recheck = overlay_layers(layer_names())
        recheck += ["kaze-settings"] * settings_windows()
        quiet_since = time.monotonic()
        deadline = quiet_since + seconds
        if self.stop.wait(max(0, deadline - time.monotonic())):
            return
        self.settles.append(Settle(
            started, deadline, quiet_since, recheck, overlay_layers(layer_names()), settings_windows(),
        ))

    def run(self):
        for phase, seconds in schedule(self.args.mode, self.args.duration):
            if self.stop.is_set():
                break
            self.sampler.phase = phase
            started = time.monotonic()
            deadline = started + seconds
            if phase == "phase_a":
                self.mixed_burst(deadline)
            elif phase == "phase_b":
                self.toggle_stress(deadline)
            elif phase == "phase_d":
                self.settle(started, seconds)
            else:
                seed = self.rng.getrandbits(64)
                if phase == "phase_c":
                    self.adversarial(deadline, seed)
                else:
                    with ThreadPoolExecutor(max_workers=1) as executor:
                        toggles = executor.submit(self.toggle_stress, deadline)
                        self.adversarial(deadline, seed)
                        toggles.result()


def quiet_metrics(settle, samples):
    tail_start = max(settle.end - QUIET_TAIL, settle.quiet_since)
    settle_samples = [
        sample for sample in samples
        if settle.start <= sample.when <= settle.end and sample.row["alive"]
    ]
    tail = [sample for sample in settle_samples
            if sample.since >= tail_start and "cpu_pct" in sample.row]
    end = settle_samples[-1].row if settle_samples else {}
    measured = sum(sample.when - sample.since for sample in tail)
    rates = {
        key: (sum(sample.row[key] * (sample.when - sample.since) for sample in tail) / measured
              if measured else None)
        for key in ("cpu_pct", "vol_cs_s", "invol_cs_s")
    }
    return {
        "elapsed": settle.end - settle.start,
        "quiet_seconds": settle.end - tail_start,
        "measured_seconds": measured,
        "samples": len(tail),
        **rates,
        **{key: end.get(key) for key in ("pss_mib", "rss_mib", "fd_count", "memfd_count", "threads")},
    }


def scan_log(path):
    if not path.is_file():
        return []
    with path.open(encoding="utf-8", errors="replace") as stream:
        return [(number, ", ".join(match.group() for match in matches), line.rstrip())
                for number, line in enumerate(stream, 1)
                if (matches := list(LOG_PATTERN.finditer(line)))]


def ascii_text(value):
    return str(value).encode("ascii", "backslashreplace").decode("ascii")


def cell(value):
    if value is None:
        return "N/A"
    if isinstance(value, float):
        return f"{value:.3f}"
    return ascii_text(value).replace("|", r"\|").replace("\r", "").replace("\n", " ")


def table(headers, rows):
    return [
        "| " + " | ".join(headers) + " |",
        "| " + " | ".join("---" for _ in headers) + " |",
        *("| " + " | ".join(map(cell, row)) + " |" for row in rows),
    ]


def pass_fail(passed):
    return "PASS" if passed else "FAIL"


def report(bench, sampler, target, stats, errors, elapsed):
    args = bench.args
    windows = [quiet_metrics(settle, sampler.samples) for settle in bench.settles]
    valid = stats["valid_overall"]
    ping = stats["ping_during_stall"]
    failures = valid["timeout"] + valid["broken_pipe"]
    failure_rate = 100 * failures / valid["count"] if valid["count"] else None
    checks = [
        ("Harness", not errors, ". ".join(errors) or "Measurement completed"),
        ("Daemon stability", target.crashes == target.restarts == 0 and target.start_time is not None,
         f"PID {target.pid}, {target.restarts} restarts, {target.crashes} crashes"),
        ("Valid IPC timeout / broken-pipe rate", failure_rate == 0,
         f"{failures}/{valid['count']} requests ({cell(failure_rate)}%)"),
        ("Phase C ping p99 <= 100.0 ms",
         ping["count"] > 0 and ping["ok"] == ping["count"] and ping["p99_ms"] <= 100,
         f"{cell(ping['p99_ms'])} ms, {ping['ok']}/{ping['count']} replies OK" + (
             " (head-of-line blocking)" if ping["p99_ms"] is not None and ping["p99_ms"] > 100 else ""
         )),
    ]

    expected_settles = sum(name == "phase_d" for name, _ in schedule(args.mode, args.duration))
    checks.append(("Settle windows", len(windows) == expected_settles,
                   f"{len(windows)}/{expected_settles} completed"))
    window_rows = []
    for index, (settle, window) in enumerate(zip(bench.settles, windows), 1):
        cpu = window["cpu_pct"]
        vol = window["vol_cs_s"]
        passed = (
            window["quiet_seconds"] >= QUIET_TAIL
            and window["samples"] >= math.floor(QUIET_TAIL / SAMPLE_INTERVAL) - 1
            and window["measured_seconds"] >= QUIET_TAIL - 1.1 * SAMPLE_INTERVAL
            and cpu <= 0.20 and vol <= 5.0
            and not settle.overlays and not settle.settings
        )
        checks.append((
            f"Settle {index}", passed,
            f"CPU {cell(cpu)}%, voluntary CS/s {cell(vol)}, "
            f"{len(settle.overlays)} zombie overlay layers, {settle.settings} Settings windows, "
            f"{window['measured_seconds']:.2f}s measured of {window['quiet_seconds']:.2f}s "
            f"quiet tail with {window['samples']} samples",
        ))
        window_rows.append((
            index, window["elapsed"], window["measured_seconds"], window["samples"], cpu, vol,
            window["invol_cs_s"], window["pss_mib"], window["rss_mib"], window["fd_count"],
            window["memfd_count"], window["threads"], len(settle.overlays),
            ", ".join(settle.overlays) or "None", settle.settings,
            ", ".join(settle.recheck) or "None", pass_fail(passed),
        ))

    drift_rows = []
    for name, key, limit in (
        ("PSS (MiB)", "pss_mib", 3.0), ("FDs", "fd_count", 2),
        ("memfds", "memfd_count", 1), ("Threads", "threads", 0),
    ):
        if len(windows) < 2:
            break
        first, final = windows[0][key], windows[-1][key]
        delta = final - first if first is not None and final is not None else None
        passed = delta is not None and (delta == 0 if key == "threads" else delta <= limit)
        comparison = f"== {limit}" if key == "threads" else f"<= +{limit}"
        checks.append((f"{name} drift", passed, f"{cell(delta)} ({comparison})"))
        drift_rows.append((name, first, final, delta, comparison, pass_fail(passed)))

    logs = scan_log(args.out / "daemon.log")
    passed = all(check[1] for check in checks)
    lines = [
        f"# kaze-shell live stress and soak benchmark ({pass_fail(passed)})",
        "",
        f"Mode {args.mode}, seed {args.seed}, {args.workers} workers, Phase A target {args.rate:g} req/s.",
        f"Scheduled {args.duration:g}s. Measured {elapsed:.2f}s including in-flight requests and queries.",
        "",
        "## Verdict checks", "",
        *table(("Check", "Status", "Measurement"),
               ((name, pass_fail(ok), value) for name, ok, value in checks)),
        "",
        "## Daemon stability", "",
        *table(("Expected PID", "Replacement PID", "Restarts", "Crashes", "Telemetry samples"),
               [(target.pid, target.replacement, target.restarts, target.crashes, len(sampler.samples))]),
        "",
        "## Settle window progression", "",
        "CPU and context switches use samples fully inside the last eight quiet seconds.",
        "Limits are CPU <= 0.20%, voluntary context switches <= 5.0/s, and zero lingering overlays.",
        "PSS, RSS, FDs, memfds, and threads are from the last live sample in each window.",
        "",
        *table(("Window", "Window (s)", "Quiet tail (s)", "Samples", "CPU (%)", "Vol CS/s",
                "Invol CS/s", "PSS (MiB)", "RSS (MiB)", "FDs", "memfds", "Threads",
                "Zombie layers", "Unexpected namespaces", "Settings windows",
                "Remaining at close recheck", "Status"), window_rows),
        "",
        "## Drift from first warm settle to final settle", "",
        *(table(("Metric", "First", "Final", "Delta", "Limit", "Status"), drift_rows)
          if drift_rows else ["Drift requires at least two settle windows."]),
    ]

    stat_keys = ("count", *STATUSES, "p50_ms", "p95_ms", "p99_ms", "max_ms")
    stat_headers = ("Name", "Count", "OK", "Err", "Timeout", "Broken pipe",
                    "p50 (ms)", "p95 (ms)", "p99 (ms)", "Max (ms)")
    adversarial_labels = {"stalled_connection", *(label for label, _ in INVALID_FRAMES)}
    commands = (item for item in stats["per_command"].items() if item[0] not in adversarial_labels)
    slowest = sorted(commands, key=lambda item: item[1]["p99_ms"], reverse=True)[:10]
    no_matches = "No matches." if (args.out / "daemon.log").is_file() else "daemon.log is unavailable."
    lines.extend([
        "", "## IPC and D-Bus", "",
        "Latency uses nearest-rank percentiles across all outcomes. Valid IPC includes the Phase C pings.",
        "Adversarial errors include expected rejections. A held connection records its hold time.",
        "Context-switch rates count observed task deltas; tasks exiting between samples can be missed.",
        "",
        *table(stat_headers, ((name, *(stats[name][key] for key in stat_keys))
                              for name in ("valid_overall", "adversarial", "ping_during_stall", "dbus_notify"))),
        "", "### Ten slowest commands by p99", "",
        *table(stat_headers, ((name, *(data[key] for key in stat_keys)) for name, data in slowest)),
        "", "## daemon.log scan", "",
        *(table(("Line", "Match", "Log"), logs) if logs else [no_matches]),
    ])
    (args.out / "report.md").write_text("\n".join(lines) + "\n", encoding="ascii")

    print(f"{pass_fail(passed)} | kaze-shell {args.mode} | {elapsed:.1f}s | PID {target.pid}")
    for name, ok, value in checks:
        print(ascii_text(f"  {pass_fail(ok)}  {name}: {value}"))
    print(f"  IPC: {valid['ok']}/{valid['count']} OK, {valid['err']} errors, "
          f"{valid['timeout']} timeouts, {valid['broken_pipe']} broken pipes")
    dbus = stats["dbus_notify"]
    print(f"  D-Bus notifications: {dbus['ok']}/{dbus['count']} OK | daemon.log matches: {len(logs)}")
    print(f"  Report: {args.out / 'report.md'}")
    return passed


def positive_number(raw):
    value = float(raw)
    if not math.isfinite(value) or value <= 0:
        raise argparse.ArgumentTypeError("expected a finite positive number")
    return value


def positive_int(raw):
    value = int(raw)
    if value <= 0:
        raise argparse.ArgumentTypeError("expected a positive integer")
    return value


def arguments():
    parser = argparse.ArgumentParser(description="Measure a private kaze-shell and Hyprland session.")
    parser.add_argument("--sock", required=True)
    parser.add_argument("--pid", type=positive_int, required=True)
    parser.add_argument("--out", type=Path, default=Path("/tmp/kaze-bench-report"))
    parser.add_argument("--mode", choices=DURATIONS, default="standard")
    parser.add_argument("--duration", type=positive_number)
    parser.add_argument("--workers", type=positive_int, default=12)
    parser.add_argument("--rate", type=positive_number, default=60)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--wallpaper-fixture", type=Path)
    parser.add_argument("--fail-on-verdict", action="store_true")
    args = parser.parse_args()
    if args.duration is None:
        args.duration = DURATIONS[args.mode]
    if args.wallpaper_fixture:
        args.wallpaper_fixture = args.wallpaper_fixture.resolve()
    return args


def main():
    args = arguments()
    args.out.mkdir(parents=True, exist_ok=True)
    stop = threading.Event()
    errors = []

    def interrupted(signum, _frame):
        errors.append(f"Interrupted by {signal.Signals(signum).name}")
        stop.set()

    for signum in (signal.SIGINT, signal.SIGTERM):
        signal.signal(signum, interrupted)
    started = time.monotonic()
    target = Target(args.pid, stop)
    with (args.out / "telemetry.csv").open("w", newline="", encoding="ascii") as stream:
        writer = csv.DictWriter(stream, fieldnames=TELEMETRY)
        writer.writeheader()
        stream.flush()
        sampler = Sampler(target, started, stop, writer, stream)
        bench = Benchmark(args, target, stop, sampler)
        thread = threading.Thread(target=sampler.run, name="daemon-telemetry")
        try:
            target.status()
            if not os.environ.get("DBUS_SESSION_BUS_ADDRESS") or not shutil.which("busctl"):
                raise RuntimeError("busctl and the private D-Bus session address are required")
            if args.wallpaper_fixture and not args.wallpaper_fixture.is_file():
                raise RuntimeError(f"wallpaper fixture is missing: {args.wallpaper_fixture}")
            thread.start()
            bench.run()
        except Exception as exc:
            errors.append(str(exc))
        finally:
            stop.set()
            if thread.ident is not None:
                thread.join()
            try:
                if target.status() is None and not any(not sample.row["alive"] for sample in sampler.samples):
                    when = time.monotonic()
                    sampler.append(when, when, dict(
                        timestamp_s=when - started, phase=sampler.phase, pid=target.pid, alive=0,
                    ))
            except (OSError, ValueError, IndexError) as exc:
                errors.append(f"final PID check: {exc}")
    if sampler.error:
        errors.append(sampler.error)
    if target.crashes:
        errors.append("Daemon exited during the measurement")
    if target.restarts:
        errors.append("Daemon identity changed during the measurement")
    stats = bench.results.summary()
    (args.out / "ipc_stats.json").write_text(json.dumps(stats, indent=2) + "\n", encoding="ascii")
    passed = report(bench, sampler, target, stats, errors, time.monotonic() - started)
    return int(bool(errors) or (args.fail_on_verdict and not passed))


if __name__ == "__main__":
    raise SystemExit(main())
