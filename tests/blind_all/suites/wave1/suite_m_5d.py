"""Suite M (5D) — Hardware Services & Privacy Engine (M01..M05)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    IsolatedDaemon,
    MockDBusDaemon,
    ensure_daemon,
    find_bar_layer,
    find_layers,
    inspect_json,
    stop_daemon_service,
    tmp_cap,
    wait_for_guest_json,
    wait_until,
)

SUITE_ID = "M"
GROUP = "wave1"
CASE_IDS = [f"M{i:02d}" for i in range(1, 6)]


def _case_m01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    # Verify graceful handling when /dev/i2c-*, backlight, and power-profiles-daemon are missing without log spam
    t_mark = time.strftime("%Y-%m-%d %H:%M:%S")
    time.sleep(1.5)
    j_spam = ctx.guest_exec(
        f"journalctl --user -u kaze-shell.service --since {shlex.quote(t_mark)} -q 2>/dev/null | wc -l || echo 0",
        timeout=5.0,
    )
    if int((j_spam.stdout.strip() or "0").splitlines()[-1]) > 25:
        raise AssertionError(f"Excessive journal log spam on missing hardware: {j_spam.stdout.strip()} lines in 1.5s")

    burst_py = """
import subprocess, time
t0 = time.monotonic()
for i in range(20):
    subprocess.run(["kaze-shell", "msg", "brightness-up" if i % 2 == 0 else "brightness-down"], capture_output=True, timeout=2.0)
    time.sleep(0.02)
