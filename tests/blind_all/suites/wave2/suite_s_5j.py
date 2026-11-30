"""Suite S (5J) — Multi-Tab Control Center & Background Services (S01..S07)."""

from __future__ import annotations

import json
import shlex
import time

from harness.framework import CaseResult, SuiteContext
from suites._common import (
    IsolatedDaemon,
    MockDBusDaemon,
    ensure_daemon,
    find_layers,
    guest_dbus_rpc,
    launch_probe,
    lock_worker_pids,
    read_guest_file,
    require_cli_contract,
    safe_teardown_lock,
    set_throwaway_pam_password,
    stop_daemon_service,
    tmp_cap,
    unlock_with_pw,
    wait_for_guest_json,
    wait_until,
    write_guest_file,
)

SUITE_ID = "S"
GROUP = "wave2"
CASE_IDS = [f"S{i:02d}" for i in range(1, 8)]

SET_PATH = "~/.local/state/kaze/settings.toml"
CC_TABS = ("home", "network", "bluetooth", "audio", "sysmon", "weather", "screen", "calendar", "notify")


def _cc_layer(ctx: SuiteContext) -> dict | None:
    lays = [l for l in find_layers(ctx, "cc", "control") if "bar" not in l["namespace"].lower()]
    return lays[0] if lays else None


