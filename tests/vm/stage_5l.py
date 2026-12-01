#!/usr/bin/env python3
"""Stage 5L black-box probes. Run only inside the disposable Arch guest."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import selectors
import struct
import subprocess
import sys
import tempfile
import time
from typing import NamedTuple
import zlib


class RawImage(NamedTuple):
    width: int
    height: int
    data: bytes


def _read_proc_text(path: Path) -> str:
    try:
        return path.read_text(errors="replace")
    except PermissionError:
        res = subprocess.run(
            ["sudo", "-n", "/usr/bin/cat", str(path)],
            check=True,
            capture_output=True,
            text=True,
            timeout=2,
        )
        return res.stdout


def read_pss_kib(pid: int) -> int:
    text = _read_proc_text(Path(f"/proc/{pid}/smaps_rollup"))
    for line in text.splitlines():
        if line.startswith("Pss:"):
            return int(line.split()[1])
    raise ValueError(f"Pss: not found in /proc/{pid}/smaps_rollup")


def read_stat(pid: int) -> tuple[int, int]:
    raw = Path(f"/proc/{pid}/stat").read_text(errors="replace")
    rparen = raw.rfind(")")
    if rparen == -1:
        raise ValueError(f"Malformed /proc/{pid}/stat")
    fields = raw[rparen + 2 :].split()
    return int(fields[19]), int(fields[11]) + int(fields[12])


def read_fd_counts(pid: int) -> tuple[int, int]:
    fd_dir = Path(f"/proc/{pid}/fd")
    total = 0
    memfd = 0
    try:
        for entry in fd_dir.iterdir():
            total += 1
            try:
                if "memfd:" in os.readlink(entry):
                    memfd += 1
            except OSError:
                pass
        return total, memfd
    except PermissionError:
        res = subprocess.run(
            ["sudo", "-n", "/usr/bin/ls", "-l", str(fd_dir)],
            check=True,
            capture_output=True,
            text=True,
            timeout=2,
        )
        for line in res.stdout.splitlines():
            if " -> " in line:
                total += 1
                if "memfd:" in line.split(" -> ", 1)[1]:
                    memfd += 1
        return total, memfd


def _parse_ppm(blob: bytes) -> RawImage:
    if not blob.startswith(b"P6"):
        raise ValueError("Not a P6 PPM stream")
    idx = 2
    n = len(blob)
    tokens: list[bytes] = []
    while len(tokens) < 3 and idx < n:
        ch = blob[idx : idx + 1]
        if ch in b" \t\r\n":
            idx += 1
            continue
        if ch == b"#":
            nl = blob.find(b"\n", idx)
            if nl == -1:
                break
            idx = nl + 1
            continue
        start = idx
        while idx < n and blob[idx : idx + 1] not in b" \t\r\n#":
            idx += 1
        tokens.append(blob[start:idx])
    if len(tokens) < 3:
        raise ValueError("Incomplete PPM header")
    width, height, maxval = int(tokens[0]), int(tokens[1]), int(tokens[2])
    if maxval != 255:
        raise ValueError(f"Unsupported PPM maxval={maxval}")
    if idx < n and blob[idx : idx + 1] in b" \t\r\n":
        idx += 1
    expected = width * height * 3
    rgb = blob[idx : idx + expected]
    if len(rgb) != expected:
        raise ValueError(f"Truncated PPM payload: got {len(rgb)}, expected {expected}")
    return RawImage(width, height, rgb)


def _grim_args(region: tuple[int, int, int, int] | None, output: str | None) -> list[str]:
    args = ["grim"]
    if region is not None:
        x, y, w, h = region
        args.extend(["-g", f"{int(x)},{int(y)} {int(w)}x{int(h)}"])
    elif output:
        args.extend(["-o", output])
    return args


def capture_ppm(
    region: tuple[int, int, int, int] | None = None,
    output: str | None = "Virtual-1",
) -> RawImage:
    cmd = [*_grim_args(region, output), "-t", "ppm", "-"]
    res = subprocess.run(cmd, check=True, capture_output=True, timeout=5)
    return _parse_ppm(res.stdout)


def capture_png(
    path: str | Path,
    region: tuple[int, int, int, int] | None = None,
    output: str | None = "Virtual-1",
) -> Path:
    out_path = Path(path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    cmd = [*_grim_args(region, output), "-t", "png", str(out_path)]
    subprocess.run(cmd, check=True, capture_output=True, timeout=5)
    return out_path

EFFECTS = (
    "fade", "wipe", "disc", "stripes", "zoom", "honeycomb",
    "vortex", "pixel", "diamond", "golden", "melt", "crt",
)
OUTPUT = "Virtual-1"
COLOR = "color:#1A2B3C"
TILE_A = ((42, 116, 176), (36, 183, 103), (210, 121, 22), (88, 22, 164))
TILE_B = ((215, 91, 58), (208, 173, 124), (34, 75, 165), (43, 194, 179))


def run(*args: str) -> str:
    result = subprocess.run(args, capture_output=True, text=True, timeout=10)
    require(result.returncode == 0,
            f"{' '.join(args[:3])} returned {result.returncode}: {result.stderr.strip()}")
    return result.stdout.strip()


def msg(*args: str) -> str:
    return run("kaze-shell", "msg", *args)


def inspect() -> dict:
    return json.loads(run("kaze-shell", "inspect"))


def require(condition: bool, detail: str) -> None:
    if not condition:
        raise RuntimeError(detail)


def until(check, detail: str, timeout: float = 4.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.03)
    raise RuntimeError(detail)


def fixture(path: Path, palette: tuple, width: int = 320, height: int = 180) -> None:
    # Broad flat quadrants give exact colors well away from resampling seams.
    def chunk(tag, value):
        return struct.pack(">I", len(value)) + tag + value + struct.pack(">I", zlib.crc32(tag + value))

    def scanline(left, right):
        return b"\0" + bytes(left) * (width // 2) + bytes(right) * (width - width // 2)

    data = scanline(*palette[:2]) * (height // 2) + scanline(*palette[2:]) * (height - height // 2)
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(data)) + chunk(b"IEND", b"")
    )


class Screen:
    def __init__(self):
        monitors = json.loads(run("hyprctl", "-j", "monitors"))
        monitor = next(info for info in monitors if info["name"] == OUTPUT)
        require((monitor["width"], monitor["height"], monitor["scale"]) == (1920, 1080, 1),
                f"{OUTPUT}: expected 1920×1080 at scale 1")
        self.x = monitor["x"]
        self.y = monitor["y"]
        self.region = (self.x + 80, self.y + 64, 1760, 952)

    def capture(self):
        return capture_ppm(region=self.region)

    def first_pixel(self, image=None):
        return tuple((image or self.capture()).data[:3])

    def wallpaper_pixel(self):
        # The guest's software cursor can appear in captures at screen center.
        x, y, _, _ = self.region
        image = capture_ppm(region=(x, y, 12, 12))
        return tuple(image.data[:3])

    def shot(self, name: str) -> None:
        capture_png(Path("/tmp") / f"shot-5l-{name}.png", output=OUTPUT)


def image_digest(image) -> bytes:
    return hashlib.sha256(image.data).digest()


def check_idle(pid: int) -> None:
    # /proc/stat ticks have 10 ms resolution in the guest. A 21 s sample can
    # distinguish one tick (0.048%) from two ticks at the 0.05% boundary.
    start_time, start_ticks = read_stat(pid)
    began = time.monotonic()
    time.sleep(21)
    end_time, end_ticks = read_stat(pid)
    require(start_time == end_time, "shell restarted during wallpaper idle sample")
    pct = 100 * (end_ticks - start_ticks) / os.sysconf("SC_CLK_TCK") / (time.monotonic() - began)
    print(f"    post-wallpaper idle CPU {pct:.3f}%")
    require(pct <= 0.05, f"wallpaper idle CPU {pct:.3f}% exceeded 0.05%")


def cpu_ns(pid: int) -> dict[str, int]:
    return {p.parent.name: int(p.read_text().split()[0]) for p in Path(f"/proc/{pid}/task").glob("*/schedstat")}


def check_effects(screen: Screen, first: Path, second: Path, pid: int) -> None:
    msg("wallpaper-transition", "none")
    endpoints = []
    for path, palette in ((first, TILE_A), (second, TILE_B)):
        msg("wallpaper-set", str(path))
        try:
            until(lambda: screen.first_pixel() == palette[0], f"{path.name} never became visible")
        except RuntimeError:
            print(f"    expected {palette[0]}, got {screen.first_pixel()}; namespaces {inspect()['namespaces']}")
            print(run("hyprctl", "clients"))
            raise
        require(inspect()["wallpaper_count"] == 1, "expected exactly one wallpaper surface")
        endpoints.append(image_digest(screen.capture()))
    require(endpoints[0] != endpoints[1], "test wallpaper endpoints are identical")

    images = (first, second)
    current = 1
    duration = 0.90
    msg("config-set", "wallpaper.duration_ms", "900")
    msg("config-set", "wallpaper.easing", "linear")
    endpoint_fds = read_fd_counts(pid)[1]
    for effect in EFFECTS:
        msg("wallpaper-transition", effect)
        target = 1 - current
        began = time.monotonic()
        msg("wallpaper-set", str(images[target]))
        intermediate = set()
        reaches_end = False
        while time.monotonic() < began + duration + 0.5:
            digest = image_digest(screen.capture())
            if digest == endpoints[target]:
                reaches_end = True
                break
            if digest != endpoints[current]:
                intermediate.add(digest)
        elapsed = time.monotonic() - began
        print(f"    {effect}: {len(intermediate)} intermediate frames, final after {elapsed:.3f}s")
        require(reaches_end, f"{effect} did not settle on the target pixels")
        require(len(intermediate) >= 3, f"{effect} produced fewer than 3 distinct intermediate frames")
        require(elapsed >= duration - 0.15, f"{effect} finished before its configured duration")
        deadline = began + elapsed + 0.5
        until(lambda: inspect()["animating_surfaces"] == 0 and read_fd_counts(pid)[1] <= endpoint_fds,
              f"{effect} retained frame callbacks or memfds", 0.5)
        time.sleep(max(0, deadline - time.monotonic()))
        # schedstat has nanosecond accounting; don't send IPC while sampling.
        cpu_start = cpu_ns(pid)
        idle_start = time.monotonic_ns()
        time.sleep(2)
        cpu_end = cpu_ns(pid)
        require(str(pid) in cpu_start and str(pid) in cpu_end, "shell exited during idle sample")
        elapsed_ns = time.monotonic_ns() - idle_start
        pct = 100 * sum(end - cpu_start.get(tid, 0) for tid, end in cpu_end.items()) / elapsed_ns
        print(f"    {effect}: resumed {pct:.3f}% idle CPU; memfd back to {endpoint_fds}")
        require(pct <= 0.05, f"{effect} did not resume <=0.05% idle CPU within 500 ms")
        current = target

    pss_start = read_pss_kib(pid)
    _, fds_start = read_fd_counts(pid)
    require(fds_start > 0, "no wallpaper memfd was observable before the resource sample")
    msg("wallpaper-transition", "fade")
    msg("config-set", "wallpaper.duration_ms", "450")
    for count in range(20):
        target = 1 - current
        msg("wallpaper-set", str(images[target]))
        until(
            lambda: image_digest(screen.capture()) == endpoints[target],
            f"wallpaper cycle {count + 1} did not settle",
            1.0,
        )
        current = target
        if (count + 1) % 5 == 0:
            print(f"    wallpaper cycle {count + 1}/20 PSS {read_pss_kib(pid)} KiB")
    until(lambda: inspect()["animating_surfaces"] == 0, "wallpaper frame callback still active", 0.5)
    time.sleep(0.5)
    pss_end = read_pss_kib(pid)
    _, fds_end = read_fd_counts(pid)
    print(f"    20 cycles PSS {pss_start}→{pss_end} KiB, memfd {fds_start}→{fds_end}")
    require(pss_end <= 80 * 1024, f"1080p wallpaper PSS {pss_end} KiB exceeded 80 MiB")
    require(pss_end - pss_start <= 4096, "wallpaper retained more than 4 MiB after warmup")
    require(fds_end <= fds_start, "wallpaper retained additional memfd descriptors")
    check_idle(pid)


def check_solid_and_overview(screen: Screen) -> None:
    msg("wallpaper-transition", "none")
    msg("wallpaper-set", COLOR)
    until(lambda: screen.wallpaper_pixel() == (26, 43, 60), "solid #1A2B3C is not exact RGB")
    screen.shot("solid")
    msg("overview-backdrop", "on")
    until(
        lambda: "namespace: kaze-overview-backdrop" in run("hyprctl", "layers"),
        "overview backdrop layer did not open",
    )
    require(inspect()["overview_backdrop"], "inspect did not report overview enabled")
    until(lambda: sum(screen.wallpaper_pixel()) < 129, "overview did not darken the background")
    screen.shot("overview")
    msg("overview-backdrop", "toggle")
    until(
        lambda: "namespace: kaze-overview-backdrop" not in run("hyprctl", "layers"),
        "overview backdrop layer remained after toggle",
    )
    until(lambda: screen.wallpaper_pixel() == (26, 43, 60), "overview toggle did not restore wallpaper")
    require(not inspect()["overview_backdrop"], "inspect did not report overview disabled")


def check_interruption(screen: Screen) -> None:
    msg("config-set", "wallpaper.duration_ms", "1000")
    msg("wallpaper-transition", "fade")
    msg("wallpaper-set", "color:#DC2038")

    def reaches_one_third():
        pixel = screen.wallpaper_pixel()
        return pixel if 76 <= pixel[0] <= 115 else None

    before = until(reaches_one_third, "first fade never reached 30%")
    msg("wallpaper-set", "color:#40BE42")
    after = screen.wallpaper_pixel()
    require(max(abs(x - y) for x, y in zip(before, after)) <= 45,
            f"interrupted fade jumped from {before} to {after}")
    screen.shot("interrupted")
    until(lambda: screen.wallpaper_pixel() == (64, 190, 66), "replacement fade never reached target")


def check_slideshow(screen: Screen, first: Path, second: Path) -> None:
    msg("wallpaper-transition", "none")
    msg("wallpaper-set", str(first))
    until(lambda: screen.first_pixel() == TILE_A[0], "slideshow initial wallpaper never appeared")
    window = subprocess.Popen(
        ["foot", "--app-id=kaze-wallpaper-probe", "--fullscreen", "-e", "sleep", "30"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        def is_fullscreen():
            active = json.loads(run("hyprctl", "-j", "activewindow"))
            return active.get("class") == "kaze-wallpaper-probe" and active.get("fullscreen") == 2

        until(is_fullscreen, "test window did not enter fullscreen")
        msg("config-set", "wallpaper.directory", str(first.parent))
        msg("config-set", "wallpaper.pause_on_fullscreen", "true")
        msg("config-set", "wallpaper.interval_secs", "2")
        end = time.monotonic() + 4.5
        while time.monotonic() < end:
            require(inspect()["wallpaper_path"] == str(first), "slideshow changed in fullscreen")
            time.sleep(0.12)
        window.terminate()
        window.wait(timeout=5)
        until(lambda: inspect()["wallpaper_path"] == str(second), "slideshow did not resume after fullscreen")
    finally:
        msg("config-unset", "wallpaper.interval_secs")
        msg("config-unset", "wallpaper.directory")
        msg("config-unset", "wallpaper.pause_on_fullscreen")
        if window.poll() is None:
            window.terminate()
            window.wait(timeout=5)
    print("    slideshow paused in fullscreen and resumed on exit")


def receive_frame(pipe) -> dict:
    deadline = time.monotonic() + 5
    with selectors.DefaultSelector() as selector:
        selector.register(pipe, selectors.EVENT_READ)

        def read_exact(size):
            data = bytearray()
            while len(data) < size:
                require(selector.select(max(0, deadline - time.monotonic())),
                        "timed out waiting for Firefox frame")
                chunk = os.read(pipe.fileno(), size - len(data))
                require(bool(chunk), "Firefox host closed mid-frame")
                data.extend(chunk)
            return data

        size = struct.unpack("<I", read_exact(4))[0]
        require(0 < size <= 1024 * 1024, f"Firefox frame invalid LE length {size}")
        return json.loads(read_exact(size))


def check_firefox() -> None:
    msg("config-set", "theming.firefox.enabled", "true")
    manifest = Path.home() / ".mozilla/native-messaging-hosts/kaze_shell_theme.json"
    until(manifest.is_file, "Firefox native host manifest was not generated")
    entry = json.loads(manifest.read_text())
    require(entry["name"] == "kaze_shell_theme" and entry["type"] == "stdio",
            "Firefox native host manifest fields are invalid")
    require(Path(entry["path"]).samefile(Path.home() / ".local/bin/kaze-shell"),
            "Firefox manifest does not point to the installed single binary")
    with subprocess.Popen(
        [entry["path"], str(manifest), entry["allowed_extensions"][0]],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    ) as host:
        try:
            request = b'{"type":"get-theme"}'
            host.stdin.write(struct.pack("<I", len(request)) + request)
            host.stdin.flush()
            initial = receive_frame(host.stdout)
            require(all(role in initial["colors"] for role in
                        ("frame", "toolbar", "tab_selected", "ntp_background", "popup")),
                    "Firefox response is missing required theme color keys")
            msg("wallpaper-set", COLOR)
            live = receive_frame(host.stdout)
            require(initial != live, "Firefox did not push the changed wallpaper palette")
            host.stdin.close()
            require(host.wait(timeout=5) == 0, "Firefox host did not exit cleanly after EOF")
        finally:
            if host.poll() is None:
                host.terminate()
    print("    Firefox manifest, LE framed request and live wallpaper update")


def check_templates() -> None:
    config = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    templates = config / "kaze-shell/templates"
    templates.mkdir(parents=True, exist_ok=True)
    created = []
    builtin = ["hyprland", "foot", "gtk3", "gtk4", "btop"]
    regular = "stage-5l-retry"
    timeout = "stage-5l-timeout"
    following = "stage-5l-following"
    probe_ids = [regular, timeout, following]
    cache = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache"))
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="kaze-stage-5l-", dir=cache) as tmp:
        output = Path(tmp)

        def template(id_, **config):
            path = templates / f"{id_}.toml"
            with path.open("x") as stream:
                created.append(path)
                for key, value in config.items():
                    stream.write(f"{key} = {json.dumps(value)}\n")

        try:
            template(
                regular,
                output_path=str(output / "retry"),
                body="{{primary.hex}} {{primary.rgba(0.8)}} {{mode}}",
                post_hook=(
                    'log="$KAZE_THEME_OUTPUT.attempts"; '
                    'if [ ! -e "$log" ]; then echo first-failure > "$log"; exit 75; fi; '
                    'echo success >> "$log"'
                ),
                undo_hook='echo undo >> "$KAZE_THEME_OUTPUT.undo"',
                retry=2,
            )
            template(
                timeout,
                output_path=str(output / "timeout"),
                body="{{outline.hex}}",
                post_hook='(sleep 1; echo survived > "$KAZE_THEME_OUTPUT.late") & wait',
                timeout_ms=80,
            )
            template(
                following,
                output_path_dynamic=(
                    "$XDG_CACHE_HOME/" + output.name + "/following-{{mode}}"
                ),
                body="{{surface_container_highest.hex_stripped}}",
            )
            msg("config-set", "theming.templates", json.dumps(builtin + probe_ids))

            def probe_statuses():
                statuses = {row["id"]: row for row in inspect()["template_status"]}
                return statuses if all(id_ in statuses for id_ in probe_ids) else None

            statuses = until(probe_statuses, "missing user template status after apply")
            require(statuses[regular]["ok"], "retry template did not recover")
            attempts = (output / "retry.attempts").read_text().splitlines()
            require(attempts[:2] == ["first-failure", "success"], f"unexpected retry sequence {attempts}")
            require(not statuses[timeout]["ok"] and "timed out" in statuses[timeout]["message"],
                    "timeout template did not report a bounded failure")
            require(statuses[following]["ok"], "timeout stopped a later template")
            require(bool(list(output.glob("following-*"))), "dynamic template output path was not generated")

            msg("config-unset", "theming.templates")
            undo = output / "retry.undo"
            until(undo.is_file, "disabling the template did not run undo_hook")
            msg("theme-undo", regular)
            require(undo.read_text().splitlines() == ["undo"], "undo_hook ran more than once")
            require(not (output / "retry").exists(), "undo did not remove generated output")
            time.sleep(1)
            require(not (output / "timeout.late").exists(), "timed-out hook survived process cleanup")
            require(not any(".tmp" in x.name for x in output.iterdir()), "template left a temporary file")
        finally:
            msg("config-unset", "theming.templates")
            for path in created:
                path.unlink()
    print("    user template retry, timeout isolation, dynamic target and exactly-once undo")


def main() -> None:
    pid = int(run("systemctl", "--user", "show", "-p", "MainPID", "--value", "kaze-shell.service"))
    require(pid > 1, "unable to find kaze-shell daemon")
    until(lambda: inspect()["animating_surfaces"] == 0, "shell did not settle before the probe")
    screen = Screen()
    with tempfile.TemporaryDirectory(prefix="kaze-stage-5l-") as tmp:
        first = Path(tmp) / "a.png"
        second = Path(tmp) / "b.png"
        fixture(first, TILE_A)
        fixture(second, TILE_B)
        check_effects(screen, first, second, pid)
        check_solid_and_overview(screen)
        check_interruption(screen)
        check_slideshow(screen, first, second)
        check_firefox()
        check_templates()
    require(run("systemctl", "--user", "show", "-p", "MainPID", "--value", "kaze-shell.service") == str(pid),
            "shell daemon PID changed during Stage 5L probes")
    print("    [PASS] Stage 5L wallpaper, overview, slideshow, resource, theming and Firefox probes")


if __name__ == "__main__":
    main()