elapsed = time.monotonic() - t0
print(round(elapsed, 3))
"""
    res = ctx.in_session(f"python3 -c {shlex.quote(burst_py)}", timeout=15.0)
    if res.rc != 0:
        raise AssertionError(f"Brightness burst failed: {res.stderr.strip()}")
    if ctx.proc.kaze_pid() != pid:
        raise AssertionError("Daemon PID changed during DDC/backlight stress")

    # Verify ping responds < 500ms (no blocked I2C/DDC timeout freezing UI)
    t0 = time.monotonic()
    r_ping = ctx.kaze_msg(["ping"], timeout=2.0)
    if r_ping.rc != 0 or (time.monotonic() - t0) > 1.0:
        raise AssertionError("Daemon wedged after DDC/backlight burst")


def _case_m02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    try:
        ctx.kaze_msg(["nightlight-set", "4500"])
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["island-clear", "all"])
        time.sleep(1.5)
        idle = ctx.proc.sample_idle(pid, 4.0)
        if idle["cpu_pct"] > 0.15 or idle["voluntary_cs_per_sec"] > 1.5:
            raise AssertionError(f"NightLight/brightness schedule polling detected: {idle}")

        # Polar latitude 78.0 -> 0 NaN / infinite loop
        ctx.kaze_msg(["config-set", "nightlight.latitude", "78.0"])
        ctx.kaze_msg(["config-set", "nightlight.longitude", "15.0"])
        ctx.kaze_msg(["reload"])
        time.sleep(0.5)
        info_txt = json.dumps(inspect_json(ctx))
        if "nan" in info_txt.lower() or "infinity" in info_txt.lower():
            raise AssertionError("Polar latitude 78.0 produced NaN/Infinity in inspect")

        idle_polar = ctx.proc.sample_idle(pid, 2.5)
        if idle_polar["cpu_pct"] > 0.20:
            raise AssertionError(f"Polar latitude 78.0 spun CPU {idle_polar['cpu_pct']}%")

        # Invalid latitude 999 rejected or clamped safely
        ctx.kaze_msg(["config-set", "nightlight.latitude", "999.0"])
        ctx.kaze_msg(["reload"])
        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon crashed on out-of-range latitude 999")
    finally:
        ctx.kaze_msg(["nightlight-set", "off"])
        ctx.restore_config(snap)


def _case_m03(ctx: SuiteContext) -> None:
    st_f = f"/tmp/kaze-m03-pow-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-m03-pow-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-m03-pow-{ctx.session_nonce}.ctrl"
    sysfs_d = f"/tmp/kaze-m03-sysfs-{ctx.session_nonce}"

    sysbus = MockDBusDaemon(ctx, "m03", bus_type="system")
    stop_daemon_service(ctx)
    proc = None
    iso = None
    try:
        sysbus.start()
        proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_power_bt.py "
            f"--bus system --on-battery --bt-battery 65 --sysfs-dir {shlex.quote(sysfs_d)} "
            f"--state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
            "m03_power_bt",
            in_session=True,
            env=sysbus.env(),
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        iso = IsolatedDaemon(ctx, "m03", env_overrides=sysbus.env())
        iso_pid = iso.start()

        # Verify kaze-shell actually reads from isolated system bus mock (not self-called busctl)
        iso.msg(["cc-open", "home"])
        lay = wait_until(lambda: ([l for l in find_layers(ctx, "cc", "control") if "bar" not in l["namespace"].lower()] or [None])[0], timeout=4.0, desc="CC open (on battery)")
        time.sleep(0.4)
        p_bat = tmp_cap(ctx, "m03_cc_bat")
        ctx.visual.capture(p_bat, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
        insp_bat = iso.inspect()
        iso.msg(["cc-close"])
        wait_until(lambda: not [l for l in find_layers(ctx, "cc", "control") if "bar" not in l["namespace"].lower()], timeout=3.0, desc="CC close")

        # Flip mock UPower AC online + PerformanceDegraded -> kaze-shell reacts to mock state changes
        ctx.guest_exec(
            f"printf '%s\\n%s\\n' '{{\"cmd\":\"set_ac\",\"on_battery\":false}}' '{{\"cmd\":\"set_degraded\",\"value\":\"lap-detected\"}}' > {shlex.quote(ct_f)}",
            timeout=4.0,
        )
        time.sleep(0.5)

        iso.msg(["cc-open", "home"])
        lay2 = wait_until(lambda: ([l for l in find_layers(ctx, "cc", "control") if "bar" not in l["namespace"].lower()] or [None])[0], timeout=4.0, desc="CC open (on AC)")
        time.sleep(0.4)
        p_ac = tmp_cap(ctx, "m03_cc_ac")
        ctx.visual.capture(p_ac, region=(lay2["x"], lay2["y"], lay2["w"], lay2["h"]))
        insp_ac = iso.inspect()
        iso.msg(["cc-close"])

        st = wait_for_guest_json(ctx, st_f, timeout=2.0)
        if st["charge_control_end_threshold"] != 80:
            raise AssertionError(f"Unexpected charge threshold: {st['charge_control_end_threshold']}")
        rc = st.get("read_counts") or {}
        if sum(rc.values()) < 1:
            raise AssertionError(f"kaze-shell did not read any UPower/PowerProfiles/BlueZ properties from mock system bus: {rc}")
        if ctx.visual.pixel_diff_ratio(p_bat, p_ac) < 0.0005 and json.dumps(insp_bat, sort_keys=True) == json.dumps(insp_ac, sort_keys=True):
            raise AssertionError("kaze-shell CC visuals & inspect did not reflect mock UPower AC/battery state change")
        if iso.inspect().get("pid") != iso_pid or iso.msg(["ping"]).rc != 0:
            raise AssertionError("Isolated daemon died or failed ping during mock system D-Bus power/BT check")
    finally:
        if iso:
            try:
                iso.msg(["cc-close"])
            except Exception:
                pass
            iso.stop()
        if proc:
            proc.stop()
        sysbus.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)} {shlex.quote(sysfs_d)}", timeout=5.0)
        ensure_daemon(ctx)


def _case_m04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    # 0 monitor streams at rest
    if ctx.proc.pw_monitor_streams("kaze-shell"):
        raise AssertionError("Unexpected PipeWire monitor stream active with 0 visualizers")

    wav_f = f"/tmp/kaze-m04-silence-{ctx.session_nonce}.wav"
    gen_wav = f"""
import wave
with wave.open({wav_f!r}, "wb") as w:
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(48000)
    w.writeframes(b"\\x00\\x00" * (48000 * 15))