def _case_s01(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    m0 = ctx.proc.proc_metrics(pid)
    try:
        # Sidebar modes full / compact / none
        side_caps: list[str] = []
        for mode in ("full", "compact", "none"):
            write_guest_file(ctx, SET_PATH, f'[control_center]\nsidebar_mode = "{mode}"\n')
            ctx.kaze_msg(["reload"])
            ctx.kaze_msg(["cc-open"])
            lay = wait_until(lambda: _cc_layer(ctx), timeout=4.0, desc=f"CC open sidebar={mode}")
            cap = tmp_cap(ctx, f"s01_sb_{mode}")
            ctx.visual.capture(cap, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
            side_caps.append(cap)
            ctx.kaze_msg(["cc-close"])
            wait_until(lambda: _cc_layer(ctx) is None, timeout=3.0, desc="CC closed")

        if ctx.visual.pixel_diff_ratio(side_caps[0], side_caps[2]) < 0.001:
            raise AssertionError("Control Center sidebar full vs none produced identical visuals")

        # 9 tabs via cc-open <tab> + save cc_tabs.png
        write_guest_file(ctx, SET_PATH, '[control_center]\nsidebar_mode = "full"\n')
        ctx.kaze_msg(["reload"])
        tab_shots: list[str] = []
        for tab in CC_TABS:
            r = ctx.kaze_msg(["cc-open", tab])
            if r.rc != 0:
                raise AssertionError(f"cc-open {tab} failed rc={r.rc}: {r.stderr.strip()}")
            lay = wait_until(lambda: _cc_layer(ctx), timeout=4.0, desc=f"CC tab {tab}")
            time.sleep(0.25)
            cap = tmp_cap(ctx, f"s01_tab_{tab}")
            ctx.visual.capture(cap, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
            if ctx.visual.variance(cap) == 0.0:
                raise AssertionError(f"CC tab {tab} rendered blank")
            tab_shots.append(cap)
            if tab == "home":
                ctx.save_evidence(cap, "cc_tabs.png")
        if ctx.visual.pixel_diff_ratio(tab_shots[0], tab_shots[-1]) < 0.001:
            raise AssertionError("CC tabs did not switch content visually across 9 tabs")
        ctx.kaze_msg(["cc-close"])

        # 15 open/close cycles -> memfd clean
        for _ in range(15):
            ctx.kaze_msg(["cc-open"])
            time.sleep(0.08)
            ctx.kaze_msg(["cc-close"])
            time.sleep(0.08)
        time.sleep(0.4)
        ok, msg = ctx.proc.check_memfd_stable(m0, ctx.proc.proc_metrics(pid), max_delta=1)
        if not ok:
            raise AssertionError(msg)
    finally:
        ctx.kaze_msg(["cc-close"])
        ctx.restore_config(snap)


def _case_s02(ctx: SuiteContext) -> None:
    st_f = f"/tmp/kaze-s02-bt-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-s02-bt-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-s02-bt-{ctx.session_nonce}.ctrl"
    wifi_pw = ctx.tag("wifisec")
    sysbus = MockDBusDaemon(ctx, "s02", bus_type="system")
    stop_daemon_service(ctx)
    proc = None
    iso = None
    try:
        sysbus.start()
        proc = ctx.start_guest_bg(
            f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_power_bt.py "
            f"--bus system --state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
            "s02_bt",
            in_session=True,
            env=sysbus.env(),
        )
        wait_for_guest_json(ctx, rd_f, timeout=5.0)
        iso = IsolatedDaemon(ctx, "s02", env_overrides=sysbus.env())
        iso.start()

        # Open Bluetooth tab -> Discovering becomes True
        iso.msg(["cc-open", "bluetooth"])
        wait_until(
            lambda: wait_for_guest_json(ctx, st_f, timeout=1.0).get("bt_discovering") is True,
            timeout=4.0,
            desc="BlueZ Discovering == true on bluetooth tab",
        )

        # Switch tab to audio -> Discovering MUST turn false within < 500ms
        t_sw = time.monotonic()
        iso.msg(["cc-open", "audio"])
        wait_until(
            lambda: wait_for_guest_json(ctx, st_f, timeout=1.0).get("bt_discovering") is False,
            timeout=1.0,
            interval=0.04,
            desc="BlueZ Discovering == false after tab switch",
        )
        if (time.monotonic() - t_sw) >= 0.5:
            raise AssertionError("BT Discovery Leak: StopDiscovery took >= 500ms after leaving Bluetooth tab")

        # Open Bluetooth tab again then cc-close -> Discovering MUST turn false < 500ms
        iso.msg(["cc-open", "bluetooth"])
        wait_until(
            lambda: wait_for_guest_json(ctx, st_f, timeout=1.0).get("bt_discovering") is True,
            timeout=4.0,
            desc="BlueZ Discovering == true again",
        )
        t_cl = time.monotonic()
        iso.msg(["cc-close"])
        wait_until(
            lambda: wait_for_guest_json(ctx, st_f, timeout=1.0).get("bt_discovering") is False,
            timeout=1.0,
            interval=0.04,
            desc="BlueZ Discovering == false after cc-close",
        )
        if (time.monotonic() - t_cl) >= 0.5:
            raise AssertionError("BT Discovery Leak: StopDiscovery took >= 500ms after cc-close")

        # Verify Wi-Fi password never lands in plaintext on disk
        iso.msg(["cc-open", "network"])
        time.sleep(0.3)
        ctx.input.type_text(wifi_pw, delay_s=0.015)
        ctx.input.key("esc")
        iso.msg(["cc-close"])
        scan = ctx.proc.scan_disk_for_secrets(
            ["~/.local/state/kaze", "~/.cache/kaze", "~/.config/kaze-shell", iso.state, iso.cache, iso.cfg, "/tmp"],
            [wifi_pw],
        )
        if not scan["clean"]:
            raise AssertionError(f"Wi-Fi password leaked in plaintext on disk: {scan}")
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
        ctx.guest_exec(f"rm -f {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)}", timeout=4.0)
        ensure_daemon(ctx)


def _case_s03(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    try:
        ctx.kaze_msg(["cc-open", "sysmon"])
        lay = wait_until(lambda: _cc_layer(ctx), timeout=4.0, desc="CC sysmon tab open")
        box = (lay["x"], lay["y"], lay["w"], lay["h"])
        time.sleep(0.4)
        p0 = tmp_cap(ctx, "s03_t0")
        ctx.visual.capture(p0, region=box)
        ctx.save_evidence(p0, "cc_sysmon.png")
        time.sleep(2.2)
        p1 = tmp_cap(ctx, "s03_t1")
        ctx.visual.capture(p1, region=box)
        if ctx.visual.pixel_diff_ratio(p0, p1) < 0.0002:
            raise AssertionError("Sysmon live graph did not update across 2.2s")

        ctx.kaze_msg(["cc-close"])
        wait_until(lambda: _cc_layer(ctx) is None, timeout=3.0, desc="CC sysmon closed")
        time.sleep(0.5)
        idle = ctx.proc.sample_idle(pid, 4.0)
        if idle["cpu_pct"] > 0.05:
            raise AssertionError(f"Sysmon 1s timer kept running after cc-close: CPU {idle['cpu_pct']}% > 0.05%")
    finally:
        ctx.kaze_msg(["cc-close"])


def _case_s04(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    orig_off = ctx.kaze_msg(["offline-mode-status"]).stdout.strip().lower()
    st_f = f"/tmp/kaze-s04-http-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-s04-http-{ctx.session_nonce}.ready"
    ct_f = f"/tmp/kaze-s04-http-{ctx.session_nonce}.ctrl"
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_http_caldav.py "
        f"--state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)} --control-file {shlex.quote(ct_f)}",
        "s04_weather",
        in_session=True,
    )
    try:
        info = wait_for_guest_json(ctx, rd_f, timeout=8.0)
        cfg = f"""
[weather]
enabled = true
endpoint = "{info['http_url']}/v1/forecast"
latitude = 21.0285
longitude = 105.8542
cache_ttl_secs = 600
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["offline-mode-set", "off"])
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["cc-open"])
        wait_until(
            lambda: wait_for_guest_json(ctx, st_f, timeout=1.0).get("route_counts", {}).get("/v1/forecast", 0) >= 1,
            timeout=6.0,
            desc="weather fetched from mock Open-Meteo",
        )
        c1 = wait_for_guest_json(ctx, st_f, timeout=2.0)["route_counts"].get("/v1/forecast", 0)
        ctx.kaze_msg(["cc-close"])
        time.sleep(0.2)
        ctx.kaze_msg(["cc-open"])
        time.sleep(0.8)
        c2 = wait_for_guest_json(ctx, st_f, timeout=2.0)["route_counts"].get("/v1/forecast", 0)
        if c2 != c1:
            raise AssertionError(f"Weather cache TTL ignored: requests grew {c1} -> {c2}")
        ctx.kaze_msg(["cc-close"])

        # offline_mode=true -> 0 requests + 0 outbound sockets
        ctx.kaze_msg(["offline-mode-set", "on"])
        write_guest_file(ctx, SET_PATH, cfg + "cache_ttl_secs = 0\n")
        ctx.kaze_msg(["reload"])
        ctx.kaze_msg(["cc-open"])
        time.sleep(0.8)
        c3 = wait_for_guest_json(ctx, st_f, timeout=2.0)["route_counts"].get("/v1/forecast", 0)
        if c3 != c2:
            raise AssertionError("Weather made HTTP request despite offline_mode=true")
        ext = [s for s in ctx.proc.outbound_sockets(pid) if not s["is_loopback"]]
        if ext:
            raise AssertionError(f"Outbound socket opened while offline_mode=true: {ext}")
        ctx.kaze_msg(["cc-close"])

        # HTTP 500 & malformed JSON do not crash
        ctx.kaze_msg(["offline-mode-set", "off"])
        for mode in ("http500", "bad_json"):
            ctx.guest_exec(f"printf '%s\\n' {shlex.quote(json.dumps({'cmd': 'set_mode', 'mode': mode}))} > {shlex.quote(ct_f)}", timeout=4.0)
            ctx.kaze_msg(["reload"])
            ctx.kaze_msg(["cc-open"])
            time.sleep(0.6)
            ctx.kaze_msg(["cc-close"])
        if ctx.proc.kaze_pid() != pid or ctx.kaze_msg(["ping"]).rc != 0:
            raise AssertionError("Daemon crashed on weather HTTP 500 or malformed JSON")
    finally:
        ctx.kaze_msg(["cc-close"])
        ctx.kaze_msg(["offline-mode-set", "on" if "on" in orig_off else "off"])
        proc.stop()
        ctx.guest_exec(f"rm -f {shlex.quote(st_f)} {shlex.quote(rd_f)} {shlex.quote(ct_f)}", timeout=4.0)
        ctx.restore_config(snap)


def _case_s05(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    pw = set_throwaway_pam_password(ctx)
    px = py = pign = None
    files: list[str] = []
    orig_epoch = int(float(ctx.guest_exec("date +%s", timeout=4.0, check=True).stdout.strip()))
    mono0 = time.monotonic()
    try:
        ign_app = f"kaze-s05-ign-{ctx.session_nonce}"
        app_x = f"kaze-s05-x-{ctx.session_nonce}"
        app_y = f"kaze-s05-y-{ctx.session_nonce}"
        write_guest_file(ctx, SET_PATH, f'[screentime]\nenabled = true\nignore_apps = ["{ign_app}"]\n')
        ctx.kaze_msg(["reload"])

        px, _, lx, rx = launch_probe(ctx, "#E61919", app_x, 300, 200)
        files.extend([lx, rx])
        time.sleep(8.0)
        px.stop()
        px = None

        py, _, ly, ry = launch_probe(ctx, "#19E619", app_y, 300, 200)
        files.extend([ly, ry])
        time.sleep(4.0)
        py.stop()
        py = None

        pign, _, li, ri = launch_probe(ctx, "#1919E6", ign_app, 300, 200)
        files.extend([li, ri])
        time.sleep(3.0)
        pign.stop()
        pign = None

        # Locked screen -> 0s added
        ctx.kaze_msg(["lock"])
        wait_until(lambda: lock_worker_pids(ctx), timeout=4.0, desc="locked for screentime test")
        time.sleep(4.0)
        unlock_with_pw(ctx, pw)

        # Clock jumps (-300s, +6h) ignored
        ctx.guest_exec("sudo -n date -s '-300 seconds'", timeout=5.0, check=True)
        time.sleep(1.0)
        ctx.guest_exec("sudo -n date -s '+21600 seconds'", timeout=5.0, check=True)
        time.sleep(1.0)

        # Open screen tab, save cc_screentime.png, verify ignore_apps & wall-clock jump rejection
        ctx.kaze_msg(["cc-open", "screen"])
        lay = wait_until(lambda: _cc_layer(ctx), timeout=4.0, desc="CC screen tab open")
        box = (lay["x"], lay["y"], lay["w"], lay["h"])
        time.sleep(0.4)
        p_st = tmp_cap(ctx, "s05_st")
        ctx.visual.capture(p_st, region=box)
        if ctx.visual.variance(p_st) == 0.0:
            raise AssertionError("Screen Time tab rendered blank")
        ctx.save_evidence(p_st, "cc_screentime.png")

        # Verify event-delta data, ignore_apps exclusion, and no negative/21600s spike in inspect
        insp = json.loads(ctx.kaze(["inspect"], timeout=8.0).stdout)
        info_txt = json.dumps(insp).lower()
        if "2160" in info_txt or "-300" in info_txt:
            raise AssertionError("Screen Time contaminated by system wall-clock jump")
        st_sub = {k: v for k, v in insp.items() if "screen" in k.lower()}
        st_txt = json.dumps(st_sub).lower()
        if ign_app.lower() in st_txt:
            raise AssertionError(f"Ignored app '{ign_app}' unexpectedly recorded in Screen Time: {st_txt}")
        if app_x.lower() not in info_txt and app_y.lower() not in info_txt:
            raise AssertionError(f"Screen Time inspect missing tracked test apps ({app_x}, {app_y})")

        # Switch views 3d / 14d + Reset button click
        ctx.input.click(lay["x"] + int(lay["w"] * 0.6), lay["y"] + 90, button="left")
        time.sleep(0.25)
        ctx.input.click(lay["x"] + int(lay["w"] * 0.72), lay["y"] + 90, button="left")
        time.sleep(0.25)
        ctx.input.click(lay["x"] + lay["w"] - 60, lay["y"] + lay["h"] - 40, button="left")
        time.sleep(0.3)
        ctx.kaze_msg(["cc-close"])
    finally:
        safe_teardown_lock(ctx, pw)
        for p in (px, py, pign):
            if p:
                p.stop()
        restore_epoch = orig_epoch + int(time.monotonic() - mono0)
        ctx.guest_exec(f"sudo -n date -s @{restore_epoch} >/dev/null 2>&1 || true", timeout=5.0)
        if files:
            ctx.guest_exec("rm -f " + " ".join(shlex.quote(f) for f in files), timeout=4.0)
        ctx.restore_config(snap)


def _case_s06(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    orig_off = ctx.kaze_msg(["offline-mode-status"]).stdout.strip().lower()
    st_f = f"/tmp/kaze-s06-cal-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-s06-cal-{ctx.session_nonce}.ready"
    vdir = f"/tmp/kaze-s06-vdir-{ctx.session_nonce}"
    cal_pass = ctx.tag("calpass")
    oauth_tok = ctx.tag("oauthtok")
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_http_caldav.py "
        f"--basic-pass {shlex.quote(cal_pass)} --oauth-token {shlex.quote(oauth_tok)} "
        f"--state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
        "s06_cal",
        in_session=True,
    )
    try:
        info = wait_for_guest_json(ctx, rd_f, timeout=8.0)
        from harness import FIXTURES_DIR
        ics_sample = (FIXTURES_DIR / "sample_rrule_valarm.ics").read_text(encoding="utf-8")
        write_guest_file(ctx, f"{vdir}/local.ics", ics_sample)

        cfg = f"""
offline_mode = false

[calendar]
vdir_paths = ["{vdir}"]
ics_urls = ["{info['http_url']}/calendar.ics"]
caldav_urls = ["{info['mtls_url']}/caldav/", "{info['bad_https_url']}/caldav/unauth"]
ca_cert = "{info['ca_cert']}"
client_cert = "{info['client_cert']}"
client_key = "{info['client_key']}"
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["offline-mode-set", "off"])
        ctx.kaze_msg(["reload"])
        time.sleep(1.0)

        # Touch/modify vdir file to trigger inotify reload
        write_guest_file(ctx, f"{vdir}/local2.ics", ics_sample.replace("Fixture Recurring Meeting", f"Vdir {ctx.tag('vdir')}"))
        time.sleep(0.6)

        ctx.kaze_msg(["cc-open", "calendar"])
        lay = wait_until(lambda: _cc_layer(ctx), timeout=4.0, desc="CC calendar tab open")
        cap = tmp_cap(ctx, "s06_cal")
        ctx.visual.capture(cap, region=(lay["x"], lay["y"], lay["w"], lay["h"]))
        if ctx.visual.variance(cap) == 0.0:
            raise AssertionError("Calendar tab rendered blank")
        ctx.save_evidence(cap, "cc_calendar.png")
        ctx.kaze_msg(["cc-close"])

        st = wait_for_guest_json(ctx, st_f, timeout=2.0)
        if st.get("route_counts", {}).get("/calendar.ics", 0) < 1:
            raise AssertionError("ICS source not fetched while broken 5th source present")
        if st.get("route_counts", {}).get("/caldav/", 0) < 1:
            raise AssertionError("CalDAV mTLS source not fetched")

        scan_sc = ctx.proc.scan_disk_for_secrets(["~/.local/state/kaze", "~/.cache/kaze"], [cal_pass, oauth_tok])
        if not scan_sc["clean"]:
            raise AssertionError(f"Calendar plaintext credential leaked to state/cache: {scan_sc}")
    finally:
        ctx.kaze_msg(["cc-close"])
        ctx.kaze_msg(["offline-mode-set", "on" if "on" in orig_off else "off"])
        proc.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(vdir)} {shlex.quote(st_f)} {shlex.quote(rd_f)}", timeout=5.0)
        ctx.restore_config(snap)


def _case_s07(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    orig_off = ctx.kaze_msg(["offline-mode-status"]).stdout.strip().lower()
    st_f = f"/tmp/kaze-s07-cal-{ctx.session_nonce}.json"
    rd_f = f"/tmp/kaze-s07-cal-{ctx.session_nonce}.ready"
    vdir = f"/tmp/kaze-s07-vdir-{ctx.session_nonce}"
    proc = ctx.start_guest_bg(
        f"python3 {ctx.guest_repo}/tests/blind_all/harness/mock_http_caldav.py "
        f"--state-file {shlex.quote(st_f)} --ready-file {shlex.quote(rd_f)}",
        "s07_cal",
        in_session=True,
    )
    try:
        info = wait_for_guest_json(ctx, rd_f, timeout=8.0)
        ctx.kaze_msg(["dnd-off"])
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["offline-mode-set", "on"])

        # Write local vdir ICS whose DTSTART is 4s from guest UTC now with VALARM TRIGGER:-PT0M
        rem_tag = ctx.tag("s07rem")
        mk_ics = f"""
from datetime import datetime, timedelta, timezone
from pathlib import Path
now = datetime.now(timezone.utc)
dt = (now + timedelta(seconds=4)).strftime("%Y%m%dT%H%M%SZ")
end = (now + timedelta(seconds=1804)).strftime("%Y%m%dT%H%M%SZ")
ics = (
    "BEGIN:VCALENDAR\\r\\nVERSION:2.0\\r\\nPRODID:-//KazeBlind//EN\\r\\n"
    "BEGIN:VEVENT\\r\\nUID:{rem_tag}@local\\r\\nDTSTAMP:" + now.strftime("%Y%m%dT%H%M%SZ") + "\\r\\n"
    "DTSTART:" + dt + "\\r\\nDTEND:" + end + "\\r\\nSUMMARY:{rem_tag}\\r\\n"
    "BEGIN:VALARM\\r\\nACTION:DISPLAY\\r\\nDESCRIPTION:{rem_tag}\\r\\nTRIGGER:-PT0M\\r\\nEND:VALARM\\r\\n"
    "END:VEVENT\\r\\nEND:VCALENDAR\\r\\n"
)
d = Path({vdir!r}); d.mkdir(parents=True, exist_ok=True)
(d / "alarm.ics").write_text(ics, encoding="utf-8")
"""
        ctx.guest_exec(f"python3 -c {shlex.quote(mk_ics)}", timeout=5.0, check=True)
        cfg = f"""
offline_mode = true

[island]
absorb_notify = false

[calendar]
vdir_paths = ["{vdir}"]
ics_urls = ["{info['http_url']}/calendar.ics"]
"""
        write_guest_file(ctx, SET_PATH, cfg)
        ctx.kaze_msg(["reload"])

        wait_until(
            lambda: [l for l in find_layers(ctx, "notif", "notify") if "bar" not in l["namespace"].lower()],
            timeout=10.0,
            desc="VALARM offline reminder notification triggered on schedule",
        )
        st = wait_for_guest_json(ctx, st_f, timeout=2.0)
        if st.get("total_requests", 0) != 0:
            raise AssertionError(f"Offline calendar reminder made {st.get('total_requests')} HTTP requests")
    finally:
        ctx.kaze_msg(["notify-clear"])
        ctx.kaze_msg(["offline-mode-set", "on" if "on" in orig_off else "off"])
        proc.stop()
        ctx.guest_exec(f"rm -rf {shlex.quote(vdir)} {shlex.quote(st_f)} {shlex.quote(rd_f)}", timeout=5.0)
        ctx.restore_config(snap)


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("S01", lambda: _case_s01(ctx)),
        ("S02", lambda: _case_s02(ctx)),
        ("S03", lambda: _case_s03(ctx)),
        ("S04", lambda: _case_s04(ctx)),
        ("S05", lambda: _case_s05(ctx)),
        ("S06", lambda: _case_s06(ctx)),
        ("S07", lambda: _case_s07(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
