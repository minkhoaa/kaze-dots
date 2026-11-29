#!/usr/bin/env python3
"""Combined mock D-Bus server for UPower, PowerProfiles, BlueZ, and logind (`PrepareForSleep` + `Inhibit` FD)."""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import selectors
import sys
import time
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from harness import ControlWatcher, install_stop_flag, write_json_atomic  # noqa: E402
from harness.dbus_wire import (  # noqa: E402
    DBusConnection,
    DBusMessage,
    InterfaceSpec,
    MethodSpec,
    ObjPath,
    PropSpec,
    SignalSpec,
    UnixFd,
    Variant,
    unwrap,
)

UPOWER_DEV_AC = "/org/freedesktop/UPower/devices/line_power_AC"
UPOWER_DEV_BAT0 = "/org/freedesktop/UPower/devices/battery_BAT0"
UPOWER_DEV_BAT1 = "/org/freedesktop/UPower/devices/battery_BAT1"
UPOWER_DEV_DISPLAY = "/org/freedesktop/UPower/devices/DisplayDevice"
UPOWER_DEV_HEADSET = "/org/freedesktop/UPower/devices/headset_dev_AA_BB_CC_DD_EE_FF"

BLUEZ_ADAPTER = "/org/bluez/hci0"
BLUEZ_DEVICE = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF"