"""
    ctx.guest_exec(f"python3 -c {shlex.quote(gen_wav)}", timeout=8.0, check=True)
    init_mod_id = ""
    sink_check = ctx.in_session(
        "pw-dump | python3 -c 'import json,sys; d=json.load(sys.stdin); "
        "sinks=[o[\"info\"][\"props\"].get(\"node.name\",\"\") for o in d "
        "if o.get(\"type\")==\"PipeWire:Interface:Node\" "
        "and \"Audio/Sink\" in str((o.get(\"info\") or {}).get(\"props\",{}).get(\"media.class\",\"\"))]; "
        "print(sinks[0] if sinks else \"\")'",
        timeout=5.0,
    ).stdout.strip()
    if not sink_check:
        mod_res = ctx.in_session(
            "pactl load-module module-null-sink sink_name=kaze_m04_sink 2>/dev/null || true",
            timeout=5.0,
        ).stdout.strip()
        if mod_res.isdigit():
            init_mod_id = mod_res
            ctx.in_session("pactl set-default-sink kaze_m04_sink 2>/dev/null || true", timeout=4.0)
            time.sleep(0.25)

    pa = ctx.start_guest_bg(
        f"exec pw-play -P '{{\"media.name\":\"kaze-app-A\"}}' {shlex.quote(wav_f)}",
        "m04_app_a",
        in_session=True,
    )
    pb = ctx.start_guest_bg(
        f"exec pw-play -P '{{\"media.name\":\"kaze-app-B\"}}' {shlex.quote(wav_f)}",
        "m04_app_b",
        in_session=True,
    )
    try:
        time.sleep(0.25)
        if not pa.is_alive():
            raise AssertionError(f"pw-play A exited prematurely before pw-dump check: {pa.read_log().strip()}")
        if not pb.is_alive():
            raise AssertionError(f"pw-play B exited prematurely before pw-dump check: {pb.read_log().strip()}")

        def _streams_ready() -> bool:
            if not pa.is_alive():
                raise AssertionError(f"pw-play A exited while waiting for PipeWire registration: {pa.read_log().strip()}")
            if not pb.is_alive():
                raise AssertionError(f"pw-play B exited while waiting for PipeWire registration: {pb.read_log().strip()}")
            dump_txt = ctx.in_session("pw-dump", timeout=5.0).stdout
            return "kaze-app-A" in dump_txt and "kaze-app-B" in dump_txt

        wait_until(
            _streams_ready,
            timeout=5.0,
            desc="PipeWire test streams registered",
        )
        ctx.kaze_msg(["cc-open", "audio"])
        time.sleep(0.5)
        # Verify App A & App B exist in pw-dump and adjust only App A stream via wpctl/mixer check
        dump_before = json.loads(ctx.in_session("pw-dump", timeout=5.0, check=True).stdout)
        app_nodes = {}
        for obj in dump_before:
            if obj.get("type") == "PipeWire:Interface:Node":
                props = (obj.get("info") or {}).get("props") or {}
                if props.get("media.name") in ("kaze-app-A", "kaze-app-B"):
                    app_nodes[props["media.name"]] = obj["id"]
        if len(app_nodes) != 2:
            raise AssertionError(f"Expected 2 PipeWire test streams, found {app_nodes}")
        ctx.in_session(f"wpctl set-volume {app_nodes['kaze-app-A']} 0.35", timeout=4.0, check=True)
        time.sleep(0.25)
        vol_a = ctx.in_session(f"wpctl get-volume {app_nodes['kaze-app-A']}", timeout=4.0).stdout
        vol_b = ctx.in_session(f"wpctl get-volume {app_nodes['kaze-app-B']}", timeout=4.0).stdout
        if "0.35" not in vol_a or "1.00" not in vol_b:
            raise AssertionError(f"Per-app stream volume isolation mismatch: A={vol_a!r}, B={vol_b!r}")

        # Verify default sink switching if multiple sinks or null sink available
        orig_sink = ctx.in_session("pactl get-default-sink 2>/dev/null || true", timeout=4.0).stdout.strip()
        mod_id = ctx.in_session("pactl load-module module-null-sink sink_name=kaze_blind_null 2>/dev/null || true", timeout=4.0).stdout.strip()
        if mod_id.isdigit():
            try:
                ctx.in_session("pactl set-default-sink kaze_blind_null", timeout=4.0, check=True)
                wait_until(
                    lambda: "kaze_blind_null" in ctx.in_session("pactl get-default-sink", timeout=4.0).stdout,
                    timeout=3.0,
                    desc="Default sink switched to kaze_blind_null",
                )
            finally:
                if orig_sink:
                    ctx.in_session(f"pactl set-default-sink {shlex.quote(orig_sink)} || true", timeout=4.0)
                ctx.in_session(f"pactl unload-module {mod_id} || true", timeout=4.0)

        if ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon hung opening CC audio mixer")
        ctx.kaze_msg(["cc-close"])
        time.sleep(0.4)
        if ctx.proc.pw_monitor_streams("kaze-shell"):
            raise AssertionError("PipeWire monitor stream remained open after closing CC")
    finally:
        ctx.kaze_msg(["cc-close"])
        pa.stop()
        pb.stop()
        if init_mod_id:
            ctx.in_session(f"pactl unload-module {init_mod_id} 2>/dev/null || true", timeout=4.0)
        ctx.guest_exec(f"rm -f {shlex.quote(wav_f)}", timeout=4.0)


def _case_m05(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    mod_id = ""
    target_opt = ""
    # Ensure a live PipeWire capture target exists in headless VM
    src_check = ctx.in_session(
        "pw-dump | python3 -c 'import json,sys; d=json.load(sys.stdin); "
        "srcs=[o[\"info\"][\"props\"].get(\"node.name\",\"\") for o in d "
        "if o.get(\"type\")==\"PipeWire:Interface:Node\" "
        "and \"Audio/Source\" in str((o.get(\"info\") or {}).get(\"props\",{}).get(\"media.class\",\"\"))]; "
        "print(srcs[0] if srcs else \"\")'",
        timeout=5.0,
    ).stdout.strip()
    if src_check:
        target_opt = f"--target={shlex.quote(src_check)}"
    else:
        mod_res = ctx.in_session(
            "pactl load-module module-null-sink sink_name=kaze_m05_mic media.class=Audio/Source/Virtual 2>/dev/null || true",
            timeout=5.0,
        ).stdout.strip()
        if mod_res.isdigit():
            mod_id = mod_res
            target_opt = "--target=kaze_m05_mic"
            time.sleep(0.25)

    rec = ctx.start_guest_bg(f"exec pw-record {target_opt} --rate=48000 - >/dev/null", "m05_mic_cap", in_session=True)
    try:
        time.sleep(0.3)
        if not rec.is_alive():
            raise AssertionError(f"pw-record exited prematurely before privacy detection: {rec.read_log().strip()}")
        t0 = time.monotonic()
        info = wait_until(
            lambda: (
                d
                if "pw-record" in json.dumps(d := inspect_json(ctx)).lower()
                else None
            ),
            timeout=3.0,
            interval=0.05,
            desc="Privacy Engine detects mic capture",
        )
        _ = info
        if (time.monotonic() - t0) > 1.5:
            raise AssertionError("Privacy Engine took too long detecting capture stream")
        if not rec.is_alive():
            raise AssertionError(f"pw-record exited before kill -9 test: {rec.read_log().strip()}")

        ctx.in_session(f"kill -9 {rec.pid}", timeout=4.0, check=True)
        wait_until(
            lambda: "pw-record" not in json.dumps(inspect_json(ctx)).lower(),
            timeout=3.0,
            desc="Privacy Engine clears after kill -9 capture app",
        )
    finally:
        rec.stop()
        if mod_id:
            ctx.in_session(f"pactl unload-module {mod_id} 2>/dev/null || true", timeout=4.0)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("M01", lambda: _case_m01(ctx)),
        ("M02", lambda: _case_m02(ctx)),
        ("M03", lambda: _case_m03(ctx)),
        ("M04", lambda: _case_m04(ctx)),
        ("M05", lambda: _case_m05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