class MockPowerBtServer:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.conn = DBusConnection(bus=args.bus)
        for name in (
            "org.freedesktop.UPower",
            "org.freedesktop.UPower.PowerProfiles",
            "net.hadess.PowerProfiles",
            "org.bluez",
            "org.freedesktop.login1",
        ):
            self.conn.request_name(name)

        self.control = ControlWatcher(args.control_file)
        self.on_battery = bool(args.on_battery)
        self.can_hibernate = args.can_hibernate
        self.active_profile = "balanced"
        self.perf_degraded = ""
        self.discovering = False
        self.holds: dict[int, dict[str, str]] = {}
        self.next_hold_cookie = 1
        self.next_inhibit_id = 1
        self.inhibitors: dict[int, dict[str, Any]] = {}
        self._fd_to_inhibit: dict[int, int] = {}
        self._threshold_path: Path | None = None

        if args.sysfs_dir:
            bat_dir = Path(args.sysfs_dir) / "BAT0"
            bat_dir.mkdir(parents=True, exist_ok=True)
            self._threshold_path = bat_dir / "charge_control_end_threshold"
            self._threshold_path.write_text("80\n", encoding="utf-8")

        self.state: dict[str, Any] = {
            "pid": os.getpid(),
            "on_battery": self.on_battery,
            "can_hibernate": self.can_hibernate,
            "active_profile": self.active_profile,
            "performance_degraded": self.perf_degraded,
            "holds": [],
            "bt_discovering": self.discovering,
            "bt_discovery_events": [],
            "charge_control_end_threshold": 80,
            "inhibitors": [],
            "login1_calls": [],
            "prepare_for_sleep_events": [],
            "read_counts": {"upower": 0, "powerprofiles": 0, "bluez": 0, "login1": 0},
            "dbus_reads": [],
        }
        self.conn.on_prop_read = self._on_prop_read
        self._export_all()
        self._flush_state()

    def _record_read(self, path: str, iface: str, member: str) -> None:
        counts = self.state["read_counts"]
        if "PowerProfiles" in iface or "PowerProfiles" in path:
            counts["powerprofiles"] += 1
        elif "UPower" in iface or "UPower" in path:
            counts["upower"] += 1
        elif "bluez" in iface or "bluez" in path or iface == "org.freedesktop.DBus.ObjectManager":
            counts["bluez"] += 1
        elif "login1" in iface or "login1" in path:
            counts["login1"] += 1
        reads = self.state["dbus_reads"]
        if len(reads) < 200:
            reads.append({"path": path, "iface": iface, "member": member, "ts": time.time()})
        self._flush_state()

    def _on_prop_read(self, path: str, iface: str, prop: str) -> None:
        self._record_read(path, iface, prop)

    def _flush_state(self) -> None:
        if self._threshold_path and self._threshold_path.exists():
            try:
                self.state["charge_control_end_threshold"] = int(self._threshold_path.read_text().strip())
            except ValueError:
                pass
        self.state["on_battery"] = self.on_battery
        self.state["can_hibernate"] = self.can_hibernate
        self.state["active_profile"] = self.active_profile
        self.state["performance_degraded"] = self.perf_degraded
        self.state["holds"] = [{"cookie": k, **v} for k, v in self.holds.items()]
        self.state["bt_discovering"] = self.discovering
        self.state["inhibitors"] = [
            {k: v for k, v in info.items() if k != "r_fd"}
            for info in self.inhibitors.values()
        ]
        write_json_atomic(self.args.state_file, self.state)

    def _export_all(self) -> None:
        # 1. UPower
        self.conn.export_interface(
            "/org/freedesktop/UPower",
            InterfaceSpec(
                name="org.freedesktop.UPower",
                methods={
                    "EnumerateDevices": MethodSpec(
                        "",
                        "ao",
                        self._upower_enumerate_devices,
                    ),
                    "GetDisplayDevice": MethodSpec("", "o", self._upower_display_device),
                    "GetCriticalAction": MethodSpec("", "s", lambda _m: "PowerOff"),
                },
                properties={
                    "DaemonVersion": PropSpec("s", "1.90.0"),
                    "OnBattery": PropSpec("b", self.on_battery),
                    "LidIsClosed": PropSpec("b", False),
                    "LidIsPresent": PropSpec("b", True),
                },
            ),
        )
        bat_state = 2 if self.on_battery else 1
        self._export_upower_device(UPOWER_DEV_AC, {
            "NativePath": PropSpec("s", "AC"),
            "Type": PropSpec("u", 1),
            "Online": PropSpec("b", not self.on_battery),
            "PowerSupply": PropSpec("b", True),
            "IsPresent": PropSpec("b", True),
            "Percentage": PropSpec("d", 0.0),
            "State": PropSpec("u", 0),
        })
        self._export_upower_device(UPOWER_DEV_BAT0, {
            "NativePath": PropSpec("s", "BAT0"),
            "Type": PropSpec("u", 2),
            "PowerSupply": PropSpec("b", True),
            "IsPresent": PropSpec("b", True),
            "IsRechargeable": PropSpec("b", True),
            "Percentage": PropSpec("d", 82.0),
            "State": PropSpec("u", bat_state),
            "EnergyRate": PropSpec("d", 11.4),
            "TimeToEmpty": PropSpec("x", 7200 if self.on_battery else 0),
            "TimeToFull": PropSpec("x", 0 if self.on_battery else 1800),
            "ChargeThresholdEnabled": PropSpec("b", True),
            "ChargeStartThreshold": PropSpec("u", 75),
            "ChargeEndThreshold": PropSpec("u", 80),
        })
        self._export_upower_device(UPOWER_DEV_BAT1, {
            "NativePath": PropSpec("s", "BAT1"),
            "Type": PropSpec("u", 2),
            "PowerSupply": PropSpec("b", True),
            "IsPresent": PropSpec("b", True),
            "IsRechargeable": PropSpec("b", True),
            "Percentage": PropSpec("d", 48.0),
            "State": PropSpec("u", bat_state),
            "EnergyRate": PropSpec("d", 8.2),
        })
        self._export_upower_device(UPOWER_DEV_DISPLAY, {
            "NativePath": PropSpec("s", "DisplayDevice"),
            "Type": PropSpec("u", 2),
            "PowerSupply": PropSpec("b", True),
            "IsPresent": PropSpec("b", True),
            "IsRechargeable": PropSpec("b", True),
            "Percentage": PropSpec("d", 65.0),
            "State": PropSpec("u", bat_state),
        })
        self._export_upower_device(UPOWER_DEV_HEADSET, {
            "NativePath": PropSpec("s", BLUEZ_DEVICE),
            "Model": PropSpec("s", "Mock BT Headset"),
            "Type": PropSpec("u", 17),
            "PowerSupply": PropSpec("b", False),
            "IsPresent": PropSpec("b", True),
            "IsRechargeable": PropSpec("b", True),
            "Percentage": PropSpec("d", float(self.args.bt_battery)),
            "State": PropSpec("u", 2),
        })

        # 2. PowerProfiles (both UPower and net.hadess interfaces & paths)
        for pp_path, pp_iface in (
            ("/org/freedesktop/UPower/PowerProfiles", "org.freedesktop.UPower.PowerProfiles"),
            ("/net/hadess/PowerProfiles", "net.hadess.PowerProfiles"),
        ):
            self.conn.export_interface(
                pp_path,
                InterfaceSpec(
                    name=pp_iface,
                    methods={
                        "HoldProfile": MethodSpec("sss", "u", self._hold_profile),
                        "ReleaseProfile": MethodSpec("u", "", self._release_profile),
                    },
                    properties={
                        "ActiveProfile": PropSpec("s", self.active_profile, writable=True, on_set=self._set_active_profile),
                        "PerformanceDegraded": PropSpec("s", self.perf_degraded),
                        "Profiles": PropSpec("aa{sv}", [
                            {"Profile": Variant("s", "power-saver"), "Driver": Variant("s", "mock")},
                            {"Profile": Variant("s", "balanced"), "Driver": Variant("s", "mock")},
                            {"Profile": Variant("s", "performance"), "Driver": Variant("s", "mock")},
                        ]),
                        "Actions": PropSpec("as", []),
                        "ActiveProfileHolds": PropSpec("aa{sv}", []),
                    },
                    signals={"ProfileReleased": SignalSpec("u")},
                ),
            )

        # 3. BlueZ
        self.conn.export_interface(
            "/",
            InterfaceSpec(
                name="org.freedesktop.DBus.ObjectManager",
                methods={"GetManagedObjects": MethodSpec("", "a{oa{sa{sv}}}", self._bluez_managed_objects)},
                signals={
                    "InterfacesAdded": SignalSpec("oa{sa{sv}}"),
                    "InterfacesRemoved": SignalSpec("oas"),
                },
            ),
        )
        self.conn.export_interface(
            BLUEZ_ADAPTER,
            InterfaceSpec(
                name="org.bluez.Adapter1",
                methods={
                    "StartDiscovery": MethodSpec("", "", self._start_discovery),
                    "StopDiscovery": MethodSpec("", "", self._stop_discovery),
                    "RemoveDevice": MethodSpec("o", "", lambda _m: None),
                },
                properties={
                    "Address": PropSpec("s", "00:11:22:33:44:55"),
                    "Name": PropSpec("s", "mock-hci0"),
                    "Alias": PropSpec("s", "mock-hci0", writable=True),
                    "Powered": PropSpec("b", True, writable=True),
                    "Discovering": PropSpec("b", self.discovering),
                    "Pairable": PropSpec("b", True, writable=True),
                    "Discoverable": PropSpec("b", False, writable=True),
                },
            ),
        )
        self.conn.export_interface(
            BLUEZ_DEVICE,
            InterfaceSpec(
                name="org.bluez.Device1",
                methods={
                    "Connect": MethodSpec("", "", lambda _m: None),
                    "Disconnect": MethodSpec("", "", lambda _m: None),
                    "Pair": MethodSpec("", "", lambda _m: None),
                    "CancelPairing": MethodSpec("", "", lambda _m: None),
                },
                properties={
                    "Address": PropSpec("s", "AA:BB:CC:DD:EE:FF"),
                    "Name": PropSpec("s", "Mock BT Headset"),
                    "Alias": PropSpec("s", "Mock BT Headset", writable=True),
                    "Icon": PropSpec("s", "audio-headphones"),
                    "Paired": PropSpec("b", True),
                    "Trusted": PropSpec("b", True, writable=True),
                    "Connected": PropSpec("b", True),
                    "Adapter": PropSpec("o", ObjPath(BLUEZ_ADAPTER)),
                    "UUIDs": PropSpec("as", ["0000110b-0000-1000-8000-00805f9b34fb"]),
                },
            ),
        )
        self.conn.export_interface(
            BLUEZ_DEVICE,
            InterfaceSpec(
                name="org.bluez.Battery1",
                properties={"Percentage": PropSpec("y", int(self.args.bt_battery))},
            ),
        )

        # 4. logind
        self.conn.export_interface(
            "/org/freedesktop/login1",
            InterfaceSpec(
                name="org.freedesktop.login1.Manager",
                methods={
                    "Inhibit": MethodSpec("ssss", "h", self._inhibit),
                    "CanHibernate": MethodSpec("", "s", lambda _m: self.can_hibernate),
                    "CanSuspend": MethodSpec("", "s", lambda _m: "yes"),
                    "CanReboot": MethodSpec("", "s", lambda _m: "yes"),
                    "CanPowerOff": MethodSpec("", "s", lambda _m: "yes"),
                    "CanRebootToFirmwareSetup": MethodSpec("", "s", lambda _m: "yes"),
                    "SetRebootToFirmwareSetup": MethodSpec("b", "", self._set_uefi),
                    "PowerOff": MethodSpec("b", "", lambda m: self._log_login1("PowerOff", interactive=bool(m.args[0]))),
                    "Reboot": MethodSpec("b", "", lambda m: self._log_login1("Reboot", interactive=bool(m.args[0]))),
                    "Suspend": MethodSpec("b", "", lambda m: self._log_login1("Suspend", interactive=bool(m.args[0]))),
                    "Hibernate": MethodSpec("b", "", lambda m: self._log_login1("Hibernate", interactive=bool(m.args[0]))),
                },
                properties={
                    "Docked": PropSpec("b", False),
                    "PreparingForSleep": PropSpec("b", False),
                },
                signals={"PrepareForSleep": SignalSpec("b")},
            ),
        )

    def _export_upower_device(self, path: str, props: dict[str, PropSpec]) -> None:
        self.conn.export_interface(path, InterfaceSpec(name="org.freedesktop.UPower.Device", properties=props))

    def _set_ac(self, on_battery: bool) -> None:
        self.on_battery = on_battery
        bat_state = 2 if on_battery else 1
        up = self.conn.objects["/org/freedesktop/UPower"]["org.freedesktop.UPower"]
        up.properties["OnBattery"].value = on_battery
        self.conn.emit_properties_changed("/org/freedesktop/UPower", "org.freedesktop.UPower", {"OnBattery": Variant("b", on_battery)})

        ac = self.conn.objects[UPOWER_DEV_AC]["org.freedesktop.UPower.Device"]
        ac.properties["Online"].value = not on_battery
        self.conn.emit_properties_changed(UPOWER_DEV_AC, "org.freedesktop.UPower.Device", {"Online": Variant("b", not on_battery)})

        for bp in (UPOWER_DEV_BAT0, UPOWER_DEV_BAT1, UPOWER_DEV_DISPLAY):
            dev = self.conn.objects[bp]["org.freedesktop.UPower.Device"]
            dev.properties["State"].value = bat_state
            self.conn.emit_properties_changed(bp, "org.freedesktop.UPower.Device", {"State": Variant("u", bat_state)})
        self._flush_state()

    def _sync_power_profiles(self) -> None:
        holds_arr = [
            {
                "ApplicationId": Variant("s", h["application_id"]),
                "Profile": Variant("s", h["profile"]),
                "Reason": Variant("s", h["reason"]),
            }
            for h in self.holds.values()
        ]
        for pp_path, pp_iface in (
            ("/org/freedesktop/UPower/PowerProfiles", "org.freedesktop.UPower.PowerProfiles"),
            ("/net/hadess/PowerProfiles", "net.hadess.PowerProfiles"),
        ):
            spec = self.conn.objects[pp_path][pp_iface]
            spec.properties["ActiveProfile"].value = self.active_profile
            spec.properties["PerformanceDegraded"].value = self.perf_degraded
            spec.properties["ActiveProfileHolds"].value = holds_arr
            self.conn.emit_properties_changed(
                pp_path,
                pp_iface,
                {
                    "ActiveProfile": Variant("s", self.active_profile),
                    "PerformanceDegraded": Variant("s", self.perf_degraded),
                    "ActiveProfileHolds": Variant("aa{sv}", holds_arr),
                },
            )
        self._flush_state()

    def _set_active_profile(self, val: Any) -> None:
        self.active_profile = str(val)
        self._sync_power_profiles()

    def _hold_profile(self, msg: DBusMessage) -> int:
        profile, reason, app_id = str(msg.args[0]), str(msg.args[1]), str(msg.args[2])
        cookie = self.next_hold_cookie
        self.next_hold_cookie += 1
        self.holds[cookie] = {"profile": profile, "reason": reason, "application_id": app_id}
        self._sync_power_profiles()
        return cookie

    def _release_profile(self, msg: DBusMessage) -> None:
        cookie = int(msg.args[0])
        if cookie in self.holds:
            del self.holds[cookie]
            self._sync_power_profiles()
            for pp_path, pp_iface in (
                ("/org/freedesktop/UPower/PowerProfiles", "org.freedesktop.UPower.PowerProfiles"),
                ("/net/hadess/PowerProfiles", "net.hadess.PowerProfiles"),
            ):
                self.conn.emit_signal(pp_path, pp_iface, "ProfileReleased", "u", (cookie,))

    def _upower_enumerate_devices(self, _msg: DBusMessage) -> list[ObjPath]:
        self._record_read("/org/freedesktop/UPower", "org.freedesktop.UPower", "EnumerateDevices")
        return [
            ObjPath(UPOWER_DEV_AC),
            ObjPath(UPOWER_DEV_BAT0),
            ObjPath(UPOWER_DEV_BAT1),
            ObjPath(UPOWER_DEV_HEADSET),
        ]

    def _upower_display_device(self, _msg: DBusMessage) -> ObjPath:
        self._record_read("/org/freedesktop/UPower", "org.freedesktop.UPower", "GetDisplayDevice")
        return ObjPath(UPOWER_DEV_DISPLAY)

    def _bluez_managed_objects(self, _msg: DBusMessage) -> dict[ObjPath, dict[str, dict[str, Variant]]]:
        self._record_read("/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects")
        out: dict[ObjPath, dict[str, dict[str, Variant]]] = {}
        for path in (BLUEZ_ADAPTER, BLUEZ_DEVICE):
            ifaces: dict[str, dict[str, Variant]] = {}
            for iname, spec in self.conn.objects[path].items():
                ifaces[iname] = {k: Variant(p.sig, p.value) for k, p in spec.properties.items()}
            out[ObjPath(path)] = ifaces
        return out

    def _set_discovering(self, val: bool, op: str) -> None:
        self.discovering = val
        spec = self.conn.objects[BLUEZ_ADAPTER]["org.bluez.Adapter1"]
        spec.properties["Discovering"].value = val
        self.conn.emit_properties_changed(BLUEZ_ADAPTER, "org.bluez.Adapter1", {"Discovering": Variant("b", val)})
        self.state["bt_discovery_events"].append({"op": op, "discovering": val, "ts": time.time(), "mono": time.monotonic()})
        self._flush_state()

    def _start_discovery(self, _msg: DBusMessage) -> None:
        self._set_discovering(True, "StartDiscovery")

    def _stop_discovery(self, _msg: DBusMessage) -> None:
        self._set_discovering(False, "StopDiscovery")

    def _inhibit(self, msg: DBusMessage) -> UnixFd:
        what, who, why, mode = str(msg.args[0]), str(msg.args[1]), str(msg.args[2]), str(msg.args[3])
        r_fd, w_fd = os.pipe2(os.O_CLOEXEC)
        iid = self.next_inhibit_id
        self.next_inhibit_id += 1
        now = time.time()
        mono = time.monotonic()
        self.inhibitors[iid] = {
            "id": iid,
            "what": what,
            "who": who,
            "why": why,
            "mode": mode,
            "acquired_ts": now,
            "acquired_mono": mono,
            "released_ts": None,
            "released_mono": None,
            "active": True,
            "r_fd": r_fd,
        }
        self._fd_to_inhibit[r_fd] = iid
        self.conn.watch_fd(r_fd, self._on_inhibit_fd_event, events=selectors.EVENT_READ)
        self._flush_state()
        # Note: `_send_raw` sends w_fd via SCM_RIGHTS synchronously during reply, then we close our copy!
        # Defer closing w_fd via one-shot cleanup or keep track? Wait: send_message happens AFTER handler returns!
        # So register w_fd to be closed right after pump/reply via a pending list.
        self._pending_close_fds.append(w_fd)
        return UnixFd(w_fd)

    _pending_close_fds: list[int] = []

    def _drain_pending_close_fds(self) -> None:
        while self._pending_close_fds:
            fd = self._pending_close_fds.pop()
            try:
                os.close(fd)
            except OSError:
                pass

    def _on_inhibit_fd_event(self, r_fd: int) -> None:
        iid = self._fd_to_inhibit.pop(r_fd, None)
        self.conn.unwatch_fd(r_fd, close_fd=True)
        if iid is not None and iid in self.inhibitors:
            info = self.inhibitors[iid]
            now = time.time()
            mono = time.monotonic()
            info["active"] = False
            info["released_ts"] = now
            info["released_mono"] = mono
            info["duration_ms"] = round((mono - info["acquired_mono"]) * 1000.0, 2)
            self._flush_state()

    def _set_uefi(self, msg: DBusMessage) -> None:
        self._log_login1("SetRebootToFirmwareSetup", enable=bool(msg.args[0]))

    def _log_login1(self, op: str, **details: Any) -> None:
        self.state["login1_calls"].append({"op": op, "ts": time.time(), **details})
        self._flush_state()

    def _emit_prepare_for_sleep(self, start: bool) -> None:
        spec = self.conn.objects["/org/freedesktop/login1"]["org.freedesktop.login1.Manager"]
        spec.properties["PreparingForSleep"].value = start
        self.conn.emit_signal("/org/freedesktop/login1", "org.freedesktop.login1.Manager", "PrepareForSleep", "b", (start,))
        self.state["prepare_for_sleep_events"].append({"start": start, "ts": time.time(), "mono": time.monotonic()})
        self._flush_state()

    def _apply_controls(self) -> None:
        for cmd in self.control.poll():
            op = cmd.get("cmd")
            if op == "set_ac":
                self._set_ac(bool(cmd.get("on_battery", False)))
            elif op == "set_degraded":
                self.perf_degraded = str(cmd.get("value", ""))
                self._sync_power_profiles()
            elif op == "set_can_hibernate":
                self.can_hibernate = str(cmd.get("value", "no"))
                self._flush_state()
            elif op == "prepare_for_sleep":
                self._emit_prepare_for_sleep(bool(cmd.get("start", True)))

    def serve(self) -> int:
        stop = install_stop_flag()
        write_json_atomic(
            self.args.ready_file,
            {"pid": os.getpid(), "bus_names": ["org.freedesktop.UPower", "org.bluez", "org.freedesktop.login1"]},
        )
        try:
            while not stop.is_set():
                self.conn.pump(0.02)
                self._drain_pending_close_fds()
                self._apply_controls()
        finally:
            self._drain_pending_close_fds()
            self.conn.close()
        return 0


def main() -> int:
    p = argparse.ArgumentParser(description="Mock UPower + PowerProfiles + BlueZ + logind D-Bus service")
    p.add_argument("--bus", default="session")
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    p.add_argument("--control-file", default="")
    p.add_argument("--sysfs-dir", default="")
    p.add_argument("--on-battery", action="store_true")
    p.add_argument("--can-hibernate", choices=("no", "yes"), default="no")
    p.add_argument("--bt-battery", type=int, default=65)
    return MockPowerBtServer(p.parse_args()).serve()


if __name__ == "__main__":
    raise SystemExit(main())
