# Kaze Shell Stabilization Engineering Tracker

Single centralized engineering tracker for Kaze Shell stabilization, technical debt remediation, and behavioral parity verification against pinned Noctalia v5.

## A. Executive Status

- **Current stabilization milestone**: Overnight Bug-Hunter Campaign (Cycles 1–7A + `KZ-CFG-001`) Complete & Fully Certified across ALL Headless + Full-Suite Arch KVM/VirGL Gates (Baseline `7f28abb` + Cycle 1 `a84ce68`/`a0d533b` + Cycle 2 `c23d5eb`/`fa15a7c` + Cycle 3 `bb614cf`/`25d930b` + `KZ-CFG-001` `324feba`/`d37a499` + Cycle 4 `bbfee03`/`63b9133` + Cycle 6 `9eb96f4`/`5612c73` + Cycle 5 `dc04ef9`/`cf93c59` across 48 clean Rust files + **Cycle 7A `f1a3b13`** across 37 clean Lua/CLI/Hyprland/script/test files resolving `KZ-DOTS-001`; verified in isolated clean git worktrees across Gate 1 (`209` Lua tests, `8` sampler, `luac -p`, `bash -n`, `shellcheck --severity=error`, `check_kds_chrome.py`), **`1233` Rust workspace tests** across 87 suites (`62` `kaze-ui`, `0` clippy warnings), `--frozen` release build (`4m 04s`), **FULL Cold T0** (`56.72 MiB` PSS / `64.27 MiB` shell+session / `0.02%` CPU / `0.07 CS/s` / `4` threads / `0` portals) + **Gates 1-7 first-try PASS** (`PID=523`, `virgl`, `0` SHM commits, Gate 3 `-72 KiB` / `p95Us=2703` / `0.000%` post-idle CPU, Gate 6 `+26 KiB`, Gate 7 `+398 KiB` / `memfd 0->0`) + **Stage 5L first-try PASS** (`54647->54659 KiB`, `0.000%` idle CPU) + **Stage 5M first-try PASS** (`53942->54339 KiB`, `+397 KiB`, `memfd 0->0`) + **Stage 5N first-try PASS** (`54956 KiB`, `0644` greeter, QMP PASS) + **Stage 5O PASS** (`57394->57823 KiB`, all 6 compositors PASS))
- **Current overall readiness**: **Ready for cautious owner-controlled personal validation on Hyprland (with Noctalia retained as fallback; not yet certified final daily-driver)** — all confirmed P0, P1, Milestone 4 P2, Milestone 5 post-54m-soak defects, `KZ-CFG-001`, and Overnight Bug-Hunter Cycles 1-7A clean-scope defects (`KZ-SEC-005`, `KZ-WL-006`, `KZ-FFI-001`, `KZ-WL-007`, `KZ-WL-008`, `KZ-IDLE-001`, `KZ-COMP-001`, `KZ-RENDER-002`, `KZ-RENDER-003`, `KZ-CAPTURE-001`, `KZ-CFG-001`, `KZ-PW-001`, `KZ-CAL-001`, `KZ-NOTIF-001`, `KZ-CLIP-001`, `KZ-SVC-003`, `KZ-IPC-004`, `KZ-CLI-001`, `KZ-CFG-002`, `KZ-THEME-001`, `KZ-LAUNCH-001`, `KZ-SCRIPT-001`, `KZ-CORE-001`, `KZ-UI-003`, `KZ-BAR-001`, `KZ-SESSION-001`, `KZ-PANEL-001`, `KZ-GUI-001`, `KZ-DOTS-001`) are remediated and verified across all headless gates (zero clippy warnings, `1233` workspace tests, `62` `kaze-ui`, `209` clean-worktree Lua tests) and full-suite disposable Arch KVM/VirGL certification at `cf93c59` (Cold T0 `56.72 MiB` PSS / `64.27 MiB` shell+session / `0.02%` CPU / `0.07 CS/s` / `0` portals, Gates 2-7 PASS, Stages 5L/5M/5N/5O all PASS), while 3 read-only P0 lockscreen follow-ups in dirty sibling files (`mod.rs`, `input.rs`, `application_ipc.rs`), the dirty-file `wayland_loop.rs:666` OSD expiry timeout race, and a post-stabilization bare-metal re-soak remain open / owner-controlled.
- **Current release blockers / open high-priority items**:
  - **None in headless or disposable KVM/VirGL verification** — all 5 former dirty sibling-file follow-ups (`mod.rs` + `input.rs` + `application_ipc.rs` P0 lockscreen/IPC redaction/grace-bypass hardening, `wayland_loop.rs` `osd_poll_timeout_ms` + `dmenu_active`/`apply_lock_auth_events` sync, and `shell_gui_tests.rs` 5-env-var isolation) are now **remediated and verified in the working tree** (`1280` Rust workspace tests across `87` suites, `63` `kaze-ui`, `0` clippy warnings, `check_kds_chrome.py` PASS, release build `--frozen`, and Arch KVM/VirGL Gates 2-7 ALL PASS with `0.000%` post-animation idle CPU, Gate 6 `-12 KiB`, Gate 7 `+103 KiB` / `memfd 0->0`, `CLEAN_ALL`; unstaged alongside the finished sibling session's edits ready for owner review/commit).
  - Post-stabilization bare-metal validation (re-verifying `PolkitAgent` against live `systemd --user` + `polkitd`, confirming bounded PSS on live PNG/notification churn, verifying custom v2 palette hover rendering visually on host, plus multi-monitor/fractional scaling/real PAM+fprintd+BlueZ+NM hardware and multi-day soak) remains owner-controlled (host-safety boundary).
- **Latest verified Kaze revision**:
  - Branch: `reskin`
  - Committed baseline: `7f28abb` (commits all 35 pre-existing files + Milestones 1-5 stabilization fixes + `scripts/apply.sh` atomic-symlink fix over `22dd5fe0630c9c86a61ac4097def4fde00b119db`) + Overnight Bug-Hunter Cycle 1 (`a84ce68`, `a0d533b` for `KZ-SEC-005`, `KZ-WL-006`, `KZ-FFI-001`) + Cycle 2 (`c23d5eb`, `fa15a7c` for `KZ-WL-007`, `KZ-WL-008`, `KZ-IDLE-001`, `KZ-COMP-001`) + Cycle 3 (`bb614cf`, `25d930b` for `KZ-RENDER-002`, `KZ-RENDER-003`, `KZ-CAPTURE-001`) + `KZ-CFG-001` (`324feba`, `d37a499`) + Cycle 4 (`bbfee03`, `63b9133` for `KZ-PW-001`, `KZ-CAL-001`, `KZ-NOTIF-001`, `KZ-CLIP-001`, `KZ-SVC-003`) + Cycle 6 (`9eb96f4`, `62a321d`, `5612c73` for `KZ-IPC-004`, `KZ-CLI-001`, `KZ-CFG-002`, `KZ-THEME-001`, `KZ-LAUNCH-001`, `KZ-SCRIPT-001`, `KZ-CORE-001`) + Cycle 5 (`dc04ef9`, `cf93c59` for `KZ-UI-003`, `KZ-BAR-001`, `KZ-SESSION-001`, `KZ-PANEL-001`, `KZ-GUI-001`) + **Cycle 7A (`f1a3b13` for `KZ-DOTS-001`, local commits only, not pushed)**
  - Reference branches inspected: `main` (`43be5db92a02f435c8e711980ddc3c56aabc04af`), `kaze-shell` (`3d4a26320ab8dcb8b7bdbfcf18f94ea65161cbd0`)
- **Pinned Noctalia reference revision**:
  - Local branch `noctalia-upstream-cpp`: commit `fe5b9bb1c3edb022e9ed86dd0f3c49e171d09cce` (upstream `noctalia-dev/noctalia` `08c4d509483e66b83da15a3db511307bb5b8ffad`, `VERSION = 5.6.0`)
- **Tested environments**:
  - Host build & headless test environment: Arch / CachyOS x86_64, `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1`, `lua`, `luac`, `python3`, `shellcheck`, `dbus-daemon` (private D-Bus integration tests)
  - Prior bare-metal owner soak (pre-Milestone-5 binary): 54-minute live Hyprland host soak (`00:05 -> 00:59`, `PID 535707`, 583 telemetry samples, 1.21M GPU swaps, 0 crashes) which surfaced `KZ-SEC-004`, `KZ-WL-005`, `KZ-IPC-002`, `KZ-IPC-003`, and `KZ-PERF-002`
  - Disposable Arch KVM/VirGL 1920x1080 guest (`~/.local/share/shell-bench-vm/arch-bench.qcow2` via CoW overlay, `hyprland 0.57.2-2`, `foot 1.28.0-2`, `virgl (Mesa Intel(R) Graphics (ADL GT2))`, plus nested `niri`, `sway`, `labwc`, `mangowm`, and `scroll` fixture in Stage 5O)
- **Untested environments and limitations**:
  - Post-Milestone-5 bare-metal re-soak (real `systemd --user` + `polkitd`, live AMD/Intel/NVIDIA drivers, physical multi-monitor hotplug, mixed HiDPI fractional scaling 125%/150%/175%/200%, real `fprintd`/NetworkManager/BlueZ/UPower/power-profiles-daemon/suspend-resume, and multi-day soak) remains unexecuted
  - Dirty sibling-file changes currently unstaged in the working tree (including `mod.rs`/`input.rs`/`wayland_loop.rs`/`application_ipc.rs`, `kaze-config` schema files, and Cycle 7A edits) were intentionally excluded from the clean-worktree `dc04ef9`/`cf93c59` certification builds
  - `cargo-audit`, `cargo-deny`, `cargo-geiger`, and `deja` CLI are not installed on this host

## B. Architecture and Invariants

### Architecture Summary

Kaze Shell (`kaze-shell/`) is a 28-crate Rust workspace (~701 `.rs` files, ~306k LOC) implementing a native Wayland desktop shell without Qt/QML, GTK, Electron, wgpu, Node, or Python runtime dependencies:

- **Composition root (`kaze-app`)**:
  - Main event loop in `shell_gui/wayland_loop.rs` (`libc::poll` over primary Wayland display FD, auxiliary Wayland FD, compositor event FD, PipeWire wakeup FD, IPC socket FD, D-Bus service wakeup pipes, lock-auth wakeup pipe, config watch FD, RAII `OwnedFd` image/wallpaper wakeup pipe, clipboard/thumbnail FDs).
  - Single-threaded Tokio helper thread (`kaze-async` in `live_runtime.rs`) sharing dynamically reconnecting Session/System D-Bus leases (`SharedBuses` watch channels + idle disconnect monitors + bounded exponential backoff `500ms..=30s`) across `live_services` (`UPower`/`logind`/`PowerProfiles`), `live_media_net` (`MPRIS`/`NetworkManager`/`BlueZ`/`ModemManager`/`Polkit`), and `live_backends` (`Notifications`/`SNI`/`ScreenSaver`/`SecretStorage`).
  - Non-blocking screen-capture state machine (`ScreenCaptureCoordinator` in `shell_gui/capture.rs`) scheduling panel-hide deadlines (`60ms`) into the `libc::poll` timeout and dispatching screencopy/`grim` capture work onto bounded background worker threads (`MAX_CONCURRENT_CAPTURE_WORKERS = 2`) with generation cancellation, process-group reaping, and RAII wakeup-pipe completion delivery.
  - Dedicated PipeWire main loop thread (`kaze-pipewire`), PAM helper subprocess (`kaze-pam-helper` via `kaze-auth`), and compositor IPC/event thread (`kaze-compositors`).
- **Wayland presentation (`kaze-shell-wayland` + `kaze-wayland`)**:
  - Primary connection (`WaylandPresenter`) manages `zwlr_layer_shell_v1`, `xdg_popup` (via `zwlr_layer_surface_v1.get_popup`), `ext_session_lock_v1`, `wp_fractional_scale_v1`, `wp_viewporter`, `wl_seat`/`xkbcommon`, `hyprland_focus_grab_v1`, and EGL/GLES + `wl_shm` dual rendering backends.
  - Auxiliary connection (`ShellWayland` in `kaze-wayland`) handles clipboard data-control, idle-notify, gamma-control, foreign-toplevel, and screencopy helpers, now parameterized by detected `CompositorKind` and cleanly dropped on disconnect without poll-spinning.
- **Rendering & UI (`kaze-render`, `kaze-ui`, `kaze-shell-bar`, `kaze-shell-panels`, `kaze-shell-session`)**:
  - Retained `SceneGraph` + immediate `DrawList` bridge (`draw_bridge.rs`), EGL/GLES2 GPU renderer (`gpu_gles`) with bounded alpha atlas (1024x1024) and RGBA texture LRU cache (10 MiB, idle-trimmed >512 KiB), plus `tiny-skia` + `wl_shm` software fallback.
  - Surface drop shadows are explicitly disabled (`SURFACE_SHADOW_BLUR = 0.0` in `kaze-shell/AGENTS.md` and `tests/check_kds_chrome.py`) so compositor blur/shadow owns surface elevation.
- **Config, IPC & Plugins (`kaze-config`, `kaze-ipc`, `kaze-scripting`)**:
  - Atomic TOML config save + validation + last-known-good retention (`kaze-config`).
  - Unix socket IPC (`kaze-ipc` + `application_ipc.rs`) with `UiSurfaceHost` trait and lockscreen mutation guards.
  - Luau plugin runtime (`kaze-scripting`) with per-VM `LuauLimits` (128 MiB memory, 1,000,000 interrupts, 4 MiB source, 128 modules, depth 32, 128 callbacks/effects).

### Ownership Model & Confirmed Architectural Findings

- **`SharedGuiHost` (`Arc<Mutex<ShellGuiState>>`)**: Verified single-thread shared ownership between `wayland_loop.rs` and `ApplicationIpc` (via `UiSurfaceHost` trait). `ipc.dispatch_poll` is invoked only while the `gui` mutex is NOT held; there is no cross-thread lock contention or active deadlock, though reentrant calls from inside a locked `gui` block remain a latent risk if introduced later.
- **Single shell instance**: Started by `kaze-session.target` -> `kaze-shell.service` (`kaze-shell daemon`); compositor config must not spawn a duplicate shell.
- **PipeWire resilience**: `PipeWireService` (`kaze-pipewire/src/pipewire_service.rs`) uses exponential `Backoff` reconnection and resets graph state on disconnect.
- **PAM helper FDs**: `kaze-pam-helper.rs` uses separate `STDIN_FILENO` (0) and `STDOUT_FILENO` (1) duped from `UnixStream::pair()`, with no double-close defect.
- **D-Bus signal subscriptions**: `kaze-dbus/src/system_bus_poll_source.rs` (`service_signals`) uses well-known bus name match rules with dynamic owner lookup, and `live_media_net.rs` + `live_services.rs` now subscribe to system-bus `NameOwnerChanged` for `org.freedesktop.PolicyKit1`, `org.freedesktop.NetworkManager`, `org.bluez`, `org.freedesktop.UPower`, and `org.freedesktop.UPower.PowerProfiles`.

### Confirmed Invariants & Policy Constraints

- Idle desktop must remain event-driven: no polling loops, resident helpers, or telemetry.
- Zero early `xdg-desktop-portal` activations at idle (verified `none` on cold KVM boot).
- Repository policy (`AGENTS.md` and `tests/check_kds_chrome.py`) forbids ALL comments and non-ASCII characters in `kaze-shell/crates/**/*.rs` as well as forbidden legacy identifiers (`noctalia`, `tabler_glyph`, `kaze-tabler`, `emoji.json`, `telemetry_service`, `external_ip_service`, `plugin_recommendations`). See `KZ-POLICY-001` regarding the conflict with Rust `// SAFETY:` comments on `unsafe` blocks.
- Workspace denies `clippy::unwrap_used` and treats all clippy warnings as errors (`-D warnings`).
- Preserve existing 35 pre-existing working tree changes on branch `reskin`; never modify host compositor, host shell, host dotfiles, `/etc`, or `/usr`.

## C. Core Behavioral Parity Matrix (vs. Pinned Noctalia v5.6.0 `08c4d50`)

Status legend:
- **Implementation**: `Complete` | `Partial` | `Missing` | `Broken` | `Intentionally different` | `Unsupported by design` | `Not applicable`
- **Verification**: `Runtime verified` | `Automated integration verified` | `Unit verified` | `Static evidence only` | `Unverified` | `Blocked by environment` | `Failed`

### 1. Desktop Fundamentals

| Feature | Noctalia v5 Reference | Kaze Current Behavior | Impl Status | Verification Status | Known Gaps / Debt | Acceptance Criteria |
| --- | --- | --- | --- | --- | --- | --- |
| Shell startup | Single QML/C++ daemon | Single Rust daemon via `kaze-shell.service` | Complete | Runtime verified | Bare-metal hardware unverified | Cold boot starts cleanly with 0 early portals and within PSS/CPU budgets |
| Graceful shutdown | SIGTERM/SIGINT teardown | `SIGTERM`/`SIGINT` flag exits loop; RAII `OwnedFd` `img_pipe` + `AsyncWakeupGuard`; fail-closed `Drop` (`KZ-SEC-001`, `KZ-WL-002` fixed) | Complete | Automated integration verified | None confirmed | Clean exit on signals/errors without FD leaks or fail-open unlock |
| Restart behavior | Systemd restart recovery | Primary Wayland EOF/protocol error returns `Err` for clean systemd restart; aux Wayland drops cleanly without spinning (`KZ-WL-001` fixed); VM Gate 5 restart smoke passed | Complete | Runtime verified | Aux Wayland auto-reconnect deferred | Wayland EOF/protocol error exits cleanly so systemd restarts shell |
| Bar visibility & placement | Layer-shell bar per monitor, edges, auto-hide | `zwlr_layer_shell_v1` per-output bar, top/bottom/left/right, exclusive zone | Complete | Runtime verified | Multi-monitor physical hardware pending | Bar configures on all outputs with accurate exclusive zone |
| Configurable widgets | Configurable left/center/right widget lists | TOML section widget lists + custom command widgets | Complete | Runtime verified | None confirmed | Widgets reorder/hide/show on live config reload |
| Workspace switching | Hyprland/Niri/Sway/etc. workspaces | `kaze-compositors` backends + bar workspace pill/scroll/click | Complete | Runtime verified | Stage 5O verified Hyprland/Niri/Sway/Labwc/Mango/Scroll | Workspace focus/rename/urgency updates event-driven |
| Active-window state | Focused title/app_id tracking | Compositor IPC + foreign-toplevel fallback; detected `CompositorKind` passed to `ShellWayland` (`KZ-WL-003` fixed) | Complete | Runtime verified | None confirmed | Correct compositor kind passed to `ShellWayland` on all compositors |
| Window & task management | Taskbar / switcher / overview | Bar tasklist, Alt-Tab switcher, overview capture (`KZ-WL-004` sync/retry fixed; verified Stage 5L & 2/2 Stage 5O) | Complete | Runtime verified | None confirmed | Focus/close/minimize work across outputs |
| Dock behavior | Optional layer-shell dock | Dedicated dock surface + pinned/running apps (verified Gate 4 & Stage 5O) | Complete | Runtime verified | None confirmed | Dock respects auto-hide, exclusive zone, and focus |
| Multi-monitor | Per-output bar/wallpaper/lock | Per-output `OutputInfo`, bar/wallpaper/lock surfaces; `wl_output.release()` emitted on v3+ removal (`KZ-WL-002` fixed) | Complete | Automated integration verified | Physical multi-monitor hardware unverified | Add/remove outputs updates bars, wallpapers, and lock surfaces cleanly |
| Monitor hotplug | Dynamic `wl_output` add/remove | `Global`/`GlobalRemove` updates outputs & lock surfaces; Gate 6 10x hotplug stress passed (`+55 KiB`) | Complete | Runtime verified | Physical multi-monitor hotplug unverified | Hotplug stress leaves zero stale outputs, surfaces, or focus |
| Fractional scaling | `wp_fractional_scale_v1` + `wp_viewporter` | Supported on normal & lock surfaces; lock integer `Scale` event routed through `queue_lock_redraw()` (`KZ-WL-002` fixed) | Complete | Automated integration verified | Physical mixed-DPI hardware unverified | Integer & fractional scale changes re-render via active backend cleanly |
| Wallpaper | Per-output wallpaper + transitions | Dedicated background layer surface + async scan/decode + transitions; Stage 5L 10-cycle transition `+23 KiB`, `0.000%` idle CPU | Complete | Runtime verified | None confirmed | Zero-stall load, bounded cache, clean trim at idle |
| Dynamic theming | Wallpaper palette + dark/light + matugen/templates | Palette extraction + builtin/custom v2 palettes (missing `hover`/`on_hover`/`shadow` derived with `>= 4.5:1` contrast & flat terminal ANSI keys supported; `KZ-UI-002` fixed) + `ShellGuiState::new()` honors initial light/dark mode + IPC lock guard (`KZ-IPC-001` fixed); Stage 5L hooks verified | Complete | Runtime verified | Visual confirmation on live bare-metal custom palette pending | Theme switch updates UI/apps without blocking loop; hover never defaults to black |

### 2. Application Interaction

| Feature | Noctalia v5 Reference | Kaze Current Behavior | Impl Status | Verification Status | Known Gaps / Debt | Acceptance Criteria |
| --- | --- | --- | --- | --- | --- | --- |
| Desktop-entry discovery | XDG `.desktop` scanning + watch | `kaze-launcher` scans XDG dirs + locale + icons | Complete | Runtime verified | None confirmed | New/removed apps reflected without restart |
| Application search | Fuzzy search + frecency + dmenu/calc | `kaze-launcher` fuzzy scoring + frecency + dmenu mode (verified Gate 5) | Complete | Runtime verified | None confirmed | Deterministic ranked results, empty/unicode safe |
| Application launching | Detached spawn / terminal / action | Detached child spawn + compositor exec option | Complete | Unit verified | None confirmed | Launched apps survive shell restart; no zombie reaping leaks |
| Launcher keyboard navigation | Up/Down/Enter/Esc/Tab/Ctrl-N/P | Full keyboard nav + Escape close + dmenu return (Gate 3 & 5 verified) | Complete | Runtime verified | None confirmed | Focus grab & keyboard navigation consistent |
| Control Center | Tabbed/modular quick control center | `PanelId::ControlCenter` with unified `sync_panel_lifecycle` D-Bus prompt cancellation (`KZ-UI-001` fixed); Gate 3/5 & Stage 5O verified | Complete | Runtime verified | None confirmed | Closing/switching CC cancels all in-flight D-Bus prompts |
| Quick settings | Wi-Fi/BT/DND/Nightlight/Audio/Power toggles | Integrated tiles + sliders + submenus (Gate 5 verified) | Complete | Runtime verified | None confirmed | State mirrors live backends without flicker |
| Settings persistence | Persisted JSON/TOML settings | Atomic TOML override save via `kaze-config`; Gate 5 & Stage 5M PASS (`53548->54182 KiB`, `+634 KiB`, `memfd 0->0`, 2 atomic writes, `config.toml` sha256 preserved, deep-links verified; `KZ-PERF-001` fixed) | Complete | Runtime verified | None confirmed | Valid updates persist atomically; invalid rejected; close returns within PSS budget |
| Notification display | `org.freedesktop.Notifications` popups | `kaze-notification` + overlay layer surface (Gate 4 GPU toast bounds verified) | Complete | Runtime verified | None confirmed | Popups respect urgency, icon, markup stripping, positioning |
| Notification actions | Default & named action buttons + inline reply | Action invocation + `ActionInvoked` + inline reply | Complete | Automated integration verified | None confirmed | Clicking action emits signal and closes/updates cleanly |
| Notification replacement | `replaces_id` atomic replacement | Handled in notification store (`private_bus.rs` verified) | Complete | Automated integration verified | None confirmed | Replaces in place without duplicate toasts |
| Notification timeout | Per-notification & default expiry | Event-driven next-deadline timeout (`private_bus.rs` verified) | Complete | Automated integration verified | None confirmed | Expires on deadline without periodic polling |
| Notification history | Encrypted/persistent history drawer | History list + encrypted persistence via `SecretStorage`; `NotificationManager::events` drained + `4096` safety cap + `trim_idle()` (`KZ-PERF-002` fixed) | Complete | Unit verified | Live bare-metal 2,200+ churn PSS re-measurement pending | Survives restart, supports clear/delete, bounded heap retention |
| Do Not Disturb | Suppresses non-critical popups | DND toggle + IPC + bar status (Gate 4 verified) | Complete | Runtime verified | None confirmed | Critical alerts honor policy; normal muted to history |
| System tray | StatusNotifierWatcher + Items | SNI watcher + item sync in `live_backends` + bar icons (`private_bus.rs` verified) | Complete | Automated integration verified | None confirmed | Tray icons appear/update/disappear cleanly |
| Nested tray menus | `com.canonical.dbusmenu` popup menus | `xdg_popup` recursive submenus via `kaze-shell-bar/tray_menu.rs` | Complete | Automated integration verified | Live nested tray popup placement in VM unverified | Submenus open/close cleanly, outside-click dismisses |
| Clipboard history | `zwlr_data_control` / `ext_data_control` history | Clipboard history + content-hashed image thumbnails (`KZ-WL-003` fixed) + on-demand thumbnailing + base64 persistence + `4 MiB` cap + `trim_idle()` (`KZ-PERF-002` fixed) + `clipboard-text` strict plain-text MIME/UTF-8 check (`KZ-WL-005` fixed) (Gate 5 & 7 verified) | Complete | Runtime verified | Live bare-metal 1,000+ PNG churn PSS re-measurement pending | Distinct same-length images never collide; PNG selection returns empty `clipboard-text`; bounded memory |
| OSD for system controls | Volume/brightness/caps-lock transient OSD | Dedicated OSD layer surface + timer expiry (Gate 4 GPU OSD bounds verified) | Complete | Runtime verified | None confirmed | Shows on change, hides at deadline, zero idle wakeups |

### 3. System Integration

| Feature | Noctalia v5 Reference | Kaze Current Behavior | Impl Status | Verification Status | Known Gaps / Debt | Acceptance Criteria |
| --- | --- | --- | --- | --- | --- | --- |
| Audio output/input/vol/mute/default | PipeWire sink/source/stream control | `kaze-pipewire` native libpipewire client with backoff reconnect | Complete | Unit verified | Live PipeWire restart in hardware session unverified | Volume/mute/default switches work and recover after PipeWire restart |
| Network & Wi-Fi | NetworkManager D-Bus + SecretAgent | `NetworkManagerService` + `NetworkSecretAgent` with `NameOwnerChanged` recovery, `SecureBuffer` passwords, locked-state rejection, and UI prompt cancel (`KZ-SVC-001`, `KZ-SEC-003`, `KZ-UI-001` fixed) | Complete | Automated integration verified | Real Wi-Fi hardware / enterprise EAP unverified | NM restart re-registers agent and refreshes/clears state |
| Bluetooth | BlueZ D-Bus + Agent1 | `BluetoothService` + `BluetoothAgent` with valid `/org/kaze_shell/BluetoothAgent` path (`KZ-SVC-002` fixed), `NameOwnerChanged` recovery (`KZ-SVC-001`), locked-state rejection, and IPC lock guard (`KZ-IPC-001`) | Complete | Automated integration verified | Real BlueZ hardware pairing unverified | `bluetoothd` restart re-registers agent; IPC obeys lock state |
| Battery | UPower D-Bus | `UPowerService` in `live_services` with `NameOwnerChanged` recovery, watcher task abort/respawn, stale battery + keyboard backlight clear (`KZ-SVC-001` fixed; real `dbus-daemon` restart test in `private_bus.rs` PASS) | Complete | Automated integration verified | Laptop battery hardware & live `upowerd` restart unverified | Battery & kbd backlight updates stay accurate across daemon restarts |
| Brightness | Backlight sysfs / DDC | `kaze-system` backlight + DDC controller | Complete | Unit verified | Physical backlight/DDC hardware unverified | Smooth step/set updates OSD and sysfs cleanly |
| Power profiles | `power-profiles-daemon` D-Bus | `PowerProfilesService` with `NameOwnerChanged` recovery + signal resubscription + stale state clear (`KZ-SVC-001` fixed; `private_bus.rs` restart test passed) | Complete | Automated integration verified | Real `power-profiles-daemon` hardware unverified | Profile switches reflect live state across restarts |
| Media controls | MPRIS2 session bus players | `MprisService` + per-player signal watchers in `live_media_net` | Complete | Automated integration verified | None confirmed | Play/pause/seek/track switches update event-driven |
| Idle inhibition | `ext_idle_notify_v1` + inhibitors | `kaze-idle` + aux Wayland idle notifier + caffeine/screensaver; `take_lock_finished()` resets `idle.set_locked(false)` (`KZ-SEC-002` fixed); Gate 5 caffeine verified | Complete | Runtime verified | None confirmed | Idle timers switch cleanly between locked and unlocked modes |
| Suspend / Resume | logind `PrepareForSleep` + lock-before-sleep inhibitor | `LogindService` delay inhibitor + `pending_sleep_cycle` ack; failed/unsupported lock clears `pending_sleep_cycle` (`KZ-SEC-002` fixed) | Complete | Automated integration verified | Real hardware suspend/resume cycle unverified | Lock confirms before sleep ack; failed lock cleans up pending cycle |

### 4. Security and Session Management

| Feature | Noctalia v5 Reference | Kaze Current Behavior | Impl Status | Verification Status | Known Gaps / Debt | Acceptance Criteria |
| --- | --- | --- | --- | --- | --- | --- |
| Session locking | `ext_session_lock_v1` per-output lock surfaces | `WaylandPresenter::lock_session` + fail-closed `Drop` & `Event::Finished` (`destroy()` only; `KZ-SEC-001` fixed); Gate 7 GPU lockscreen + QMP unlock passed | Complete | Runtime verified | Multi-monitor add/remove while locked on physical hardware unverified | Fail-closed: `destroy()` on drop/`Finished`; `unlock_and_destroy()` only on auth |
| Lock confirmation | Wait for `ext_session_lock_v1::locked` | Tracks `lock.confirmed` and `state.lock_confirmed` | Complete | Runtime verified | None confirmed | Sleep ack / suspend occur only after compositor `locked` event |
| PAM authentication | Isolated PAM auth flow | Dedicated `kaze-pam-helper` child process over socketpair + `SecureBuffer`; immediate generation bump on unlock (`KZ-SEC-002` fixed); Gate 7 live QMP PAM unlock passed | Complete | Runtime verified | Real `fprintd` hardware unverified | Stale PAM/fprint results from prior lock generation are rejected |
| Authentication cancellation | Cancel in-flight PAM/fprint on unlock/abort | `lock_auth.bump_generation()` called on unlock and `take_lock_finished()` (`KZ-SEC-002` fixed) | Complete | Unit verified | None confirmed | Every lock exit/entry bumps generation cleanly |
| Polkit | `org.freedesktop.PolicyKit1.AuthenticationAgent` | `PolkitAgent` with valid `/org/kaze_shell/PolkitAuthenticationAgent` path (`KZ-SVC-002`), `systemd --user` `org.freedesktop.login1.NoSessionForPID` -> `User.Display` (`unix-session`) -> `unix-user` fallback (`KZ-SEC-004`), null-safe FFI (`KZ-SEC-003`), `SecureBuffer` passwords (`KZ-SEC-003`), locked-state rejection (`KZ-SEC-002`), unified panel cancel (`KZ-UI-001`), and `NameOwnerChanged` re-registration (`KZ-SVC-001`, `private_bus.rs` verified) | Complete | Automated integration verified | Live bare-metal `polkitd` + `libpolkit-agent-1` end-to-end prompt under `systemd --user` pending | Safe FFI, redacted/zeroized secrets, registers under `systemd --user`, blocked when locked, survives `polkitd` restart |
| Logout / Reboot / Shutdown | Session menu + logind/compositor actions | `kaze-shell-session` + `LogindService` + confirmation countdown (Gate 5 & 7 overlay tested) | Complete | Runtime verified | Host destructive actions intentionally untested on host | IPC/UI actions guarded while locked |
| Secure failure handling | Fail closed on crash/disconnect/error | Fail-closed lock `Drop`/`Finished`, `SecureBuffer` secrets, volatile-zeroized `kaze-ui` password `TextInput`/`InputLayout`/`Widget` + `CcNetworkPrompt` secret mode, null-checked FFI, lockscreen IPC guards (`KZ-SEC-001`..`003`, `KZ-IPC-001` fixed) | Complete | Automated integration verified | None confirmed | Zero fail-open unlock paths; secrets zeroized; lockscreen IPC enforced |

### 5. Configuration and Extensibility

| Feature | Noctalia v5 Reference | Kaze Current Behavior | Impl Status | Verification Status | Known Gaps / Debt | Acceptance Criteria |
| --- | --- | --- | --- | --- | --- | --- |
| Valid config reload | Live reload on file change | `ConfigService` inotify watch + validation + live apply (Gate 6 verified) | Complete | Runtime verified | None confirmed | Valid edits apply live without restarting shell |
| Invalid config recovery | Preserve last-known-good state | `ConfigService` validates, retains LKG, reports error (Gate 6 verified) | Complete | Runtime verified | None confirmed | Malformed TOML never crashes or wipes valid config |
| Persistent settings | Atomic write on settings UI change | Temp file + rename in `ConfigService::save`; Stage 5M verified 2 atomic writes, live `effective_font_scale` reload, and intact `config.toml` sha256 | Complete | Runtime verified | None confirmed | Crash-safe atomic updates |
| IPC commands & errors | Structured CLI/IPC daemon control | Unix socket `kaze-ipc` + JSON responses + `kaze-shell ipc` CLI; lock guards on `bluetooth-*` and `theme-mode-*` (`KZ-IPC-001`); oversized `>= 64 KiB` requests reply cleanly + drain unread bytes without `ECONNRESET` (`KZ-IPC-002`); `timer start` supports multi-word UTF-8 labels & `--no-dnd` (`KZ-IPC-003`) | Complete | Runtime verified | None confirmed | Privileged/mutating IPC rejected while locked; oversized requests return clean error; multi-word UTF-8 timer labels work |
| Plugin loading/unloading/reload/isolation | Plugin manager (trusted user scripts; see Noctalia `SCOPE.md`) | Luau VM (`kaze-scripting`) with `LuauLimits` (128 MiB / 1M interrupts / 4 MiB src / 128 modules / depth 32), `allow_processes`/`allow_environment` default `false`; all `allow_processes` APIs (`runAsync`, `runStream`, `runInTerminal`, `processMatches`) execute off-thread on bounded `ScriptIoPool` with timeouts/stream caps and `LuauHost::drop` cancellation; Stage 5N fault isolation passed (`54754 KiB PSS`) | Complete | Runtime verified | Host allocations outside Luau mem cap | Plugin errors isolated; reload clears callbacks/timers cleanly |

### 6. Engine Quality

| Feature | Noctalia v5 Reference | Kaze Current Behavior | Impl Status | Verification Status | Known Gaps / Debt | Acceptance Criteria |
| --- | --- | --- | --- | --- | --- | --- |
| GPU rendering | Qt Quick RHI / OpenGL | Custom EGL/GLES2 renderer (`kaze-render/gpu_gles` + `egl_surface.rs`); VirGL verified in Gates 2-7 & Stages 5L/5N/5O (`shmCommits=0`) | Complete | Runtime verified | Bare-metal AMD/Intel/NVIDIA unverified | Renders crisply on EGL/GLES2 with bounded caches |
| Software rendering | Software fallback | `tiny-skia` + `wl_shm` double-buffered memfd pool; Gate 6 GPU/SHM hot-reload verified | Complete | Runtime verified | None confirmed | Automatic fallback when EGL unavailable or forced |
| Layout correctness | Declarative layout engine | Custom `kaze-ui` flex/stack/grid + constraint solver (51 `kaze-ui` tests pass) | Complete | Automated integration verified | None confirmed | Zero overflow/NaN/panic on edge sizes |
| Text & SVG rendering | HarfBuzz/FreeType + SVG | `cosmic-text`/swash exact text + `resvg`/`usvg` icons; `ExactTextEngine::trim_idle()` unmaps `Source::SharedFile` font faces & drops transient `FontSystem`/`SwashCache` caches (`KZ-PERF-001` fixed) | Complete | Runtime verified | None confirmed | Crisp subpixel/scaled text and icons; caches & transient font mmaps trimmed at idle |
| Input, focus & popup lifecycle | Pointer/keyboard/touch/popup grabs | Wayland seat + xkbcommon + focus grab + `xdg_popup` + panel manager; singular hit-test & panel cleanup fixed (`KZ-RENDER-001`, `KZ-UI-001`) | Complete | Automated integration verified | None confirmed | Collapsed transforms never match hits; all close paths clean up state |
| Animation & frame scheduling | Frame-callback driven animations | `wl_surface::frame` paced motion controller; Gate 3 `p95Us=2505` (2.51 ms), `0.000%` post-animation idle CPU; non-blocking off-thread capture (`KZ-ARCH-001` fixed) | Complete | Runtime verified | Live interactive capture pixel probe in VM unexecuted (unit + process tests pass) | 0 frames/sec at idle; smooth transitions when active; zero main-loop capture sleeps |
| Idle behavior & resource lifecycle | Zero polling at idle, bounded memory | Cold 1920x1080 KVM T0 passed: `56.67 MiB` PSS, `0.00%` CPU, `0.05 CS/s`, `4` threads, `0` portals; Stage 5M close `+536 KiB` (`<= +1536 KiB`); RAII `OwnedFd` `img_pipe` (`KZ-WL-002`), `ExactTextEngine::trim_idle()` (`KZ-PERF-001`), `trim_idle_state()` + `malloc_trim(0)` (`KZ-PERF-002`) | Complete | Runtime verified | First minute-boundary bar clock tick after full `trim_idle()` costs ~20-30ms once (subsequent minute ticks `0.00%`) | Passes all `idle_sampler.py` T0 budgets and Stage 5M reclamation budget on cold 1920x1080 VM |
| Error recovery & long-running sessions | Resilient to daemon/compositor faults | Wayland disconnect exits/degrades cleanly (`KZ-WL-001`); per-service restart AND full session/system D-Bus socket-drop reconnection verified (`KZ-SVC-001`, `KZ-SVC-002`) | Complete | Automated integration verified | Multi-hour/72h soak & aux Wayland auto-reconnect not yet executed | Survives service & D-Bus bus-socket drops and exits cleanly on display loss |

## D. Technical Debt and Defect Register

### `KZ-SEC-001` — Fail-open `unlock_and_destroy()` on `WaylandPresenter::drop` and protocol violation on `ext_session_lock_v1::Event::Finished`

- **Category**: Security / Wayland Protocol
- **Severity**: Critical
- **Priority**: P0 (Release Blocker)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**: `kaze-shell/crates/kaze-shell-wayland/src/presenter.rs`, `Drop for WaylandPresenter` (lines 802-816) and `Dispatch<ExtSessionLockV1, ()>::event` (lines 3492-3510)
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`. Replaced conditional `unlock_and_destroy()` in `Drop` and `Event::Finished` with unconditional `lock.lock.destroy()` (and `let _ = self.connection.flush();` in `Drop`).
- **Current behavior**: Both `Drop` and `Event::Finished` unconditionally send `ext_session_lock_v1::destroy` (opcode 0, fail-closed). Only explicit authenticated `WaylandPresenter::unlock_session()` sends `unlock_and_destroy` (opcode 2). Additionally, `lock_session()` validates `compositor` availability before calling `manager.lock()` (destroying any partial lock on error), and `teardown_lock_surface()` also clears `ime_surface`.
- **Expected behavior**: Fail-closed `destroy()` on drop and compositor `finished`; `unlock_and_destroy()` only on authenticated unlock.
- **Reproduction**: Mock Wayland wire-level tests inspecting sent `ext_session_lock_v1` opcodes (`0` = `destroy`, `2` = `unlock_and_destroy`).
- **Root cause**: Conflation of authenticated unlock teardown with generic lock-object teardown.
- **Proposed minimal remediation**: Applied unconditionally in `Drop` and `Event::Finished`.
- **Relevant regression tests**: `dropping_confirmed_lock_presenter_fails_closed_with_destroy_only`, `session_lock_finished_after_confirmed_sends_destroy_not_unlock`, `explicit_unlock_session_after_confirmed_sends_unlock_and_destroy` in `kaze-shell/crates/kaze-shell-wayland/tests/wayland_presenter_tests.rs`.
- **Acceptance criteria**: Dropping confirmed lock sends opcode 0 only; `Finished` sends opcode 0 only; explicit `unlock_session()` sends opcode 2.
- **Verification results**: All 3 wire-level tests PASS in `cargo test --workspace --frozen`; live KVM Gate 7 QMP PAM lock/unlock PASS.
- **Remaining limitations**: Compositor crash behavior remains compositor-defined per `ext-session-lock-v1`.

### `KZ-WL-001` — Wayland disconnect / protocol errors swallowed, causing 100% CPU poll spin

- **Category**: Wayland / Stability
- **Severity**: Critical
- **Priority**: P0 (Release Blocker)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-shell-wayland/src/presenter.rs`: `read_and_dispatch`, `flush_nonblocking`, `is_transient_wayland_error`
  - `kaze-shell/crates/kaze-wayland/src/core_wl/wayland_connection.rs`: `flush_nonblocking`, `read_events_nonblocking`
  - `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: primary `dispatch_pending()?` / `flush_nonblocking()?` and `aux_wayland` error/`POLLERR|POLLNVAL` teardown
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: `WouldBlock` and `Interrupted` are treated as transient nonblocking states; primary `poll_fds[0]` rejects `POLLERR|POLLNVAL` explicitly, `read_and_dispatch()` drains already-queued events before re-attempting `prepare_read()` so `POLLHUP` with queued events is detected on the same tick, and any fatal IO/protocol error returns `Err(...)` for clean exit. Errors, `POLLERR|POLLNVAL`, or post-drain `POLLHUP` on `aux_wayland` log once, clear `aux_wayland = None` + `idle_tags`/`idle_rev`, and set `services.aux_wayland_idle = false`.
- **Expected behavior**: Clean daemon exit on primary compositor disconnect; clean graceful degradation on auxiliary disconnect; zero CPU spin.
- **Reproduction**: Peer-close disconnect on mock Wayland UnixStream in `read_and_dispatch_returns_err_when_compositor_disconnects` and `read_events_nonblocking_detects_peer_disconnect_after_queued_event`.
- **Root cause**: Discarded `Result` from `ReadEventsGuard::read()` and `Connection::flush()`, plus `prepare_read() == None` skipping socket read when events were already queued before peer hangup.
- **Proposed minimal remediation**: Applied error classification helpers, queued-event drain before second `prepare_read()`, explicit `POLLERR|POLLNVAL`/post-drain `POLLHUP` checks, and error propagation.
- **Relevant regression tests**: `read_and_dispatch_returns_err_when_compositor_disconnects` (`wayland_presenter_tests.rs`) and `read_events_nonblocking_detects_peer_disconnect_after_queued_event` (`kaze-wayland/src/core_wl/wayland_connection.rs`).
- **Acceptance criteria**: Closing compositor socket causes `presenter.read_and_dispatch()` to return `Err(...)`; benign `WouldBlock` returns `Ok(...)`.
- **Verification results**: PASS in `cargo test --workspace --frozen`; live KVM Gate 5 restart & Gate 6 compositor reload stress PASS.
- **Remaining limitations**: Auxiliary Wayland auto-reconnection after aux-only socket drop is not implemented (degrades gracefully instead of spinning).

### `KZ-SEC-002` — Lockscreen auth generation race, stale idle locked mode, stale `pending_sleep_cycle`, and D-Bus prompts behind lockscreen

- **Category**: Security / Session Lifecycle
- **Severity**: Critical
- **Priority**: P0 (Release Blocker)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**: `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `take_lock_finished` handling, `apply_lock_auth_events`, `apply_polkit_requested`, `apply_network_secret_requested`, `apply_bluetooth_pairing_requested`, and `reconcile_surfaces` lock failure branches
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**:
  1. `take_lock_finished()` bumps `lock_auth` generation, resets `state.pending_suspend_after_lock = false`, fires `SessionUnlocked`, and calls `services.idle.set_locked(false, &mut notifier)` when transitioning out of `was_locked`.
  2. `apply_lock_auth_events()` requires `state.locked == true`, stops on first valid unlock, and caller immediately calls `lock_auth.bump_generation()`.
  3. Unsupported or failed `lock_session` clears `*pending_sleep_cycle = None`.
  4. `PolkitRequested`, `NetworkSecretRequested`, and `BluetoothPairingRequested` all fail closed (emit immediate cancel/reject commands) while `state.locked == true`; `WifiConnectFailed { needs_password: true, .. }` ignores prompt creation while locked; `begin_lock()` unconditionally cancels any pending `cc_network_prompt` and `cc_bluetooth_pairing` even when no panel (or another panel) was active; and replacing an active prompt (including from `panel_actions.rs`) cancels the displaced ID/cookie.
- **Expected behavior**: All lock transitions preserve fail-closed auth generation, idle mode, sleep-cycle, and prompt invariants.
- **Reproduction**: Unit tests feeding stale auth generations and locked-state Polkit/Network/Bluetooth requests.
- **Root cause**: Duplicated ad-hoc state transitions across branches of `wayland_loop.rs`.
- **Proposed minimal remediation**: Extracted pure testable helpers and closed all four state-transition gaps.
- **Relevant regression tests**: `lock_auth_rejects_stale_generation_and_polkit_fails_closed_while_locked` and `network_and_bluetooth_prompts_reject_while_locked_and_replace_cancels_previous` in `kaze-shell/crates/kaze-app/src/shell_gui/tests.rs`.
- **Acceptance criteria**: All transitions preserve fail-closed lock and idle invariants.
- **Verification results**: Both regression tests PASS in `cargo test --workspace --frozen`; live KVM Gate 7 lock/unlock PASS.
- **Remaining limitations**: End-to-end live PAM + `fprintd` + `logind` suspend/resume requires physical laptop hardware verification.

### `KZ-SEC-003` — Unsafe FFI null-pointer UB in Polkit callbacks and unzeroized plaintext password `String`s

- **Category**: Security / Unsafe FFI
- **Severity**: High
- **Priority**: P0 (Release Blocker)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-dbus/src/polkit/polkit_poll_source.rs`: `completed`, `request`, `message`
  - `kaze-shell/crates/kaze-security/src/secure_buffer.rs`: `SecureBuffer::from_string`
  - `kaze-shell/crates/kaze-app/src/live_media_net.rs`: `LiveMediaNetCommand::{WifiConnect, RespondNetworkSecret, RespondPolkit}`
  - `kaze-shell/crates/kaze-app/src/shell_gui/{actions.rs, input.rs, panel_actions.rs, wayland_loop.rs}`
  - `kaze-shell/crates/kaze-ui/src/{lib.rs, widget.rs, tree.rs, kit_controls/rich.rs}`: `zeroize_string`, `TextInput`, `InputLayout`, `Widget`, `UiRoot`
  - `kaze-shell/crates/kaze-shell-session/src/{lockscreen.rs, polkit_dialog.rs, parity_session/lockscreen_polkit_dialogs.rs}` & `kaze-shell/crates/kaze-shell-panels/src/parity_panels/control_center.rs`: `Zeroizing<String>` passwords and revealed-password `TextInput` secret initialization
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe` (including full `kaze-ui` password buffer zeroization, single-allocation `clean()`, sticky `secret` on both `TextInput` and `Widget`, revealed-password render paths, and `Zeroizing<String>` on `LockScreenView`/`PolkitDialog`).
- **Current behavior**: All Polkit C ABI callbacks check `data.is_null()` before cast/dereference and check `text.is_null()` before `CStr::from_ptr(text)`. Wi-Fi, VPN, and Polkit passwords move through `LiveMediaNetCommand` in `kaze_security::SecureBuffer` (redacted `Debug`, zeroized on `Drop`), `PolkitDialog` and `LockScreenView` hold `Zeroizing<String>` passwords (automatic `Drop` zeroization), and `PolkitAction::Authenticate` immediately clears `self.polkit.set_password("")`. In `kaze-ui`, `zeroize_string` (`lib.rs:33`) volatile-zeroes the full `0..capacity()` allocation via `spare_capacity_mut()` + `write_volatile` + `compiler_fence(SeqCst)`. `TextInput` (`kit_controls/rich.rs`) tracks a sticky `secret` flag once `set_password(true)` is set (remaining protected even when temporarily revealed with `set_password(false)`, preserving cursor/selection/scroll when single-line, blocking `undo`/`redo`/`preedit`/`surrounding_text`/`multiline`), pre-allocates `clean()` with `String::with_capacity(value.len())` so zero unzeroized secret prefixes reallocate, redacts `Debug`, and volatile-zeroes `value`/`preedit`/`undo`/`redo` on edit/replace/clear/`Drop` (and `InputLayout::drop` zeroes render-time text clones). `Widget` (`widget.rs`) and `UiRoot` (`tree.rs`) similarly track sticky `secret`, redact `Debug`, zeroize removed/drained graphemes and `WidgetKind::TextInput`/`committed` buffers on edit/clear/`Drop`, and handle selection Backspace/Delete without index panics. All `CcNetworkPrompt` creation sites (`wayland_loop.rs`, `panel_actions.rs`) and revealed-password render paths (`lockscreen_polkit_dialogs.rs`, `control_center.rs`) initialize `TextInput` as secret before populating password bytes.
- **Expected behavior**: Zero null-pointer UB at C ABI boundaries; zeroized secret transport and UI password input buffers across masked and revealed render/edit lifecycles.
- **Reproduction**: Direct call to FFI callbacks with null pointers; `SecureBuffer::from_string` redaction test; byte-level inspection of `spare_capacity_mut()` after password edit/replace/selection-delete/clear in `kaze-ui`.
- **Root cause**: Missing defensive null checks at C ABI boundary, plain `String` password fields, unzeroized `TextInput`/`InputLayout`/`Widget` allocations, reallocating `clean()`, missing `Zeroizing<String>` `Drop` on session dialogs, and unmasked/non-secret `TextInput` construction on `CcNetworkPrompt` and revealed-password render paths.
- **Proposed minimal remediation**: Applied null pointer guards, `SecureBuffer` password transport, `Zeroizing<String>` in `kaze-shell-session`, volatile zeroization + single-allocation `clean()` + sticky `secret` in `kaze-ui` without adding crate dependencies, and secret initialization on all password `TextInput` sites.
- **Relevant regression tests**: `polkit_callbacks_handle_null_pointers_safely` (`kaze-dbus`), `secure_buffer_from_string_copies_and_redacts` (`kaze-security`), `network_password_submit_uses_secure_buffer` & `network_prompt_initializes_password_input_as_secret` (`kaze-app`), `zeroize_string_overwrites_entire_capacity`, `password_text_input_zeroizes_buffers_on_edit_replace_clear_and_redacts_debug`, and `password_widget_zeroizes_on_edit_and_clear_and_redacts_debug` (`kaze-ui`).
- **Acceptance criteria**: Null pointers never cause UB; password fields in `LiveMediaNetCommand` use `SecureBuffer`; `kaze-ui` and session password buffers zeroize full capacity on edit/replace/clear/drop, preserve cursor on reveal toggle, and redact `Debug`.
- **Verification results**: All 7 regression tests PASS in `cargo test --workspace --frozen` and `cargo test -p kaze-ui --frozen`.
- **Remaining limitations**: Compositor/Wayland IME or XKB buffers outside `kaze-shell` remain controlled by the compositor/input stack.

### `KZ-SVC-002` — Illegal hyphenated D-Bus object paths completely broke `PolkitAgent` and `BluetoothAgent` registration

- **Category**: System Services / D-Bus Protocol / Security
- **Severity**: Critical
- **Priority**: P0 (Release Blocker — newly discovered during `KZ-SVC-001` private D-Bus testing)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-dbus/src/polkit/polkit_agent.rs:13` (`const PATH`)
  - `kaze-shell/crates/kaze-dbus/src/bluetooth/bluetooth_agent.rs:14` (`const PATH`)
- **Supporting evidence & inspected revision**: Discovered when executing new real `dbus-daemon` integration test in `kaze-dbus/tests/private_bus.rs`, which immediately failed with `Error: Variant(InvalidObjectPath)`. Both constants previously contained hyphens (`"/org/kaze-shell/PolkitAuthenticationAgent"` and `"/org/kaze-shell/BluetoothAgent"`), violating the D-Bus Specification rule that object path elements may contain only `[A-Za-z0-9_]`. Because `live_media_net.rs` converted startup errors via `.ok()`, neither agent had ever registered on a live system bus.
- **Current behavior**: Changed to spec-compliant `"/org/kaze_shell/PolkitAuthenticationAgent"` and `"/org/kaze_shell/BluetoothAgent"`. Audited all remaining `kaze-dbus/src/**/*.rs` string literals and confirmed zero other hyphenated D-Bus object paths exist.
- **Expected behavior**: All exported D-Bus object paths conform strictly to `[A-Za-z0-9_]` per segment and register cleanly against `dbus-daemon`/`dbus-broker`.
- **Reproduction**: Call `BluetoothAgent::start_on(...)` or `PolkitAgent::start_on(...)` against a real `dbus-daemon`.
- **Root cause**: Hyphenated crate/app name used directly in D-Bus object path literals without a live `dbus-daemon` registration test.
- **Proposed minimal remediation**: Replaced `-` with `_` in both `PATH` constants and added real `dbus-daemon` tests covering registration and restart recovery.
- **Relevant regression tests**: `power_profiles_and_bluetooth_agent_recover_across_daemon_restart` in `kaze-shell/crates/kaze-dbus/tests/private_bus.rs` (verifies `BluetoothAgent`, `PolkitAgent`, `NetworkSecretAgent`, and `PowerProfilesService` against a real `dbus-daemon`).
- **Acceptance criteria**: Both agents register, unregister, and re-register cleanly across daemon restarts on a real D-Bus daemon.
- **Verification results**: PASS in `cargo test -p kaze-dbus --test private_bus --frozen` and full `cargo test --workspace --frozen`.
- **Remaining limitations**: Live host `polkitd`/`bluez` authentication prompts were not exercised against the host desktop (host-safety boundary).

### `KZ-UI-001` — Panel cleanup split-brain leaks pending NetworkManager, BlueZ, and Polkit D-Bus prompts

- **Category**: UI / Panel Lifecycle / D-Bus
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-app/src/shell_gui/mod.rs`: `sync_panel_lifecycle`
  - `kaze-shell/crates/kaze-app/src/shell_gui/panel_escape.rs`: `close_active_panel_with_cleanup`
  - `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: focus-grab clear branch
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: `sync_panel_lifecycle` cancels pending `cc_network_prompt` (`RespondNetworkSecret { password: None }`) and `cc_bluetooth_pairing` (`RespondBluetoothPairing { accepted: false }`) when leaving `ControlCenter` or `Notifications`, cancels `polkit_cookie` (`CancelPolkit`) and clears password/authenticating state when leaving `"polkit"`, and clears `avatar_file_dialog` when leaving `"settings"`. `close_active_panel_with_cleanup()` delegates to `close_panel_and_sync()`, and duplicate inline polkit/dmenu cleanup was removed from `wayland_loop.rs`.
- **Expected behavior**: Every panel close, escape, outside-click, lock, or panel-switch path routes through unified lifecycle cleanup.
- **Reproduction**: Open `ControlCenter` or `"polkit"` with active pending prompts, switch or close panel, and inspect `pending_media_net`.
- **Root cause**: Parallel ad-hoc cleanup helpers (`cleanup_closed_panel_state` vs `sync_panel_lifecycle` vs inline code in `wayland_loop.rs`).
- **Proposed minimal remediation**: Unified cancellation inside `sync_panel_lifecycle` and delegated `close_active_panel_with_cleanup`.
- **Relevant regression tests**: `sync_panel_lifecycle_cancels_network_bluetooth_and_polkit_prompts_on_close_or_switch` in `kaze-shell/crates/kaze-app/src/shell_gui/tests.rs`.
- **Acceptance criteria**: Zero leaked D-Bus prompts on any close, escape, outside-click, lock, or panel-switch path.
- **Verification results**: PASS in `cargo test --workspace --frozen`; live KVM Gates 3/5/7 panel cycling PASS.
- **Remaining limitations**: None confirmed.

### `KZ-WL-002` — Raw `img_pipe` FD leak/dangling callback, lock surface scale bypasses GPU path, missing `wl_output.release()`

- **Category**: Wayland / Resource Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `create_wakeup_pipe`, `AsyncWakeupGuard`, `img_pipe`
  - `kaze-shell/crates/kaze-shell-wayland/src/presenter.rs`: `WlOutput::Event::Scale` and `GlobalRemove`
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: `img_pipe` uses `(OwnedFd, Arc<OwnedFd>)` with `AsyncWakeupGuard` clearing `set_async_image_wakeup(None)` and `wallpaper_scan_wakeup = None` on drop (including early `?` exits); lock surface integer `WlOutput::Event::Scale` routes through `state.queue_lock_redraw(global_name)` so active GPU/SHM backend renders cleanly; `GlobalRemove` calls `out.proxy.release()` when `out.proxy.version() >= 3`.
- **Expected behavior**: Zero raw FD leaks, GPU-consistent lock redraws on scale changes, spec-compliant `wl_output.release()`.
- **Reproduction**: Wire-level mock Wayland tests for `wl_output` removal and lock surface integer scale change.
- **Root cause**: Manual `libc::close` FD lifecycle and direct SHM render call predating GPU lock surfaces.
- **Proposed minimal remediation**: RAII `OwnedFd` + `AsyncWakeupGuard`, `queue_lock_redraw()`, and `wl_output.release()`.
- **Relevant regression tests**: `global_remove_releases_wl_output_proxy_v3_plus` and `lock_surface_integer_scale_event_queues_and_flushes_redraw` in `wayland_presenter_tests.rs`.
- **Acceptance criteria**: Zero raw `libc::close` on `img_pipe`; lock surface scale uses active renderer path; `wl_output.release` emitted on v3+ removal.
- **Verification results**: Both wire-level tests PASS in `cargo test --workspace --frozen`; live KVM Gate 6 hotplug & Gate 7 lock PASS.
- **Remaining limitations**: `wl_seat` hot-removal remains rare on single-seat desktop compositors; tracked separately if needed.

### `KZ-RENDER-001` — Singular transform hit-testing fallback to identity and NaN opacity / negative clip dirty loop in `SceneGraph`

- **Category**: Renderer / Scene Graph
- **Severity**: Medium
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**: `kaze-shell/crates/kaze-render/src/scene/graph.rs`: `set_opacity`, `set_clip`, `hit_test`, `try_inverse`, `inside_rect`
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: `try_inverse()` returns `Option<Mat3>` (`None` when `!det.is_finite() || det.abs() <= 1e-6`), causing `inside_rect` to return `false` and `hit_test` to skip collapsed nodes. `set_opacity` maps non-finite values to `0.0` before dirty check; `set_clip` sanitizes `clip_radius` (`max(0.0)` / `0.0` on non-finite) before dirty check.
- **Expected behavior**: Collapsed nodes never hit-test; `NaN` opacity and negative clip radius never poison state or cause endless dirty invalidation.
- **Reproduction**: Unit tests with `scale_x = 0.0`, `scale_y = 0.0`, `set_opacity(f32::NAN)`, and `set_clip(true, -8.0)`.
- **Root cause**: `inverse()` silently substituted identity matrix and `set_clip` compared raw vs clamped values.
- **Proposed minimal remediation**: `try_inverse() -> Option<Mat3>` and pre-comparison finite/clamped normalization.
- **Relevant regression tests**: `singular_transform_never_matches_hit_test_or_clip` and `non_finite_opacity_and_negative_clip_radius_are_sanitized` in `kaze-render/src/scene/graph.rs`.
- **Acceptance criteria**: Collapsed nodes never match hit tests or clips; repeated invalid inputs do not re-dirty nodes.
- **Verification results**: PASS in `cargo test --workspace --frozen`.
- **Remaining limitations**: None.

### `KZ-WL-003` — Clipboard image thumbnail cache key collision and hardcoded `CompositorKind::Hyprland`

- **Category**: Wayland / Multi-Compositor
- **Severity**: Medium
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `clipboard_thumbnail_id`, `wayland_compositor_kind_from_name`
  - `kaze-shell/crates/kaze-app/src/live_features.rs`: `capture_wayland_image` detected `CompositorKind` mapping + `read_pipe_text_bounded` sub-ms timeout floor (`max(1)`)
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`. Also fixed sub-millisecond `timeout` truncation (`remaining.as_millis().max(1)`) in `read_pipe_text_bounded`.
- **Current behavior**: Clipboard thumbnail IDs use `clip:<len>:<fnv1a64>`; `ShellWayland` receives the detected `CompositorKind` from compositor detection.
- **Expected behavior**: Distinct equal-length images never collide thumbnails; non-Hyprland compositors receive accurate `CompositorKind`.
- **Reproduction**: Unit test hashing equal-length byte slices and mapping all compositor names; live Stage 5O multi-compositor run.
- **Root cause**: Placeholder `data.len()` key and shortcut `CompositorKind::Hyprland` literal.
- **Proposed minimal remediation**: Deterministic FNV-1a content hash key and compositor name mapping helper.
- **Relevant regression tests**: `clipboard_thumbnail_id_hashes_content_and_compositor_kind_maps_all_known_names` (`kaze-app`), `read_pipe_text_bounded_handles_small_oversized_failing_and_slow_pipes` (10x soak PASS), plus live KVM Stage 5O across Hyprland, Niri, Sway, Labwc, Mango, and Scroll.
- **Acceptance criteria**: Equal-length distinct images produce distinct cache keys; all supported compositors run cleanly.
- **Verification results**: Unit tests PASS; Stage 5O PASS across all 6 compositor configurations.
- **Remaining limitations**: None.

### `KZ-IPC-001` — Lockscreen IPC guard missing on Bluetooth and theme-mode mutation commands

- **Category**: Security / IPC
- **Severity**: Medium
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**: `kaze-shell/crates/kaze-app/src/application_ipc.rs`: `theme-mode-set`, `theme-mode-toggle`, `bluetooth-toggle`, `bluetooth-set`, `bluetooth-enable`, `bluetooth-disable`
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: All mutating `theme-mode-*` and `bluetooth-*` IPC commands check `is_locked()` and return `Err("{name} refused while session is locked")` while locked; read-only `theme-mode-get` and `bluetooth-status` remain allowed.
- **Expected behavior**: Mutating Bluetooth and theme-mode IPC commands fail cleanly when locked and behave identically when unlocked.
- **Reproduction**: Integration test in `kaze-app/tests/app_ipc_cli.rs` with locked mock `UiSurfaceHost`.
- **Root cause**: Inconsistent lock-guard coverage across IPC command branches.
- **Proposed minimal remediation**: Added `is_locked()` checks matching sibling guarded commands.
- **Relevant regression tests**: `ipc_enforces_lockscreen_guards_and_validates_wallpaper_palette_osd_and_notifications` in `kaze-shell/crates/kaze-app/tests/app_ipc_cli.rs`.
- **Acceptance criteria**: All 6 mutating commands fail with lock error when locked; `theme-mode-get` succeeds.
- **Verification results**: PASS in `cargo test --workspace --frozen`.
- **Remaining limitations**: IPC socket remains restricted to the current user (`$XDG_RUNTIME_DIR`); lockscreen guard is defense-in-depth consistent with sibling commands.

### `KZ-SVC-001` — D-Bus service restart recovery, agent re-registration & full session/system bus-socket drop reconnection

- **Category**: System Services / D-Bus Resilience
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (per-service restart recovery AND initial-failure / full session & system bus-socket drop reconnection complete)
- **Location**:
  - `kaze-shell/crates/kaze-app/src/live_runtime.rs`: `BusRetryPolicy`, `BusLease<T>`, `BusSlotInner<T>`, `wait_for_bus_disconnect`, `SharedBuses` (`subscribe_session`, `subscribe_system`, `invalidate_session`, `invalidate_system`), `RestartablePrivateBus` test harness
  - `kaze-shell/crates/kaze-app/src/live_backends.rs`: `run_dbus` / `run_dbus_connected` session-bus lease loop, watcher/task teardown & stale notification/tray/screensaver clearing on `BusLost`
  - `kaze-shell/crates/kaze-app/src/live_media_net.rs`: `WATCHED_SYSTEM_SERVICES` `NameOwnerChanged` recovery, concurrent `tokio::join!` startup, `session_rx`/`system_rx` bus-lease lifecycle with stale snapshot/prompt cancellation & single agent re-registration (`keep_existing_agent`), shared `cancel_pending_polkit`/`cancel_pending_bluetooth_pairing`/`cancel_pending_network_secrets` across `SetPolkitEnabled(false)`, agent-channel EOF, bus drops, and shutdown
  - `kaze-shell/crates/kaze-app/src/live_services.rs`: `run_services` / `run_services_connected` system-bus lease loop, `PowerLoopState` inhibitor/brightness persistence across bus drops, `WATCHED_POWER_SERVICES` `NameOwnerChanged` recovery, and stale battery/power-profile/kbd-backlight clearing on `BusLost`
  - `kaze-shell/crates/kaze-app/src/shell_gui/{mod.rs, tray_menu_input.rs}`: `reconcile_tray_menu_with_items` closes orphaned external SNI tray popup menus on session bus drop / tray item disappearance while preserving internal `"__*"` menus
- **Supporting evidence & inspected revision**: Fixed across `live_runtime.rs`, `live_backends.rs`, `live_media_net.rs`, `live_services.rs`, `shell_gui/mod.rs`, and `shell_gui/tray_menu_input.rs` on `reskin` working tree over `22dd5fe`.
- **Current behavior**: `SharedBuses` replaces one-shot `OnceCell` slots with generation-stamped `watch::Sender<Option<BusLease<T>>>` channels, serialized `connect_lock` initialization, idle event-driven disconnect monitoring (`wait_for_bus_disconnect` matching `NameOwnerChanged` on `org.freedesktop.DBus`, zero idle wakeups), and bounded exponential backoff (`500ms -> 1s -> ... -> 30s`) when a bus is unavailable at startup or drops mid-session. All consumers (`live_backends`, `live_services`, `live_media_net`) subscribe to bus-lease changes, abort prior watcher tasks, stop agents with `500ms` timeout, clear stale notifications/tray/orphaned tray menus/screensaver/battery/power-profile/network/Bluetooth/prompt state on disconnect/EOF/disable, and cleanly re-subscribe / re-register exactly once upon reconnect (preserving offline `LivePowerServices` brightness/caffeine/lock-before-suspend settings). Event-driven `NameOwnerChanged` handlers continue recovering individual daemon restarts (`polkitd`, `NetworkManager`, `bluetoothd`, `UPower`, `PowerProfiles`).
- **Expected behavior**: Initial bus unavailability, individual service restarts, and full session/system bus-socket drops recover automatically with bounded backoff, zero idle polling, zero duplicate listeners/registrations, and zero stale UI state.
- **Reproduction**: Private `dbus-daemon` integration tests stopping/restarting individual mock services (`private_bus.rs`) and stopping/restarting the `dbus-daemon` process itself (`live_runtime.rs`, `live_backends.rs`, `live_services.rs`, `live_media_net.rs`).
- **Root cause**: One-shot `OnceCell` connections and startup-only subscriptions/registrations with no disconnect detection or reconnect lifecycle.
- **Proposed minimal remediation**: Upgraded `SharedBuses` to generation-tracked watch leases with idle disconnect monitor + exponential backoff, and updated all three D-Bus consumers plus tray-menu reconciliation to react cleanly to lease transitions.
- **Relevant regression tests**: `backoff_delay_doubles_and_caps` and `shared_buses_recovers_from_initial_failure_and_socket_drop_with_bounded_backoff` (`live_runtime.rs`), `run_dbus_recovers_from_initial_failure_and_session_bus_drop_without_duplicates` (`live_backends.rs`), `power_services_recover_from_initial_failure_and_system_bus_drop` (`live_services.rs`), `media_net_recovers_from_system_bus_drop_and_reregisters_bluetooth_agent_once` and `media_net_polkit_disable_and_bus_drop_cancel_active_prompt_and_reregister_once` (`live_media_net.rs`), `tray_item_disappearance_closes_external_tray_menu_but_preserves_internal_menu` (`shell_gui/tests.rs`), plus `power_profiles_and_bluetooth_agent_recover_across_daemon_restart` and `upower_service_and_name_owner_changed_recover_across_daemon_restart` (`kaze-dbus/tests/private_bus.rs`).
- **Acceptance criteria**: Initial outage, service restarts, and full bus-socket drops recover with bounded backoff, zero idle wakeups, zero stale state, and zero duplicate listeners/agent registrations.
- **Verification results**: All unit, restartable private `dbus-daemon` tests (5/5 soak PASS), and `private_bus.rs` (8/8) PASS in `cargo test --workspace --frozen`; cold KVM T0 stayed `0.02%` CPU, `0.08 CS/s`, `4` threads, `57.41 MiB` PSS (zero polling regression).
- **Remaining limitations**: Live host `systemd` `dbus-broker` restart and real hardware daemons remain untested on the host (host-safety boundary).

### `KZ-PERF-001` — Stage 5M Settings window close PSS delta exceeds `+1536 KiB` cap due to retained `FontSystem` `SharedFile` font mmaps and idle text/hit caches

- **Category**: Performance / Memory Lifecycle
- **Severity**: Medium
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-render/src/text/exact.rs`: `ExactTextEngine::trim_idle` (lines 438-466)
  - `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `should_trim` idle cleanup (`last_panel_hits.clear(); shrink_to_fit()`)
- **Supporting evidence & inspected revision**: Live `/proc/<pid>/smaps` differential profiling in a disposable Arch KVM/VirGL overlay (`reskin` working tree over `22dd5fe`) disproved the earlier hypothesis that `Inter` static fonts were responsible (`Inter.ttc` grew only `+85 KiB`) and isolated the true `+1783..+1967 KiB` retention breakdown:
  - `+1105 KiB` in `fontdb::Source::SharedFile` font mmaps (`JetBrainsMonoNerdFont-ExtraBold.ttf` `+344 KiB`, `JetBrainsMonoNerdFont-Bold.ttf` `+340 KiB`, `JetBrainsMonoNerdFont-Regular.ttf` `+272 KiB`, `Inter.ttc` `+85 KiB`, `JetBrainsMonoNerdFont-SemiBold.ttf` `+64 KiB`) kept permanently mapped by `cosmic_text::FontSystem::font_cache` + `fontdb::Database`
  - `+656 KiB` in `[heap]` (harfrust `ShaperData`/`Shaper`/`font_matches_cache`, `swash_cache` skipped when `swash_ops < 128`, 48 retained `raster_cache` bitmaps, and unshrunk `ShellGuiState::last_panel_hits`)
  - Repeat Settings open/close delta was `-16 KiB`, confirming one-time retention rather than an unbounded per-cycle leak.
- **Current behavior**: `ExactTextEngine::trim_idle()` trims `raster_cache` to `16` and `measure_cache` to `64`, resets `swash_cache` whenever `swash_ops > 0`, and when `Source::SharedFile` faces exist, consumes `FontSystem` via `into_locale_and_db()` (dropping `font_cache` / harfrust heap structures), calls safe `db.make_face_data_unshared(id)` to unmap transient `.ttf`/`.ttc` files without losing `fontdb::Database` metadata or re-scanning disk/fontconfig, and re-wraps `(locale, db)` via `FontSystem::new_with_locale_and_db`. `wayland_loop.rs` idle trim also clears and shrinks `state.last_panel_hits`. All 35 pre-existing `reskin` user changes (including font weights/preferences) were preserved untouched.
- **Expected behavior**: Closing `kaze-settings` returns well within `<= +1536 KiB` PSS delta (and `memfd == 0`), allowing Stage 5M's atomic `settings.toml` write and deep-link checks to complete.
- **Reproduction**: Run `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5M`.
- **Root cause**: `ExactTextEngine::trim_idle()` never cleared `FontSystem`'s internal `font_cache` or unshared `fontdb::Source::SharedFile` mmaps and skipped `swash_cache` reset below 128 ops.
- **Proposed minimal remediation**: Safe `into_locale_and_db()` -> `make_face_data_unshared()` -> `new_with_locale_and_db()` in `ExactTextEngine::trim_idle()` + `last_panel_hits.shrink_to_fit()` at idle.
- **Relevant regression tests**: `trim_idle_trims_caches_and_preserves_subsequent_rasterization` (`kaze-render/src/text/exact.rs`, asserting zero remaining `Source::SharedFile` faces) and live `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5M`.
- **Acceptance criteria**: `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5M` passes cleanly without relaxing budgets, with no T0 or Gate 3 animation latency regression.
- **Verification results**: **PASS** — Stage 5M Settings close PSS dropped from `+1967 KiB` FAIL to **`53549->54225 KiB` (`+676 KiB`, `860 KiB` below cap; `memfd 0->0`)**, 2 atomic `settings.toml` writes + `config.toml` sha256 preservation + deep-links PASSED; Gate 3 animation latency improved (`p95Us=4401`, `-48 KiB` PSS delta) and retained PSS dropped by `1.3-2.4 MiB` across Gates 3/6 and Stages 5L/5N/5O.
- **Remaining limitations**: First text draw after full idle lazily re-mmaps the single active font face (~276 KiB, sub-ms); no observable latency regression in Gate 3 (`p95Us=4401`).

### `KZ-WL-004` — Switcher preview capture skipped `core.roundtrip()` sync and used a tight untried `80ms` VirGL capture deadline

- **Category**: Wayland / Capture Reliability
- **Severity**: Medium
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**: `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `capture_switcher` branch (lines 2876-2913), `capture_toplevel_frame_with_retry` (lines 3990-4014), `capture_switcher_thumbnails` (lines 4016-4080)
- **Supporting evidence & inspected revision**: Observed in 1 of 2 Stage 5O KVM/VirGL runs (`no exported #ee239f window pixels in switcher preview card`). Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: Before capturing switcher thumbnails, `capture_switcher` runs `core.roundtrip()` -> `shell.synchronize(core)` -> `core.roundtrip()` -> `shell.dispatch_pending()` (and checks `core.flush_nonblocking()` after capture, cleanly disabling `aux_wayland` on error without spinning), ensuring newly mapped `ext_foreign_toplevel_list_v1` handles and properties are synchronized before matching. `capture_switcher_thumbnails` delegates each toplevel capture to `capture_toplevel_frame_with_retry` with a `250ms` per-attempt timeout, `1200ms` total batch budget across up to 8 windows, and 1 retry on transient `CaptureError::Timeout` or `CaptureError::Protocol(_)` (no retry on `Unavailable`/`Geometry`/`Format`).
- **Expected behavior**: Newly mapped toplevel windows synchronize cleanly before switcher capture and survive transient VirGL readback jitter without affecting idle behavior.
- **Reproduction**: Repeated `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5O` runs and mock `CaptureBackend` unit tests.
- **Root cause**: `capture_switcher` omitted `core.roundtrip()` before/after `shell.synchronize(core)` (unlike sibling capture paths) and failed permanently after a single `80ms` deadline.
- **Proposed minimal remediation**: Added full `aux_wayland` sync + clean error teardown and bounded retry/budget helper.
- **Relevant regression tests**: `switcher_thumbnail_capture_retries_transient_errors_and_respects_budget` (`kaze-app/src/shell_gui/tests.rs`, including multi-window deadline clamping) and 2 consecutive `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5O` runs.
- **Acceptance criteria**: Mock retry/budget unit test passes; Stage 5O passes 2/2 consecutive KVM/VirGL runs with zero idle regression.
- **Verification results**: Unit test PASS; Stage 5O PASS **2/2 consecutive runs** (`57198->57478 KiB` and `57137->57433 KiB`, `memfd 0->0`).
- **Remaining limitations**: Capture runs synchronously when Switcher opens (bounded to `<= 1200ms` worst-case batch budget; zero idle cost).

### `KZ-HOOK-001` — Untimed blocking `[hooks]` command runner could permanently freeze main Wayland UI thread

- **Category**: Reliability / Process Lifecycle
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**: `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `HOOK_COMMAND_TIMEOUT`, `kill_process_group_and_reap`, `run_blocking_hook_command_impl` / `run_blocking_hook_command` (lines 3794-3911), `build_hook_manager_with_blocking_timeout` (lines 3913-3961), `build_hook_manager` (lines 3963-3965)
- **Supporting evidence & inspected revision**: `build_hook_manager` previously called `cmd.status()` inside `manager.set_blocking_command_runner_fn` with zero timeout and no process-group isolation for `[hooks]` (`logging_out`, `rebooting`, `shutting_down`). (Note: an earlier tracker entry inaccurately referred to this as a "plugin blocking command runner"; auditing `kaze-scripting/src/plugin_bindings.rs` and adding `plugin_run_async_bounds_timeout_and_saturated_pool_returns_nonblocking_false` in `kaze-scripting/tests/scripting.rs` confirmed all `allow_processes` plugin bindings—`runAsync`, `runStream`, `runInTerminal`, `processMatches`—are already offloaded to background `ScriptIoPool` worker threads with bounded timeouts `100..=60000ms`, `1 MiB` output cap, `4`-stream concurrency cap, `process_group(0)` + `SIGTERM`/`SIGKILL` cleanup, `LuauHost::drop()` cancellation, and immediate non-blocking `false` on pool saturation.) Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: Both async and blocking hook runners place the spawned `sh -c` hook in its own process group via safe `CommandExt::process_group(0)`. `run_blocking_hook_command` waits with `HOOK_COMMAND_TIMEOUT` (`6s`) using `pidfd_open` + `libc::poll` (explicitly requiring `POLLIN` before `child.wait()` and falling through on `POLLERR|POLLNVAL` or unavailable `pidfd_open` to the bounded `try_wait` loop), and on timeout or error kills the entire process group (`kill(-pid, SIGKILL)`) + `child.kill()` + `child.wait()` before returning `false`.
- **Expected behavior**: A hung blocking session hook cannot permanently freeze the desktop shell or leak orphaned child processes.
- **Reproduction**: Unit tests spawning hanging blocking hooks (`sleep 30 & pid=$!; ...; wait`) via both `pidfd` and `try_wait` fallback paths with `250ms` timeout.
- **Root cause**: Direct `cmd.status()` wait on the Wayland event loop thread without deadline or process-group management.
- **Proposed minimal remediation**: Bounded process-group wait + `SIGKILL` reap helper wired into `build_hook_manager`.
- **Relevant regression tests**: `blocking_hook_runner_enforces_timeout_and_kills_process_group` (`kaze-app/src/shell_gui/tests.rs`, asserting grandchild PID file creation and kill across both `pidfd` and `try_wait` fallback paths) and `plugin_run_async_bounds_timeout_and_saturated_pool_returns_nonblocking_false` (`kaze-scripting/tests/scripting.rs`).
- **Acceptance criteria**: Fast hooks return exit status immediately; hanging blocking hooks terminate within deadline and leave zero surviving child-group processes; saturated plugin IO pools return `false` non-blocking.
- **Verification results**: Both tests PASS in `cargo test --workspace --frozen`; Stage 5L theme hooks PASS in KVM.
- **Remaining limitations**: Synchronous blocking session hooks intentionally wait up to `6s` before proceeding with logout/reboot/shutdown.

### `KZ-TEST-001` — Live KVM/VirGL T0 runtime verification gap on current `reskin` revision

- **Category**: Verification / Runtime
- **Severity**: High
- **Priority**: P1
- **Classification**: Verification gap
- **Status**: **Resolved for Disposable KVM/VirGL** (Default Cold T0 + Gates 1-7 + Stages 5L, 5M, 5N + 2/2 consecutive 5O all PASS on final release binary; bare-metal/multi-monitor/hardware-daemon/soak remain owner-controlled)
- **Location**: `tests/vm/verify-kaze-shell.sh`, `tests/vm/idle_sampler.py`
- **Supporting evidence & inspected revision**: Rebuilt release binaries (`kaze-shell`, `kaze-dmenu`, `kaze-pam-helper`) with `--frozen` after all final edits and executed `./tests/vm/verify-kaze-shell.sh` (Cold T0 + Gates 1-7), `--samples 0 --stage 5M`, `--samples 0 --stage 5L`, `--samples 0 --stage 5N`, and 2 consecutive `--samples 0 --stage 5O` runs in disposable Arch KVM/VirGL overlays.
- **Current behavior**: All 5 VM verification modes PASS cleanly with generous budget headroom and zero Stage 5O flakes (`2/2` consecutive passes).
- **Expected behavior**: All VM stages including Stage 5M and Stage 5O pass reliably without weakening budgets.
- **Reproduction**: `./tests/vm/verify-kaze-shell.sh` and `--samples 0 --stage {5L,5M,5N,5O}`.
- **Root cause**: Hardware-specific tests remain bounded by host-safety policy; earlier Stage 5O flake was fixed in `KZ-WL-004`.
- **Proposed minimal remediation**: Completed all KVM/VirGL stages including 2/2 consecutive Stage 5O runs.
- **Relevant regression tests**: `tests/vm/verify-kaze-shell.sh`.
- **Acceptance criteria**: All VM functional checks and T0 budgets pass.
- **Verification results**: Default Cold T0 + Gates 1-7: **PASS**; Stage 5L: **PASS**; Stage 5M: **PASS**; Stage 5N: **PASS**; Stage 5O: **PASS (2/2 consecutive)**.
- **Remaining limitations**: VM VirGL GPU differs from bare-metal AMD/Intel/NVIDIA drivers, physical multi-monitor/HiDPI, real hardware D-Bus daemons, and multi-day soak.

### `KZ-ARCH-001` — Blocking capture operations in `wayland_loop.rs` and event-loop modularity

- **Category**: Architecture / Maintainability / Responsiveness
- **Severity**: Medium
- **Priority**: P2
- **Classification**: Confirmed technical debt
- **Status**: **Resolved & Verified for Blocking Capture & Hook Reaping** (further speculative splitting of `wayland_loop.rs` intentionally deferred per project anti-speculative-refactor constraint)
- **Location**:
  - `kaze-shell/crates/kaze-app/src/shell_gui/capture.rs`: `ScreenCaptureCoordinator`, `ScreenCaptureRequest`, `ScreenCapturePayload`, `ScreenCaptureDispatch`, `CaptureSpawnFallback`, `CaptureWorkerSlot` (`MAX_CONCURRENT_CAPTURE_WORKERS = 2`), `schedule_screen_capture`, `dispatch_due_screen_capture`, `apply_screen_capture_result`, `capture_image_via_command_bounded`, `grim_region_args`/`capture_region_via_grim_bounded`, `run_screen_capture_worker`
  - `kaze-shell/crates/kaze-app/src/motion.rs`: `ShellMotion::clear_transient_surfaces_for_capture`
  - `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `is_capture_hidden_surface_id`, `hide_panel_surfaces_for_capture` (layer surfaces + deepest-first `active_popups`), `process_screen_captures`, `SharedGuiHost::request_region_geom`, `reap_hook_child_with_spawner`, `img_idx` / `process_screen_captures` immediate `flush_live_backends`
  - `kaze-shell/crates/kaze-app/src/shell_gui/{mod.rs, capture_overlays.rs, panel_escape.rs}`: `screen_capture` lifecycle integration, `cancel_pending_screen_capture` on lock/panel-open/cleanup, non-blocking `PendingRegionPostCapture`
  - `kaze-shell/crates/kaze-app/src/live_features.rs`: `command_output_bounded_cancellable` (`process_group(0)` + `SIGKILL` process-group cleanup + explicit pipe drop + pre-`try_wait` cancel check + sub-ms poll clamp) and `capture_wayland_image_cancellable`
- **Supporting evidence & inspected revision**: Fixed on `reskin` working tree over `22dd5fe`. Audited all `thread::sleep` and capture call sites in `wayland_loop.rs`: zero synchronous `60ms` panel-hide sleeps and zero synchronous `grim`/screencopy capture calls remain on the main Wayland loop (only `wait_child_process_group_bounded`'s fallback `try_wait` path for explicit blocking session hooks and off-thread hook reapers uses `sleep`).
- **Current behavior**: Eyedropper, frozen/unfrozen Region, Annotate, and post-selection `RegionPostSelect` captures unmap all panel/shield/tray-menu/tooltip/capture-overlay layer surfaces AND popups (`kaze-panel`, `kaze-panel-closing`, `kaze-panel-shield[:*]`, `kaze-tray-menu`, `kaze-tray-menu-closing`, `kaze-tray-shield[:*]`, `kaze-tray-submenu-*`, `kaze-tooltip`, `kaze-region-capture:*`, `kaze-eyedropper:*`), suppress closing-panel/closing-tray/tooltip re-mapping via `ShellMotion::clear_transient_surfaces_for_capture()` + clearing cached panel scenes so surfaces never reappear during the `60ms` hide window, flush non-blocking, schedule the `60ms` hide deadline directly into `libc::poll` timeout (`ScreenCaptureCoordinator::next_deadline()`), and run Wayland screencopy + bounded `grim` fallback (including region `grim [-c] -g ...` fallback for `RegionPostSelect`) off-thread on at most `2` concurrent `kaze-capture-worker` threads. Cancellation or `6s` hard timeout flips the atomic cancel flag, bumps generation so stale payloads are rejected, kills running `grim` process groups within `<= 50ms`, and runs full `CaptureSpawnFallback` recovery (`ReopenColorPicker`, `OpenEmptyAnnotate`, `OpenUnfrozenRegion` preserving `pending_region_geom_tx`, or `PendingRegionFallback` with immediate `flush_live_backends`). `SharedGuiHost::request_region_geom` also enforces `state.locked` and `state.live_mode` before mutating state, and `reap_hook_child_with_spawner` kills+reaps the child process group if spawning `kaze-reap` returns `EAGAIN`.
- **Expected behavior**: Capture operations never block the Wayland event thread, suppress closing transient animations during hide delay, cancel cleanly without leaking worker threads or subprocesses, and degrade safely when worker slots, capture protocols, or timeouts occur.
- **Reproduction**: Unit and subprocess tests covering coordinator deadlines/generation rejection/timeouts/worker-slot caps, live-motion closing-panel & closing-tray suppression during hide delay, mid-flight cancellation + grandchild process-group kill, multi-monitor & popup hidden surface matching, `RegionPostSelect` `grim` args & fallback, `request_region_geom` lock guard, and `reap_hook_child_with_spawner` fallback.
- **Root cause**: Incremental feature growth originally ran panel-hide `thread::sleep(60ms)` and `grim` fallback directly inside `run_live_wayland_shell`.
- **Proposed minimal remediation**: Extracted `ScreenCaptureCoordinator` and off-thread cancellable capture workers into `shell_gui/capture.rs` and `live_features.rs` without rewriting the event loop.
- **Relevant regression tests**: `screen_capture_coordinator_schedules_cancels_and_rejects_stale_results`, `bounded_capture_command_enforces_timeout_and_precancel_and_reaper_fallback_kills_group`, `capture_hidden_surfaces_midflight_cancel_and_post_select_fallback_are_enforced`, and `screen_capture_suppresses_closing_panel_and_tray_surfaces_and_recovers_all_timeouts` in `kaze-app/src/shell_gui/tests.rs`.
- **Acceptance criteria**: Zero synchronous `60ms` sleeps or blocking `grim`/region/eyedropper/annotate capture calls on the Wayland event thread; zero closing-panel/tray bleed-through during hide window; zero idle CPU/CS/s/thread regressions in KVM T0.
- **Verification results**: All capture/reaper unit & subprocess tests PASS (5/5 soak); cold KVM T0 stayed `0.02%` CPU, `0.08 CS/s`, `4` threads, `57.41 MiB` PSS; Gate 3 `p95Us=2505`.
- **Remaining limitations**: `wayland_loop.rs` remains large (~4,800 LOC), intentionally left unsplit beyond concrete cohesive extractions because `SharedGuiHost` is verified single-threaded; Switcher thumbnail capture (`KZ-WL-004`) remains bounded synchronous (`<= 1200ms` worst-case) on Switcher open with zero idle impact; live interactive region/eyedropper/annotate pixel capture on a compositor was not driven by an automated VM stage.

### `KZ-POLICY-001` — Zero-comment repository rule conflicts with standard Rust `// SAFETY:` documentation at `unsafe` boundaries

- **Category**: Policy / Unsafe Governance
- **Severity**: Low
- **Priority**: P2
- **Classification**: Intentional architectural decision (with documented tradeoff)
- **Status**: Documented (Rule respected strictly; zero comments written)
- **Location**: `AGENTS.md`, `tests/check_kds_chrome.py`, and unsafe FFI files (`egl_surface.rs`, `polkit_poll_source.rs`, `kaze-pam-helper.rs`, `shm_pool.rs`, `wayland_loop.rs`, `secure_buffer.rs`)
- **Supporting evidence & inspected revision**: `tests/check_kds_chrome.py` fails CI on any `//` or `/*` comment anywhere in `kaze-shell/crates/**/*.rs`.
- **Current behavior**: All Rust files contain zero comments, preventing inline `// SAFETY:` invariants directly above `unsafe` blocks/functions.
- **Expected behavior**: Follow the current repository rule strictly unless repository owners decide to carve out a narrow exception in `tests/check_kds_chrome.py` permitting strictly formatted `// SAFETY:` single-line annotations immediately preceding `unsafe`.
- **Reproduction**: N/A (CI rule check).
- **Root cause**: Repo-wide anti-noise comment policy applied uniformly to Rust code.
- **Proposed minimal remediation**: Keep zero comments in code; track unsafe boundary invariants here in `KAZE_STABILIZATION.md` and propose optional narrow `// SAFETY:` allowlist to repo owner.
- **Relevant regression tests**: `python3 -B tests/check_kds_chrome.py`.
- **Acceptance criteria**: `check_kds_chrome.py` stays green.
- **Verification results**: Verified green (exit 0) after all stabilization edits.
- **Remaining limitations**: Developers must inspect `KAZE_STABILIZATION.md` rather than inline comments for unsafe invariants.

### `KZ-BUILD-001` — Unused Cargo dependencies warnings in workspace manifests

- **Category**: Build / Dependencies
- **Severity**: Low
- **Priority**: P2
- **Classification**: Confirmed technical debt
- **Status**: **Resolved & Verified**
- **Location**: `kaze-shell/crates/kaze-net/Cargo.toml` (`serde`, `tokio`, `zbus`), `kaze-shell/crates/kaze-scripting/Cargo.toml` (`sha2`), `kaze-shell/crates/kaze-security/Cargo.toml` (`sha2`), and `kaze-shell/Cargo.lock`
- **Supporting evidence & inspected revision**: Removed all 5 unused manifest dependency edges and minimally refreshed `kaze-shell/Cargo.lock` (only those 5 dependency lines removed; zero crate version churn) on `reskin` working tree over `22dd5fe`.
- **Current behavior**: Zero unused-dependency warnings and zero compiler/clippy warnings across the entire workspace.
- **Expected behavior**: Clean `--frozen` clippy, test, and release builds with zero warnings.
- **Reproduction**: Run `(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)`.
- **Root cause**: Leftover crate dependencies after code moved between crates.
- **Proposed minimal remediation**: Removed the 5 unused manifest entries and updated `Cargo.lock` minimally.
- **Relevant regression tests**: Workspace `cargo clippy --workspace --all-targets --frozen -- -D warnings`, `cargo test --workspace --frozen`, and `cargo build --release --frozen`.
- **Acceptance criteria**: Zero clippy/rustc/unused-dependency warnings under `--frozen`.
- **Verification results**: **PASS** — `0` warnings in `cargo clippy --workspace --all-targets --frozen -- -D warnings`, `cargo test --workspace --frozen`, and `cargo build --release --frozen`.
- **Remaining limitations**: None.

### `KZ-SEC-004` — `PolkitAgent` fails 100% under `systemd --user` on real Arch Linux hosts (`org.freedesktop.login1.NoSessionForPID`)

- **Category**: Security / System Services / D-Bus
- **Severity**: High
- **Priority**: P0 (Release Blocker — breaks Polkit authentication under `kaze-shell.service`)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-dbus/src/polkit/polkit_session_support.rs`: `AgentSubject::current` (lines 19-21), `AgentSubject::resolve_from_logind` (lines 23-44), `no_session_for_pid` (lines 46-50), `is_no_session_for_pid_dbus_error` (lines 52-59)
  - `kaze-shell/crates/kaze-dbus/src/logind/logind_service.rs`: `session_path_for_pid` (lines 53-65), `display_session` (lines 67-82), `session_path_for_pid_or_user` (lines 84-99)
  - `kaze-shell/crates/kaze-dbus/tests/private_bus.rs`: `polkit_agent_resolves_systemd_user_display_session_and_user_fallback`
- **Supporting evidence & inspected revision**: Observed in live `journalctl --user -u kaze-shell.service` during the 54-minute bare-metal host soak (`00:05 -> 00:59`, `PID 535707`): `kaze-shell: PolkitAgent subject lookup failed: org.freedesktop.login1.NoSessionForPID: PID 535707 does not belong to any known session`. Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: `no_session_for_pid()` matches `NoSessionForPID`, `"does not belong to any known session"`, and case-insensitive `"no session for pid"`, and `is_no_session_for_pid_dbus_error()` also checks structured `zbus::Error::MethodError` error names. When `GetSessionByPID(pid)` returns `NoSessionForPID` (always true for `systemd --user` services in `user@.service` cgroups), `AgentSubject::resolve_from_logind` queries `org.freedesktop.login1.Manager.GetUser(uid)` -> `org.freedesktop.login1.User.Display` (bounded by `750ms` timeout so unresponsive mocks/daemons cannot stall startup) and returns `AgentSubject::Session(id)` (`unix-session`, supported across all `polkitd` versions), falling back to `AgentSubject::User(uid)` (`unix-user`) when `User.Display` has no active session. In `live_media_net.rs`, `polkit_with_subject` also retries once with `AgentSubject::User(uid)` if `RegisterAuthenticationAgent` rejects `unix-session` with a non-`AlreadyExists`, non-absent-service error (e.g., stale `XDG_SESSION_ID`). Unrelated lookup errors (`AccessDenied`, etc.) still propagate. `LogindService::session_path()` also uses `session_path_for_pid_or_user` so `SetLockedHint`, `session_lock_events`, and `set_backlight_with_logind` work under `systemd --user`.
- **Expected behavior**: `PolkitAgent` resolves the active graphical display session under `systemd --user` (or falls back cleanly to `unix-user`) instead of failing 100% on `org.freedesktop.login1.NoSessionForPID`.
- **Reproduction**: Run `kaze-shell daemon` under `systemd --user` or invoke `AgentSubject::resolve_from_logind` / `PolkitAgent::start_on` against a private `dbus-daemon` whose mock `logind` returns `org.freedesktop.login1.NoSessionForPID: PID 535707 does not belong to any known session`.
- **Root cause**: `no_session_for_pid()` checked only exact substring `"No session for pid"`, which does not match `systemd-logind`'s actual D-Bus error name (`org.freedesktop.login1.NoSessionForPID`) or message (`"PID ... does not belong to any known session"`).
- **Proposed minimal remediation**: Broadened `NoSessionForPID` detection, added bounded `User.Display` lookup before `AgentSubject::User(uid)` fallback, added non-`AlreadyExists` `unix-session` -> `unix-user` registration retry in `live_media_net.rs`, and wired `LogindService::session_path_for_pid_or_user`.
- **Relevant regression tests**: `no_session_for_pid_matches_real_systemd_logind_errors` (`kaze-dbus/src/polkit/polkit_session_support.rs`), `polkit_agent_resolves_systemd_user_display_session_and_user_fallback` (`kaze-dbus/tests/private_bus.rs`), and `polkit_session_registration_failure_falls_back_to_user_subject_unless_already_exists` (`kaze-app/src/live_media_net.rs`).
- **Acceptance criteria**: Exact real `systemd-logind` error resolves `unix-session` via `User.Display`, falls back to `unix-user` when `Display` is empty or `unix-session` registration fails (non-`AlreadyExists`), and propagates non-`NoSessionForPID` errors.
- **Verification results**: Unit and real private `dbus-daemon` tests PASS in `cargo test --workspace --frozen`, and live disposable Arch KVM verification (`polkit.service: active`, `kaze-shell.service: active` under real `systemd --user`) recorded zero `PolkitAgent` / `NoSessionForPID` errors in `journalctl --user -u kaze-shell.service`.
- **Remaining limitations**: Live interactive `pkexec` prompt confirmation on the owner's bare-metal host remains owner-verified.

### `KZ-WL-005` — `kaze-shell msg clipboard-text` returns lossy UTF-8 decoded binary PNG bytes when clipboard holds `image/png`

- **Category**: Wayland / Clipboard / IPC Contract
- **Severity**: Medium
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-app/src/live_features.rs`: `ClipboardTextProbe` (lines 85-89), `select_clipboard_text_mime`, `is_empty_clipboard_stderr`, `decode_clipboard_text_bytes`, `read_child_pipes_bounded`, `probe_clipboard_text_with_binary` (lines 321-372), `probe_clipboard_text_bounded` (lines 374-386), `read_clipboard_text_bounded` (lines 387-393)
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/clipboard_service.rs`: `ClipboardService::clipboard_text`
- **Supporting evidence & inspected revision**: Observed live during the 54-minute bare-metal host soak (Agent 3 Wave 2): after `wl-copy --type image/png`, `kaze-shell msg clipboard-text` printed ~97 KiB of `\xef\xbf\xbdPNG\r\n\x1a\n...IHDR...` instead of returning empty per its documented CLI contract. Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: When `kaze-shell` itself owns the Wayland data-control selection (`ClipboardService::owned_clipboard_text()` synced into `ShellGuiState::owned_clipboard_selection` via `UiSurfaceHost::owned_clipboard_selection`), `application_ipc.rs` answers `clipboard-text` directly from in-memory owned selection state (text or empty string for owned PNG) with zero subprocess spawn and zero Wayland main-thread self-deadlock. When an external client owns the selection, `probe_clipboard_text_bounded()` queries `wl-paste --list-types` first, selects only plain-text MIME types (preferring normalized `text/plain;charset=utf-8` including whitespace-separated `text/plain; charset=utf-8`, then `text/plain`, `UTF8_STRING`, `text/plain;*`, `TEXT`, `STRING`), then fetches `wl-paste --no-newline --type <mime>` with captured stderr and strictly validates UTF-8 (rejecting NUL bytes, binary headers, and invalid UTF-8 while cleanly handling mid-codepoint truncation at `max_bytes`). Non-text selections (`image/png`) and empty selections (`"Nothing is copied"` / `"no selection"`) return `ClipboardTextProbe::NoTextSelection` -> `Some("")`; subprocess timeouts and compositor errors return `ClipboardTextProbe::Unavailable` -> `None`. `ClipboardService::clipboard_text(&self)` and `owned_clipboard_text(&self)` likewise enforce `TEXT.contains(&mime_type)`, no NUL bytes, and strict `std::str::from_utf8`.
- **Expected behavior**: `clipboard-text` returns empty when the Wayland selection holds `image/png`, binary data, or nothing, and returns valid UTF-8 text immediately for both self-owned and external plain-text selections without stalling the Wayland loop.
- **Reproduction**: Set clipboard via `wl-copy --type image/png < image.png` or `kaze-shell msg clipboard-copy "hello"`, then run `kaze-shell msg clipboard-text`.
- **Root cause**: `read_clipboard_text_bounded` invoked plain `wl-paste --no-newline` without checking offered MIME types and decoded raw bytes via `String::from_utf8_lossy`; additionally, shelling out to `wl-paste` from the Wayland main loop while `kaze-shell` itself owned the selection self-deadlocked for 500ms.
- **Proposed minimal remediation**: Added direct `owned_clipboard_selection` fast path on `ClipboardService`/`ShellGuiState`/`UiSurfaceHost`, `--list-types` normalized plain-text MIME selection, strict UTF-8 validation, and stderr/timeout-aware `ClipboardTextProbe` handling.
- **Relevant regression tests**: `clipboard_text_probe_returns_empty_for_png_selection_and_reads_utf8_text` (`kaze-app/src/live_features.rs` covering `image/png`, `text/plain; charset=utf-8`, invalid binary claiming `text/plain`, valid UTF-8, empty selection, raced empty stderr, timeout -> `Unavailable`, and broken display), `clipboard_text_returns_none_for_png_selection_and_base64_roundtrips_legacy` (`kaze-wayland`), and owned text/PNG IPC assertions in `kaze-app/tests/app_ipc_cli.rs`.
- **Acceptance criteria**: PNG/binary/empty selections yield empty `clipboard-text`; self-owned selections return instantly without deadlocking `wayland_loop.rs`; external plain UTF-8 text returns intact; headless fallback still works when `WAYLAND_DISPLAY` is absent.
- **Verification results**: All unit/integration tests PASS in `cargo test --workspace --frozen`; live disposable Arch KVM check verified `clipboard-copy "hello-self-owned"` -> `clipboard-text` returned `"hello-self-owned"` in `17ms`, `wl-copy --type image/png` -> `clipboard-text` returned empty (`len=0`), and `wl-copy "external-Tập trung"` -> `clipboard-text` returned `"external-Tập trung"`.
- **Remaining limitations**: External selections still read via `wl-paste` when `kaze-shell` does not own the selection.

### `KZ-IPC-002` — Oversized (`>= 64 KiB`) IPC requests trigger abrupt `Connection reset by peer (os error 104)` instead of a clean error response

- **Category**: IPC / Protocol Reliability
- **Severity**: Medium
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-ipc/src/ipc_service.rs`: `Frame::Write` completion (`shutdown(Shutdown::Write)` + `drain_unread_nonblocking`, lines 263-297)
  - `kaze-shell/crates/kaze-ipc/src/ipc_client.rs`: `IpcClient::send_raw` write/shutdown/read `BrokenPipe`/`ConnectionReset` reply recovery
- **Supporting evidence & inspected revision**: Observed live during the 54-minute bare-metal host soak (Agent 3 Wave 3): sending a 64 KiB `clipboard-copy` payload failed with `error: read() failed: Connection reset by peer (os error 104)`. Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: When an IPC request exceeds `MAX_COMMAND_BYTES`, `IpcService` writes `"error: IPC command too large\n"`, shuts down its write half (`Shutdown::Write`), and non-blockingly drains unread client bytes (`drain_unread_nonblocking`, capped at `512 KiB`) before closing so Linux `af_unix` (`unix_release_sock`) does not set `ECONNRESET` and wipe the client's unread error reply. `IpcClient::send_raw` also reads any already-sent server error reply if writing/shutting down a huge payload hits `BrokenPipe`/`ConnectionReset`, and returns a valid non-empty response cleanly without swallowing true empty-response resets.
- **Expected behavior**: Oversized IPC requests (`64 KiB`, `512 KiB`, `2 MiB`, etc.) deterministically return `"error: IPC command too large\n"` with zero panics, zero leaked server FDs, and zero `ECONNRESET` transport failures.
- **Reproduction**: Send a `>= 64 KiB` command payload via `IpcClient::send_to` or `kaze-shell msg clipboard-copy <64KB>`.
- **Root cause**: Closing the server `UnixStream` while unread bytes remained in the kernel receive queue caused Linux `af_unix` to signal `ECONNRESET` on the peer socket, discarding the server's error response.
- **Proposed minimal remediation**: Added `Shutdown::Write` + bounded non-blocking unread drain on the server and reply-aware `BrokenPipe`/`ConnectionReset` handling in `IpcClient::send_raw`.
- **Relevant regression tests**: `oversized_ipc_client_requests_receive_clean_error_without_reset` (`kaze-ipc/src/ipc_service.rs`, testing `64 KiB` `clipboard-copy`, `512 KiB`, and `2 MiB` via `IpcClient` plus a raw non-`IpcClient` `UnixStream` sending `128 KiB`, verifying zero remaining open server connections and subsequent normal command success).
- **Acceptance criteria**: All oversized requests receive `"error: IPC command too large\n"`, leak zero connections/FDs, and leave the IPC server healthy for subsequent requests.
- **Verification results**: PASS in `cargo test --workspace --frozen` and verified live in disposable Arch KVM (`70,000`-byte `kaze-shell msg clipboard-copy` -> `rc=1`, `error: IPC command too large`, zero `ECONNRESET`).
- **Remaining limitations**: Server drain cap is `512 KiB` to prevent unbounded DoS; payloads above `512 KiB` rely on the paired `IpcClient::send_raw` reply-reading path (verified up to `2 MiB`).

### `KZ-IPC-003` — `kaze-shell msg timer start <duration> <label>` rejects multi-word labels

- **Category**: IPC / CLI Parsing
- **Severity**: Low
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-ipc/src/cli/schema.rs`: `timer start` CLI schema (`--no-dnd` + optional joined `label`)
  - `kaze-shell/crates/kaze-app/src/application_ipc.rs`: `"timer"` IPC command dispatch (`split_shell_words`, line 958), `parse_timer_start_args` & `sanitize_timer_label` (lines 2232-2315)
  - `kaze-shell/crates/kaze-app/tests/app_ipc_cli.rs`: CLI-to-IPC round-trip tests
- **Supporting evidence & inspected revision**: Observed live during the 54-minute bare-metal host soak (Agent 1 Wave 4): `kaze-shell msg timer start 5m "Tập trung"` returned `error: unexpected extra argument 'trung'`. Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: `"timer"` IPC dispatch tokenizes arguments with `kaze_core::util::string_utils::split_shell_words` (preserving shell-quoted strings from CLI serialization) and `parse_timer_start_args` supports `--dnd`, `--no-dnd`, `--label <value>`, `--label=<value>`, `--` option terminator, standalone `-` separators inside titles (`Work - Part 2`), and single- or multi-word positional UTF-8/quoted labels (`5m 'Tập trung'`, `5m Tập trung`, `7m "It's Focus Time"`), while symmetrically rejecting unknown flags and conflicting `--label` + positional label arguments in either order (`--label A extra` and `extra --label A`).
- **Expected behavior**: `kaze-shell msg timer start 5m "Tập trung"` and raw IPC multi-word labels succeed cleanly while preserving `--dnd`/`--no-dnd`/`--label` semantics.
- **Reproduction**: Run `kaze-shell msg timer start 5m "Tập trung"`.
- **Root cause**: `"timer"` used plain whitespace `kaze_ipc::split_words` and `parse_timer_start_args` accepted only a single positional label token, rejecting subsequent words as unexpected arguments.
- **Proposed minimal remediation**: Switched `"timer"` to `split_shell_words`, joined positional label tokens in `parse_timer_start_args` with symmetrical `--label`/positional conflict rejection, and added `--no-dnd` + positional `label` to CLI schema.
- **Relevant regression tests**: `parses_timer_start_multiword_utf8_labels_and_dnd_flags` (`kaze-app/src/application_ipc.rs`) and expanded CLI-to-IPC round-trips in `kaze-app/tests/app_ipc_cli.rs`.
- **Acceptance criteria**: Multi-word and UTF-8 timer labels work via both CLI and raw IPC; flags and error cases remain enforced.
- **Verification results**: Both unit and CLI-to-IPC integration tests PASS in `cargo test --workspace --frozen`, and live disposable Arch KVM check verified `timer start 5m "Tập trung"`, `timer start 3m "It's Focus Time"`, and `timer start 5m extra --label Conflict` rejection.
- **Remaining limitations**: None.

### `KZ-PERF-002` — Sustained heap PSS retention after heavy clipboard PNG & notification churn (`+11.3 MiB`, peak `130.6 MiB`)

- **Category**: Performance / Memory Lifecycle
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified (Headless + KVM; bare-metal re-soak pending)**
- **Location**:
  - `kaze-shell/crates/kaze-notification/src/notification_manager.rs`: `MAX_QUEUED_EVENTS = 4096` (line 27), `push_event` (lines 87-95), `NotificationManager::trim_idle`
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/clipboard_service.rs`: base64 persistence (`serialize_data`/`deserialize_data` with legacy array fallback), default `HISTORY_BYTES = 16 MiB`, `history_bytes_used()`, `trim_idle()`
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/clipboard_thumbnailer.rs`: `clear()` with `shrink_to_fit()`
  - `kaze-shell/crates/kaze-render/src/core/async_cache.rs`: `AsyncTextureCache::clear()`
  - `kaze-shell/crates/kaze-app/src/shell_gui/render.rs`: 128x128 `make_thumbnail` for clipboard preview instead of full-resolution `decode_image`
  - `kaze-shell/crates/kaze-app/src/shell_gui/timer_notifications.rs`: prune `cc_expanded_notifications` during `prune_notification_history()`
  - `kaze-shell/crates/kaze-app/src/shell_gui/mod.rs`: drain `services.notifications.take_events()`, `trim_idle_state()` (lines 2217-2237)
  - `kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs`: `CLIPBOARD_HISTORY_MAX_BYTES = 4 * 1024 * 1024` (line 3207), on-demand `clipboard_thumbnailer` requests only while `PanelId::Clipboard` is open (lines 1352-1373), `idle_trim_needed` triggers on clipboard/live-notification/expiry/toast animations, `trim_process_heap()` (`libc::malloc_trim(0)`, lines 3209-3214)
- **Supporting evidence & inspected revision**: Observed during the 54-minute bare-metal host soak (`PID 535707`, 1,000+ PNG clipboard writes + 2,200+ notifications): PSS grew `69.3 -> 80.7 MiB` (`+11.3 MiB` sustained), peaked at `130.6 MiB`, with `[heap]=27.6 MiB` and `[anon]=13.4 MiB`. Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**:
  1. `NotificationManager::events` (previously never drained in `kaze-app`, leaking every `Added`/`Updated`/`Removed`/`Expired` event indefinitely) is drained on every live event, backend flush, and expiration, guarded by `MAX_QUEUED_EVENTS = 4096`, and cleared/shrunk in `NotificationManager::trim_idle()`.
  2. `ClipboardService` encodes `ClipboardEntry::data` as compact base64 (`1.33x` instead of `~3.8x` serde JSON integer array blowup that drove the `130.6 MiB` `sync_persistence` spikes) while remaining backwards-compatible with legacy JSON byte-array histories; `wayland_loop.rs` caps in-memory clipboard history at `4 MiB` (down from `32 MiB`) and only dispatches `clipboard_thumbnailer` jobs while `PanelId::Clipboard` is actually open; `render.rs` decodes 128x128 thumbnails (`<= 64 KiB`) using zero-copy `Arc::clone` of PNG bytes instead of per-frame `.to_vec()` clones and full-resolution RGBA (`~8.3 MiB`/1080p PNG).
  3. Idle trim calls `state.trim_idle_state()`, `clipboard_thumbnailer.clear()`, `shell.state.clipboard.trim_idle()`, `services.notifications.trim_idle()`, `dbus_to_mgr.shrink_to_fit()`, `presenter.trim_idle_caches()`, `trim_image_caches()`, `trim_exact_text_caches()`, and `libc::malloc_trim(0)` to release glibc arena heap back to the OS, triggered only by actual memory-allocating events (clipboard, notifications, tray menus, image decodes, panels) rather than audio/tray ticks, and idle loop ticks skip `dbus_to_mgr` HashSet/Vec allocation when empty.
- **Expected behavior**: High-churn clipboard image and notification workloads stay strictly bounded in memory and reclaim transient heap allocations cleanly at idle without breaking encrypted history persistence.
- **Reproduction**: Run 1,000+ PNG clipboard writes + 2,200+ notifications and inspect retained entries/capacities/PSS after idle trim.
- **Root cause**: Five compounding retention leaks: undrained `NotificationManager::events`, `32 MiB` clipboard byte cap + `~3.8x` JSON byte-array serialization spike, unconditional background thumbnailing when clipboard panel was closed + full-res preview decode, unshrunk UI/cache collections (including `AsyncTextureCache` and `cc_expanded_notifications`), and missing `malloc_trim(0)` after glibc arena churn.
- **Proposed minimal remediation**: Drained/capped `NotificationManager::events`, switched clipboard persistence to backwards-compatible base64 + `4 MiB` cap + on-demand 128x128 zero-copy thumbnails, narrowed `idle_trim_needed` triggers and guarded idle `dbus_to_mgr` scans, expanded idle trimming across GUI/backend/cache collections, and added `libc::malloc_trim(0)` at idle.
- **Relevant regression tests**: `notification_churn_2500_cycles_remains_bounded_after_expiry_and_trim_idle` (`kaze-notification`), `clipboard_history_stays_bounded_over_1000_png_churn_cycles` & `clipboard_text_returns_none_for_png_selection_and_base64_roundtrips_legacy` (`kaze-wayland`), `sustained_clipboard_png_and_notification_churn_stays_bounded_after_idle_trim` (`kaze-app/src/shell_gui/tests.rs`), and `AsyncTextureCache::clear` assertion (`kaze-render`).
- **Acceptance criteria**: 2,500+ notification cycles and 1,000+ PNG clipboard cycles remain strictly bounded after idle trim; KVM T0 and Stage 5M PSS do not regress.
- **Verification results**: All unit/integration churn tests PASS; KVM Cold T0 improved to **`56.39 MiB`** (`-1.02 MiB` vs Milestone 4), Gate 3 animation delta `-32 KiB`, Stage 5M Settings close **`+680 KiB`**, Gate 7 overlay delta **`+158 KiB`**, and live disposable Arch KVM 60-PNG + 80-notification churn settled at `55533->56216 KiB` (`+683 KiB`, `memfd=0`).
- **Remaining limitations**: Live 1-hour bare-metal PNG+notification re-soak PSS measurement on the post-Milestone-5 binary remains to be confirmed by the owner.

### `KZ-UI-002` — Custom v2 palettes omitting `hover`/`on_hover` resolve `ColorRole::Hover` and `ColorRole::OnHover` to solid black (`#000000`)

- **Category**: UI / Theming
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-theme/src/fixed_palette.rs`: `expand_fixed_palette_mode` (`resolved_hover`/`resolved_on_hover`/`resolved_shadow`, lines 170-241), `apply_terminal_palette`, `FixedPaletteMode::expand`
  - `kaze-shell/crates/kaze-theme/src/fixed_palette_json.rs`: `read_mode` & `expand_cli_fixed_mode` (optional `hover`/`on_hover`/`shadow` + flat `"terminal"` ANSI keys fallback)
  - `kaze-shell/crates/kaze-app/src/shell_gui/mod.rs`: `ShellGuiState::new()` `dark_mode: initial_dark` (lines 1060, 1152 — related theme-mode initialization fix)
- **Supporting evidence & inspected revision**: Reported directly by owner (`"sao hover color của tôi giờ thành màu đen rồi"`). Inspection of all 8 bundled custom v2 palettes (`config/kaze-shell/palettes/Kaze-*.json`, including `Kaze-Everforest.json`, `Kaze-Swiss.json`, `Kaze-Phosphor.json`, `Kaze-Retro90s.json`, `Kaze-Amber.json`, `Kaze-Monochrome.json`, `Kaze-RosePine.json`, `Kaze-Sakura.json`) confirmed none define explicit `"hover"`, `"on_hover"`, or `"shadow"` keys (and all use flat `"terminal"` ANSI keys `"black"`, `"bright_black"`, etc.). Previously `read_color` returned `RgbaColor::clear()` (`0x0000_0000`), `expand_fixed_palette_mode` wrote `0x0000_0000` verbatim into `TokenMap["hover"]`/`TokenMap["on_hover"]`, and `map_generated_palette_mode` turned `0x0000_0000` via `RgbaColor::rgb_hex(0x0000_0000)` into **opaque black `#000000`** for both hover background and hover text. Audited `BUILTIN_GTK_TEMPLATE`, `config/gtk-3.0/kaze-thunar.css`, `kaze-ui/src/palette.rs`, `kaze-shell-bar`, and `kaze-shell-panels` and confirmed no other black-hover source. Fixed on `reskin` working tree over `22dd5fe`.
- **Current behavior**: When `palette.hover.a == 0.0`, `expand_fixed_palette_mode` derives `hover` from `tertiary` (matching all 10 builtin palettes and `set_generated_hover_tokens`), falling back to `surface_container_high` if `tertiary` is absent; missing `on_hover` derives via `readable(on_tertiary, resolved_hover)` (or `readable(on_surface, resolved_hover)`) guaranteeing `>= 4.5:1` WCAG contrast; missing `shadow` derives cleanly; flat `"terminal"` ANSI keys are parsed cleanly and missing entries synthesized. Separately, `ShellGuiState::new()` now initializes `dark_mode` from `theme_style_with_wallpaper(&config, None)` rather than hardcoding `true` when config starts in `ThemeMode::Light`.
- **Expected behavior**: Custom v2 palettes without explicit `hover`/`on_hover` never render black (`#000000`) hover states and always maintain readable `>= 4.5:1` contrast on hover.
- **Reproduction**: Parse and expand `config/kaze-shell/palettes/Kaze-Everforest.json` via `parse_palette_json(...).expand()` and `map_generated_palette_mode(...)`, then inspect `ui.hover` and `ui.on_hover`.
- **Root cause**: `RgbaColor::clear()` sentinel (`0x0000_0000`) from optional v2 palette keys was not replaced with derived fallback colors before RGB hex mapping stripped alpha to opaque `#000000`.
- **Proposed minimal remediation**: Derived missing `hover`, `on_hover`, and `shadow` in `expand_fixed_palette_mode` and supported optional keys + flat terminal keys in `fixed_palette_json.rs`.
- **Relevant regression tests**: `custom_v2_palette_without_hover_derives_non_black_contrast_hover_and_flat_terminal` (`kaze-theme/src/fixed_palette_json.rs`, validating `Kaze-Everforest` dark+light, CLI expansion, missing-tertiary fallback to `surface_container_high`, null nested terminal group fallback, all 10 builtin palettes, and all 8 actual `config/kaze-shell/palettes/Kaze-*.json` files on disk in both dark and light modes) plus `theme_hub_filter_keyboard_nav_enter_apply_and_layered_escape` (`kaze-app`).
- **Acceptance criteria**: Both custom v2 palettes (with or without `tertiary`) and all 10 builtin palettes produce non-black `hover` distinct from `surface` and `>= 4.5:1` contrast `on_hover`.
- **Verification results**: PASS in `cargo test --workspace --frozen`; live disposable Arch KVM switch to `custom Kaze-Everforest` succeeded cleanly.
- **Remaining limitations**: Live visual inspection of hovered controls on the owner's bare-metal desktop with custom palettes remains owner-verified.

### `KZ-SEC-005` — Greeter & lockscreen password buffer retention, unredacted `GreeterAction` `Debug`, and greeter `RawFd` lifetime/disconnect hazards

- **Category**: Security / Memory Hygiene / FD Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-shell-session/src/{lib.rs,greeter.rs,lockscreen.rs,polkit_dialog.rs}`: shared `SecretString` (volatile full-capacity `0..capacity()` zeroization via `zeroize` + `spare_capacity_mut`, safe reallocation scrubbing old buffer before swap on `push_str`/`push_filtered`, automatic `Drop` preserving struct-update syntax) used across `GreeterView`, `LockScreenView`, and `PolkitDialog`; manual redacted `fmt::Debug` on `GreeterAction`, `LockScreenAction`, `LockAction`, and `PolkitAction`
  - `kaze-shell/crates/kaze-security/src/secure_buffer.rs`: `SecureBuffer::from_string` volatile-zeroizes full `0..capacity()` of consumed `String`
  - `kaze-shell/crates/kaze-app/src/greeter_runtime.rs`: `ScrubbedBytes` RAII guard in `send_greetd_request`, full-capacity `scrub_secret_string` (including `InputEvent::TextInput` commit/paste chunks), `GreeterImageWakeupGuard` + `Arc<OwnedFd>` for `img_wake_w` and `auth_wake_w`, unconditional `auth_rx.try_iter()` draining with bounded fallback timeout when `auth_wake_r` is `None`, Wayland `dispatch_pending()?`/`flush_nonblocking()?` and `POLLERR | POLLNVAL` disconnect handling
  - `kaze-shell/crates/kaze-app/src/shell_gui/{mod.rs,input.rs,wayland_loop.rs}`: RAII `ScrubbedSecret` wrapper for `pending_lock_password` and non-live `LockScreenAction::SubmitPassword`
  - `kaze-shell/crates/kaze-app/src/live_session.rs`: move `tokio::runtime::Builder::new_current_thread()` ahead of `password.as_bytes().to_vec()` in `verify_user_password_with_message`; volatile full-capacity zeroization in `AsyncLockAuth::start_pam` fallback thread
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 1 audit & hardening review on `reskin` (`7f28abb` -> `a84ce68`). Previously: (1) `#[derive(Debug)]` on `GreeterAction`, `LockScreenAction`, `LockAction`, and `PolkitAction` printed plaintext passwords; (2) `GreeterView`, `LockScreenView`, `PolkitDialog`, and `SecureBuffer::from_string` left plaintext bytes in `String` spare capacity on `pop`/`truncate`/`clear`/drop (`zeroize::Zeroize for String` only zeroes `0..len()`) and leaked old heap allocations when `push_str`/`extend` grew past capacity; (3) `send_greetd_request` serialized plaintext password JSON without zeroizing, `greeter_runtime.rs` dropped `TextEvent::Commit`/`Paste` strings unzeroized, hung on "Authenticating..." if `auth_wake_r` pipe creation failed (`auth_rx.try_iter()` was gated behind `auth_idx`), leaked raw wakeup FDs across early `?` returns / detached threads, and ignored Wayland dispatch/flush/error revents; (4) `pending_lock_password` in `ShellGuiState` and `verify_user_password_with_message` could drop unzeroized heap password bytes on error/clear.
- **Current behavior**: All 4 auth action enums redact passwords as `"[REDACTED]"` in `Debug`; `SecretString`, `ScrubbedSecret`, `ScrubbedBytes`, `SecureBuffer::from_string`, `scrub_secret_string`, and `live_session` volatile-zeroize full `0..capacity()` with `SeqCst` compiler fences across edit/pop/truncate/grow-reallocation/submit/clear/error/drop; `GreeterImageWakeupGuard` clears the global wakeup callback on every exit path; `auth_wake_w` uses `Option<Arc<OwnedFd>>` and `auth_rx` drains unconditionally even without a wakeup pipe; `run_greeter` propagates Wayland disconnect/flush errors cleanly.
- **Expected behavior**: Authentication secrets are never exposed via `Debug` or left unzeroized in freed/spare heap capacity, and greeter wakeup pipes and Wayland disconnects cannot cause dangling-FD writes, auth hangs, or silent spin loops.
- **Reproduction**: Inspect `format!("{action:?}")`, inspect password `spare_capacity_mut()` after `pop`/`DeleteSurrounding`/`clear`, grow password past 64 bytes, or exit `run_greeter` while a wakeup pipe is registered or Wayland disconnects.
- **Root cause**: Session dialog views and `greeter_runtime` predated Milestone 3's full-capacity zeroization pattern, relied on `String::push_str`/`zeroize` (which leave old/spare allocations unzeroized), and coupled `auth_rx` polling strictly to pipe readiness.
- **Proposed minimal remediation**: Added shared `SecretString` + custom redacted `Debug` + `ScrubbedSecret` + `ScrubbedBytes` + `GreeterImageWakeupGuard` + `Arc<OwnedFd>` wakeup ownership + unconditional `auth_rx` drain + Wayland error propagation.
- **Relevant regression tests**: `greeter_redacts_action_debug_and_zeroizes_password_capacity`, `lockscreen_redacts_action_debug_and_zeroizes_password_capacity`, `polkit_redacts_action_debug_and_zeroizes_password_capacity` (`kaze-shell-session`), `secure_buffer_from_string_copies_and_redacts` (`kaze-security`), `greetd_ipc_roundtrip_authenticates_and_starts_session` (`kaze-app/src/greeter_runtime.rs`), and live Stage 5N mock greetd QMP test.
- **Acceptance criteria**: Password spare capacity is `0` across all mutations/clear/drop, none of the auth action `Debug` impls leak plaintext, and Stage 5N mock greetd passes cleanly.
- **Verification results**: PASS in `cargo test --workspace --frozen` and live Arch KVM/VirGL Stage 5N (`greetd wrong-password prompt, retry, session start and clean exit`).
- **Remaining limitations**: `Arc<OwnedFd>` lifetime race on premature `run_greeter` exit and `pipe2` failure fallback in `run_greeter` are guaranteed by ownership/control-flow inspection rather than exercised via a dedicated syscall fault-injection harness.

### `KZ-SEC-006` — `gnome-keyring-daemon 51.1` `SIGABRT` core-dump triggered by `kaze-shell` Secret Service clients (`gkd_secret_service_get_pkcs11_session: assertion 'client' failed`)

- **Category**: Security / D-Bus Secret Service Protocol / Host Stability
- **Severity**: Critical
- **Priority**: P0 (Release Blocker)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-security/Cargo.toml` & `kaze-shell/Cargo.lock`: add workspace `tokio` and `zbus` dependencies to `kaze-security` (strictly local lockfile metadata; zero external crates fetched)
  - `kaze-shell/crates/kaze-security/src/secret_store.rs`: replace the 3 separate one-shot `busctl` subprocesses in `SecretToolBackend::passive_collection_guard` with pure safe-Rust single-connection `zbus` `passive_default_collection_guard` (`NameHasOwner` -> `GetNameOwner` -> `Properties.GetAll("org.freedesktop.Secret.Service")` client-registration barrier -> `OpenSession("plain", "")` -> `ReadAlias("default")` -> `path != "/"` guard -> `Properties.Get("org.freedesktop.Secret.Collection", "Locked")` -> unconditional `Session.Close()` + `Connection::close()`), honoring `SecretStoreCancellation` and `2s` overall / `500ms` close timeouts without spawning GLib/GIO background threads
  - `kaze-shell/crates/kaze-security/src/libsecret_backend.rs`: enforce `passive_default_collection_guard` inside `LibsecretBackend::with_cancellation` before `dlopen("libsecret-1.so.0")` so absent `org.freedesktop.secrets` never triggers D-Bus auto-activation and locked/missing collections never trigger `gcr-prompter` lock prompts
  - `kaze-shell/crates/kaze-dbus/src/secret/secret_collection_probe.rs`: pin `NameHasOwner` + `GetNameOwner`, call `Properties.GetAll("org.freedesktop.Secret.Service")` barrier, call `OpenSession("plain", "")` before `ReadAlias("default")` and `Collection.Locked`, and unconditionally call `Session.Close()` on exit
  - `kaze-shell/crates/kaze-dbus/src/network/network_secret_keyring.rs`: enforce passive `NameHasOwner` + `GetNameOwner`, call `Properties.GetAll("org.freedesktop.Secret.Service")` barrier inside `open()`, open/close a session around `lookup()`, `store()`, and `delete()` (eliminating `SearchItems`, `ReadAlias("default")`, and `Collection.Locked` before `OpenSession`), and validate `path != "/"` before constructing the `Collection` proxy in `store()`
- **Supporting evidence & inspected revision**: Diagnosed on Arch/CachyOS (`gnome-keyring 1:51.1-1.1`, `glib2 2.90.2-1.1`, `libsecret 0.21.8.2-1.1`) against `reskin` (`1ef6644`). Live `journalctl --user` captured `gnome-keyring-daemon` aborting with `status=6/ABRT` (`gkd_secret_service_get_pkcs11_session: assertion 'client' failed` -> `secret_objects_lookup_gck_object_for_path: assertion 'session' failed` -> `GLib-GIO:ERROR:../glib/gio/gdbusconnection.c:4796:invoke_get_property_in_idle_cb: assertion failed: (error != NULL)`), wiping its unlocked master key from RAM and causing `gnome-keyring-daemon.service` to race with D-Bus activation (`org.freedesktop.secrets.service` lacks `SystemdService=gnome-keyring-daemon.service`).
- **Root cause**: Disassembly and isolated private-bus testing of `gnome-keyring-daemon 51.1` proved that `on_filter_message` (on the GDBus worker thread) registers new D-Bus unique senders lazily via `g_idle_add_full(G_PRIORITY_HIGH /* -100 */, initialize_service_client)` while GDBus schedules `invoke_get_property_in_idle_cb` / method handlers at `G_PRIORITY_DEFAULT (0)`. When `g_main_context_prepare()` unlocks `context->mutex` while scanning priority-`0` sources, a brand-new sender's first message can dispatch at priority `0` before `initialize_service_client` (`-100`) inserts the sender into `self->clients`. On `Collection`/`Item` `Properties.Get` (from `busctl get-property` or unguarded `zbus` property calls), `secret_objects_lookup_gck_object_for_path` returns `NULL` without setting `GError`, tripping GLib's fatal `assert(error != NULL)` (`SIGABRT`). Calling `OpenSession` as the very first call hits the same race (`plain_negotiate: assertion 'session' failed` -> `SIGABRT`), while `ReadAlias("default")` or `SearchItems` as the first call logs `CRITICAL` assertions and silently returns `"/"` / empty results. Additionally, `SecretCollectionProbe::probe` and `NetworkSecretKeyring::store` queried `Collection.Locked` before `OpenSession`, `NetworkSecretKeyring::store` created the collection proxy before checking `path == "/"`, and `SecretCollectionProbe` never closed sessions or pinned `GetNameOwner`.
- **Empirical reproduction (isolated private `dbus-daemon` + private `/usr/bin/gnome-keyring-daemon 1:51.1-1.1`, zero host touch)**:
  - `get_only` (`Properties.Get(Collection, "Locked")` as first call, 30 parallel `busctl get-property` and `16x40` native connections in `0.18s`): reproduced exact **`SIGABRT` (`exit = -6`)** (`gkd_secret_service_get_pkcs11_session: assertion 'client' failed` -> `secret_objects_lookup_gck_object_for_path: assertion 'session' failed` -> `invoke_get_property_in_idle_cb: assertion failed: (error != NULL)`).
  - `open_first` (`OpenSession("plain", "")` as first call, `16x40` in `0.21s`): reproduced **`SIGABRT` (`exit = -6`)** (`plain_negotiate: assertion 'session' failed` -> `g_variant_get_type: assertion 'value != NULL' failed`).
  - `read_default_first` (`16x100` in `0.19s`) and `search_first` (`16x80` in `0.25s`): triggered `CRITICAL` `assertion 'client' failed` / `assertion 'session' failed` and `7x` false `"/"` (`FALSE_MISSING`) responses.
  - Fixed sequence (`Properties.GetAll("org.freedesktop.Secret.Service")` -> `OpenSession("plain", "")` -> `ReadAlias("default")` -> `Properties.Get(Collection, "Locked")` -> `Session.Close()` on one connection): **`6,400` unlocked (`16x400`, `1.94s`) + `3,200` locked (`16x200`, `0.95s`) = `9,600` brand-new connections -> ZERO assertions, ZERO errors, ZERO crashes**.
- **Current behavior**: All 4 Secret Service clients in `kaze-shell` check `NameHasOwner` passively, pin `GetNameOwner`, issue `Properties.GetAll("org.freedesktop.Secret.Service")` first (matching `libsecret`'s `GDBusProxy` initialization, reading only the skeleton's cached `Collections` property on the main thread without touching `self->clients` and guaranteeing `initialize_service_client` finishes before the next call), open a session before any `ReadAlias`/`SearchItems`/`Collection`/`Item` access, validate `path != "/"` before creating collection proxies, and unconditionally close sessions on every exit path.
- **Relevant regression tests**:
  - `secret_collection_probe_and_network_keyring_enforce_session_protocol_and_passive_activation` (`kaze-dbus/tests/private_bus.rs`): strict wire-level mock `org.freedesktop.secrets` failing on any `OpenSession` before `Service Properties.GetAll`, any `ReadAlias`/`SearchItems`/`Collection.Properties.Get`/`Item.Properties.Get`/`CreateItem`/`GetSecret`/`Delete` without an active session from the exact same unique sender, or any unclosed session; includes real D-Bus `<servicedir>` activation canary and negative self-check.
  - `passive_collection_guard_enforces_session_protocol_and_handles_all_states` (`kaze-security/src/secret_store.rs`): strict wire-level mock covering empty address, absent service + activation canary, pre-cancellation, unlocked/locked/missing states, active-Tokio-runtime invocation, in-flight cancellation (`< 1s`), and negative self-check.
  - `real_gnome_keyring_daemon_isolated_verification` (`#[ignore]` in `kaze-dbus/tests/private_bus.rs`): executes all 4 real clients (`SecretToolBackend`, `LibsecretBackend`, `SecretCollectionProbe`, `NetworkSecretKeyring`, including `400` concurrent probe connections + `80` concurrent tool probes) against a real isolated `/usr/bin/gnome-keyring-daemon 51.1` across absent/unlocked/locked states with zero stderr assertions, zero crashes, zero D-Bus activation, and zero `gcr-prompter` prompts.
- **Acceptance criteria**: Strict mock tests fail if any `Collection`/`Item` property get precedes `OpenSession` from the same sender or leaks a session; real isolated `gnome-keyring-daemon 51.1` run finishes with zero assertions, zero crashes, zero activation when absent, and zero lock prompts when locked.
- **Verification results**: PASS across `check_kds_chrome.py`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked/--frozen -- -D warnings`, `cargo test --workspace --locked/--frozen` (`1284 passed, 0 failed, 1 ignored`), `cargo test -p kaze-ui --locked/--frozen` (`65 passed`), and `real_gnome_keyring_daemon_isolated_verification -- --ignored --test-threads=1` (`1 passed, 0 failed` in `1.0s`).
- **Remaining limitations**: Host-side PAM `greetd` / `/usr/share/dbus-1/services/org.freedesktop.secrets.service` lacking `SystemdService=gnome-keyring-daemon.service` is an upstream/distro packaging concern outside the repo (never touched by `kaze-dots`).

### `KZ-WL-006` — Wayland `wl_keyboard::keymap` `MAP_PRIVATE`/bounds/`SIGBUS` safety, keycode overflow, stale touch/repeat/output teardown state, and gamma-control hardening

- **Category**: Wayland Protocol / Input & Lifecycle Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-wayland/src/core_wl/wayland_seat.rs`: `handle_keyboard_keymap_fd` (`MmapOptions::new().len(size).map_copy_read_only` + `metadata().len() >= size`), `install_keymap` (`repeat_active = false`)
  - `kaze-shell/crates/kaze-shell-wayland/src/presenter.rs`: `wl_keyboard::Event::Keymap` (`size == 0` / `> 16 MiB` / `metadata.len() < size` validation + `held_key = None` + active compose preedit reset), `wl_keyboard::Event::Key` (`key.saturating_add(8)`), `teardown_live_surface` & `teardown_lock_surface` (clear matching `active_touch`, `held_key`, `pending_redraws`, `cursor_shape`, `pending_scroll`, and `compose_preedit_active`/`compose_state`), `GlobalRemove` (prune removed output ID from `live.entered_outputs` & lock surfaces, update `live.output_id`, recompute fallback integer `scale`, send `set_buffer_scale`, and queue redraw)
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/state.rs`: `sanitize_gamma_size`/`build_gamma_ramp_bytes` (`MAX_GAMMA_SIZE = 65_536`), `upload_gamma_ramp` (`EINTR` retry), `Dispatch<ZwlrGammaControlV1, u32>` (`ctrl.id() == proxy.id()` + `proxy.is_alive()` guard before `destroy()`), `Dispatch<ExtIdleNotificationV1, u64>` (`watch.id() == proxy.id()` stale-proxy guard)
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 1 audit & hardening review on `reskin` (`7f28abb` -> `a84ce68`). Confirmed against `xkbcommon` crate `Keymap::new_from_fd` (`src/xkb/mod.rs:741-759`): (1) `wayland_seat.rs` mapped keymap FDs with `Mmap::map` (`MAP_SHARED`, violating Wayland `wl_keyboard` v7+ `MAP_PRIVATE` requirement on `F_SEAL_WRITE` memfds and mapping the whole file rather than `size` without verifying `file.len() >= size`); (2) `presenter.rs` passed `size` directly to `xkb::Keymap::new_from_fd`, which computes `size - 1` (usize underflow on `size == 0`) and maps `size` bytes without checking `file.len() >= size` (`SIGBUS` risk) or an upper bound, and did not clear active dead-key `compose_preedit_active` on keymap swap; (3) `presenter.rs` computed `key + 8` without saturation (debug panic / release wrap on `key > u32::MAX - 8`); (4) `teardown_live_surface` and `teardown_lock_surface` did not clear `active_touch`, `held_key`, `pending_redraws`, `cursor_shape`, `pending_scroll`, or `compose_preedit_active`; (5) `GlobalRemove` removed outputs without pruning `entered_outputs`/`output_id` or recomputing fallback integer scale & queueing redraw when a surface spanned outputs with different scales; (6) `upload_gamma_ramp` had no upper bound on compositor-supplied `size` (multi-GiB OOM), aborted on `EINTR`, `ZwlrGammaControlV1::GammaSize`/`Failed` lacked size validation / proxy-ID / `is_alive()` guards, and `ExtIdleNotificationV1` dispatched stale events from disarmed/superseded idle watches.
- **Current behavior**: Keymap FDs use `MAP_PRIVATE` (`map_copy_read_only`) after verifying `0 < size <= 16 MiB` and `file.len() >= size` and clear active key-repeat & compose preedit; keycodes use `saturating_add(8)`; surface and lock-surface teardown clear matching input/focus/redraw state; `GlobalRemove` prunes `entered_outputs`, refreshes `output_id`, recomputes fallback integer `scale`, calls `set_buffer_scale`, and queues redraw; gamma ramp uploads enforce `1..=65_536`, retry `EINTR`, and both `ZwlrGammaControlV1` and `ExtIdleNotificationV1` verify proxy identity before mutating state.
- **Expected behavior**: Malformed or sealed Wayland keymap/gamma/key/idle events cannot crash, `SIGBUS`, OOM, or fire stale actions, and destroying a surface mid-touch/mid-repeat or hot-unplugging an output leaves input, scale, and output tracking coherent.
- **Reproduction**: Send `wl_keyboard::Keymap` with `size == 0` or truncated fd, send `key = u32::MAX`, remove a surface during `wl_touch::Down` and held key repeat, or send `GlobalRemove` for a scale-2 output on a surface spanning scale-1 and scale-2 outputs.
- **Root cause**: Missing bounds/file-length validation before FFI/mmap boundaries, incomplete focus/input teardown, partial `GlobalRemove` fallback missing integer-scale recomputation, and missing proxy-ID correlation in gamma/idle dispatch.
- **Proposed minimal remediation**: Hardened keymap mapping/validation, saturating keycode addition, complete surface teardown state cleanup, output hot-unplug scale/redraw fallback, and bounded/ID-checked gamma & idle-watch dispatch.
- **Relevant regression tests**: `handle_keyboard_keymap_fd_uses_private_map_and_rejects_short_fd` (`kaze-wayland`), `gamma_ramp_builder_enforces_size_bounds` (`kaze-wayland`), `keymap_zero_size_truncated_fd_and_overflow_keycode_do_not_crash`, `teardown_surface_clears_active_touch_and_held_key_and_global_remove_clears_stale_output_id`, and `global_remove_recomputes_fallback_integer_scale_and_queues_redraw` (`kaze-shell-wayland/tests/wayland_presenter_tests.rs`).
- **Acceptance criteria**: All malformed keymap/keycode/teardown/hot-unplug-scale/gamma boundary tests pass without crash, `SIGBUS`, wedged touch, stale scale, or stale output state.
- **Verification results**: PASS in `cargo test --workspace --frozen` and live Arch KVM/VirGL Gates 2-7 (including Gate 5 Night Light & Gate 6 hotplug stress).
- **Remaining limitations**: Physical multi-monitor touch + hot-unplug hardware interaction and live wire-level superseded `ExtIdleNotificationV1` race remain untested outside unit/mock harnesses.

### `KZ-FFI-001` — Unsafe FFI boundary hardening across EGL/GLES `dlclose`, PipeWire C ABI/type confusion, libcurl null callbacks, Intel Xe DRM `ioctl` bounds, libsecret NULL panics, and subprocess post-exit stdout/stderr drain

- **Category**: FFI Safety / Resource Leaks / System Correctness
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-shell-wayland/src/egl_surface.rs` & `kaze-shell/crates/kaze-render/src/backend/gpu_gles/loader.rs`: wrap `load_sym(...)` calls in inner IIFE closures so `if loaded.is_err()` / `if result.is_err()` actually executes `dlclose` on missing symbol failure; factored `EglApi::load_from_libraries` / `GlesApi::load_from_library` with runtime unit tests executing `dlopen` + missing-symbol `dlclose` paths
  - `kaze-shell/crates/kaze-pipewire/src/pipewire_context.rs` & `kaze-shell/crates/kaze-pipewire/src/native.c`: null-pointer guards on all `extern "C"` callbacks and C entry points (`nt_media_new`, `nt_media_fd`, `nt_media_dispatch`, `nt_media_property`, `nt_media_mixer_props`, `nt_stream_new`, `nt_mixer_free`), empty-slice `(null, 0)` and `isize::MAX` bounds checks avoiding `slice::from_raw_parts` UB, `Stream::play` + `stream_process` sample-count clamping, `channels == 0` / `channels > SPA_AUDIO_MAX_CHANNELS` / `rate == 0` / NULL `spa_pod` rejection in `nt_stream_new` (preventing playback `SIGFPE`), `bool is_node` proxy-type check + `if (!pod) return -ENOMEM;` in `nt_media_mixer_props`
  - `kaze-shell/crates/kaze-net/src/http_client.rs`: null checks on `data` and `context` in `receive_body` and `receive_header`
  - `kaze-shell/crates/kaze-system/src/intel_gpu.rs`: `MAX_XE_QUERY_BYTES = 1 MiB`, `parse_xe_mem_regions` using `reported_size.min(bytes.len())` and checked arithmetic (`checked_mul`/`checked_add`)
  - `kaze-shell/crates/kaze-security/src/libsecret_backend.rs`: replaced 6 `.expect(...)` panics on C/GLib NULL returns (`g_list_prepend`, `CString`, `secret_schema_new`, `g_hash_table_new`, `g_cancellable_new`, `secret_value_new`) with graceful error results and guarded `entry.data.is_null()` in `first_unlocked`
  - `kaze-shell/crates/kaze-system/src/process.rs`: replaced fixed read-count post-exit drain with `DrainBudget::Reads(32)` during active poll and `DrainBudget::FinalBytes(max(limit + 1 MiB, 32 MiB))` after exit (draining small-chunk pipes completely without silent loss and setting `truncated = true` if the runaway-grandchild byte cap is hit)
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 1 unsafe-FFI audit & hardening review on `reskin` (`7f28abb` -> `a84ce68`): (1) both `EglApi::load` and `GlesApi::load` used `?` directly inside `fn load()`, bypassing `if loaded.is_err() { dlclose(...) }` and leaking shared-library handles on symbol-load failure; (2) `native.c` stored `Node`, `Device`, `Client`, and `Metadata` bindings in the same list and `nt_media_mixer_props` cast any matching ID to `(struct pw_node *)` without verifying proxy type, `nt_stream_new`/`stream_process` lacked `channels == 0` (`SIGFPE`), `param == NULL`, and playback `samples > max_samples` guards, and Rust `extern "C"` callbacks lacked null/zero-len/return-clamp checks; (3) `intel_gpu.rs` trusted unbounded `query.size` from the second `ioctl`; (4) `http_client.rs` callbacks dereferenced `data`/`context` without null guards; (5) `libsecret_backend.rs` panicked on NULL C/GLib allocations or dereferenced NULL `GList.data`; (6) `process.rs` capped post-exit pipe drain by read count (`32` originally, then `div_ceil(8192)` in initial Cycle 1), which still silently lost output with `truncated == false` when pipes returned smaller chunks (e.g. 64B or 4 KiB page chunks) or failed to set `truncated = true` when hitting the cap.
- **Current behavior**: All 6 FFI/system boundaries handle error, null, overflow, proxy-mismatch, playback `SIGFPE`/over-report, and small-chunk/runaway post-exit drain edge cases without UB, leaks, panics, or silent truncation.
- **Expected behavior**: C/Rust FFI boundaries never trigger UB, leaked `dlopen` handles, proxy type confusion, `SIGFPE`, OOB reads, panics on NULL returns, or silent output loss.
- **Reproduction**: Call `GlesApi::load_from_library(c"libc.so.6")` / `EglApi::load_from_libraries(c"libc.so.6", c"libc.so.6")`; invoke `extern "C"` callbacks with null pointers or over-reporting `play()`; invoke `nt_media_mixer_props`/`nt_stream_new` with null/zero-channel inputs; call `parse_xe_mem_regions` with `reported_size > bytes.len()` or `num_mem_regions = u32::MAX`; drain a `320 KiB` 64-byte-chunked stream and an infinite stream via `Capture::drain`.
- **Root cause**: Direct `?` inside outer functions bypassed cleanup branches, missing null/type/bounds/div-by-zero guards at FFI edges, and read-count assumption on post-exit pipe drains.
- **Proposed minimal remediation**: Targeted local fixes at each verified defect site with zero new dependencies.
- **Relevant regression tests**: `load_from_library_closes_handle_on_missing_symbol_and_missing_library` (`kaze-render`), `egl_api_load_closes_handles_on_missing_library_or_symbol` (`kaze-shell-wayland`), `native_callbacks_ignore_null_pointers_and_handle_empty_null_slices` (`kaze-pipewire`), `curl_callbacks_reject_null_pointers_safely` (`kaze-net`), `parse_xe_mem_regions_handles_valid_truncated_and_inflated_buffers` (`kaze-system`), and `final_drain_captures_more_than_256k_without_silent_loss` (`kaze-system`).
- **Acceptance criteria**: All unit regression tests pass, `kaze-pipewire` C shim compiles cleanly, and Gates 2-7 GPU/PipeWire/subprocess paths pass in live KVM.
- **Verification results**: PASS in `cargo clippy --workspace --all-targets --frozen -- -D warnings`, `cargo test --workspace --frozen` (`1053` passed), release build, and live Arch KVM/VirGL Stage 5N + Gates 2-7.
- **Remaining limitations**: Live Intel Xe GPU `ioctl` path and live `libsecret` NULL-allocation fault injection are verified via unit parsing tests and code inspection rather than hardware/OOM injection.

### `KZ-WL-007` — `kaze-shell-wayland` presenter stale proxy dispatch, premature `set_buffer_scale`, layer-shell v3 `OnDemand` protocol error, multi-seat clobber, IME `Done` ordering/teardown, focus `Leave` races, and popup reparenting

- **Category**: Wayland Protocol Correctness / Input & IME / Lifecycle Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-shell-wayland/src/presenter.rs`: proxy-ID validation (`proxy.id()` / equality) across `ZwlrLayerSurfaceV1`, `XdgSurface`, `XdgPopup`, `XdgToplevel`, `WpFractionalScaleV1`, `ExtSessionLockV1`, `ExtSessionLockSurfaceV1`, `ZxdgOutputV1`, `WlSeat`, `WlPointer`, `WlKeyboard`, `WlTouch`, `ZwpTextInputV3`, `WlOutput`, and `WlSurface` dispatches; `HyprlandFocusGrabV1` `is_alive()` guards on `Cleared`/`set_focus_grab`/`recommit_focus_grab`/`clear_focus_grab` + `Drop` teardown; removal of premature out-of-band `live.surface.set_buffer_scale(...)` calls in `GlobalRemove`, `WlOutput::Event::Scale`, and `WlSurface::Event::Enter`/`Leave` (deferred to atomic buffer attach + commit); `PreferredScale` zero-value rejection and `12..=1920` clamping; version-gated `to_wp_keyboard_mode(mode, layer_version)` mapping `OnDemand -> Exclusive` on `zwlr_layer_shell_v1` v1–v3; `seat_global_name` tracking ignoring secondary `wl_seat` globals and tearing down seat/input/IME objects while emitting UI `InputEvent::Leave` / `TextEvent::Preedit("")` cleanup events on `wl_seat` `GlobalRemove`, `WlSeat::Capabilities` loss, and direct `WlPointer::Enter` / `ZwpTextInputV3::Enter` surface switches (also resetting `pending_scroll`); `zwp_text_input_v3::Event::Done` spec-compliant preedit-clear -> `DeleteSurrounding` -> `Commit` ordering strictly bound to `ime_surface` (no `keyboard_focus` cross-surface fallback) + `ime_*` clearing in `teardown_live_surface`, `teardown_lock_surface`, and `zwp_text_input_v3::Event::Enter`; leaving-surface identity checks in `wl_pointer`/`wl_keyboard`/`zwp_text_input_v3` `Leave` + `held_key`/compose reset on `wl_keyboard::Enter` surface switch; `teardown_surface_tree_with_dismiss` recording nested child popups into `dismissed_popups` on server-initiated `PopupDone` or parent `Closed`; `reposition_popup` reparenting rejection and checked `i32::MAX` clamping across `build_positioner`, `set_window_geometry`, `wp_viewport.set_destination`, fractional buffer size `u32::try_from`, and `wl_shm::create_pool`
  - `kaze-shell/crates/kaze-shell-wayland/src/egl_surface.rs`: rejected `width > i32::MAX as u32 || height > i32::MAX as u32` in `create_window` and clamped to `1..=i32::MAX as u32` in `resize_window` to prevent negative `c_int` casts into `wl_egl_window_create`/`wl_egl_window_resize`
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 2 audit & adversarial review on `reskin` (`a0d533b` -> `c23d5eb`): (1) destroying and recreating a surface or rebinding seat/output globals allowed in-flight events from dead proxies (`Closed`/`PopupDone`/`Close`/`Configure`/`PreferredScale`/seat/input/surface/output) to tear down, misconfigure, or inject events into newly created objects; (2) calling `set_buffer_scale(2)` outside frame render on a surface with an attached odd-dimensioned or trimmed buffer risks `wl_surface::error::invalid_size` on commit; (3) `KeyboardInteractivity::OnDemand` was introduced in `zwlr_layer_shell_v1` v4 and triggers a fatal compositor protocol error on v1–v3 compositors; (4) binding a second `wl_seat` global overwrote the primary seat state without releasing the previous seat, and `wl_seat` `GlobalRemove` / capability loss / direct `Enter` surface switches cleared focus without emitting `InputEvent::Leave` or `TextEvent::Preedit("")`, leaving UI hover/touch/preedit stuck; (5) `zwp_text_input_v3::Event::Done` emitted `DeleteSurrounding`/`Commit` before clearing stale preedit, fell back to `keyboard_focus` when `ime_surface` was `None` (leaking stale IME text across surfaces), and surface teardown left pending IME state intact; (6) server-initiated `PopupDone` or parent `Closed` tore down child popups without recording them in `dismissed_popups`; (7) `reposition_popup` lacked reparenting validation, and `wp_viewport.set_destination` / `egl_surface` lacked `i32::MAX` bounds checks.
- **Current behavior**: Stale proxy and stale `Leave` events are ignored across all presenter Wayland objects; seat removal, capability loss, and direct `Enter` switches emit clean UI leave/preedit-clear events; buffer scale changes apply atomically with matching resized buffers; v1–v3 layer shells safely fall back from `OnDemand` to `Exclusive`; IME `Done` is strictly scoped to `ime_surface` with spec-ordered preedit-clear -> delete -> commit; server-initiated popup/parent dismissal records the full torn-down popup subtree; `reposition_popup` rejects reparenting and all Wayland/EGL geometry casts enforce `i32::MAX` bounds.
- **Expected behavior**: Fast surface recreate, scale cycles, v3 layer-shell compositors, multi-seat/seat-removal transitions, IME commit sequences, and nested popup dismissals remain protocol-compliant without fatal Wayland errors or stuck UI state.
- **Reproduction**: Wire-level mock Wayland server sending stale events on old proxy IDs, advertising `zwlr_layer_shell_v1` v3 + secondary `wl_seat`, removing & rebinding `wl_seat`, sending direct `Enter` switches and out-of-focus IME events, dismissing parent surfaces/popups with nested child popups, and cycling output scale `1 -> 2 -> 1`.
- **Root cause**: Incomplete Wayland proxy-ID correlation, unversioned enum usage, out-of-band `set_buffer_scale` calls, silent state clears missing UI notifications, IME fallback across surfaces, missing nested popup dismissal bookkeeping, and unchecked `u32 -> i32` casts.
- **Proposed minimal remediation**: Complete proxy-identity checks, UI cleanup event emission on seat/focus transitions, strict `ime_surface` scoping, recursive server-dismissal tracking, deferred atomic `set_buffer_scale`, and checked `i32::MAX` geometry bounds in `presenter.rs` and `egl_surface.rs`.
- **Relevant regression tests**: `stale_layer_and_popup_proxy_events_do_not_destroy_or_configure_recreated_surface`, `layer_shell_v3_maps_ondemand_to_exclusive_and_second_seat_ignored`, `ime_done_orders_preedit_clear_before_delete_and_teardown_clears_pending_and_stale_leave_ignored`, `trimmed_wallpaper_scale_change_defers_buffer_scale_and_zero_fractional_scale_ignored`, `seat_global_remove_and_rebind_emits_leave_clears_preedit_and_ignores_stale_proxies`, `direct_enter_switches_clear_prior_hover_scroll_and_ime_without_cross_surface_leak`, `server_dismissed_popup_chain_and_parent_close_record_all_popups_and_drop_destroys_focus_grab`, and `integer_scale_cycle_one_two_one_commits_matching_buffer_scale_atomically` (`kaze-shell-wayland/tests/wayland_presenter_tests.rs`).
- **Acceptance criteria**: All 42 wire-level + 12 unit presenter tests and live multi-compositor KVM tests pass with zero protocol errors.
- **Verification results**: PASS in `cargo test --workspace --frozen` (`kaze-shell-wayland`: `12` unit + `42` wire tests) and live Arch KVM/VirGL Stage 5O + Gates 2-7.
- **Remaining limitations**: Physical multi-monitor mixed-HiDPI hardware and real desktop IME frameworks (fcitx5/ibus) remain untested outside mock wire tests.

### `KZ-WL-008` — `kaze-wayland` clipboard offer queue starvation & orphaned proxy leak, `zwlr_foreign_toplevel_manager_v1::Finished` handle leak, `ShellState` gamma/idle teardown, `core_wl` stale proxies, and virtual-keyboard keymap memfd cursor offset

- **Category**: Wayland Protocol / Resource Management
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/clipboard_service.rs`: replaced `offers: HashMap<ObjectId, Offered>` cap-and-reject behavior with FIFO `OfferQueue<Offered>` (`MAX_OFFERS = 16`) evicting and destroying the oldest unclaimed offer instead of dropping newest clipboard selections; returned `bool` from `select()` and destroyed unmatched/non-current live `Selection`/`PrimarySelection` offer proxies even when `current == true`
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/wayland_toplevels.rs`: drained `state.batch` and destroyed all live `ZwlrForeignToplevelHandleV1` proxies on `zwlr_foreign_toplevel_manager_v1::Event::Finished if current`
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/state.rs`: guarded `ctrl.destroy()`, `watch.destroy()`, and `upload_gamma_ramp` with `is_alive()`, evicted dead gamma entries in `set_gamma_kelvin`, and added `impl Drop for ShellState` to destroy live `gamma_controls` and `idle_watches`
  - `kaze-shell/crates/kaze-wayland/src/core_wl/wayland_connection/{live.rs, live/roles.rs}`: added proxy-identity checks on `WlOutput`, `ZxdgOutputV1`, `WlSurface`, `WpFractionalScaleV1` (plus `scale == 0` rejection), `XdgSurface`, `XdgToplevel`, and `XdgPopup`
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/virtual_keyboard_service.rs`: rewound keymap memfd (`file.seek(SeekFrom::Start(0))?`) before sending fd to compositor
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 2 audit & adversarial review on `reskin` (`a0d533b` -> `c23d5eb`): (1) once 16 unclaimed `data_offer` objects accumulated in `ClipboardService.offers`, `if self.offers.len() < MAX_OFFERS` rejected every subsequent new `data_offer`, permanently breaking clipboard updates until restart, and unmatched `Selection` events on the current device leaked live compositor proxies; (2) `zwlr_foreign_toplevel_manager_v1::Event::Finished` unbound the manager without clearing `state.batch` or destroying live toplevel handle proxies, leaving phantom windows permanently; (3) `ShellState` lacked `Drop` cleanup and `set_gamma_kelvin`/`upload_gamma_ramp` lacked `is_alive()` checks on gamma entries; (4) `core_wl` output/surface/role dispatches lacked proxy-identity checks and `PreferredScale(0)` rejection; (5) `VirtualKeyboardService::send_keymap` left keymap memfd at EOF offset without seeking back to `0`.
- **Current behavior**: Unclaimed clipboard offers roll over FIFO destroying the oldest entry so new clipboard selections always succeed; orphaned live selection proxies are destroyed without double-destroy; `Finished` drains and destroys all foreign toplevel handles; `ShellState` cleans up dead/live gamma & idle proxies safely; `core_wl` ignores stale proxy events and zero fractional scale; virtual-keyboard keymap memfd starts at offset `0`.
- **Expected behavior**: Long-running sessions never wedge clipboard tracking after 16 unclaimed offers, never retain phantom windows after `Finished`, never leak live data-control/toplevel/gamma/idle proxies, and pass valid rewound keymap FDs.
- **Reproduction**: Wire-level socket tests over `UnixStream::pair()` driving >16 offers + eviction + selection, `zwlr_foreign_toplevel_manager_v1::Finished`, `ShellState` drop with active gamma/idle proxies, and `paste_keymap_fd()` memfd offset inspection.
- **Root cause**: Static `len() < MAX_OFFERS` gate without FIFO eviction, missing proxy destruction on unmatched selection / `Finished` / `ShellState` drop, missing `core_wl` proxy-ID validation, and missing `seek(SeekFrom::Start(0))` after `write_all`.
- **Proposed minimal remediation**: Bounded FIFO `OfferQueue` + `select()` bool check, `Finished` batch drain & handle destroy, `is_alive()` proxy guards + `Drop for ShellState`, `core_wl` proxy-ID checks, and `SeekFrom::Start(0)` on keymap memfd.
- **Relevant regression tests**: `offer_queue_evicts_oldest_unclaimed_offer_instead_of_dropping_newest`, `wire_eviction_destroys_oldest_offers_and_selects_newest_without_double_destroy`, `manager_finished_drains_windows_and_destroys_live_handles`, `shell_state_drop_destroys_live_gamma_controls_and_idle_watches`, and `paste_keymap_rewinds_memfd_to_start_with_nul_terminated_xkb` (`kaze-wayland`).
- **Acceptance criteria**: All 47 `kaze-wayland` unit/wire tests and KVM Gate 5 clipboard/night-light probes pass.
- **Verification results**: PASS in `cargo test --workspace --frozen` (`kaze-wayland`: `47` tests) and live Arch KVM/VirGL Gates 2-7.
- **Remaining limitations**: `VirtualKeyboardService` end-to-end keystroke injection against a live `zwp_virtual_keyboard_v1` compositor remains untested outside memfd offset/format unit tests.

### `KZ-IDLE-001` — `kaze-idle` monitor hotplug dropping active `logind` inhibitor FD, `IdleManager::reload` stuck dim/DPMS, Rust `Box` FFI aliasing UB, and C shim / FFI guards

- **Category**: Power Management Correctness / Memory Safety (FFI UB)
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-idle/src/idle_inhibitor.rs`: split `clear_wayland(&mut self)` from `clear(&mut self)` so `IdleInhibitor::outputs_changed()` preserves active `self.logind` inhibitor `OwnedFd` while recreating Wayland surface-anchored inhibitors
  - `kaze-shell/crates/kaze-idle/src/idle_manager.rs`: called `self.resume(index)` for all active behaviors inside `IdleManager::reload()` before replacing `self.behaviors` so config reload while dimmed or DPMS-off emits `Undim`/`DisplayOn`
  - `kaze-shell/crates/kaze-idle/src/wayland_idle.rs` & `kaze-shell/crates/kaze-idle/src/wayland_overlay.rs`: eliminated Stacked Borrows / `noalias` UB from moving `Box<WatchData>`/`Box<SurfaceData>` after passing raw pointers to C by switching to `Box::into_raw` + `NonNull<T>` + explicit `Box::from_raw` in `Drop` after C teardown (and on C null failure); switched `extern "C"` callbacks (`event`, `frame_ready`) to `try_borrow_mut()` with null guards to avoid panic-abort across FFI
  - `kaze-shell/crates/kaze-idle/src/wayland_native.c`: added NULL checks at all C entry points (`nt_idle_arm`, `nt_idle_disarm`, `nt_idle_inhibit`, `nt_idle_uninhibit`, `nt_fade_new`, `nt_fade_paint`, `nt_fade_request_frame`, `render`) and callbacks (`idled`, `resumed`, `buffer_release`, `frame_done`, `layer_configure`, `layer_closed`), moved `if (fade->closed) return;` BEFORE `zwlr_layer_surface_v1_ack_configure` in `layer_configure`, and checked `!fade->viewport || !fade->surface`
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 2 audit & adversarial review on `reskin` (`a0d533b` -> `c23d5eb`): (1) `IdleInhibitor::outputs_changed()` called `self.clear()`, unconditionally dropping `self.logind` on every monitor hotplug while Caffeine stayed active; (2) `IdleManager::reload()` dropped `Phase::Idled` behaviors without emitting `Undim`/`DisplayOn`, leaving monitors stuck dimmed or powered off after config reload; (3) `wayland_idle.rs` and `wayland_overlay.rs` derived raw pointers via `ptr::from_ref(data.as_ref())` and then moved the owning `Box<T>` into structs/maps (invalidating the raw pointer provenance under Rust's `Box` `noalias` semantics) and used panicking `.borrow_mut()` inside `extern "C"` callbacks; (4) `wayland_native.c` lacked NULL guards and called `zwlr_layer_surface_v1_ack_configure` even when `fade->closed` was already true.
- **Current behavior**: `outputs_changed()` refreshes only Wayland surface inhibitors while preserving active `logind` `OwnedFd`; `IdleManager::reload()` resumes active idled behaviors before installing new timeouts; C-owned callback contexts use stable `Box::into_raw`/`NonNull` provenance freed strictly after C teardown; `extern "C"` callbacks use null checks and `try_borrow_mut()`; `wayland_native.c` checks NULL and `fade->closed` before acking configure or rendering.
- **Expected behavior**: Monitor hotplug preserves `logind` inhibition, config reload never traps displays in dimmed/DPMS-off state, and Rust/C idle FFI boundaries obey aliasing, null-safety, and post-close protocol invariants.
- **Reproduction**: Activate `IdleInhibitor` with a live `logind` FD and call `outputs_changed`; trigger `Dim` and `Dpms` idles then call `IdleManager::reload` verifying `Undim` and `DisplayOn` actions fire; invoke all `nt_idle_*` / `nt_fade_*` C symbols with NULL arguments.
- **Root cause**: Shared `clear()` helper conflated Wayland teardown with `logind` FD release, `reload()` omitted `resume()` before discarding `behaviors`, `Box` move invalidated C callback pointer provenance, and C shim lacked defensive NULL / pre-ack `closed` guards.
- **Proposed minimal remediation**: Separate `clear_wayland()`, resume behaviors on `reload()`, `Box::into_raw`/`NonNull` ownership + `try_borrow_mut()` in FFI wrappers, and pre-ack `fade->closed`/NULL guards in `wayland_native.c`.
- **Relevant regression tests**: `outputs_changed_preserves_logind_inhibitor_and_refreshes_wayland_anchors`, `native_c_shim_handles_null_pointers_safely`, and `reload_resumes_idled_behaviors_before_installing_new_config` (`kaze-idle/src/tests.rs`).
- **Acceptance criteria**: All 8 `kaze-idle` tests pass and KVM Gate 5 Caffeine + Gate 6 hotplug/reload stress pass.
- **Verification results**: PASS in `cargo test --workspace --frozen` (`kaze-idle`: `8` tests) and live Arch KVM/VirGL Gates 2-7.
- **Remaining limitations**: Live `wayland_overlay.rs` dim/fade surface rendering against a compositor sending `layer_closed` followed by `layer_configure` is verified statically rather than injected over a live Wayland socket.

### `KZ-COMP-001` — `kaze-compositors` illegal KWin D-Bus path & JS separator escaping, socket `POLLERR` spin & `EINTR`, non-UTF-8 lines, Hyprland stale workspace/focus state, and reconnect `Changes::CONNECTION`

- **Category**: Compositor IPC Correctness / D-Bus Spec Compliance / Event-Loop Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-compositors/src/kde/kwin_active_window.rs`: fixed illegal hyphenated D-Bus object path in both `pub const PATH` and embedded KWin JS `SCRIPT` (`"/dev/kaze_shell/KWinActiveWindow"`) and added `js_string()` escaping `\u{2028}`/`\u{2029}` in `action_script` for pre-ES2019 Qt/QJSEngine safety
  - `kaze-shell/crates/kaze-compositors/src/unix_socket.rs`: retried `libc::connect` on `EINTR`; returned `Err(BrokenPipe)` when `ready & libc::POLLERR != 0` yields `SO_ERROR == 0` so the poll loop cannot busy-spin
  - `kaze-shell/crates/kaze-compositors/src/wire.rs`: decoded event-stream lines with `String::from_utf8_lossy` instead of silently dropping lines containing non-UTF-8 window titles (e.g. XWayland titles on Hyprland `socket2`)
  - `kaze-shell/crates/kaze-compositors/src/hyprland/hyprland_workspace_backend.rs`: cleared stale `self.snapshot.focused_window`, `self.active`, and `self.snapshot.overlay_by_output` entries matching the destroyed workspace on `destroyworkspacev2`
  - `kaze-shell/crates/kaze-compositors/src/compositor_platform.rs`: propagated `Changes::CONNECTION` in `Platform::dispatch()` return value when a scheduled `self.retry()` reconnect succeeds (notifying pre-retry changes first without double-notifying `subscriptions`)
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 2 audit & adversarial review on `reskin` (`a0d533b` -> `c23d5eb`): (1) `kwin_active_window.rs` carried the same illegal hyphenated D-Bus object path defect (`KZ-SVC-002`) and emitted unescaped `U+2028`/`U+2029` line separators into generated KWin JS literals; (2) `unix_socket.rs` failed non-blocking `connect` on `EINTR` and returned `Ok(0)` on `POLLERR` when `SO_ERROR == 0`; (3) `wire.rs` dropped any compositor event line containing invalid UTF-8 bytes; (4) Hyprland `destroyworkspacev2` left stale `focused_window`, `active`, and `overlay_by_output` references to destroyed workspaces; (5) `Platform::dispatch()` omitted `Changes::CONNECTION` in its return value after a scheduled reconnect succeeded.
- **Current behavior**: KWin active-window script and D-Bus object path comply with D-Bus spec and safely escape JS line/paragraph separators; socket connect retries `EINTR` and `POLLERR` never spins; non-UTF-8 titles survive lossily; Hyprland workspace destruction clears stale `focused_window`, `active`, and `overlay_by_output`; scheduled reconnects report `Changes::CONNECTION` and notify subscribers once.
- **Expected behavior**: Compositor IPC reconnects cleanly, never busy-spins on `POLLERR`, preserves non-UTF-8 event lines, maintains accurate workspace/overlay/focused-window state, and generates spec-valid D-Bus paths and JS scripts on KDE/KWin.
- **Reproduction**: Validate `kwin_active_window::PATH`, `SCRIPT`, and `action_script` with `\u{2028}`/`\u{2029}`; feed `POLLERR` and non-UTF-8 lines through `EventStream`; dispatch `destroyworkspacev2` on active/special workspaces holding the focused window and verify `Platform::dispatch()` reconnect notification count.
- **Root cause**: Missed hyphenated path & JS separator escaping outside `kaze-dbus`, incomplete socket error/UTF-8 handling, incomplete workspace-destruction cleanup, and dropped reconnect return bit.
- **Proposed minimal remediation**: Localized fixes in the 5 `kaze-compositors` modules with 4 targeted integration tests.
- **Relevant regression tests**: `kwin_dbus_object_path_is_spec_compliant_and_matches_script`, `socket_pollerr_with_zero_so_error_returns_err_and_non_utf8_lines_survive`, `hyprland_destroyworkspace_clears_stale_focused_window_and_platform_reconnect_reports_connection`, and `hyprland_destroyworkspace_clears_active_and_overlay_kwin_escapes_separators_and_reconnect_notifies_once` (`kaze-compositors/tests/protocols.rs`).
- **Acceptance criteria**: All 21 `kaze-compositors` tests and Stage 5O multi-compositor KVM matrix pass.
- **Verification results**: PASS in `cargo test --workspace --frozen` (`kaze-compositors`: `21` tests) and live Arch KVM/VirGL Stage 5O (Hyprland, Niri, Sway, Labwc, Mango, Scroll) + Gates 2-7.
- **Remaining limitations**: KDE/KWin runtime D-Bus registration is verified via unit spec checks rather than a live KWin session (not present in the Arch KVM image).

### `KZ-RENDER-002` — GLES2/software renderer context-loss texture-0 uploads, RGBA LRU eviction & filter drift, IEEE-754 `NaN` clip/blur/gradient/radius/transform hazards, `i32` blit/text/icon overflows, and `ShmSlot` scale-clamp stride mismatch

- **Category**: Rendering Correctness / GPU & Software Pipeline Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-render/src/backend/gpu_gles/{atlas.rs, loader.rs, renderer.rs}`: guarded `tex == 0` on GL context loss before uploading to `GL_TEXTURE_2D` in `GpuResourceCache::new`, `insert_alpha`, `get_or_upload_rgba`, `draw_transient_alpha`, and `create_rgba_texture`; checked `w`/`h <= i32::MAX` and pixel buffer lengths before GL uploads; tracked `linear: bool` on `RgbaTexEntry` updating `GL_TEXTURE_MIN_FILTER`/`MAG_FILTER` on cache hits; promoted `last_used` in `get_rgba_entry(&mut self)` so hot RGBA text/image entries survive LRU eviction; rejected `viewport_w`/`viewport_h > i32::MAX` in `render_scene`/`render_paint_into_fbo`; hardened `compute_gl_scissor` against non-finite/empty clip, non-finite scale, and `vw`/`vh > i32::MAX`; fixed IEEE-754 `maxNum`/`minNum` `NaN` bypass in `intersect_rect` and `PushClip` (collapsing non-finite/empty clips to zero rect so nested `PushClip(valid) -> PushClip(NaN)` suppresses draws); sanitized all GL uniform inputs (`ColorF` channels, `radii`, `insets`, `cutout`, `exclusion`, `bounds`, opacity, thickness, saturation, progress, `ar`/`tr`, `tx`/`ty`, `transition.clip_rect`, `BlurRegion`), restored full GL framebuffer/viewport/blend state on `BlurRegion` error paths, and rejected singular transforms in `draw_text`/`draw_glyph`; switched `draw_text`, `draw_rgba_text_run`, and `draw_glyph` pixel offsets to `.saturating_add(...)`; extended mock GLES test harness (`loader::mock`) to assert zero non-finite GL uniform uploads and verify `GL_NEAREST` -> `GL_LINEAR` filter transitions
  - `kaze-shell/crates/kaze-render/src/backend/{analytic.rs, paint_scene.rs, mod.rs}`: fixed `draw_rect_sdf` copying `FillStyle::LinearGradient` by value before `sanitize()` (changed to `match &mut style.fill`), sanitized `ColorF`/`radii`/`insets`/`cutout`/`exclusion` and checked finite `bounds` across `rounded_box_sdf`, `draw_rect_sdf`, `draw_ring_sdf`, `draw_spinner_sdf`, and `draw_image_exact` (preventing `NaN` `fill.a`/`fill_color.a` from erasing valid borders/tracks and rejecting non-finite `ar`/`tr`/`su`/`sv`); hardened `gaussian_blur_rgba` against `NaN` radius (identity instead of max `20.0`), short buffers, and `width`/`height > i32::MAX` (`clamp(0, -1)` panic); guarded `NaN`/empty `clip_scissor` in `pixel_bounds`/`draw_glyph_mask`/`draw_rgba_blit` and `i64` offset clipping; fixed `paint_scene.rs` `intersect_rect`/`PushClip` `NaN` clip bypass, added `scale_clip_to_buffer` (preventing huge finite clips like `1e38 * 2.0` from overflowing `scaled_clip` to `Inf`), clamped `Ring`/`Spinner`/`Text`/`Glyph` per-op opacities to `0..=1` before multiplying `active_opacity` (matching GPU), guarded `TransformPush` overflow & non-finite `(tx, ty)`, saturated `PaintOp::Text`/`Glyph` `i32` offsets, and guarded `PaintOp::BlurRegion`/`border_width`; fixed `SoftwareRenderer` (`backend/mod.rs`) clamping `scale` (`0.01..=16.0`) consistently across transitions and empty-damage paths, rejecting `0x0` `paint_scene` on empty damage, and sanitizing `composite_transition` `NaN` `clip_rect`/`clip_radii`/`clip_border_width`
  - `kaze-shell/crates/kaze-render/src/{core/{geometry.rs, styles.rs}, animation/easing.rs, scene/graph.rs, icons/mod.rs, text/{exact.rs, mod.rs}}`: fixed `Rect::is_empty` (`!(w > 0 && h > 0)`), `Rect::is_finite`, `Rect::intersect`, `DamageRegion::add`, `Opacity::combined`, and `Easing::sample`/`cubic_bezier` non-finite guards; hardened `Mat3::inverse` (rejecting non-finite inputs and computed entries) and `Gradient4::sanitize` (non-finite angle, stop positions, and stop color channels); delegated `SceneGraph::try_inverse` to `Mat3::inverse()`, pruned singular/overflowing subtrees in `collect_paint_order`, guarded `translate_paint_ops` against non-finite `(dx, dy)`, and excluded negative-dimension `hit_circle` and `NaN` opacity; bounded `rasterize_icon_mask` `size`/`box_w`/`box_h` (`<= 65535`) with `.saturating_add` and `i64` bounds in `draw_icon_pixmap`; normalized `scale`/`box_w`/`box_h` across `ExactTextEngine` & `TextEngine` (`i64` pixel offsets in `draw_family`, early return on non-finite/empty `rect` in `draw_glyph`), capped raster dimensions/bytes (`8192` / `16 MiB`), and saturated glyph coordinate additions
  - `kaze-shell/crates/kaze-shell-wayland/src/{draw_bridge.rs, shm_pool.rs, egl_surface.rs}`: sanitized negative/non-finite UI `DrawCommand` fields and clamped image targets (`1..=4096`) in `draw_bridge.rs`; refactored `ShmSlot::render` to render `Pixmap` directly via `SoftwareRenderer::render` and copy RGBA->BGRA using exact `pixmap.width()`/`height()` (eliminating scale-clamp stride skew and a multi-MiB per-commit temporary `Vec<u8>`); clamped `height` in `egl_surface::egl_damage_rect` to `i32::MAX` preventing `clamp(0, -1)` panics
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 3 audit & adversarial review on `reskin` (`fa15a7c` -> `bb614cf` -> hardening follow-up). Confirmed directly by unit/mock-GLES tests: (1) GL context loss (`glGenTextures` returning `0`) uploaded alpha/RGBA pixel buffers into default texture `0`; (2) `get_rgba_entry` did not update `last_used`, causing hot textures to be evicted before cold entries, and cached RGBA textures ignored filter-mode changes; (3) GLES2 still uploaded raw `NaN` for `ColorF`/`radii`/`insets`/`cutout`/`exclusion`/extreme `ar`, accepted `viewport > i32::MAX`, and skipped full framebuffer/viewport/blend restore on `BlurRegion` error; (4) Rust's IEEE-754 `f32::max`/`min` caused `intersect_rect(valid, NaN)` and `Rect::intersect(valid, NaN)` to return the valid rect unchanged, `NaN` `fill.a`/`fill_color.a` in `analytic.rs` erased opaque borders/tracks, `gaussian_blur_rgba` blurred at max radius on `NaN` and panicked on `w > i32::MAX`, `draw_rect_sdf` sanitized a temporary copy of `Gradient4`, `Gradient4::sanitize` skipped stop color channels, `SceneGraph` kept a broken duplicate `try_inverse` without finiteness checks, `paint_scene.rs` overflowed `scaled_clip` on huge finite clips (`1e38 * 2.0`) and diverged from GPU on per-op opacity `> 1.0`, `egl_damage_rect` panicked on `height > i32::MAX`; (5) extreme text/icon offsets overflowed `i32`, `ExactTextEngine` had no raster allocation cap, and `ShmSlot::render` computed `src_w` without clamping `scale` for legacy command scenes.
- **Current behavior**: Context-loss `tex == 0` never binds/uploads; RGBA cache tracks filter mode and promotes LRU recency on every hit; GLES2 uploads zero non-finite uniforms and restores GL state on blur error paths; CPU & GPU handle `NaN`/non-finite/empty clips, huge finite clips, opacities, gradients, radii, insets, cutouts, blur radii, transition masks, and singular/overflowing transforms deterministically without panics or OOB writes; `ExactTextEngine` enforces `8192` / `16 MiB` raster caps; `ShmSlot::render` uses exact rendered pixmap dimensions directly; `egl_damage_rect` clamps `height` safely.
- **Expected behavior**: Both GPU GLES2 and software SHM backends remain memory-safe, panic-free, and visually deterministic under GL context loss, non-finite inputs, singular matrices, extreme coordinates, and high scales.
- **Reproduction**: Drive mock GLES with `FAIL_GEN_TEXTURES = true`, LRU eviction, filter transitions, and `NaN`/extreme uniforms asserting `non_finite_uniforms() == 0`; render nested `PushClip(valid) -> PushClip(NaN)`, huge finite clip `1e38`, `NaN` `fill.a` with opaque border, `NaN` `fill_color.a` with opaque track, `gaussian_blur_rgba(..., 3_000_000_000, 1, 2.0)`, singular transforms, `1e12` text/icon coordinates, `egl_damage_rect(..., u32::MAX)`, and `ShmSlot::render(..., 20.0)`.
- **Root cause**: Missing `tex == 0`/length/`i32::MAX` checks before GL/EGL calls, immutable `get_rgba_entry`, incomplete non-finite uniform & color sanitization, IEEE-754 `maxNum`/`minNum` `NaN` semantics in clip intersections, by-value `Gradient4` copy in `draw_rect_sdf`, duplicate unhardened `SceneGraph::try_inverse`, unchecked `i32` pixel additions, and duplicated dimension math in `ShmSlot::render`.
- **Proposed minimal remediation**: Targeted local guards across `kaze-render` and `kaze-shell-wayland/{draw_bridge,shm_pool,egl_surface}` with mock GLES and software unit tests.
- **Relevant regression tests**: `context_loss_gen_textures_zero_never_uploads_to_texture_zero`, `get_rgba_entry_promotes_lru_recency_so_hot_entry_survives_eviction` (including `GL_NEAREST` -> `GL_LINEAR` filter transition), `gles_renderer_handles_negative_nan_clip_nan_opacity_and_singular_text_without_panic` (asserting `non_finite_uniforms() == 0`), `nan_gradient_stops_and_nan_clip_scissor_behave_deterministically`, `nan_opacity_nan_clip_singular_text_and_extreme_blit_offsets_are_safe`, `non_finite_transition_clip_and_rect_intersect_damage_are_safe`, `icon_mask_handles_extreme_and_non_finite_dimensions`, `negative_hit_circle_nan_opacity_and_singular_subtree_are_excluded`, `non_finite_scale_and_box_bounds_stay_consistent_and_never_overflow`, `gradient_positions_are_clamped_and_ordered` (`kaze-render`), `software_renderer_names_and_egl_damage_y_flip`, `draw_bridge_sanitizes_negative_and_non_finite_ui_commands`, and `render_clamped_high_scale_uses_actual_pixmap_stride_without_skew` (`kaze-shell-wayland`).
- **Acceptance criteria**: All `kaze-render` (`65` unit + `9` integration) and `kaze-shell-wayland` (`14` unit + `42` wire) tests plus KVM Stage 5M & Gates 2-7 GPU/SHM probes pass with `0` warnings.
- **Verification results**: PASS in `cargo test --workspace --frozen` and live Arch KVM/VirGL Stage 5M (`53987->54472 KiB`, `+485 KiB`, `memfd 0->0`) + Gates 2-7 (`virgl`, `shmCommits=0`, Gate 3 `p95Us=3630` / `-18 KiB` / `0.000%` post-idle, Gate 6 GPU/SHM hot-reload `+24 KiB`, Gate 7 `+179 KiB`, `memfd 0->0`).
- **Remaining limitations**: Mock GLES unit tests verify GL call invariants headlessly; real GPU driver context-loss recovery on bare-metal AMD/Intel/NVIDIA drivers remains hardware-dependent.

### `KZ-RENDER-003` — Image/SVG/thumbnail codec OOM-bomb bounds, non-blocking fd-verified regular-file decoding, atomic thumbnail writes, duplicate thumbnail byte accounting, and async decode worker panic/race hardening

- **Category**: Memory Safety / DoS Resilience / Concurrency
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-render/src/codecs/image_codec.rs`: added `pub(crate) fn open_regular_file_nonblocking` (`O_NONBLOCK` on Unix + fd-verified `file.metadata()?.is_file() && len() <= max_bytes`) used across `read_regular_file_bounded`, `load_image_file_conformance`, `read_svg_string`, and `decode_dynamic_image_oriented` (eliminating TOCTOU and preventing `open()` from blocking indefinitely on FIFOs); enforced `image::Limits` (`MAX_DECODE_DIM = 16_384`, `MAX_DECODE_ALLOC_BYTES = 160 MiB`) and byte caps (`MAX_IMAGE_FILE_BYTES = 64 MiB`, `MAX_SVG_FILE_BYTES = 16 MiB`); clamped target dimensions (`<= 8192`) before `ScaledCacheKey` and `ThumbnailService::disk_cache_path` in `load_scaled_internal` and `decode_scaled_now`; rolled back `worker_running`/queue/`in_flight_*` on thread spawn failure and respawned idle dead workers across all 3 enqueue helpers (`enqueue_async_decode`, `enqueue_async_processed`, `enqueue_async_processed_dynamic`); wrapped both async job execution and `wakeup` callback `cb()` in `catch_unwind` and added disarmable `WorkerRunningGuard` (disarmed under mutex on clean idle exit so an exiting worker cannot clobber `worker_running` of a newly spawned worker while still resetting on unexpected unwind)
  - `kaze-shell/crates/kaze-render/src/codecs/thumbnail.rs`: routed `load_cached_thumbnail` through `open_regular_file_nonblocking` (FIFO-safe, fd-verified `<= 16 MiB`), hardened `store_cached_thumbnail` with collision-retried `OpenOptions::create_new(true)` + `0o600` mode on Unix instead of symlink-following `fs::write`, clamped target dims to `<= 8192`, routed `get_or_decode_cover` through `decode_dynamic_image_oriented`, and fixed `insert_mem` to subtract displaced entry bytes and deduplicate `order` when overwriting an existing key
  - `kaze-shell/crates/kaze-render/src/core/async_cache.rs`: added monotonic `generation` tags to `CacheEntry` and `LoadRequest` so stale in-flight loads completing after `invalidate_source` never overwrite fresh requests; wrapped worker loaders in `catch_unwind` and added automatic worker respawn retry on `SendError`
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 3 audit & adversarial review on `reskin` (`fa15a7c` -> `bb614cf` -> hardening follow-up): (1) `decode_image`, `load_icon_texture`, `decode_dynamic_image_oriented`, and `ThumbnailService` originally lacked `image::Limits` or fd-verified non-blocking regular-file checks (allowing crafted `32768x32768` PNG headers to trigger multi-GiB allocations and Unix FIFOs to block `open()` forever, and `bb614cf` still relied on pre-open `fs::metadata()` in `read_regular_file_bounded`, `load_image_file_conformance`, and `load_cached_thumbnail` plus symlink-following `fs::write` in `store_cached_thumbnail`); (2) `ThumbnailService::insert_mem` leaked `used_bytes` and duplicated `order` entries on key overwrite; (3) `AsyncTextureCache` had no generation tracking (allowing a slow invalidated load to overwrite a newer pending request) and died permanently if a loader panicked; (4) `image_codec`'s async decode worker could strand `worker_running = true` on spawn error, job panic, or uncaught panic inside the `wakeup` callback `cb()`, and `load_scaled_internal` inserted unclamped target dims into `ScaledCacheKey`.
- **Current behavior**: Crafted oversized PNGs, directories, and Unix FIFOs are rejected cleanly without blocking or huge allocations; thumbnail cache writes use collision-retried `create_new` temp files (`0o600`) and keep `used_bytes`/LRU queues exact; `AsyncTextureCache` rejects stale completions via generation matching and survives panicking loaders; `image_codec` async worker survives both job and wakeup-callback panics, respawns cleanly across all enqueue entry points, and disarms `WorkerRunningGuard` atomically under lock on clean exit.
- **Expected behavior**: Untrusted wallpapers/icons/thumbnails/FIFOs cannot OOM, block, follow cache symlinks, or wedge async image decode workers, and invalidation races never resurrect stale textures.
- **Reproduction**: Pass a synthetic `32768x32768` IHDR PNG header, directory path, and Unix `mkfifo` pipe to all decode/thumbnail entry points; overwrite the same thumbnail ID; invalidate a blocked `AsyncTextureCache` load and enqueue a fresh load; run panicking async jobs and a panicking `set_async_image_wakeup` callback verifying subsequent jobs still drain.
- **Root cause**: Missing `image::Limits`, `O_NONBLOCK` + fd-verified `file.metadata()`, `create_new` temp writes, unchecked map overwrite in `ThumbnailService::insert_mem`, missing generation correlation + `cb()` unwind isolation in async workers, and unclamped `ScaledCacheKey` dims.
- **Proposed minimal remediation**: Shared `open_regular_file_nonblocking`, `create_new` atomic thumbnail cache writes, exact overwrite accounting, generation-checked `AsyncTextureCache`, `catch_unwind` on jobs and wakeup callbacks, and disarmed `WorkerRunningGuard`.
- **Relevant regression tests**: `oversized_png_dimensions_are_rejected_and_async_worker_survives_job_panic` (including Unix `mkfifo` rejection and panicking wakeup callback recovery in `kaze-render/src/codecs/image_codec.rs`), `duplicate_insert_keeps_used_bytes_exact_and_rejects_non_file` (including Unix `mkfifo` rejection in `kaze-render/src/codecs/thumbnail.rs`), and `stale_load_after_invalidate_never_overwrites_fresh_request_and_panic_recovers` (`kaze-render/src/core/async_cache.rs`).
- **Acceptance criteria**: All codec/cache regression tests pass and KVM Gate 4/5 wallpaper & icon loading pass cleanly.
- **Verification results**: PASS in `cargo test --workspace --frozen` and live Arch KVM/VirGL Gates 2-7.
- **Remaining limitations**: `Thread::Builder::spawn` OS `EAGAIN` failure rollback is verified by control-flow inspection rather than syscall fault injection.

### `KZ-CAPTURE-001` — `kaze-capture` screencopy/image-copy format ranking & `bpp` stride, Wayland queue `POLLHUP` spin/proxy cleanup, `--save-only` atomic delivery, FIFO-safe `open_file`, overlay resize OOM caps, and annotation/gesture/view panic & bounds safety

- **Category**: Screen Capture Protocol / File Safety / Raster Correctness
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-capture/src/{screencopy_capture.rs, pointer_cursor_capture.rs}`: assigned positive preference ranks (`1..=6`) to all supported 8-bit, 10-bit HDR, and 24-bit RGB/BGR formats; selected highest-ranked valid `BufferSpec` in `ScreencopyCapture` v3 while preserving unsupported fallback error diagnostics; fixed `ImageCopySession` `ShmFormat` selection (`self.format.is_none_or(...)`) and computed `stride = width * format.bytes()` instead of hardcoding `4` (which corrupted 3-byte `RGB24`/`BGR24` buffers)
  - `kaze-shell/crates/kaze-capture/src/wayland_capture.rs`: checked `POLLNVAL` before `read.read()`, returned `CaptureError::Unavailable` on `Ok(0)` or `WouldBlock` with `POLLERR|POLLHUP` (preventing clean-hangup busy-loop until deadline), validated `i32::try_from` on SHM pool/buffer/damage dimensions, and destroyed superseded live `WlBuffer`/`ImageFrame` proxies before creating replacements
  - `kaze-shell/crates/kaze-capture/src/screenshot_service.rs`: wired `options.save_only_path` in `deliver()` using collision-retried (`64` attempts) atomic temp file + `fs::rename` (creating parent dirs and cleaning up temp files on error); hardened `open_file()` with Unix `O_NONBLOCK` + fd-verified regular-file `64 MiB` cap, `image::Limits` (`16384` dim / `160 MiB` alloc), EXIF orientation, and `0x0` rejection; rejected `0x0` single-piece frames in `compose_global_region` and skipped non-positive output rects in `CaptureTarget::AllOutputs`
  - `kaze-shell/crates/kaze-capture/src/{annotation_raster.rs, annotation_view.rs, annotation_overlay.rs, color_picker_overlay.rs, screenshot_region_overlay.rs, screenshot_region_gesture.rs, screenshot_backdrop.rs, screenshot_geometry.rs}`: clamped `draw_path` segment loop to `bounds` intersection, guarded `blur_rect` bounds & `sigma` (`finite && > 0`, `<= 64.0`), prevented `pixelate` `step == 0` infinite loop, fixed `draw_bitmap_text` `u32` coordinate truncation wrap (`4_294_967_296 -> 0`) and clamped `px_height` before `measure_bitmap_text`, guarded non-finite coordinates/dims/thickness across `BitmapText::coverage`, `fill_rect_alpha`, `fill_rounded_rect`, `stroke_rect`, `apply_screenshot_backdrop`, `region_canvas_scale`, and `device_bounds` (returning `(0, 0)` on non-finite/non-positive inputs); guarded `ViewTransform::clamp_pan`/`fit_canvas`, `AnnotationOverlay::point`/`motion` (empty-points OOB + negative/zero-resize clamp panics), and `RegionDrag::update` (negative/non-finite desktop clamp panics); enforced `128 * 1024 * 1024` pixel cap before `imageops::resize` in both `ColorPickerOverlay::paint_output` and `ScreenshotRegionOverlay::paint_output`
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 3 audit & adversarial review on `reskin` (`fa15a7c` -> `bb614cf` -> hardening follow-up): (1) `ScreencopyCapture` v3 blindly overwrote `self.spec` with the last `Buffer` event while `PixelFormat::preference()` returned `0` for all 10-bit/24-bit formats so `ImageCopySession` rejected every 10-bit HDR and 24-bit format and hardcoded `width * 4` stride; (2) `CaptureQueue::next` spun until deadline on `POLLHUP` with `Ok(0)` or `WouldBlock` and leaked superseded `wl_buffer`/`frame` proxies; (3) `deliver()` ignored `options.save_only_path`, `open_file()` blocked on Unix FIFOs and lacked `image::Limits`, and `compose_global_region` accepted `0x0` single-piece frames; (4) `annotation_raster`, `screenshot_geometry`, `annotation_view`, `annotation_overlay`, `screenshot_region_gesture`, and overlay `paint_output` contained `draw_path` OOB indexing, `pixelate` `step == 0` infinite loop, `draw_bitmap_text` `u32` wrap, `device_bounds(NaN)` returning `(0, extent)`, direct `f64::clamp(min, max)` / empty-points panics, and unbounded `imageops::resize` OOM bypasses.
- **Current behavior**: Screencopy v3 and `ext-image-copy-capture` negotiate the best supported format including 10-bit HDR and 24-bit RGB with exact byte stride; Wayland capture disconnects return `Unavailable` immediately (verified on real `UnixStream::pair()` socket hangup) without leaking proxies; `deliver()` atomically writes `--save-only` targets and `open_file()` rejects image bombs and Unix FIFOs without blocking; overlay resize paths enforce the `128M` pixel cap; annotation/view/gesture/backdrop/geometry helpers stay bounded and panic-free on edge/non-finite inputs.
- **Expected behavior**: Capture works reliably across 8-bit/10-bit/24-bit Wayland compositors, exits promptly on compositor hangup, writes `--save-only` atomically, rejects image bombs and FIFOs in `open_file`, and never OOMs, panics, or loops infinitely during overlay/annotation/backdrop rendering.
- **Reproduction**: Drive `ScreencopyCapture` v3 with mixed/unsupported formats and `ImageCopySession` with `XB30`/`AR30`/`BG24`; drop peer end of `UnixStream::pair()` on `CaptureQueue::next`; pass `32768x32768` PNG bomb and Unix `mkfifo` to `ScreenshotService::open_file`; pass negative/non-finite rects to `ViewTransform::clamp_pan`, `AnnotationOverlay` (`press` -> `resize(0)` -> `motion`), `RegionDrag::update`, `device_bounds`, `draw_bitmap_text` at `x = 2^32`, and `50_000x50_000` at `16.0` scale to `ScreenshotRegionOverlay`/`ColorPickerOverlay::paint_output`.
- **Root cause**: Last-event-wins buffer selection, rank-0 preference tie against `0` default, hardcoded 4-bpp stride, missing `POLLHUP` check on `WouldBlock`, missing `O_NONBLOCK` / `save_only_path` / `0x0` single-piece checks, missing `128M` pixel guard before `imageops::resize`, and unguarded `f64::clamp` / `u32` casts / slice indexing in capture helpers.
- **Proposed minimal remediation**: Targeted fixes in `kaze-capture/src/` with unit and socket-pair tests.
- **Relevant regression tests**: `screencopy_v3_and_image_copy_negotiate_preferred_and_ten_bit_formats`, `backdrop_nan_annotation_bounds_and_save_only_delivery_are_safe` (`kaze-capture/src/tests.rs`), and `capture_queue_exits_immediately_on_peer_hangup_without_spinning` (`kaze-capture/src/wayland_capture.rs`).
- **Acceptance criteria**: All 20 `kaze-capture` tests pass cleanly with `0` clippy warnings.
- **Verification results**: PASS in `cargo test --workspace --frozen` (`kaze-capture`: `20` passed, `0` failed).
- **Remaining limitations**: Live Wayland 10-bit HDR (`AR30`/`XB30`) and `BG24` compositor buffers are verified via protocol state-machine tests rather than a 10-bit display output in KVM.

### `KZ-CFG-001` — Config writes not persisting across restart (Dark/Light mode reverting to Light, array/object overrides dropped, `kaze-style` wiping `settings.toml`, premature `pending_config_reload` clear, template drain busy-spin risk, and wallpaper fill_mode/favorites)

- **Category**: Configuration / State Persistence / Theming
- **Severity**: High
- **Priority**: P1 (High-priority stabilization — user-reported daily-driver regression)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-app/src/live_features.rs`: added `LiveFeatures::resolve_app_theme_dark(&PublicConfig) -> bool` so app templates, `gsettings`, `KAZE_SHELL_THEME_MODE`, `resolved_theme_mode`, and `theme-mode-toggle` reflect resolved `theme.mode` (including `Auto` via solar schedule) even when `theme.shell_mode` is pinned
  - `kaze-shell/crates/kaze-app/src/shell_gui/actions.rs`: updated `theme-mode-toggle` and `theme-mode` to push `SettingsPatch("theme.mode", ...)`, regenerate templates via `trigger_theme_templates(generated, app_dark)`, and flip resolved app mode when `shell_mode` is pinned; persisted `dock.enabled` for `dock-show`/`dock-hide`/`dock-toggle` (matching `kaze-ipc/src/cli/schema.rs` `(persists override)`) while keeping `bar-auto-hide-set`, `bar-layer-set`, `bar-reserve-toggle`, `osd-*`, and `desktop-widgets-*` strictly runtime-only
  - `kaze-shell/crates/kaze-app/src/application_ipc.rs`: fixed `theme-mode-get` / `theme-mode-toggle` when `theme.mode == "auto"` to resolve and toggle opposite the resolved mode instead of falling through to `"light"`
  - `kaze-shell/crates/kaze-app/src/shell_gui/{hubs.rs, render.rs, bar_dock.rs}`: added `ShellGuiState::effective_theme_mode_dark()` (using `self.dark_mode` when `shell_mode == Follow` and `LiveFeatures::resolve_app_theme_dark` when `shell_mode` is pinned) across Theme Hub indicator/swatches, bar `theme_mode` widget, and `theme-mode-toggle`; matched `"tile" | "repeat"` in wallpaper `WallpaperFillMode` rendering; ensured `actions.rs` theme actions call `motion.invalidate_panel_cache()` + `mark_all_dirty()` and refresh `populate_theme_hub()`
  - `kaze-shell/crates/kaze-app/src/shell_gui/system_helpers.rs`: updated `json_to_toml()` to recursively convert `serde_json::Value::Array` and `Object` (fixing persistence of `dock.pinned`, `widget.taskbar.pinned`, `shell.launcher.pinned`, and `plugins.enabled`)
  - `kaze-shell/crates/kaze-app/src/shell_gui/{mod.rs, wayland_loop.rs, input.rs}` & `kaze-shell/crates/kaze-config/src/config_service.rs`: updated `flush_backend_services()` to check `Ok(changed)` and log `Err`/`None`, removed premature `pending_config_reload` clearing from `flush_backend_services()` / `has_pending_backend_work()` so `wayland_loop.rs:2518` is the sole canonical reload handler (calling `force_reload()` on `explicit_reload`, clearing `reload_deadline`/`pending_overrides_reload` in `ConfigService::force_reload()`, and waking via `|| state.pending_config_reload` at `wayland_loop.rs:641`), triggered `trigger_theme_templates(generated, app_dark)` on actual theme or solar-`Auto` resolution changes in `apply_config()`, stopped Setup Wizard (`input.rs`) from pre-mutating `self.settings.config.theme.*` ahead of `SettingsPatch`, persisted non-parity `WallpaperPanelAction::CycleFillMode` in `input.rs`, and updated `wayland_loop.rs` post-capture flush to `state.pending_screenshot.is_some() || state.pending_theme_templates.is_some()` so templates drain on the same tick with zero busy-spin
  - `kaze-shell/crates/kaze-app/src/shell_gui/panel_actions.rs` & `kaze-shell/crates/kaze-shell-panels/src/wallpaper_panel.rs`: aligned `wallpaper.fill_mode` cycle values to schema-valid `["crop", "fit", "stretch", "center", "repeat", "span"]`, marked wallpaper surface dirty on fill-mode cycle, synced `wallpaper_panel.fill_mode` from `config.wallpaper.fill_mode` on startup/reload, and wired wallpaper favorite toggles to persist via `ConfigService::{add,remove}_wallpaper_favorite`
  - `lua/kaze/{styles.lua, theme_hub_tui.lua}`: reverted 4 accidentally leaked font hunks from `324feba` in `styles.lua`, added quote-aware `strip_toml_comment` + `scan_line_state` multiline safety in `M.extract_theme`/`prune_theme_block`, honored `KAZE_SHELL_STATE_HOME` before `XDG_STATE_HOME` in `M.shell_state_file`, supported single-quoted TOML strings and root dotted `theme.*` keys in `M.extract_theme`, added `extract_effective_theme(cfg_text, state_path)` merging `settings.toml` over `config.toml` across `M.current_theme()`, `M.apply()` backup/`theme_changed`, and `M.apply_theme()`, scoped `clean_shell_state_overrides` so layout-only presets never wipe `[theme]`/`[theme.*]` from `settings.toml` and theme operations prune only owned keys (preserving `pure_black_dark`, `shell_mode`, `[theme.templates]`), and snapshotted/restored `settings.toml` plus forwarded custom state/config path opts in `theme_hub_tui.lua`
- **Supporting evidence & inspected revision**: Reported directly by owner on `reskin` (`25d930b`): switching to Dark mode via Theme Hub / bar toggle reverted to Light mode after restart or style switch. Confirmed across both Rust (`actions.rs` in-memory-only `theme-mode-toggle`/`theme-mode`, `json_to_toml` dropping arrays/objects, `flush_backend_services` clearing `pending_config_reload` early, `apply_config` skipping templates) and Lua (`styles.lua` unconditionally deleting `[theme]`/`[theme.*]` from `settings.toml` on layout-only preset apply and ignoring `settings.toml` in `apply_theme`/`current_theme`/backup, plus `theme_hub_tui.lua` omitting `settings.toml` from `Esc` rollback). Adversarial review of `324feba` additionally caught 4 foreign font hunks leaked into `styles.lua` (breaking clean-checkout `bb.cli.smart_defaults_and_overrides`), frozen Theme Hub/bar indicator under pinned `shell_mode`, skipped repaint on IPC `theme-mode`, un-reloaded `dock-reload`, missing solar-`Auto` coordinate template trigger, dropped non-parity `CycleFillMode` persistence, and naive `#` comment stripping in `styles.lua`.
- **Current behavior**: Dark/Light/Auto theme switches from Theme Hub (`hub-mode` / `Ctrl+D`), Launcher `/theme`, IPC (`theme-mode-set`/`theme-mode-toggle`), Settings Window, and Setup Wizard all persist atomically to `settings.toml`, repaint all surfaces, regenerate app templates and `gsettings` on the same tick with `0.000%` idle CPU, survive layout-only and multi-hop theme-locked `kaze-style` switches (`omarchy-rail`, `swiss-grid -> tui-hacker -> omarchy-rail`, `install.sh --no-reload`, etc.) and `kaze-shell.service` restarts, and restore cleanly on `theme_hub_tui` `Esc` cancel. Array/object overrides (`dock.pinned`, `widget.taskbar.pinned`, `shell.launcher.pinned`, `plugins.enabled`), `dock.enabled`, `dock-reload`, `wallpaper.fill_mode`, and wallpaper favorites persist and reload cleanly across restarts.
- **Expected behavior**: Every user-persisted shell setting survives restarts, layout-only style changes, and TUI preview cancellations without busy-spinning the event loop.
- **Reproduction**: Start `kaze-shell` with `mode = "light"` (optionally with `shell_mode = "dark"`) in `config.toml`, switch to Dark mode via Theme Hub `Ctrl+D`, run `kaze-style omarchy-rail --no-reload` and multi-hop `swiss-grid -> tui-hacker -> omarchy-rail`, measure 10s post-toggle idle CPU, and restart `kaze-shell.service`.
- **Root cause**: Split ownership between in-memory `ShellGuiState` actions, `settings.toml` runtime overrides, and `styles.lua` `config.toml` rewriting/pruning.
- **Proposed minimal remediation**: Targeted fixes in `kaze-app`, `kaze-config`, `kaze-shell-panels`, `lua/kaze/styles.lua`, and `lua/kaze/theme_hub_tui.lua`.
- **Relevant regression tests**: `theme_mode_toggle_and_launcher_mode_persist_across_restart`, `theme_mode_toggle_works_with_pinned_shell_mode`, `settings_window_theme_mode_queues_templates_and_drains_without_duplicate_apply`, `json_to_toml_persists_arrays_and_objects_across_restart`, `dock_toggle_persists_override_while_runtime_actions_do_not`, `wallpaper_fill_mode_and_favorites_persist_across_restart`, `apply_config_solar_auto_coordinate_change_and_non_parity_fill_mode_persist` (`kaze-app/src/shell_gui/tests.rs`), `force_reload_clears_pending_reload_deadline` (`kaze-config/src/config_service.rs`), `ipc_theme_mode_toggle_respects_resolved_auto_mode` (`kaze-app/tests/c4_runtime_regressions.rs`), and `bb.style.preserves_shell_state_dark_mode_across_style_palette_and_tui_cancel` (`tests/integration/style_theming.lua`).
- **Acceptance criteria**: All clean-worktree Gate 1 + Rust workspace gates (`0` warnings), KVM Stage 5M, KVM Gates 2-7, and live KVM dark-mode restart + `0.000%` post-toggle idle CPU probe pass.
- **Verification results**: PASS in isolated clean git worktree (`ff3e3e7`) across Gate 1 (`203` Lua tests, `8` sampler tests, `check_kds_chrome.py`), Rust workspace gates (`1099` passed, `0` failed, `0` warnings; `51` `kaze-ui`), release build `--frozen`, KVM Stage 5M (`53823->54511 KiB` / `+688 KiB`, `memfd 0->0`), KVM Gates 2-7 (`PID=512`, `threads=4`, `virgl`, `0` SHM commits, Gate 3 `-9 KiB` / `p95Us=4562` / `0.000%` post-idle CPU, Gate 6 `+48 KiB`, Gate 7 `+53 KiB` / `memfd 0->0`), and live KVM pinned-`shell_mode=dark` Theme Hub `Ctrl+D` -> `0.000%` 10s idle (`dj=0`, `d_vcs=0`) -> `omarchy-rail` + multi-hop `swiss-grid -> tui-hacker -> omarchy-rail` -> `dock-show` + restart -> external edit + `dock-reload` -> `auto` + toggle + restart probe.
- **Remaining limitations**: Live host deployment and real `gsettings` desktop app visual sync remain owner-controlled (host-safety boundary).

### `KZ-PW-001` — PipeWire/WirePlumber FFI `Box` provenance UB, panicking C callbacks, C NULL/NaN/alignment defects, `NaN` max-volume blast, FIFO-blocking sound reads, PCRE2 ReDoS, spectrum `Inf*0` NaN, and camera-scan panic wedge

- **Category**: PipeWire / WirePlumber FFI / Audio Safety / DoS
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-pipewire/src/{pipewire_context.rs, wireplumber_mixer.rs}`: converted `Context.queue`, `Stream.data`, and `WirePlumberMixer.changed` from `Box<...>` (moved after exposing raw pointer -> Stacked Borrows `noalias` UB) to `Box::into_raw` + `NonNull<...>` freed via `Box::from_raw` strictly after `nt_media_free`/`nt_stream_free`/`nt_mixer_free` (and on constructor failure); switched all `extern "C"` callbacks to non-panicking `try_borrow_mut()` plus null and `.is_aligned()` guards (`Stream::capture`/`Stream::play`); fixed `WirePlumberMixer::flush` removing failed pending entries instead of leaving them stuck indefinitely
  - `kaze-shell/crates/kaze-pipewire/src/native.c`: added NULL checks across `nt_mixer_*`, `mixer_changed`, `mixer_disconnected`, `emit_route`, `node_info`, `node_param`, `device_info`, `client_info`, `property`, `removed`, `core_done`, `core_error`, `core_info`, `global`, `stream_state`, `stream_drained`, `stream_format`, and `stream_process`; acquired/released `GMainContext` and pushed/popped thread-default context in `nt_mixer_dispatch` and `nt_mixer_free`; rejected non-finite/negative gains in `nt_media_mixer_props` and `nt_mixer_write` and guarded `isfinite()` in `read_channel_volume`, `parse_volume`, and `nt_mixer_read`; enforced float pointer alignment, whole-frame playback truncation (`samples -= samples % s->channels`), and explicit zeroing (`d->chunk->offset = 0; d->chunk->size = 0; b->size = 0`) on invalid/misaligned playback buffers in `stream_process` so uninitialized memory is never queued; unbound any duplicate `binding(m, id)` before rebinding in `global`
  - `kaze-shell/crates/kaze-pipewire/src/pipewire_service.rs`: rejected `!volume.is_finite()` in `AudioCommand::Set` BEFORE `volume.min(max)` (fixing IEEE `f32::NAN.min(1.5) == 1.5` blasting speakers to max volume); normalized `-0.0` via `+ 0.` after `clamp` in `set_volume`; matched `(r.index, r.device, r.direction)` in `Routes::update`; guarded `context.fd() >= 0` before inserting into `PollPlan`
  - `kaze-shell/crates/kaze-pipewire/src/{sound_player.rs, direct_camera.rs, privacy_filter.rs, pipewire_spectrum.rs, pipewire_spectrum_poll_source.rs}`: switched `SoundBuffer::decode` (`sf_open_fd` with `close_desc = 0` + owned `File` in `SoundFile`) and `read_index` to `O_NONBLOCK | O_CLOEXEC` + fd-verified regular-file size bounds + `saturating_add` in `room_for`; added `NotifyOnDrop(UnixDatagram)` in `CameraWatch::start` and preserved pending `self.rescan` before returning `worker.join()` errors in `CameraWatch::dispatch`; switched `Capture::capture` in `pipewire_spectrum_poll_source.rs` to non-panicking `try_borrow_mut()`; added PCRE2 match context (`match_limit = 20_000`, `depth_limit = 100`) and length bounds in `PrivacyFilter`; clamped `state.fall <= 1000.0` + finite guard in `PipeWireSpectrum`
- **Supporting evidence & inspected revision**: Discovered during Overnight Bug-Hunter Cycle 4 audit and adversarial hardening on `reskin` (`d37a499` -> `bbfee03` -> `63b9133`).
- **Relevant regression tests**: `native_callbacks_ignore_null_pointers_and_handle_empty_null_slices` (`pipewire_context.rs`), `mixer_ffi_guards_null_pointers_and_reentrant_callback` (`wireplumber_mixer.rs`), `execute_rejects_nan_and_normalizes_negative_zero_and_route_keys` (`pipewire_service.rs`), `decode_and_read_index_reject_fifos_and_decode_valid_wav` (`sound_player.rs`), `notify_on_drop_wakes_reader_when_worker_panics` & `dispatch_preserves_pending_rescan_when_worker_panics` (`direct_camera.rs`), `capture_callback_does_not_panic_when_analyzer_is_borrowed` (`pipewire_spectrum_poll_source.rs`), `catastrophic_backtracking_is_bounded_by_match_limit` (`privacy_filter.rs`), and `long_band_silence_never_produces_nan` (`pipewire_spectrum.rs`).
- **Verification results**: PASS in clean worktree `63b9133` (`kaze-pipewire`: `21` passed, `0` failed, `0` clippy/C warnings under `-Wall -Wextra -Werror`).
- **Remaining limitations**: Live hardware PipeWire/WirePlumber hotplug and multi-channel audio stream tests remain owner-controlled on bare metal.

### `KZ-CAL-001` — Calendar custom `VTIMEZONE` lookup failure, `libical` RRULE CPU DoS, recursive component traversal, FIFO-blocking `vdir_reader` & credential file reads, unzeroized OAuth tokens, and worker panic wedge

- **Category**: iCalendar Parsing / DoS / File & Secret Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-calendar/src/{ical_bridge.c, ical_parser.rs}`: fixed `resolve_zone` passing `component` (`VEVENT`) instead of `root` (`VCALENDAR`) to `icalcomponent_get_timezone` (empirically confirmed `libical 4.0.9` returned `NULL` on `VEVENT` vs non-null on `VCALENDAR` for custom `VTIMEZONE` definitions, and confirmed `icalproperty_recurrence_is_excluded` resolves parent `VTIMEZONE` for `EXDATE`); hardened `kaze_ical_recur` and `kaze_ical_excluded` with NULL checks and rejected `interval <= 0`, `ICAL_NO_RECURRENCE`, and `ICAL_SECONDLY_RECURRENCE`; replaced the per-step `>= 5ms` wall-clock check (which was bypassed by untimed `kaze_ical_recur` init floods and sub-5ms steps) with cumulative microsecond RRULE FFI accounting across both `kaze_ical_recur` and `icalrecur_iterator_next` charging `500` work units per `1ms` (`500ms` total RRULE CPU cap across a calendar / vdir batch) plus repeated-timestamp break; clamped negative `RDATE` period durations with `.max(0)`; converted `collect_events` to iterative traversal capped at `50_000` components; switched `IcalDuration::seconds`, `alarms`, `parse_iso`, and recurring duration math to saturating arithmetic
  - `kaze-shell/crates/kaze-calendar/src/{vdir_reader.rs, google_oauth.rs, calendar_service.rs}` & `kaze-shell/crates/kaze-app/src/live_features.rs`: replaced blocking/TOCTOU `File::open` in `vdir_reader::{read, collection}` with `O_NONBLOCK | O_CLOEXEC` + fd-verified `is_file()` + bounded `read_prefix`; replaced `tokens.*.clear()` in `google_oauth.rs` with `SecureBuffer::from_string`; wrapped `CalendarService` vdir and CalDAV worker bodies in `catch_unwind` so panics still deliver completion and unstick `self.worker`; replaced raw `fs::read_to_string(&acct.password_file)` in `live_features.rs` with `kaze_calendar::calendar_credential_store::read_credential_file` (`O_NOFOLLOW | O_NONBLOCK`, `0o600` check, bounded `SecureBuffer`)
- **Supporting evidence & inspected revision**: Empirically verified against host `libical 4.0.9` and fixed on `reskin` (`bbfee03` -> `63b9133`).
- **Relevant regression tests**: `custom_vtimezone_and_pathological_rrules_and_vdir_fifo_safety` and `ical_custom_vtimezone_exdate_and_cumulative_rrule_init_dos_budget` (`kaze-calendar/tests/fixtures.rs`).
- **Verification results**: PASS in clean worktree `63b9133` (`kaze-calendar`: `4` unit + `14` integration = `18` passed, `0` failed, `0` warnings).
- **Remaining limitations**: Real remote CalDAV/Google OAuth server behavior relies on local mock HTTP server fixtures in CI.

### `KZ-NOTIF-001` — Notification FIFO-blocking `image-path` & legacy history TOCTOU, mutex held across async D-Bus emit, blocking KDE ingest, unbounded internal notification fields, and deadline/ID edge cases

- **Category**: D-Bus Notifications / File Safety / Concurrency
- **Severity**: Medium-High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-core/src/util/file_utils.rs`: added `read_regular_file_bounded(path, max_bytes, no_follow)` using `O_NONBLOCK | O_CLOEXEC` (and optional `O_NOFOLLOW`) + fd-verified `meta.is_file()` + bounded `take(max_bytes + 1)`
  - `kaze-shell/crates/kaze-dbus/src/notification/{notification_service.rs, notification_poll_source.rs, kde_notification_client.rs}`: switched `snapshot_image_path` to `read_regular_file_bounded` (rejecting FIFOs without blocking); dropped `store.state` mutex BEFORE emitting `ActivationToken`/`ActionInvoked`/`NotificationReplied` in `invoke`; used `saturating_add` for image byte budgets; switched `KdeNotificationClient::notify` to `Notification::ingest_async(...).await`; used `Instant::now().max(due)` in `expire` loops
  - `kaze-shell/crates/kaze-notification/src/{notification_manager.rs, notification_history_store.rs, notification_image.rs, notification_filter.rs}`: switched `read_legacy` to `read_regular_file_bounded(..., true)` (`O_NOFOLLOW | O_NONBLOCK`); bounded UTF-8 `app_name`/`summary`/`body`/`icon`/`category`/`desktop_entry`/`actions` and `update_body` lengths in `NotificationManager`; excluded `pending` and `handlers` IDs in `allocate_id`; used overflow-safe `i32::try_from` / `saturating_mul` in `NotificationImageData::from_rgba`; added `pcre2_set_depth_limit_8(context, 100)` and `subject.floor_char_boundary(4096)` in `NotificationFilters` PCRE2 matching
- **Supporting evidence & inspected revision**: Discovered during Cycle 4 audit and adversarial hardening on `reskin` (`bbfee03` -> `63b9133`).
- **Relevant regression tests**: `snapshots_image_path_file_bytes_on_ingest` (FIFO assertion added in `kaze-dbus`), `bounds_oversized_utf8_fields_and_rejects_symlink_legacy_history` (`kaze-notification/tests/lifecycle.rs`), and `pattern_enforces_depth_limit_and_utf8_subject_boundary` (`kaze-notification/src/notification_filter.rs`).
- **Verification results**: PASS in clean worktree `63b9133` (`kaze-notification`: `8` unit + `4` integration = `12` passed; `kaze-dbus`: `17` unit + `11` private-bus = `28` passed).
- **Remaining limitations**: KDE Plasma `org.kde.NotificationWatcher` live daemon interop is verified via unit/private-bus contracts rather than a running Plasma desktop.

### `KZ-CLIP-001` — Clipboard sensitive MIME bypass past 128-MIME flood, spurious `orphan` wakeup on empty/sensitive clear, unbounded deserialization, persistence load ordering, and corrupt-envelope state mapping

- **Category**: Clipboard Security / Wayland / Persistence
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-wayland/src/shell_wl/clipboard_service.rs`: tracked `sensitive: bool` directly on `Offered` and checked `SENSITIVE_MIMES` (`x-kde-passwordManagerHint`, `application/x-nspasteboard-concealed-type`, `ExcludeClipboardContentFromMonitorProcessing`) case-insensitively BEFORE the `mimes.len() < 128` cap so >128 dummy MIMEs cannot bypass password-manager suppression; fixed `select(None)` to set `self.orphan = self.keep_from_closed_apps && self.backup.is_some()` (eliminating spurious zero-deadline wakeups when clearing sensitive/empty clipboards); bounded `decode_base64` and `visit_seq` at `32 MiB` with capped initial capacity (`64 KiB`); updated `retry_persistence` to keep newer live entries ahead of loaded entries and skip redundant dirty writes on clean initial loads
  - `kaze-shell/crates/kaze-app/src/application_services.rs`: mapped `InvalidHeader`, `UnsupportedVersion`, `UnsupportedAlgorithm`, `Oversized`, `Truncated`, and `AuthenticationFailed` in `EncryptedClipboardPersistence::load` to `ClipboardPersistenceState::RecoveryRequired`
- **Supporting evidence & inspected revision**: Discovered during Cycle 4 audit on `reskin` (`bbfee03`).
- **Relevant regression tests**: `sensitive_hint_survives_mime_flood_and_select_none_avoids_spurious_orphan` (`kaze-wayland`, including real Wayland wire socket-pair 140-MIME flood) and `corrupt_clipboard_envelope_maps_to_recovery_required` (`kaze-app`).
- **Verification results**: PASS in clean worktree `bbfee03` (`kaze-wayland`: `48` passed, `0` failed; `kaze-app`: `corrupt_clipboard_envelope_maps_to_recovery_required` PASS).
- **Remaining limitations**: Live multi-app password-manager interop (KeePassXC/Bitwarden) remains host-validated.

### `KZ-SVC-003` — D-Bus service & live-adapter DoS/races/FFI/secret gaps (Polkit `Box` provenance & cancellation leaks, hung SNI/MPRIS 25s freezes, SNI signal/snapshot races & 4 GiB menu bombs, ScreenSaver/SNI/prompt caps, EAP identity stripping, Bluetooth stale pairing ID & invalid passkey `0`, secret zeroization, and non-UTF-8 Hyprland events)

- **Category**: D-Bus Services / Live Adapters / Security / Resilience
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified**
- **Location**:
  - `kaze-shell/crates/kaze-security/src/secure_buffer.rs`: added `SecureBuffer::zeroize_vec` and `SecureBuffer::zeroize_string` (volatile zeroization + `SeqCst` fence)
  - `kaze-shell/crates/kaze-dbus/src/{polkit/polkit_poll_source.rs, polkit/polkit_agent.rs, network/network_secret_agent.rs, network/network_secret_keyring.rs, network/vpn_auth_dialog.rs, network/iwd_secret_agent.rs, bluetooth/bluetooth_agent.rs}`: fixed `CallbackState` `Box` provenance UB in `polkit_poll_source.rs` via `Box::into_raw` + RAII `SessionGuard` disconnecting GLib signals and cancelling only when `initiated` before freeing; replaced `tokio::sync::Mutex` pending slots in `PolkitAgent` and `NetworkSecretAgent` with `std::sync::Mutex` + RAII `PendingGuard` preventing permanently stuck pending slots on future cancellation; added `SecretRequest.closed` oneshot signal so `CancelGetSecrets`/timeout/abort immediately notifies UI to dismiss stale prompts; preserved `identity` alongside required `password` for `802-1x` EAP in `NetworkSecretAgent`; volatile-zeroized VPN `Request`/`Field`/`Prompt` via `Drop`, pre-sized `dialog_input` via `write!` (zero temporary secret `format!` strings) and capped VPN `-t` hints at `64`, zeroized leftover VPN `secrets` in `network_secret_keyring::remember`, keyring `GetSecret` buffers, `vpn_auth_dialog` stdin/stdout buffers (plus FIFO-safe `.name` reads), and `PairingResponse::Pin` via `Drop`; cancelled in-flight prompts in `BluetoothAgent::stop` & `IwdSecretAgent::stop` (plus object-server cleanup on `IwdSecretAgent` failure/stop) and emitted `PairingEvent::Cancelled` on Bluetooth prompt timeout; redacted `PairingResponse::Pin`/`Passkey` in `Debug`
  - `kaze-shell/crates/kaze-dbus/src/{tray/tray_service.rs, idle/screensaver_service.rs, mpris/mpris_service.rs}`: moved `owner().await?` out of mutex in `register_status_notifier_host`; added concurrent `2s` `probe_item` timeout around `all_properties` in `Watcher::register_status_notifier_item`; capped SNI items (`256`), SNI hosts (`64`), menu total icon bytes (`8 MiB`), menu text (`512` bytes), ScreenSaver inhibitors (`1024`), and inhibitor strings (`256` bytes); accepted `u64` `mpris:length`, bounded track metadata and player `identity`/`desktop_entry`/`loop_status`, and clamped negative `length_us` in `PlayerState::position_at`
  - `kaze-shell/crates/kaze-app/src/{live_backends.rs, live_media_net.rs, live_features.rs, live_session.rs, live_services.rs}`: subscribed `watcher_changes()` before initial `registered_items()` fetch, moved tray refreshes (`JoinSet` concurrent `fetch_tray_items`, `2s` `TRAY_RPC_TIMEOUT` incl. `registered_items()`, `64`-item cap) and tray commands (`channel(32)` + RAII `AbortOnDrop` `menu_watch`, single `item.info()` + prefetched menu path on `Activate` fallback, dropped redundant `about_to_show(0)`) onto session-scoped background tasks so hung SNI items never starve notifications/screensaver/shutdown, wired `spawn_tray_menu_watch` on `Activate` fallback, cached unchanged notification `LiveImageData` via `Arc::ptr_eq`; moved MPRIS refreshes (`JoinSet` concurrent `fetch_mpris`, `2s` `MPRIS_RPC_TIMEOUT` incl. `player.changes()`, `64`-player cap, `Notify` coalescing) and MPRIS control commands (`channel(16)`) off `run_async`'s `select!` loop so hung players never starve Polkit/NM/BlueZ, registered system agents before initial NM/MM/BlueZ snapshots, added `5s` `SYSTEM_RPC_TIMEOUT` and priority-sorted caps (`256` APs, `128` VPNs, `256` Bluetooth devices), wired `SecretRequest.closed` -> `NetworkSecretCancelled`, switched Polkit responses/cancels to non-blocking `try_send`, saturating seek delta, `file://localhost/` + NUL-safe `decode_file_art_url`, refreshed `wifi_device_path`, ignored stale `RespondBluetoothPairing` IDs, zeroized rejected/non-PIN Bluetooth response strings, rejected non-numeric/`>999_999` passkeys, pruned/capped pending Polkit and network-secret maps (`32`); hardened `request_media_art_download` (`http(s)://`, `<=2048` URLs, control/whitespace rejection, `16` in-flight cap, `ensure_private_art_dir` checking `symlink_metadata` before creation without `chmod`ing symlinks and rejecting symlinks/unowned/group-world-accessible dirs + symlink `dest`); wrapped PAM password in `SecureBuffer::from_string` before task/thread spawn and used `from_utf8_lossy` in `HyprlandEventStream::drain_events`; guarded `is_finite()` battery percentages and `u128` backlight math in `live_services.rs`
- **Supporting evidence & inspected revision**: Discovered during Cycle 4 audit and adversarial hardening on `reskin` (`bbfee03` -> `63b9133`).
- **Relevant regression tests**: `screensaver_and_tray_enforce_caps_and_secret_agent_preserves_eap_identity` & `agents_recover_on_cancel_and_stop_and_hung_tray_register_times_out` (`kaze-dbus/tests/private_bus.rs`), `dialog_input_formats_without_control_chars` & `track_decode_accepts_u64_length_and_position_at_handles_negative_length` (`kaze-dbus`), `hung_sni_items_do_not_starve_notifications_and_activate_fallback_watches_menu` (`kaze-app/src/live_backends.rs`), `decode_file_art_url_supports_localhost_and_rejects_nul`, `stale_bluetooth_pairing_response_does_not_destroy_active_prompt`, & `hung_mpris_does_not_starve_polkit_and_nm_cancel_emits_network_secret_cancelled` (`kaze-app/src/live_media_net.rs`), `stream_preserves_non_utf8_xwayland_window_event` (`kaze-app/src/live_session.rs`), and `request_media_art_download_rejects_non_http_and_oversized_urls` (`kaze-app/src/live_features.rs`).
- **Verification results**: PASS in clean worktree `63b9133` (`kaze-dbus`: `17` unit + `11` private-bus = `28` passed; `kaze-app`: all `live_*` tests PASS) + disposable Arch KVM/VirGL Gates 2-7 PASS.
- **Remaining limitations**: Live hardware BlueZ pairing, NetworkManager EAP/VPN plugins, and hung third-party SNI/MPRIS apps are verified via private-bus/unit tests rather than physical hardware.

### `KZ-IPC-004` — IPC framing-separator command injection, missing `SO_PEERCRED` peer UID verification, runtime-dir `set_permissions` TOCTOU, and `pixel_stream_client` `cmsg` alignment/EINTR hazards (Cycle 6)

- **Category**: Security / IPC Framing & Socket Hygiene
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`9eb96f4` + adversarial hardening `5612c73`)
- **Location**:
  - `kaze-shell/crates/kaze-ipc/src/ipc_service.rs`: `start_at`, `remove_bound_socket_if_matches`, `execute_bytes`, `poll_timeout_ms`, `accept_connections`
  - `kaze-shell/crates/kaze-ipc/src/ipc_client.rs`: `ensure_safe_runtime_dir`, `peer_matches_euid`, `runtime_dir_or_uid_fallback`, `connect`, `IpcClient::send_raw`
  - `kaze-shell/crates/kaze-ipc/src/pixel_stream_client.rs`: `SCM_RIGHTS` `cmsg` extraction, `connect` and `send_message` `EINTR` retry
- **Root cause & remediation**:
  - `IpcService::execute_bytes` scanned the entire request payload for `\x1f` (`HOOK_DEPTH_SEPARATOR`) and `\x1e` (`CALLER_CWD_SEPARATOR`), allowing unprefixed arguments containing `\x1f`/`\x1e` (e.g. `clipboard-copy hello\x1fstatus`) to truncate the prefix and execute arbitrary IPC commands. Fixed by requiring a non-empty pure ASCII-digit `u32` prefix before `\x1f` and a NUL-free leading-`/` path prefix before `\x1e`.
  - Added `SO_PEERCRED` UID verification (`peer_matches_euid`) on both `IpcService::accept_connections` and `IpcClient::send_raw`, captured `bound_identity` `(dev, ino)` in `start_at` so setup-error cleanup only unlinks the socket if `(dev, ino)` still matches (never deleting a replacement listener's socket), clamped `poll_timeout_ms` to `i32::MAX`, switched `ensure_safe_runtime_dir` to `O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC` + `fstat` + `fchmod`, added bounded attempt fallback in `runtime_dir_or_uid_fallback` so rejected `/tmp` symlinks are never returned, retried `EINTR` on `connect` and `pixel_stream_client::send_message`, and used `saturating_sub` + `read_unaligned()` for `SCM_RIGHTS` descriptors.
- **Relevant regression tests**: `framing_separators_inside_command_args_cannot_inject_commands`, `setup_error_cleanup_preserves_replacement_socket_identity` (`ipc_service.rs`), `peer_matches_euid_accepts_same_user_and_rejects_invalid_fd` & expanded `ensure_safe_runtime_dir_rejects_symlinks_and_files` (`ipc_client.rs`).
- **Verification results**: PASS in clean worktree `5612c73` (`kaze-ipc`: `35/35` passed) + Arch KVM Stage 5N & Gates 2-7 PASS.

### `KZ-CLI-001` — CLI parser silently accepted `=value` on boolean flags and lacked `--` end-of-options support (Cycle 6)

- **Category**: CLI Parsing / Usability
- **Severity**: Medium
- **Priority**: P2
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`9eb96f4`)
- **Location**: `kaze-shell/crates/kaze-cli/src/parse.rs`, `kaze-shell/crates/kaze-cli/tests/cli_tests.rs`
- **Root cause & remediation**: Passing `--json=false` silently enabled `--json` because inline values were ignored when `flag.value_name.is_empty()`, and `--` was rejected as an unknown argument instead of ending option parsing. Rejected inline `=value` on boolean flags and added `--` handling to both `parse_args` and `count_remaining_positionals`.
- **Relevant regression tests**: `parser_rejects_boolean_flag_values_and_supports_double_dash` (`kaze-cli/tests/cli_tests.rs`).
- **Verification results**: PASS in clean worktree `9eb96f4` (`kaze-cli`: `8/8` passed).

### `KZ-CFG-002` — Atomic write mode widening, `settings.toml` secret exposure, FIFO-blocking reload/report reads, unbounded inotify drains, and unbounded include recursion (Cycle 6 — clean files only)

- **Category**: Security / Config Persistence & Reliability
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`9eb96f4`; strictly excluded the 5 pre-existing dirty sibling `kaze-config` files)
- **Location**:
  - `kaze-shell/crates/kaze-config/src/atomic_file.rs`: `write_text_file_atomic`, `create_staging_file`, `write_existing_file`
  - `kaze-shell/crates/kaze-config/src/{config_origins.rs, state_store.rs, config_service.rs, config_overrides.rs}`
  - `kaze-shell/crates/kaze-config/src/{config_poll_source.rs, config_merge.rs}`
- **Root cause & remediation**:
  - `write_text_file_atomic(..., mode: None, ...)` created temp files with `0o666 & ~umask`, silently widening existing `0o600` files to `0o644`; now preserves existing regular target mode when `mode.is_none()` and passes `O_CLOEXEC`.
  - `settings.toml` overrides (which may contain plugin tokens/calendar URLs) now explicitly write with `Some(0o600)` in `config_service.rs` and `config_overrides.rs`.
  - Replaced blocking unbounded `fs::read_to_string` in `check_reload`, `read_optional_text`, and `report_content` with `config_origins::read_config_source` (`O_NONBLOCK | O_CLOEXEC`, regular-file check, size bound), and added `O_CLOEXEC` to `state_store.rs`.
  - Bounded `Inotify::drain` in `config_poll_source.rs` to `64` reads per dispatch with checked header+len arithmetic and enforced `MAX_INCLUDE_DEPTH = 32` in `config_merge.rs`.
- **Relevant regression tests**: `preserves_existing_file_mode_when_mode_is_none` (`atomic_file.rs`), `overrides_are_saved_private_and_fifo_settings_do_not_block` (`config_service.rs`), `include_chain_stops_at_max_depth` (`config_merge.rs`).
- **Verification results**: PASS in clean worktree `9eb96f4` (`kaze-config`: `72/72` passed) + Arch KVM Gates 2-7 PASS.

### `KZ-THEME-001` — Template engine range/nesting/output DoS, image/ICO OOM-bomb & negative-DIB panic, CSS/WCAG/M3 non-finite & infinite-loop hazards, FIFO-blocking theme reads, and non-atomic custom palette writes (Cycle 6)

- **Category**: Security / Denial-of-Service / Color Math & Atomic I/O
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`9eb96f4` + adversarial hardening `5612c73`)
- **Location**:
  - `kaze-shell/crates/kaze-theme/src/template_engine.rs`
  - `kaze-shell/crates/kaze-theme/src/{image_loader.rs, ico_decoder.rs}`
  - `kaze-shell/crates/kaze-theme/src/{color.rs, contrast.rs, m3_schemes.rs}`
  - `kaze-shell/crates/kaze-theme/src/{fixed_palette_json.rs, custom_palettes.rs, kde_color_scheme.rs, gtk_extensions.rs, community_templates.rs, template_apply_service.rs, firefox_theme/{mod.rs, css.rs, settings.rs, manifest.rs, host.rs}, checksum.rs}`
- **Root cause & remediation**:
  - Bounded `template_engine.rs` parsing recursion (`MAX_PARSE_DEPTH = 64`), render steps (`100_000`), output size (`16 MiB`), cumulative string-filter byte allocations (`filter_bytes` cap tripping `limit_exceeded` & `error_count` on `replace` amplification), range iterations (`10_000`), `Stdio::null()` on hooks/dynamic-path commands, `rem_euclid(360.0)` for negative hue wraps, and FIFO-safe bounded file reads.
  - Added `image::Limits` (`16_384` dim / `160 MiB` alloc for wallpapers; `1024` dim / `16 MiB` alloc for ICOs) and FIFO-safe bounded reads in `image_loader.rs` and `ico_decoder.rs`; fixed negative top-down `dib_height` halving (`dib_height / 2`), checked `u32` size conversions, and added dimension/buffer bounds checks in `apply_and_mask`.
  - Fixed `color.rs` (`from_hsl` non-finite/negative hue, CSS `hsl()` non-finite hue, `strip_suffix('%')`, and percent/4-arg `hsla()` alpha), `contrast.rs` (channel clamp `0..=255`, non-finite/`< 1.0` ratio guards, plus non-finite/negative-`y` guards in `ratio_of_ys`/`ratio_of_tones`), and `m3_schemes.rs` (`find_desired_chroma_by_tone` infinite loop at tone boundaries and `NaN.clamp` fallback returning `50.0`).
  - Converted blocking reads in `fixed_palette_json.rs`, `kde_color_scheme.rs`, `gtk_extensions.rs`, `community_templates.rs`, `template_apply_service.rs`, `firefox_theme/{mod.rs, css.rs, settings.rs, manifest.rs, host.rs}` (plus `O_CLOEXEC` in `firefox_theme::atomic_write`), and `checksum.rs` (`sha256_file`) to FIFO-safe bounded `O_NONBLOCK | O_CLOEXEC` reads; resolved multi-hop dangling symlinks up to 40 hops with `ELOOP` in `kde_color_scheme::write_target`; rejected `.`/`..`/`\` and symlinks in `custom_palettes.rs` using atomic writes.
- **Relevant regression tests**: `template_bounds_prevent_range_nesting_and_negative_hue_hazards`, `negative_dib_height_and_apply_mask_handle_bounds_safely`, `css_hsl_rejects_non_finite_hue_and_double_percent`, `guards_out_of_range_channels_and_non_finite_ratios`, `find_desired_chroma_by_tone_terminates_at_tone_boundaries`, `custom_palette_save_refuses_symlinks_and_dot_names`, `write_target_follows_multi_hop_dangling_symlinks_and_rejects_cycles`, `rejects_fifo_inputs_without_blocking`.
- **Verification results**: PASS in clean worktree `5612c73` (`kaze-theme`: `59/59` passed) + Arch KVM Gates 2-7 PASS.

### `KZ-LAUNCH-001` — UsageTracker crash-bricking fixed temp file, dmenu IPC missing `SO_PEERCRED`/cleanup-identity/`swap_remove` fd matching, desktop-entry field-code executable injection & unbounded reads/walks, streaming process stdin inheritance, and calculator FFI UB/null guards (Cycle 6)

- **Category**: Reliability / Security / Process Lifecycle
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`9eb96f4` + adversarial hardening `5612c73`)
- **Location**:
  - `kaze-shell/crates/kaze-launcher/src/{usage_tracker.rs, dmenu_ipc.rs, dmenu_cli.rs, qalculate_bridge.cc, math_provider.rs}`
  - `kaze-shell/crates/kaze-system/src/{freedesktop_key_file.rs, desktop_entry.rs, desktop_entry_launch.rs, process.rs}`
- **Root cause & remediation**:
  - `UsageTracker::save` used fixed `.json.new` with `create_new(true)`, permanently failing all future saves if a crash left the temp file behind; replaced with collision-retried PID+counter atomic staging, symlink refusal, and FIFO-safe bounded `load`.
  - Enforced `SO_PEERCRED` UID matching in both `DmenuIpc::accept` and `dmenu_cli::run_with_timeout`, replaced blocking stale socket probe in `DmenuIpc::bind` with non-blocking `O_CLOEXEC` connect + inode verification before unlink, guarded `DmenuIpc::bind` setup-error cleanup with `(dev, ino)` identity verification so replacement sockets are never deleted, matched `DmenuIpc::dispatch` revents by `RawFd` within `poll_session_fds` instead of positional index (surviving `complete()` `swap_remove`), and clamped `poll_timeout_ms` to `i32::MAX`.
  - Blocked `.desktop` field-code executable injection after env assignments / `env` options (`FOO=1 %f`, `env %f`, `/usr/bin/env -i %u`) by rejecting missing/empty/unescaped-`%` `effective_program` tokens in `desktop_entry_launch::prepare_command`.
  - Made `freedesktop_key_file::parse_key_file` and `desktop_entry::is_app_image` FIFO-safe and bounded (`1 MiB`, `O_NONBLOCK | O_CLOEXEC`, `is_file()`), capped `WalkDir` depth (`8`) and visited entries (`50_000`), attached `Stdio::null()` and replaced unconditional `100ms` cancel sleep with `pidfd` poll in `process::run_streaming`, eliminated `std::memcpy(nullptr, ..., 0)` UB and wrapped `noexcept` mutex lock in `try/catch` in `qalculate_bridge.cc`.
- **Relevant regression tests**: `saves_despite_stale_temp_file_and_recovers_from_fifo_load` (`usage_tracker.rs`), `setup_cleanup_checks_identity_and_dispatch_matches_fd_after_swap_remove` (`dmenu_ipc.rs`), `handles_null_ffi_buffers_and_adversarial_expressions_within_timeout` (`math_provider.rs`), `rejects_field_code_executable_injection_after_env_or_assignments` (`desktop_entry_launch.rs`), `parse_key_file_rejects_fifo_without_blocking` (`freedesktop_key_file.rs`), `run_streaming_attaches_null_stdin_when_none` (`process.rs`).
- **Verification results**: PASS in clean worktree `5612c73` (`kaze-launcher`: `14/14`, `kaze-system`: `83/83`) + Arch KVM Gates 2-7 PASS.

### `KZ-SCRIPT-001` — Unbounded host heap growth in `PluginStateStore`/bindings/string utilities, leaked watchers/callbacks/streams on failed Luau invocations, worker-panic mailbox wedge, git symlink checkout, and `writeFile` pre-check truncation (Cycle 6)

- **Category**: Security / Plugin Sandbox Isolation & Cleanup
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`9eb96f4` + adversarial hardening `5612c73`)
- **Location**:
  - `kaze-shell/crates/kaze-scripting/src/{plugin_state_store.rs, script_api_context.rs, luau_host.rs, plugin_bindings.rs, plugin_i18n.rs, script_runtime.rs, plugin_git.rs, plugin_source_paths.rs, plugin_file_cache.rs}`
  - `kaze-shell/crates/kaze-scripting/tests/scripting.rs`
- **Root cause & remediation**:
  - Enforced `MAX_KEYS_PER_PLUGIN = 1024`, `MAX_KEY_BYTES = 256`, `MAX_BYTES_PER_PLUGIN = 8 MiB` (tracked per-key with overwrite reuse), and `MAX_WATCHERS_PER_PLUGIN = 256` via `try_set`/`try_watch_with_id` so plugins cannot exhaust host RAM outside Luau's 128 MiB cap.
  - Enforced host string byte budgets across `launcher.setResults` (`4 MiB`), `widget.setTooltip` (`256 KiB`), `kaze.tr`/`trp` substitutions (`256 KiB`), `kaze.copyToClipboard` (`1 MiB`), `kaze.log`/`kaze.notify`/`notifyError`/widget/shortcut single-string patches (`64 KiB`), and sanitized non-finite/negative `widget.setImage` dimensions so interned Luau strings cannot amplify into multi-GiB Rust heap allocations.
  - Tracked invocation-local `added_callbacks`, `added_process_streams`, `added_state_watchers`, and `stopped_http_lines` in `Invocation`; on failed `LuauHost::invoke`, rolled back all newly added callbacks, cancelled newly started process streams, removed newly added state watchers, and kept stopped HTTP line callbacks intact unless the invocation committed.
  - Added RAII `ProcessGuard` in `script_runtime::Shared::process` so a worker panic caught by `ScriptWorkerPool` clears `mailbox.scheduled`, removes corrupted worker state, and reschedules pending events instead of permanently wedging the runtime.
  - Disabled symlinks/submodules/fsmonitor (`-c core.symlinks=false -c core.fsmonitor=false -c submodule.recurse=false`) in `plugin_git.rs`, added `O_CLOEXEC` to `plugin_source_paths::read_bounded_file`, added `0o600` + `O_CLOEXEC` + `AlreadyExists` retry to `plugin_file_cache::write_cache_file`, removed `.truncate(true)` from `kaze.writeFile`'s `open()` (adding `O_CLOEXEC`) so regular-file metadata is verified before `set_len(0)`, and bounded `kaze.string.{trim,urlEncode,urlDecode}`, `kaze.fuzzyScore`, and `PluginTranslationCatalog::translate` (`1 MiB`).
- **Relevant regression tests**: `process_guard_clears_scheduled_flag_and_worker_state_on_panic` (`script_runtime.rs`), `failed_invocation_rolls_back_watchers_and_state_store_enforces_key_cap`, `string_utilities_and_write_file_reject_oversized_and_non_regular_targets`, `host_bindings_enforce_string_byte_budgets_and_sanitize_image_dims`, `pcall_cannot_bypass_interrupt_budget_and_rollback_handles_async_and_http_stop`, and `git_export_disables_symlinks_when_materializing_plugin_source` (`kaze-scripting/tests/scripting.rs`).
- **Verification results**: PASS in clean worktree `5612c73` (`kaze-scripting`: `25/25` passed) + Arch KVM Stage 5N PASS.

### `KZ-CORE-001` — Negative `format_duration` wraparound, `strftime`/`chrono_format` OOM caps, FIFO-blocking core/timezone/i18n reads, language-tag path chars, `walk_directory_tree` depth/error abort, unbounded `Inotify::drain`, and quadratic `sanitize_markup` (Cycle 6)

- **Category**: Reliability / Core Utilities & DoS Hardening
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`9eb96f4` + adversarial hardening `5612c73`)
- **Location**:
  - `kaze-shell/crates/kaze-core/src/time/{time_format.rs, timezone.rs}`
  - `kaze-shell/crates/kaze-core/src/core/{inotify.rs, file_watcher.rs}`
  - `kaze-shell/crates/kaze-core/src/i18n/{language_tag.rs, i18n_service.rs}`
  - `kaze-shell/crates/kaze-core/src/util/{file_utils.rs, string_utils.rs}`
- **Root cause & remediation**:
  - Clamped negative `seconds` in `format_duration` (`seconds.max(0) as u64`) instead of wrapping `i64` to `u64::MAX`, capped `strftime_bytes` growth at `64 KiB`, and capped `chrono_field` padding width and `chrono_format` total output at `64 KiB` (blocking `{:1000000000}` 1 GB OOM DoS).
  - Replaced blocking reads in `timezone::load` (plus `1024`-entry cache cap), `i18n_service::load_catalog` (plus `depth < 64` cap on `flatten` and strict ASCII-alphanumeric subtag validation in `language_tag::normalize_language_tag`), `default_pictures_directory`, `read_small_text_file`, and `read_binary_file` (eliminating `metadata()` -> `open()` TOCTOU) with bounded `O_NONBLOCK | O_CLOEXEC` regular-file reads.
  - Bounded `walk_directory_tree` depth (`64`) and handled transient subdirectory errors without aborting the entire walk; bounded `Inotify::drain` (`64` reads per dispatch + checked event length), triggered watches on `IN_Q_OVERFLOW` in `FileWatcher::dispatch`, and replaced `sanitize_markup`'s remaining `O(N^2)` tag scanning on `"<<<...>"` with a zero-allocation linear `O(N)` scanner tracking cached `next_close`.
- **Relevant regression tests**: Expanded `translates_duration_and_relative_age_at_all_thresholds` & `formats_named_timezones_chrono_compatibility_and_unix_seconds` (`time_format.rs`), `small_text_and_binary_reads_reject_fifos_without_blocking` (`file_utils.rs`), `load_catalog_rejects_fifo_without_blocking` (`i18n_service.rs`), expanded `normalizes_case_separators_and_posix_suffixes` (`language_tag.rs`), and expanded `formats_markup_shell_words_and_paths` (`string_utils.rs`).
- **Verification results**: PASS in clean worktree `5612c73` (`kaze-core`: `57/57` passed).

### `KZ-UI-003` — `kaze-ui` non-finite layout/flex/grid/scroll/progress/spinner sanitization, stable `FocusManager` ID tracking, `Ctrl+W` password zeroization & caret clamping, and slider/menu/overlay-scrollbar hardening (Cycle 5A)

- **Category**: UI Engine / Layout / Input & Focus Correctness
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`dc04ef9`, `cf93c59`)
- **Location**:
  - `kaze-shell/crates/kaze-ui/src/{controls.rs, focus.rs, geometry.rs, layout.rs, tree.rs, widget.rs}`
  - `kaze-shell/crates/kaze-ui/src/kit_controls/{common.rs, display.rs}`
  - `kaze-shell/crates/kaze-ui/src/kit_layout/{layout.rs, scroll.rs}`
  - `kaze-shell/crates/kaze-ui/tests/ui_tests.rs`
- **Root cause & remediation**:
  - Sanitized non-finite axis constraints (`constrain_axis`), non-negative finite flex/size-policy/grow values (`non_negative_finite`), progress values, spinner/rotated-glyph angles, and grid participation flags so `NaN`/`Inf` never poison layout sizes or emit non-finite draw primitives.
  - Updated `FocusManager` to track focused widgets by stable widget ID across order changes instead of fragile positional indices.
  - Hardened `TextInput` / `Widget` `Ctrl+W` selection clearing, clamped carets, and password single-grapheme deletion with full buffer zeroization (`password_ctrl_w_deletes_single_grapheme_before_caret_and_zeroizes`).
  - Fixed slider invalid-bounds, `NaN`, pointer-leave, repress, and scroll handling; menu `Up` navigation and `Tabs`/`ContextMenu` OOB / `usize::MAX` / `isize::MAX` navigation clamping (`cf93c59`); and overlay-scrollbar / `ScrollView` zero-overflow, clamped-drag, reduced-motion, non-finite scale/scroll input handling, and wrapping/RTL/border/horizontal-overflow remeasure.
- **Relevant regression tests**: `non_finite_size_policy_and_grow_are_ignored_and_grid_respects_participates`, `vertical_scroll_view_remeasure_updates_height_and_overflow_for_wrapping_child`, `non_finite_scroll_inputs_and_clamped_extents_preserve_state_and_stop_animation`, `vertical_scroll_view_rtl_border_and_horizontal_overflow_remeasure_cleanly`, `password_ctrl_w_deletes_single_grapheme_before_caret_and_zeroizes`, `tabs_and_context_menu_clamp_oob_indices_without_overflow`, `focus_manager_tracks_focused_widget_by_id_across_order_changes`, `text_input_ctrl_w_selection_clearing_and_clamped_caret`, `slider_nan_leave_repress_scroll_and_menu_up_navigation`, `constraints_progress_widget_paint_and_flex_layout_sanitize_non_finite_inputs`, `spinner_and_rotated_glyph_guard_non_finite_angles` (`kaze-ui`).
- **Verification results**: PASS in clean worktree `cf93c59` (`kaze-ui`: `42 unit + 20 integration = 62/62`, `+11` over `5612c73`).

### `KZ-BAR-001` — `kaze-shell-bar` non-finite backdrop/bar/dock/rich-widget sanitization, invisible-expander layout, dock hit/reorder consistency, wallpaper span overflow, command-line parsing, and clock second-tick parsing (Cycle 5A)

- **Category**: Bar / Dock / Wallpaper Surface Correctness
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`dc04ef9`)
- **Location**:
  - `kaze-shell/crates/kaze-shell-bar/src/{backdrop.rs, bar.rs, bar_layout.rs, dock.rs, wallpaper.rs, widget_action.rs, widgets_rich.rs, widgets_system.rs}`
- **Root cause & remediation**:
  - Sanitized non-finite intensities, background opacities, `min_length`, audio-spectrum samples, tray-drawer geometry, and dock config/magnification/pointer/drag inputs (`unit_f32`, `clamp_finite`, `non_negative_finite`, `sanitized`).
  - Skipped invisible expanders in `bar_layout.rs`, aligned dock hover/topmost/reordered-draw/reconcile/right-click hit geometry in `dock.rs`, guarded wallpaper `span` parameters against `i32` overflow (falling back to fill on invalid span), preserved command verbs and C-locale whitespace delimiters in `widget_action.rs`, and hardened `clock_wants_second_ticks` (`strftime_needs_seconds`/`clock_format_needs_seconds`) for `%%S`, brace escapes, active vs paused focus timers, and `NaN` absorbed-OSD progress in `widgets_system.rs`.
- **Relevant regression tests**: `backdrop_model_sanitizes_non_finite_intensities`, `floating_islands_guards_non_finite_background_opacity`, `draw_list_ignores_invisible_expanders_and_sanitizes_min_length_opacity_and_spectrum`, `dock_hover_topmost_reordered_draw_reconcile_and_right_click_stay_consistent`, `dock_sanitizes_non_finite_config_magnification_pointer_and_drag_inputs`, `span_params_avoid_i32_overflow_and_invalid_span_falls_back_to_fill`, `exec_command_line_preserves_verb_and_parses_c_locale_whitespace_delimiters`, `tray_drawer_and_audio_spectrum_sanitize_non_finite_values`, `clock_wants_second_ticks_handles_escapes_braces_timers_and_nan_osd` (`kaze-shell-bar`).
- **Verification results**: PASS in clean worktree `dc04ef9` (`kaze-shell-bar`: `62/62`) + KVM Cold T0 + Gates 1-7 + Stages 5L/5O PASS.

### `KZ-SESSION-001` — `kaze-shell-session` secret byte cap, greeter/lockscreen/polkit input & zeroization hardening, session-menu confirmation reset, settings-window/setup-wizard/dialog bounds, and plugin-layer recursion/node caps (Cycle 5B)

- **Category**: Session / Lockscreen / Greeter / Polkit / Settings Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`dc04ef9`, `cf93c59`)
- **Location**:
  - `kaze-shell/crates/kaze-shell-session/src/{desktop_widgets.rs, dialogs.rs, greeter.rs, lib.rs, lockscreen.rs, plugin_layer.rs, polkit_dialog.rs, session_menu.rs, settings_window.rs, setup_wizard.rs}`
- **Root cause & remediation**:
  - Capped secret buffers at `MAX_SECRET_BYTES` on valid UTF-8 boundaries (`lib.rs`); filtered control characters, clamped user/session indices (`clamped_user_index`/`clamped_session_index`), and zeroized failed-submit passwords in `greeter.rs`; hardened password reveal/error/power bounds and layout indices in `lockscreen.rs`; clamped shrunk identity lists and added `Ctrl+U`/`Shift+Tab` in `polkit_dialog.rs`.
  - Cleared armed session-menu confirmation on non-confirmed activation while preserving hibernate/null rows (`session_menu.rs`); aligned settings-window tab keys, query bounds, scrollbar `NaN`/drag cancellation (`cancel_scrollbar_drag` including on `handle_pointer` query edits, non-finite `Scroll` `dy` rejection, and finite `bounds` gating before scrollbar `Press` in `cf93c59`), and registry routing (`settings_window.rs`); closed child file dialogs on Setup Wizard cancel/apply (`setup_wizard.rs`); assigned distinct card/builtin IDs, rejected `NaN`, and aligned `paint_styled` card bounds clamping with `bounds.x`/`bounds.y` (`cf93c59`) in `desktop_widgets.rs`; clamped stale search-picker selection and avoided move overflow (`dialogs.rs`); sanitized sliders and capped tree depth and node counts in `plugin_layer.rs`.
- **Relevant regression tests**: `secret_string_caps_at_max_secret_bytes_on_utf8_boundary`, `greeter_filters_control_chars_clamps_indices_and_zeroizes_failed_submit`, `password_reveal_error_power_bounds_and_layout_index_are_hardened`, `polkit_clamps_shrunk_identities_and_supports_ctrl_u_and_shift_tab`, `non_confirmed_activation_clears_armed_confirmation_and_rows_preserve_hibernate_and_null`, `tab_keys_query_bounds_scrollbar_nan_and_registry_routing_are_consistent`, `cancel_and_apply_close_child_file_dialog`, `add_card_and_add_builtin_have_distinct_ids_and_reject_nan`, `search_picker_clamps_stale_selection_and_avoids_move_overflow`, `plugin_layer_sanitizes_sliders_and_caps_depth_and_nodes` (`kaze-shell-session`).
- **Verification results**: PASS in clean worktree `cf93c59` (`kaze-shell-session`: `39/39`) + KVM Gate 7 + Stages 5M/5N PASS.

### `KZ-PANEL-001` — `kaze-shell-panels` non-finite/OOB/preedit/deadline hardening across all 9 panels and RAII IPC server shutdown guard in integration tests (Cycle 5B)

- **Category**: Panel State Machines / Input Bounds / Test Harness Safety
- **Severity**: High
- **Priority**: P1
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`dc04ef9`)
- **Location**:
  - `kaze-shell/crates/kaze-shell-panels/src/{calendar_panel.rs, clipboard_panel.rs, control_center.rs, launcher_panel.rs, notification_toast.rs, osd.rs, overview.rs, switcher.rs, wallpaper_panel.rs}`
  - `kaze-shell/crates/kaze-integration-tests/tests/{cli_ipc_app_parity.rs, config_cli_ipc.rs}`
- **Root cause & remediation**:
  - Hardened `calendar_panel.rs` (`effective_year` default-year extremes, right-edge/`NaN` hits, midnight events), `clipboard_panel.rs` (pointer-delete clamping + `NaN`/negative coord rejection), `control_center.rs` (pointer leave cancels drag + `clamp_finite`/OOB sanitization), `launcher_panel.rs` (`handle_pointer`/`pointer_row_index` bounds/infinity/leave/visible-rows + commit-edits preserving undo/redo/selection while clearing preedit), `notification_toast.rs` (stale target pruning + OOB click rejection), `osd.rs` (`clamp_unit` `NaN` safety + `safe_deadline` huge-timeout overflow guard), `overview.rs` (right-edge/`NaN` workspace hit + capture clearing preedit), `switcher.rs` (OOB cycle clamping + grid pointer/render alignment), and `wallpaper_panel.rs` (scroll offset, hit card, highlight, hovered, and preedit sync).
  - Added RAII `Drop` shutdown guards in `cli_ipc_app_parity.rs` and `config_cli_ipc.rs` so client-thread panics always unblock the IPC test server cleanly.
- **Relevant regression tests**: `calendar_handles_default_year_extremes_right_edge_nan_and_midnight_events`, `pointer_delete_clamps_selected_and_rejects_nan_or_negative_coords`, `leave_cancels_drag_nan_and_oob_are_sanitized`, `commit_edits_preserve_undo_redo_selection_and_clear_preedit`, `pointer_bounds_infinity_leave_and_visible_rows_are_safe`, `stale_toast_targets_are_pruned_and_oob_pointer_clicks_ignored`, `nan_value_and_huge_timeout_do_not_corrupt_or_panic`, `workspace_at_clamps_right_edge_and_rejects_nan_and_capture_clears_preedit`, `cycle_clamps_oob_and_grid_pointer_aligns_with_render`, `row_scroll_offset_hit_card_highlight_hovered_and_preedit_stay_synced` (`kaze-shell-panels`), and `ipc_shutdown_guard_unblocks_server_when_client_panics` (`kaze-integration-tests`).
- **Verification results**: PASS in clean worktree `dc04ef9` (`kaze-shell-panels`: `57/57`, `cli_ipc_app_parity`: `3/3`, `config_cli_ipc`: `2/2`) + KVM Gates 2-7 + Stages 5L/5O PASS.

### `KZ-GUI-001` — `shell_gui/` 5 P0 security/safety fixes (lockscreen action/bar/tray gating, `.desktop` action shell-injection elimination, `annotate` FIFO/OOM read cap, `sys-kill` PID validation + `0600` symlink-safe `export_config`, UTF-8 slice-panic & sub-ms focus-timer busy-spin fixes) plus panel/bar/tray/notification lifecycle hardening (Cycle 5C)

- **Category**: Security (P0) / Event-Loop Stability / Shell GUI Lifecycle
- **Severity**: Critical
- **Priority**: P0 (5 P0 fixes in clean `shell_gui/` modules)
- **Classification**: Confirmed defect
- **Status**: **Resolved & Verified** (`dc04ef9`, `cf93c59`)
- **Location**:
  - `kaze-shell/crates/kaze-app/src/shell_gui/{actions.rs, bar_dock.rs, bar_dock_input.rs, panel_actions.rs, panel_escape.rs, system_helpers.rs, timer_notifications.rs, tray_menu_input.rs}`
- **Root cause & remediation**:
  - **P0 #1 — Lockscreen action, panel, bar, dock & tray dispatch gating (`actions.rs`, `bar_dock_input.rs`, `tray_menu_input.rs`, `panel_actions.rs`)**: Enforced an explicit lock-safe allowlist in `ShellGuiState::handle_action()` rejecting mutating verbs (`panel-open`, `settings-open`, `session shutdown/menu`, `caffeine`, `dock-hide`, `bar-hide`, `clipboard-*`, `screenshot-*`, `annotate`, `timer-start`, `wifi-*`, `nightlight-*`, `power-set`, `notification-dismiss`, `notifications-clear`, `color-pick`, etc.) while `self.locked == true`; made `bar_dock_input.rs` dispatch helpers no-op while locked; made `tray_menu_input.rs` close active menus and block dispatch while locked; and in `cf93c59` fixed `panel_actions.rs::handle_panel_input()` to return `Some(false)` (instead of `None`) when `self.locked == true` — immediately sealing the entire `"kaze-panel"` fallthrough path at `input.rs:960` — plus added defense-in-depth `self.locked` guards across `parity_control_action`, `parity_launcher_action`, `parity_clipboard_input`, `parity_clipboard_action`, `parity_wallpaper_action`, `activate_session_entry_at`, `parity_session_action`, `parity_settings_input`, and `parity_settings_press`.
  - **P0 #2 — `.desktop` action shell-injection elimination (`bar_dock_input.rs`, `panel_actions.rs`, `system_helpers.rs`)**: Replaced `spawn_detached_shell_command(&act.exec)` for dock and launcher context-menu `.desktop` actions with direct `argv`-based `spawn_desktop_entry(de, &act.id)`, and guarded `spawn_desktop_entry` so an empty `action_id` never matches an empty-id desktop action.
  - **P0 #3 — `annotate <path>` blocking/OOM file-read DoS (`actions.rs`)**: Replaced unbounded blocking `std::fs::read(path)` with `O_NONBLOCK | O_NOCTTY` open + fd-verified `meta.is_file()` + `64 MiB` `MAX_ANNOTATE_BYTES` cap, rejecting `/dev/zero`, directories, and Unix FIFOs without blocking or exhausting RAM.
  - **P0 #4 — `sys-kill` PID overflow / arbitrary-PID kill & symlink-safe `0600` `export_config` (`panel_actions.rs`)**: Added `libc::pid_t::try_from(pid)` and `self.top_processes` membership validation before `libc::kill(..., SIGTERM)`; refactored config export (`export_config_with_home` / `export_config_to_home`) to require a valid `HOME`, refuse symlink targets, and write atomically with `0o600` permissions.
  - **P0 #5 — Multibyte UTF-8 slice panics & sub-ms focus-timer busy-spin (`panel_actions.rs`, `system_helpers.rs`, `timer_notifications.rs`)**: Made clipboard `Ctrl+U`/`Ctrl+W` char-boundary-safe across multibyte UTF-8 whitespace; hardened `json_hex_rgb` against 6-byte multibyte UTF-8 panics; switched focus-timer remaining seconds and poll deadlines to `duration_ceil_secs` and nanosecond `div_ceil(1_000_000)` avoiding sub-ms busy-spin and premature `0s` display.
  - **Additional 5C + review hardening (`dc04ef9`, `cf93c59`)**: Multi-bar auto-hide settle & `bar_peek` slide-to-1 + built-widget `bar_has_active_marquee` (`bar_dock.rs`); `dispatch_tray_menu_item` `checked_sub(1)` rejecting `<= 0`/`i32::MIN`, tray-drawer/screenshot/context-menu mutual exclusion, and full departing/closed-panel & dmenu toggle cleanup + `sync_panel_lifecycle` (`bar_dock_input.rs`); expanded `cleanup_closed_panel_state` & `cleanup_departing_panel_state` across `Launcher` (`launcher_context_menu_index`, `launcher_drag_source`, `launcher_reorder_target`, `active_dmenu_source_command`), `ControlCenter` (`cc_reply_state`, `cc_audio_menu`, `cc_keyboard_focused_hit`, network/BT prompts), `Clipboard` (`clipboard_confirm_*`), `Session` (`session_countdown`, `session_pending_entry`, confirmation), `SetupWizard`, `Switcher`, and capture overlays, plus launcher Escape cancelling drag/context-menu before closing (`panel_escape.rs`); overdrive-capped `parse_percent_arg_capped` & `NaN`-safe volume/media actions, kind-specific `osd-show` mute, and full notification reply/hover/backend/surface cleanup (`actions.rs`, `panel_actions.rs`, `timer_notifications.rs`); clipboard pinned-metadata retention & confirm reset, finite/clamped session countdowns (`0.1..=300.0`), cached-key wallpaper sorting, `shift_calendar` delegation to `CalendarPanel::shift_month` (fixing `year == 0` and `i32::MAX` overflow), `parity_launcher_action` cleanup-on-close, and `parity_settings_input` releasing scrollbar drags on `InputEvent::Leave` (`panel_actions.rs`); `scroll_index` `-0.0`/`NaN`, `parse_layout_state_preset`, and `submap_hud` `NaN` scale (`system_helpers.rs`); dock context-menu keyboard/pointer execution, `pressed_target` clear, and D-Bus menu click-before-close (`tray_menu_input.rs`).
- **Relevant regression tests**: `lockscreen_refuses_mutating_actions_and_allows_lock_safe_verbs`, `locked_panel_input_blocks_surface_fallthrough_and_parity_handlers`, `shift_calendar_delegates_effective_year_and_extreme_deltas`, `parity_settings_leave_releases_scrollbar_drags`, `volume_set_and_media_volume_set_respect_overdrive_and_ignore_nan`, `annotate_rejects_dev_zero_directories_and_fifos_without_blocking`, `notification_actions_sync_backend_clean_reply_state_and_dirty_surfaces`, `panel_close_toggle_switch_cleans_departing_state_without_clobbering_confirm_open`, `osd_show_uses_kind_specific_mute_state`, `multi_bar_auto_hide_settles_without_infinite_loop_and_bar_peek_slides_to_one`, `bar_has_active_marquee_uses_built_widgets_with_disabled_and_grouped_prefixes`, `dock_desktop_action_uses_argv_launch_without_shell_injection`, `dispatch_tray_menu_item_rejects_non_positive_and_min_i32_ids`, `tray_drawer_screenshot_and_context_menu_toggle_mutual_exclusion_and_close_menu`, `bar_widget_panel_switch_cleans_departing_settings_and_wallpaper_state`, `bar_and_tray_dispatch_helpers_noop_while_locked`, `launcher_ctx_action_uses_argv_launch_without_shell_injection`, `sys_kill_rejects_pid_overflow_and_unlisted_pids`, `clipboard_ctrl_w_handles_multibyte_utf8_whitespace_without_panic`, `clipboard_clear_keep_pinned_and_unconfirmed_clear_preserve_pinned_meta_and_reset_confirm`, `cc_clear_notifications_and_palette_token_toast_cleanup_and_expiry`, `activate_session_entry_handles_infinite_nan_and_huge_countdowns`, `wallpaper_sort_modes_cycle_and_order_by_mtime_with_cached_keys`, `export_config_requires_valid_home_refuses_symlinks_and_writes_0600`, `launcher_escape_cancels_drag_and_context_menu_before_closing_panel`, `cleanup_closed_panel_state_clears_settings_wallpaper_dialog_and_plugin_state`, `cleanup_departing_panel_state_only_cleans_left_panel`, `json_hex_rgb_rejects_multibyte_six_byte_strings_without_panicking`, `parse_percent_arg_rejects_non_finite_and_respects_cap`, `scroll_index_handles_zero_negative_zero_and_non_finite`, `layout_state_preset_skips_prefixed_keys_and_submap_hud_handles_nan_scale`, `spawn_desktop_entry_empty_action_id_ignores_empty_id_desktop_action`, `focus_timer_submillisecond_avoids_busy_spin_and_premature_zero`, `push_notifications_set_wall_time_dirty_surfaces_and_handle_max_ttl`, `expire_and_sync_retain_active_reply_and_prune_stale_toast_state`, `toggle_mute_notification_app_clears_removed_toast_state`, `dock_context_menu_return_executes_action_and_closes`, `dock_context_menu_pointer_press_and_release_execute_and_clear_pressed_target`, `dbus_menu_emits_click_before_close_menu`, `locked_tray_menu_input_closes_active_menu_and_blocks_dispatch` (`kaze-app`).
- **Verification results**: PASS in clean worktree `cf93c59` (`kaze-app`: `229` unit + `13` `shell_gui_tests`) + FULL Arch KVM/VirGL Cold T0 + Gates 1-7 + Stages 5L/5M/5N/5O PASS.

#### `KZ-DOTS-001` — Cycle 7A Lua Modules, CLIs, Hyprland Configs & Shell Script Safety Hardening
- **Category**: Safety / Shell Scripts / CLI / Lua Parsers | **Severity**: P0/P1 | **Priority**: P0/P1 | **Classification**: Confirmed defect | **Status**: **Remediated & Verified (`f1a3b13`)**
- **Location**: 37 clean files across `lua/kaze/{vm,json,mirror,mirror_tui,display,tune,hypr_user,capture,toml_diff,fs,popups,utility}.lua`, `bin/{kaze-vm,kaze-display,kaze-record,kaze-project,kaze-thunar-action}`, `hypr/{rules,env,execs,hyprland,keybinds}.lua`, `scripts/{dev-vm-warm,bench-live,bench-brutal,bootstrap,watch-vm-monitor,install-packages,launch-vm,new-test-vm}.sh`, and 7 clean test files in `tests/{unit,integration}/`
- **Root cause & remediation**:
  - **Data-loss / process-group kill safety (`scripts/dev-vm-warm.sh`, `scripts/bench-live.sh`, `scripts/bench-brutal.sh`, `scripts/watch-vm-monitor.sh`)**: Stripped trailing slashes before symlink check `[ -L ]` and blocked ancestors of `$HOME`/XDG dirs in `dev-vm-warm.sh` (preventing `KAZE_WARM_VM_DIR=/path/sym/` or `$HOME`-ancestor deletion); tightened PID validation to `^[1-9][0-9]*$` across `bench-live.sh` (eliminating `kill -TERM 0` process-group kill), `dev-vm-warm.sh`, `bench-brutal.sh`, and `watch-vm-monitor.sh`; guarded `stop_recorder` against removed `WORK_DIR`; added `--` guards and signal traps in `bootstrap.sh`/`install-packages.sh`.
  - **Lua 5.5 `math.huge` / `1e500` infinite loops, crashes & NaN bypasses (`lua/kaze/{vm,json,mirror,mirror_tui,display,tune,hypr_user,capture,toml_diff,fs}.lua`, `hypr/{rules,env}.lua`)**: Replaced `math.floor(x) == x` with `math.tointeger` + finite bounds in `vm.lua` (fixing `-math.huge` port infinite loop & `math.huge` QEMU argv crash) and `hypr/rules.lua` (`persistent_workspaces = math.huge` infinite loop); rejected overflow `1e500` in `json.lua` and fixed `indent = true`; escaped `%` in `mirror.lua::expand_base_url`, rejected `1e500` timings, and tracked `[options]` in `build_temp_pacman_conf`; guarded non-finite numbers across `display.lua`, `tune.lua`, `hypr_user.lua`, `mirror_tui.lua` (plus `fs.shell_quote` on `orig_stty`), and `hypr/env.lua`; rejected concatenated top-level JSON arrays in `capture.lua`, guarded `entry.missing` in `toml_diff.lua`, added `--` in `fs.command_exists`, and stripped 4 residual inline comments (`mirror_tui.lua`, `install-packages.sh`).
  - **CLI lifecycle & display ordering (`bin/{kaze-vm,kaze-display,kaze-record,kaze-project,kaze-thunar-action}`)**: Fixed `kaze-vm` helper `os.exit` bypassing `cmd_sandbox`/`provision_vm` cleanup (eliminating `instances/*` leaks), rejected `1e500`/empty `--url=`/`--image=`/conflicting flags; ordered `kaze-display profile apply` to enable target monitors before disabling old ones; cleaned up 0-byte reserved `.gif` on incomplete `kaze-record` stop; guarded malformed non-table snapshot entries in `kaze-project`.
- **Verification results**: Verified in isolated clean git worktree `/tmp/kaze-cert-c7a` at `f1a3b13` (`luac -p` PASS, `lua tests/run.lua` **`209 passed, 0 failed`** [`+6` new tests over `0e2b0df`'s `203`], `test_idle_sampler.py` **`8 OK`**, `bash -n` PASS, `shellcheck --severity=error` PASS, `check_kds_chrome.py` PASS; zero Rust files modified, preserving `cf93c59` binary & full KVM certification).

### Resolved Former Dirty Sibling-File Items (Remediated & Verified in Working Tree)

- **P0 Lockscreen Hardening #1 & #2 (`kaze-shell/crates/kaze-app/src/shell_gui/{mod.rs, input.rs}` — Remediated & Verified)**:
  - `mod.rs`: Hardened `begin_lock()` with `was_locked` tracking so duplicate `begin_lock(false)` never re-arms an expired grace period or wipes active typing, and `begin_lock(true)` clears `lock_started_boottime_secs = None` (closing suspend-then-resume grace bypass); scrubbed all pre-armed queues/overlays/drags (`hot_corner_*`, `pending_blocking_session`, `pending_bar_exec_commands`, `pending_workspace_switch`/`focus`/`close`, `pending_notif_actions`, non-`CloseMenu` `pending_tray_commands`, `dmenu_finished`, replies, tooltips, edit modes, `pin_overlay` drags); gated `tick_hot_corners`, `trigger_hot_corner`, `tick_session_countdown`, `flush_*`, `tick_tooltip`, and `open_or_toggle_panel` on `self.locked`; included `lock_output_sizes` in `mark_lock_dirty()`.
  - `input.rs`: Sealed `handle_input_inner()` to reject all non-lockscreen surfaces when `self.locked` (requiring exact `"kaze-lockscreen"` or non-empty `"kaze-lockscreen:<output>"`); switched grace-period elapsed calculation to fail-closed `checked_sub`; routed `LauncherAction::Activate("lock")` through `begin_lock(false)`; invalidated `lock_auth` generation and zeroized `pending_lock_password` on grace-period unlock and lockscreen Suspend/Reboot/Shutdown parity buttons; blocked reveal toggle while authenticating and tracked `prev_revealed` for Escape/`Ctrl+Alt+U` dirty repaints. (`10/10` `p0_lockscreen_hardening_tests` PASS.)
- **P0 Lockscreen IPC Boundary Parity #3 (`kaze-shell/crates/kaze-app/src/application_ipc.rs` & `tests/app_ipc_cli.rs` — Remediated & Verified)**:
  - Added fail-closed `is_locked()` gating for 40+ mutating and read-sensitive IPC endpoints (`caffeine-*` including headless `idle.set_manual_inhibited`, `power-*`, `nightlight-*`, `dock-*`, `bar-*`, `desktop-widgets-*`, `osd-*`, `workspace-alert-*`, `island-toggle`, `log-level-set`, `config-get`, `plugins-list`, `network-status`, `wifi-status`, `wallpaper-get`, and top-level `timer` incl. `timer status`), aligned `window-switcher close|hide` parity with `actions.rs`, and redacted sensitive desktop fields in `"status"` (`kaze-shell inspect`) when locked while preserving schema + `locked`/`namespaces`/`render` for Gate 7. (`6/6` `app_ipc_cli` incl. real `ShellGuiState` end-to-end parity test PASS.)
- **OSD Expired-Timeout Poll Race & Lock Auth/Dmenu Sync (`kaze-shell/crates/kaze-app/src/shell_gui/wayland_loop.rs` — Remediated & Verified)**:
  - Extracted `osd_poll_timeout_ms(osd, osd_visible, osd_animating, now)` returning `None` when hidden/locked (no spurious wakeups), `Some(rem)` when visible & unexpired, `Some(0)` when visible, expired & not animating (eliminating stuck mapped `kaze-osd`), and `None` during exit animations; gated absorbed-OSD `mark_bar_dirty()` on `!locked`; captured `had_dmenu` before `begin_lock()` in `PrepareForSleep`/`SessionLockChanged(true)` and guarded `apply_lock_auth_events` failure/fingerprint updates on `state.locked`.
- **Host Config/State Test Isolation (`kaze-shell/crates/kaze-app/tests/shell_gui_tests.rs` — Remediated & Verified)**:
  - Serialized and isolated all 5 env vars (`KAZE_SHELL_CONFIG_HOME`, `KAZE_SHELL_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_CONFIG_DIRS`) across `shell_gui_tests.rs`; `14/14` tests pass out-of-the-box without external `XDG_CONFIG_HOME` override and under poisoned env vars.
- **Unified Working-Tree Verification**: `check_kds_chrome.py` PASS, `cargo fmt --all -- --check` PASS, `cargo clippy --workspace --all-targets --frozen -- -D warnings` `0` warnings, `cargo test --workspace --frozen` **`1280 passed, 0 failed, 0 ignored`** (`87` suites, `63` `kaze-ui`), release build `--frozen` PASS, and Arch KVM/VirGL Gates 2-7 ALL PASS (`PID=525`, `threads=4`, `virgl`, `shmCommits=0`, Gate 3 `p95Us=5657` / `+47 KiB` / **`0.000%`** post-animation idle CPU, Gate 4 OSD PASS, Gate 5 PASS, Gate 6 `-12 KiB` PASS, Gate 7 GPU lockscreen + QMP unlock `+103 KiB` / `memfd 0->0` PASS, `CLEAN_ALL`).

### Additional Supporting Fixes (Milestone 5)

- **`scripts/apply.sh` (`atomic_symlink`, line 151)**: Preserved the atomic temporary-directory `ln -sfn` + `mv -Tf` symlink replacement fix and replaced `rmdir -- "$tmp_dir"` with `rm -rf -- "$tmp_dir"` so `apply.sh` also works inside minimal-PATH environments (fixed 18 Lua installer/style integration tests; `202/202` PASS).
- **`kaze-shell/crates/kaze-app/src/live_runtime.rs` (`#[cfg(test)] RestartablePrivateBus::start`, line 484)**: Added `/usr/bin/dbus-daemon` fallback on `NotFound` so parallel `live_features` tests that temporarily mutate `PATH` cannot flake `dbus-daemon` spawns.
- **Gate 3 clock-phase sensitivity observation (`verify-kaze-shell.sh:346-369`)**: During the first Milestone 5 full KVM run (`task-382`), Cold T0 (`57.07 MiB`, `0.00%` CPU, `0.05 CS/s`) and Gates 2, 4, 5, 6, 7 passed, while Gate 3's 10s post-animation idle CPU window (`<= 0.05%`, i.e. 0 jiffies at `HZ=100`) straddled a `:00` minute boundary right after `ExactTextEngine::trim_idle()` + `malloc_trim(0)` and measured `0.300%` (3 jiffies = ~30ms for the first cold font re-shape on bar clock update). Subsequent runs not straddling `:00` (`task-409` Gates 2-7 and `task-415` full Cold T0 + Gates 1-7) both measured **`0.000%` CPU** and passed all gates, and T0's 60s window (which always crosses `:00` once fonts are warm) measured `0.00%` CPU / `0.05 CS/s`. Tracked honestly as a known ~16.7% clock-phase sensitivity between `KZ-PERF-001` cold font unsharing and Gate 3's 0-jiffy 10s sample window.

### Revalidated Leads (Confirmed Non-Defects)

- `wayland_loop.rs` (`let _ = live_features.reload_plugins(...)`): Returns `usize` plugin count, not `Result`; not a swallowed error.
- `kaze-pam-helper.rs:224-226`: `STDIN_FILENO` and `STDOUT_FILENO` are independent duped child FDs from `try_clone()` of `UnixStream::pair()`; no double-close.
- `kaze-render/src/backend/gpu_gles/atlas.rs`: Bounded alpha atlas (1024x1024) + bounded RGBA texture cache (10 MiB LRU + idle trim >512 KiB); no unbounded GPU growth confirmed.
- `kaze-config/src/config_service.rs`: Atomic temp-write + validation + last-known-good retention already implemented and integration-tested.
- `kaze-pipewire/src/pipewire_service.rs`: Exponential backoff reconnection and clean graph reset on disconnect already implemented.
- **Cycle 1 Revalidated Leads (Confirmed Non-Defects)**:
  - `kaze-calendar/src/ical_parser.rs:528-532`: Shadowing `let root = Component(...); let root = root.0.as_ptr();` keeps the shadowed RAII `Component` guard alive until scope exit; no use-after-free.
  - `kaze-idle/src/wayland_native.c:146-156`: `fade->pixels = MAP_FAILED;` is initialized before `goto fail`; no uninitialized `munmap`.
  - `kaze-ipc/src/pixel_stream_client.rs`: CMSG fd cleanup, `F_SEAL_SHRINK`, `SO_PEERCRED`, and `MAX_BUFFERS` bounds are enforced and tested.
  - `kaze-system/src/gpu_monitor.rs`: `Drop::drop` invokes `(self.shutdown)()` before `_library` drops.
  - `kaze-security/src/secret_store.rs`: `SecretStoreCancellation::set_cancel_callback` immediately fires if already cancelled.
  - `xkbcommon` `Keymap::layout_get_name`: Verified in registry source to return `""` when `xkb_keymap_layout_get_name` returns NULL.
- **Cycle 2 Revalidated Leads (Confirmed Non-Defects)**:
  - `kaze-shell-wayland/src/shm_pool.rs`: Fractional buffer stride calculation matches `SoftwareRenderer` `.ceil()` dimensioning; no stride mismatch.
  - `kaze-compositors/src/sway/sway_workspace_backend.rs` (`load_tree`): Iterative tree traversal; no recursion stack-overflow risk on deeply nested Sway trees.
  - `kaze-compositors/src/sway/sway_runtime.rs` (`quote`) & `kaze-compositors/src/hyprland/hyprland_runtime.rs` (`safe_argument`, `lua_string`): Properly reject control characters and escape `\` and `"`; no command-injection gap found.
  - `kaze-idle/src/wayland_native.c`: Closes `memfd` on all success and failure paths and creates memfds with `MFD_CLOEXEC`.
- **Cycle 4 Revalidated Leads (Confirmed Non-Defects)**:
  - `kaze-dbus/src/network/network_manager_service.rs:72`: `EnterpriseSuiteB` is intentionally excluded from username+password PEAP/TTLS because `enterprise_credentials.rs:47` requires client-certificate authentication for SuiteB-192.

## E. Stabilization Roadmap

- **Milestone 0 — Baseline & Audit (Completed)**:
  - Verified git revisions, preserved 35 pre-existing dirty files on `reskin`, pinned Noctalia v5.6.0 (`08c4d50`), ran Gate 1 + Rust workspace gates, audited all core crates, established `KAZE_STABILIZATION.md`.
- **Milestone 1 — Wave 1 P0 Security & Wayland Protocol Fixes (Completed & Verified)**:
  - `KZ-SEC-001` (fail-closed `ext_session_lock_v1` `Drop` + `Finished`)
  - `KZ-WL-001` (primary & aux Wayland disconnect error propagation)
  - `KZ-SEC-002` (lock auth generation race, `take_lock_finished` idle reset, stale `pending_sleep_cycle`, locked-state Polkit/Network/Bluetooth rejection)
  - `KZ-SEC-003` (Polkit FFI null-pointer guards + `SecureBuffer` passwords in `LiveMediaNetCommand`)
  - `KZ-SVC-002` (fixed illegal hyphenated D-Bus object paths in `PolkitAgent` and `BluetoothAgent`)
- **Milestone 2 — Wave 2 P1 Lifecycle, Renderer, IPC & D-Bus Resilience Fixes (Completed & Verified)**:
  - `KZ-UI-001` (unified panel close/switch D-Bus prompt cancellation)
  - `KZ-WL-002` (RAII `OwnedFd` `img_pipe`, lock surface scale GPU redraw path, `wl_output.release()`)
  - `KZ-RENDER-001` (singular matrix hit-test & NaN opacity / negative clip guards)
  - `KZ-WL-003` (content-hashed clipboard thumbnail key + detected `CompositorKind` mapping + `read_pipe_text_bounded` sub-ms timeout fix)
  - `KZ-IPC-001` (lockscreen guard on mutating `bluetooth-*` and `theme-mode-*` IPC)
  - `KZ-SVC-001` (system-bus `NameOwnerChanged` recovery for `PolkitAgent`, `NetworkSecretAgent`, `BluetoothAgent`, `UPower`, and `PowerProfiles`, stale state clearing, `SharedBuses` error logging, real `dbus-daemon` integration tests)
- **Revalidated Non-Defects (Additional Audit)**:
  - `kaze-scripting/src/plugin_bindings.rs` (`allow_processes`): Audited `runAsync`, `runStream`, `runInTerminal`, and `processMatches`; all execute off the main Wayland thread on bounded `ScriptIoPool` workers with explicit timeouts (`100..=60000ms`), output caps (`1 MiB`), stream concurrency caps (`4`), process-group termination, and `LuauHost::drop()` cancellation (`allow_processes` defaults to `false`).
- **Milestone 3 — Live Disposable Arch KVM/VirGL Verification, `KZ-PERF-001` & Follow-Up Hardening (Completed & Verified)**:
  - Profiled Stage 5M `/proc/<pid>/smaps`, fixed `KZ-PERF-001` (`ExactTextEngine::trim_idle()` font mmap unsharing + `FontSystem`/`SwashCache` reset + `last_panel_hits.shrink_to_fit()`), resolved `KZ-WL-004` (switcher preview `aux_wayland` sync + bounded retry/budget), resolved `KZ-HOOK-001` (`6s` process-group timeout on blocking `[hooks]` runner + `plugin_bindings.rs` audit), closed remaining `KZ-SEC-003` password buffer zeroization in `kaze-ui` (`TextInput`, `InputLayout`, `Widget`, `UiRoot`, and `CcNetworkPrompt`), rebuilt release binaries with `--frozen`, and verified Cold T0 + Gates 1-7 (PASS), Stage 5M (PASS), Stage 5L (PASS), Stage 5N (PASS), and Stage 5O (**2/2 consecutive PASS**).
- **Milestone 4 — Build Hygiene, Non-Blocking Capture Offload & Full D-Bus Bus-Socket Drop Recovery (Completed & Verified)**:
  - `KZ-BUILD-001`: Removed 5 unused Cargo manifest dependencies (`kaze-net`: `serde`, `tokio`, `zbus`; `kaze-scripting`: `sha2`; `kaze-security`: `sha2`) with minimal `Cargo.lock` refresh (`0` clippy/rustc warnings).
  - `KZ-ARCH-001`: Replaced main-loop `thread::sleep(60ms)` and blocking `grim`/screencopy captures with `ScreenCaptureCoordinator` (`shell_gui/capture.rs`), bounded worker slots (`MAX_CONCURRENT_CAPTURE_WORKERS = 2`), multi-monitor & popup `hide_panel_surfaces_for_capture` (`is_capture_hidden_surface_id`), `ShellMotion::clear_transient_surfaces_for_capture` preventing closing-panel/tray animations from re-mapping during the `60ms` hide window, full `CaptureSpawnFallback` recovery on worker hard timeout, `RegionPostSelect` bounded `grim` fallback, cancellable `command_output_bounded_cancellable` (`process_group(0)` + `SIGKILL` group cleanup + pre-`try_wait` cancel check) & `capture_wayland_image_cancellable`, immediate `pending_screenshot` flush, `SharedGuiHost::request_region_geom` lock guard, and `reap_hook_child_with_spawner` EAGAIN fallback.
  - `KZ-SVC-001` (bus-socket drop): Upgraded `SharedBuses` (`live_runtime.rs`) to generation-stamped `watch` leases with idle disconnect monitoring and bounded exponential backoff (`500ms..=30s`), updated `live_backends.rs`, `live_services.rs`, `live_media_net.rs` (including concurrent bus startup, unconditional pending-prompt cancellation across `SetPolkitEnabled(false)`, agent-channel EOF, bus drops, and shutdown, plus private-bus Polkit disable/bus-drop test), and `shell_gui/tray_menu_input.rs` (`reconcile_tray_menu_with_items`), verified via restartable private `dbus-daemon` tests (5/5 soak), full Gate 1 + Rust workspace gates (`1028` tests, `0` warnings), and all 5 disposable KVM/VirGL stages (Cold T0 + Gates 1-7 + Stages 5L, 5M, 5N, 5O).
- **Milestone 5 — 54-Minute Bare-Metal Host Soak Remediation & Black Hover Color Fix (Completed & Verified)**:
  - Remediated all 5 defects surfaced by the 54-minute bare-metal host soak (`00:05 -> 00:59`, `PID 535707`, 583 telemetry samples, 1.21M GPU swaps, 0 crashes) plus the owner-reported black hover color bug:
    - `KZ-SEC-004`: Fixed `PolkitAgent` + `LogindService` under `systemd --user` (`org.freedesktop.login1.NoSessionForPID` -> `User.Display` `unix-session` -> `unix-user` fallback with `750ms` timeout, verified on real private `dbus-daemon`).
    - `KZ-WL-005`: Fixed `kaze-shell msg clipboard-text` returning lossy UTF-8 binary PNG bytes via `wl-paste --list-types` plain-text MIME selection + strict UTF-8 validation (`ClipboardTextProbe`) and strict `ClipboardService::clipboard_text`.
    - `KZ-IPC-002`: Fixed oversized (`>= 64 KiB`) IPC `Connection reset by peer (os error 104)` via `Shutdown::Write` + bounded non-blocking unread drain (`512 KiB`) and reply-aware `IpcClient::send_raw`.
    - `KZ-IPC-003`: Fixed `timer start <duration> <label>` multi-word UTF-8 labels and `--no-dnd` via `split_shell_words` and positional label joining.
    - `KZ-PERF-002`: Fixed sustained `+11.3 MiB` / `130.6 MiB` peak heap retention under heavy PNG clipboard & notification churn by draining/capping `NotificationManager::events` (`4096`), replacing JSON byte-array clipboard persistence with backwards-compatible base64 + `4 MiB` cap + on-demand 128x128 thumbnails, expanding `trim_idle_state()` / `AsyncTextureCache::clear()` / `cc_expanded_notifications` pruning, and adding `libc::malloc_trim(0)` at idle.
    - `KZ-UI-002`: Fixed solid `#000000` hover colors on custom v2 palettes lacking explicit `hover`/`on_hover` (e.g. `Kaze-Everforest.json`) by deriving `hover` from `tertiary` (fallback `surface_container_high`) and `on_hover` with `>= 4.5:1` contrast + flat terminal ANSI key support, plus fixing `ShellGuiState::new()` initial `dark_mode` detection.
    - Supporting fixes: `scripts/apply.sh` atomic-symlink minimal-PATH `rm -rf` compatibility (`202/202` Lua tests) and `RestartablePrivateBus` `/usr/bin/dbus-daemon` test fallback.
  - Verified across all Gate 1 checks, Rust workspace gates (`1038` passed, `0` failed, `0` warnings), release build (`--frozen`), and disposable Arch KVM/VirGL (Cold T0 `56.67 MiB` PSS / `0.00%` CPU / `0.05 CS/s` + Gates 1-7 + Stage 5M `+536 KiB` + Stage 5O all 6 compositors PASS, zero leftover overlays).
- **Overnight Continuous Bug-Hunter Plan (`2026-12-09 03:13 -> 07:00 +07:00`)**:
  - Systematic multi-cycle defect-hunting campaign executing after committing baseline `7f28abb` cleanly on `reskin` (local commits only, zero cosmetic churn, regression test + minimal root-cause fix + full Gate 1 & Rust gates per cycle, KVM runtime verification as applicable):
  - **Cycle 1 (`03:13 -> 04:01 +07:00`, Completed & Verified incl. Adversarial Review Hardening)**: Security, authentication/greeter/lockscreen/polkit, unsafe FFI, C shims, Wayland protocol core/seat/keymap/teardown/gamma/idle-watch, and FD/process-drain hazards (`kaze-shell-session`, `kaze-app/{greeter_runtime,live_session,shell_gui}`, `kaze-shell-wayland/{presenter,egl_surface}`, `kaze-wayland/{wayland_seat,shell_wl/state}`, `kaze-render/gpu_gles/loader`, `kaze-pipewire`, `kaze-net`, `kaze-security`, `kaze-system`) -> resolved & verified `KZ-SEC-005`, `KZ-WL-006`, and `KZ-FFI-001` (`+14` new tests, `1053` total, KVM Stage 5N + Gates 2-7 PASS).
  - **Cycle 2 (`04:04 -> 04:51 +07:00`, Completed & Verified incl. Adversarial Review Hardening)**: Wayland surfaces, `xdg_popup` chains/repositioning/grabs, fractional scaling & viewport/EGL geometry bounds, multi-monitor output/seat/input/IME lifecycle, clipboard offer queue, foreign-toplevel `Finished` cleanup, idle inhibitor/reload/FFI provenance & overlay C shim, and compositor IPC backends (`kaze-shell-wayland`, `kaze-wayland`, `kaze-idle`, `kaze-compositors`) -> resolved & verified `KZ-WL-007`, `KZ-WL-008`, `KZ-IDLE-001`, and `KZ-COMP-001` (`+20` new tests total across `c23d5eb` + `fa15a7c`, `1073` total, KVM Stage 5O + Gates 2-7 PASS).
  - **Cycle 3 (Completed & Verified incl. Adversarial Review Hardening)**: Renderer pipeline, EGL/GLES2 context-loss/LRU/filter/clip/non-finite-uniform/overflow/state-restore safety, SHM direct-pixmap stride & EGL damage bounds, scene-graph transforms/clipping/opacity, exact text shaping/raster caps, SVG/image/thumbnail OOM-bomb & `O_NONBLOCK` fd-verified decoding + atomic thumbnail writes, async cache generation/panic/wakeup-unwind/worker-guard races, and `kaze-capture` protocol negotiation/`POLLHUP` hangup/atomic `--save-only`/FIFO-safe `open_file`/overlay resize caps/annotation-view-gesture-backdrop safety (`kaze-render`, `kaze-capture`, `kaze-shell-wayland/{draw_bridge,shm_pool,egl_surface}`) -> resolved & verified `KZ-RENDER-002`, `KZ-RENDER-003`, and `KZ-CAPTURE-001` (`+17` new tests, `1090` total, KVM Stage 5M `+485 KiB` + Gates 2-7 PASS).
  - **Focused Config Persistence & Dark/Light Mode Round (Completed & Verified incl. Clean-Worktree Adversarial Hardening before Cycle 4)**: Resolved & verified `KZ-CFG-001` across `kaze-app` (`live_features.rs`, `application_ipc.rs`, `shell_gui/{actions,bar_dock,system_helpers,mod,wayland_loop,hubs,render,input,panel_actions}.rs`), `kaze-config/src/config_service.rs`, `kaze-shell-panels/src/wallpaper_panel.rs`, `lua/kaze/{styles,theme_hub_tui}.lua`, and regression tests (`+9` Rust tests, `+1` Lua integration test; verified in an isolated clean worktree across Gate 1 `203` Lua tests, `1099` Rust workspace tests, `51` `kaze-ui`, `0` clippy warnings, `--frozen` release build, KVM Stage 5M `+688 KiB`, KVM Gates 2-7 `-9 KiB` / `0.000%` post-idle / `+48 KiB` / `+53 KiB`, and live disposable KVM pinned-`shell_mode=dark` Theme Hub `Ctrl+D` + `0.000%` idle (`dj=0`, `d_vcs=0`) + multi-hop `swiss-grid -> tui-hacker -> omarchy-rail` + `dock-show` restart + external edit `dock-reload` + `auto` toggle restart probe).
  - **Cycle 4 (Completed & Verified incl. Adversarial Review Hardening — `bbfee03`, `63b9133`)**: D-Bus services & agents, PipeWire/WirePlumber FFI/mixer/spectrum/sound/camera/privacy, NetworkManager/BlueZ/UPower/MPRIS/SNI/ScreenSaver/Polkit, notification daemon/persistence/expiry/PCRE2 filter, clipboard offer/selection/sensitive-MIME/persistence, and calendar/iCal recurrence/timezones/vdir/OAuth (`kaze-dbus`, `kaze-pipewire`, `kaze-notification`, `kaze-calendar`, `kaze-wayland`, `kaze-core`, `kaze-security`, `kaze-app/src/{application_services,live_*}.rs`) -> resolved & verified `KZ-PW-001`, `KZ-CAL-001`, `KZ-NOTIF-001`, `KZ-CLIP-001`, and `KZ-SVC-003` (`+24` new regression tests total over `d37a499`, `1123` workspace tests, `51` `kaze-ui`, `203` Lua tests, `0` warnings, clean-worktree release build + Arch KVM Gates 2-7 PASS).
  - **Cycle 5 (Completed & Fully Certified incl. Adversarial Review Hardening — `dc04ef9`, `cf93c59`)**: Hardened all 48 clean UI/bar/session/panel/integration-test/`shell_gui/` Rust files across 3 parallel workers (**5A**: 19 files in `kaze-ui` & `kaze-shell-bar`; **5B**: 21 files in `kaze-shell-session`, `kaze-shell-panels`, & `kaze-integration-tests`; **5C**: 8 clean modules in `kaze-app/src/shell_gui/`) plus adversarial review hardening (`cf93c59` across 6 of those 48 files sealing locked `kaze-panel` fallthrough, departing/closed-panel cleanup, `shift_calendar`, Settings scrollbar/bounds/scroll edges, and `Tabs`/`ContextMenu` index overflow), resolving `KZ-UI-003`, `KZ-BAR-001`, `KZ-SESSION-001`, `KZ-PANEL-001`, and `KZ-GUI-001` (plus 3 read-only P0 lockscreen follow-up notes for dirty sibling files `mod.rs`/`input.rs`/`application_ipc.rs`); certified in an isolated clean worktree at `cf93c59` across Gate 1 (`203` Lua tests, `8` sampler, `check_kds_chrome.py`), **`1233` Rust workspace tests** across 87 suites (`62` `kaze-ui`, `+81` over `5612c73`, `0` clippy warnings), `--frozen` release build (`4m 04s`), and **FULL Cold T0 + Gates 1–7 + Stages 5L/5M/5N/5O** disposable Arch KVM/VirGL certification (all PASS).
  - **Cycle 6 (Completed & Verified incl. Adversarial Review Hardening — `9eb96f4`, `5612c73`)**: IPC server/client framing, `SO_PEERCRED`, identity-checked setup cleanup & `EINTR` retry; CLI parser flags/`--`; clean `kaze-config` atomic save/permissions/FIFO-safe reads/inotify drain/include depth; theming/templates/filter-byte caps/image+ICO limits/color+WCAG+M3 math/multi-hop dangling symlinks/Firefox+GTK FIFO-safe reads/custom palettes; launcher/dmenu fd-matched dispatch/desktop-entry field-code executable injection/process-runner/qalculate FFI UB fixes; Luau plugin sandbox/host string byte budgets/state-store 8 MiB cap/worker-panic `ProcessGuard`/rollback/git symlink disable; and `kaze-core` `chrono_format` padding OOM cap/time/timezone/i18n FIFO+tag checks/inotify/file/linear `O(N)` `sanitize_markup` (`kaze-ipc`, `kaze-cli`, clean `kaze-config`, `kaze-theme`, `kaze-launcher`, `kaze-system`, `kaze-scripting`, `kaze-hooks`, `kaze-core`) -> resolved & verified `KZ-IPC-004`, `KZ-CLI-001`, `KZ-CFG-002`, `KZ-THEME-001`, `KZ-LAUNCH-001`, `KZ-SCRIPT-001`, and `KZ-CORE-001` (`+29` new regression tests total over `63b9133`, `1152` workspace tests, `51` `kaze-ui`, `203` Lua tests, `0` warnings, clean-worktree release build + Arch KVM Stage 5N & Gates 2-7 first-try PASS).
  - **Cycle 7A (Completed & Verified — `f1a3b13`)**: Audited and hardened 37 clean non-Rust files across `lua/kaze/`, `bin/kaze-*`, `hypr/`, `scripts/`, and `tests/`, resolving `KZ-DOTS-001` (22 confirmed defects incl. `dev-vm-warm.sh` trailing-slash symlink/`$HOME`-ancestor deletion guard, `bench-live.sh` `kill -TERM 0` process-group fix, `vm.lua`/`hypr/rules.lua` `math.huge` infinite loops, `json.lua`/`mirror.lua`/`display.lua`/`tune.lua` `1e500`/NaN fixes, `kaze-vm` sandbox leak cleanup, `kaze-display` enable-before-disable ordering, `kaze-record`/`kaze-project` edge cases); verified in clean worktree `/tmp/kaze-cert-c7a` across ALL Gate 1 checks (`209` Lua tests, `8` sampler, `luac -p`, `bash -n`, `shellcheck --severity=error`, `check_kds_chrome.py`). (Rust binary unchanged from `cf93c59` full Cold T0 + Stages 5L/5M/5N/5O KVM certification.)
- **Next Owner-Controlled Validation (Post-Stabilization)**:
  - Re-run live bare-metal host validation on post-Milestone-5 binary: confirm `PolkitAgent` registers cleanly under `systemd --user` with zero `NoSessionForPID` errors, confirm bounded PSS under 1,000+ PNG clipboard & 2,200+ notification churn, visually confirm non-black hover on custom v2 palettes (`Kaze-Everforest`, etc.), plus multi-monitor hotplug, mixed fractional DPI (125%/150%/175%/200%), real `fprintd`/hardware `polkitd`/Wi-Fi/BlueZ/`upowerd`/suspend-resume, live interactive region/eyedropper/annotate capture, and multi-day owner soak (with Noctalia kept as fallback).
- **Explicitly Rejected Changes**:
  - Rewriting the shell, replacing custom UI/EGL/Luau/TOML/IPC stack, or introducing Qt/GTK/Electron/wgpu/Python/Node runtime dependencies.
  - Adding background polling timers to work around D-Bus/Wayland lifecycle issues.
  - Removing experimental/optional features (VM Hub, OCR, QR, Annotation, Pomodoro, etc.) or reverting uncommitted user changes on `reskin`.
  - Weakening `tests/vm/stage_5m.sh` PSS cap to hide `KZ-PERF-001`.
  - Adding `// SAFETY:` comments before repository policy permits them (would break `tests/check_kds_chrome.py`).

## F. Performance and Resource Baseline

- **Build profile (`kaze-shell/Cargo.toml`)**:
  - `[profile.release]`: `opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`
  - `[profile.release.package.kaze-render]`: `opt-level = 3`
  - Compiler: `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1`, `--frozen`
- **Test environment**:
  - Disposable Arch Linux KVM/VirGL CoW overlay (`~/.local/share/shell-bench-vm/arch-bench.qcow2`), 1920x1080 single output (`Virtual-1`), `hyprland 0.57.2-2`, `foot 1.28.0-2`, `xdg-desktop-portal 1.22.1-2`, GPU renderer `virgl (Mesa Intel(R) Graphics (ADL GT2))`, default `config/kaze-shell/config.toml` (wallpaper enabled, minimal profile, zero Noctalia/legacy helpers).
- **Sampling methodology**:
  - Cold boot -> `wait_session` -> 45s settle -> 60.00s passive sample via `tests/vm/idle_sampler.py` before any interactive probes (`PSS` from `/proc/<pid>/smaps_rollup`, CPU/CS/threads from `/proc/<pid>/stat` & `status`, passive portal check without activation).
- **Prior 54-minute bare-metal host soak (pre-Milestone-5 binary, `00:05 -> 00:59`, `PID 535707`)**:
  - Duration & telemetry: 54 minutes continuous live Hyprland desktop soak, `583` telemetry samples, `1.21M` GPU swaps, `0` crashes.
  - Findings surfaced and fixed in Milestone 5: `KZ-SEC-004` (`PolkitAgent` `NoSessionForPID` under `systemd --user`), `KZ-WL-005` (`clipboard-text` lossy PNG dump), `KZ-IPC-002` (`>= 64 KiB` IPC `ECONNRESET`), `KZ-IPC-003` (`timer start` multi-word label rejection), and `KZ-PERF-002` (`+11.3 MiB` sustained PSS `69.3 -> 80.7 MiB`, peak `130.6 MiB`, `[heap]=27.6 MiB`, `[anon]=13.4 MiB` after 1,000+ PNG clipboard writes and 2,200+ notifications).
- **Enforced T0 Budgets vs. Latest Full-Suite Certified Results (`reskin` Cycle 5 `dc04ef9` + Adversarial Review `cf93c59` — Clean Worktree Cold 1920x1080 KVM/VirGL)**:

| Metric | Budget | Cycle 5 `cf93c59` Measured (Cold 1920x1080 KVM/VirGL) | Status |
| --- | --- | --- | --- |
| Guest cold SSH boot | `< 20s` | **`10s`** (Cold T0 run; `9-12s` across stages 5L-5O) | **PASS** |
| `kaze-shell` PSS (default w/ wallpaper) | `<= 80 MiB` (`<= 65 MiB` no-wp) | **`56.72 MiB`** (`4` threads; `dc04ef9`: `57.92 MiB`) | **PASS** |
| `shell` total PSS (`kaze-shell` + `foot-server`) | N/A | **`62.86 MiB`** (`foot` `6.14 MiB`) | Info |
| `shell + session` PSS | `<= 95 MiB` | **`64.27 MiB`** (`dconf-service` `1.42 MiB`) | **PASS** |
| Idle CPU (`kaze-shell`) | `<= 0.20%` | **`0.02%`** (`dc04ef9`: `0.00%`) | **PASS** |
| Idle context switches (`kaze-shell`) | `<= 5.0 CS/s` | **`0.07 CS/s`** (`dc04ef9`: `0.05 CS/s`) | **PASS** |
| Thread count (`kaze-shell`) | `<= 7` | **`4`** | **PASS** |
| Early `xdg-desktop-portal` processes | `0` | **`0` (`none`)** | **PASS** |
| Gate 3: 20x CC + 10x Launcher GPU transitions | `shmCommits=0`, post-idle `<= 0.05%` | `GPU swaps=+289`, `shmCommits=+0`, **`p95Us=2703` (2.70 ms)**, PSS `58185->58113 KiB` (**`-72 KiB`**), post-idle **`0.000%`** | **PASS** |
| Gate 6: GPU/SHM reload + malformed config + 10x hotplug / 5x reload stress | PSS growth `<= 8 MiB` | PSS `58032->58058 KiB` (**`+26 KiB`**) | **PASS** |
| Gate 7: GPU Lockscreen + QMP PAM unlock + 10x overlay cycle | PSS delta `<= 4096 KiB`, `memfd <= +2` | PSS delta **`+398 KiB`**, `memfd 0->0` | **PASS** |
| Stage 5L: 10x wallpaper transitions + overview + theme hooks (`--samples 0`) | Bounded PSS, idle CPU `<= 0.20%` | PSS `54647->54659 KiB` (**`+12 KiB`**), `memfd 0->0`, post-wallpaper idle **`0.000%`** | **PASS** |
| Stage 5M: Cold Settings open/close PSS reclamation + atomic writes (`--samples 0`) | PSS delta `<= +1536 KiB`, `memfd <= 0` | PSS `53942->54339 KiB` (**`+397 KiB`**), `memfd 0->0`, 2 atomic writes, `config.toml` OK, deep-links PASS | **PASS** |
| Stage 5N: Plugin fault isolation + mock greetd QMP (`--samples 0`) | Clean fault isolation | **`54956 KiB`** PSS, `0644` bundle, zero secret leakage, greetd QMP PASS | **PASS** |
| Stage 5O: Hyprland switcher + Niri/Sway/Labwc/Mango/Scroll (`--samples 0`) | Bounded PSS, all 6 compositors pass | Hyprland switcher `57394->57823 KiB` (**`+429 KiB`**), `memfd 0->0`; all 6 compositors PASS | **PASS** |

- **Pre-remediation & historical baselines**: Prior to `KZ-PERF-001` fix, Stage 5M measured `+1967 KiB` (`54725->56692 KiB`, FAIL) and Gate 3 sat at `60330 KiB` / `p95Us=6279`. Milestone 3 measured `57.30 MiB` cold T0 PSS (`64.80 MiB` shell+session); Milestone 4 measured `57.41 MiB` cold T0 PSS (`64.88 MiB` shell+session, Stage 5M `+681 KiB`, Gate 7 `+228 KiB`); Milestone 5 measured `56.39 MiB` cold T0 PSS (`63.91 MiB` shell+session, Gate 3 `-32 KiB`, Stage 5M `+680 KiB`, Stage 5O `+476 KiB`); Cycle 5 initial commit `dc04ef9` measured `57.92 MiB` cold T0 PSS (`65.42 MiB` shell+session, `0.00%` CPU, `0.05 CS/s`, Gate 3 `-46 KiB`, Stage 5L `+23 KiB` / `0.167%` CPU, Stage 5M `-560 KiB`, Stage 5N `54821 KiB`, Stage 5O `+216 KiB`).
- **Detected regressions**: None in resource budgets — Cycle 5 final `cf93c59` passed Cold T0 + Gates 1-7 (`56.72 MiB` PSS, `23.28 MiB` below the 80 MiB budget; `0.02%` CPU; `0.07 CS/s`; `0` portals; Gate 3 `-72 KiB` / `p95Us=2703` / `0.000%` CPU; Gate 6 `+26 KiB`; Gate 7 `+398 KiB` / `memfd 0->0`), Stage 5L (`+12 KiB`, `0.000%` CPU), Stage 5M (`+397 KiB`, `memfd 0->0`), and Stage 5N (`54956 KiB`) all on the FIRST try, and passed Stage 5O (`+429 KiB`, all 6 compositors PASS) after two transient host-load timeouts (`load average: 26.84` from concurrent host work slowed guest cold boot to `16-19s` and delayed `foot`/nested `niri` startup). The earlier `dc04ef9` run had exhibited the known `:00` minute-boundary cold-font-reshape sensitivity after `ExactTextEngine::trim_idle()` when a short post-idle window (`Gate 3` 10s / `Stage 5L` 6s) straddled `:00`.
- **Measurement limitations**: VirGL memory and frame-timing overhead differs from bare-metal GPU drivers; Gate 3 `p95Us=2703` reflects guest render/swap pacing rather than physical monitor scanout presentation latency.

## G. Verification and Regression Results

### `KZ-SEC-006` Secret Service `gnome-keyring-daemon 51.1` `SIGABRT` Remediation Verification (All PASS)

All executed locally from `/home/khoa/Projects/kaze-dots` on `reskin` (over `1ef6644`) with 100% isolated private `dbus-daemon` + private `/usr/bin/gnome-keyring-daemon 1:51.1-1.1` (zero host keyring/bus/unit interaction):

1. Empirical pre-fix reproduction (`gnome-keyring 1:51.1-1.1`, `glib2 2.90.2-1.1`, isolated private bus):
   - 30 parallel `busctl get-property ... Locked` and `16x40` native `Properties.Get(Collection, "Locked")` (`0.18s`) -> **`SIGABRT` (`exit = -6`)** matching host journal verbatim (`gkd_secret_service_get_pkcs11_session: assertion 'client' failed` -> `secret_objects_lookup_gck_object_for_path: assertion 'session' failed` -> `invoke_get_property_in_idle_cb: assertion failed: (error != NULL)`).
   - `16x40` native `OpenSession("plain", "")` as first call (`0.21s`) -> **`SIGABRT` (`exit = -6`)** (`plain_negotiate: assertion 'session' failed`).
   - `16x100` `ReadAlias("default")` first (`0.19s`) and `16x80` `SearchItems` first (`0.25s`) -> `CRITICAL` assertions + `7x` false `"/"` (`FALSE_MISSING`).
   - Fixed single-connection sequence (`GetAll("org.freedesktop.Secret.Service")` -> `OpenSession` -> `ReadAlias("default")` -> `Get(Collection, "Locked")` -> `Session.Close()`): `6,400` unlocked + `3,200` locked (`9,600` fresh connections) -> **ZERO assertions, ZERO errors, ZERO crashes**.
2. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`)
3. `(cd kaze-shell && cargo fmt --all -- --check)` -> **PASS** (exit 0)
4. `(cd kaze-shell && cargo clippy --workspace --all-targets --locked -- -D warnings)` & `--frozen` -> **PASS** (exit 0; **`0` warnings**)
5. `(cd kaze-shell && cargo test --workspace --locked)` & `--frozen` -> **PASS** (**`1284 passed, 0 failed, 1 ignored`** across `87` suites, incl. new strict mock tests `secret_collection_probe_and_network_keyring_enforce_session_protocol_and_passive_activation` and `passive_collection_guard_enforces_session_protocol_and_handles_all_states`)
6. `(cd kaze-shell && cargo test -p kaze-ui --locked)` & `--frozen` -> **PASS** (`43 unit + 22 integration = 65 passed, 0 failed`)
7. `(cd kaze-shell && cargo test -p kaze-dbus --test private_bus real_gnome_keyring_daemon_isolated_verification --frozen -- --ignored --test-threads=1 --nocapture)` -> **PASS** (`1 passed, 0 failed` in `1.01s`; verified `SecretToolBackend`, `LibsecretBackend`, `SecretCollectionProbe` (`400` concurrent), and `NetworkSecretKeyring` against real isolated `gnome-keyring-daemon 51.1` across absent/unlocked/locked states with zero stderr assertions, zero crashes, zero activation canary hits, and zero `gcr-prompter` lock prompts).

### Overnight Bug-Hunter Cycle 5 Unified Clean-Worktree & Full-Suite KVM Certification (`dc04ef9` + Adversarial Review Hardening `cf93c59` — ALL Gates & Stages 5L/5M/5N/5O PASS)

All executed in an isolated clean temporary `git worktree` (`/tmp/kaze-review-c5`, removed after verification) checked out at exact commit `cf93c59` on `reskin` (zero contamination from pre-existing unstaged sibling files or concurrent Cycle 7A non-Rust edits):

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`203 passed, 0 failed` in clean worktree at `a711d3d`; `cf93c59` touched only 6 `.rs` files)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`)
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `(cd kaze-shell && cargo fmt --all -- --check)` -> **PASS** (exit 0)
8. `(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)` -> **PASS** (exit 0; **`0` warnings**)
9. `(cd kaze-shell && XDG_CONFIG_HOME=/tmp/kaze-review-c5-xdg cargo test --workspace --frozen)` -> **PASS** (**`1233 passed, 0 failed, 0 ignored`** across 87 suites — **`+81` new Cycle 5 regression tests** over `5612c73`'s `1152` / `+4` over `dc04ef9`'s `1229`: `kaze-ui` `42 unit + 20 integration = 62`, `kaze-shell-bar` `62`, `kaze-shell-panels` `57`, `kaze-shell-session` `39`, `kaze-app` `229` unit + `13` `shell_gui_tests`, `kaze-integration-tests` `cli_ipc_app_parity` `3` + `config_cli_ipc` `2`)
10. `(cd kaze-shell && XDG_CONFIG_HOME=/tmp/kaze-review-c5-xdg cargo test -p kaze-ui --frozen)` -> **PASS** (`42 unit + 20 integration = 62 passed, 0 failed, 0 ignored`)
11. `(cd kaze-shell && cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)` -> **PASS** (`4m 04s`, `0` warnings; `kaze-shell` `21M`, `kaze-dmenu` `331K`, `kaze-pam-helper` `308K`)
12. `./tests/vm/verify-kaze-shell.sh` (FULL Cold T0 + Gates 1–7 at `cf93c59`, `3m 29s`, exit 0 — **FIRST-TRY ALL PASS**):
    - **Cold T0**: Cold boot `10s`, `dt=60.00s` (45s settle), `kaze-shell` **`56.72 MiB`** PSS / **`0.02%` CPU** / **`0.07 CS/s`** / **`4` threads**, `foot-server` `6.14 MiB`, `shell` total `62.86 MiB`, `dconf-service` `1.42 MiB`, **`shell+session=64.27 MiB`**, **`live portals=none`** -> **PASS: T0**.
    - **Gate 2**: `PID=523`, `threads=4`, `virgl (Mesa Intel(R) Graphics (ADL GT2))`, `gpuSurfaces=['kaze-bar', 'kaze-wallpaper']`, `shmCommits=0` -> **PASS**.
    - **Gate 3**: `GPU swaps=+289`, `shmCommits=+0`, **`p95Us=2703`**, PSS `58185->58113 KiB` (**`-72 KiB`**), post-animation 10s idle CPU **`0.000%`** -> **PASS**.
    - **Gate 4 & Gate 5**: Wallpaper, GPU Toast/OSD bounds, DND, GPU Dock, `kaze-share`, CC, Caffeine, Night Light, Clipboard, Session, Launcher, Settings, dmenu & restart -> **PASS**.
    - **Gate 6**: GPU/SHM hot-reload, malformed config & 10x hotplug / 5x reload stress: `PID=1238`, `58032->58058 KiB` (**`+26 KiB`**) -> **PASS**.
    - **Gate 7**: GPU Lockscreen BlurRegion + QMP PAM unlock + 10x overlay cycle: PSS delta **`+398 KiB`**, `memfd=0->0` -> **PASS**.
13. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5L` (Wallpaper transitions, overview, slideshow, theme hooks & Firefox host at `cf93c59`, `51s`, exit 0 — **FIRST-TRY PASS**):
    - Cold boot `9s`, 10 cycles PSS `54647->54659 KiB` (**`+12 KiB`**), `memfd 0->0`, post-wallpaper idle CPU **`0.000%`** (`<= 0.20%`).
14. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5M` (Settings window, atomic `settings.toml` overrides, deep-links & PSS reclamation at `cf93c59`, `1m 18s`, exit 0 — **FIRST-TRY PASS**):
    - Cold boot `12s`, Settings close PSS `53942->54339 KiB` (**`+397 KiB`**, budget `<= +1536 KiB`), `memfd 0->0`, `2 atomic write(s)`, `config.toml: OK`.
15. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5N` (Plugin fault isolation + mock greetd QMP at `cf93c59`, `50s`, exit 0 — **FIRST-TRY PASS**):
    - Cold boot `9s`, plugin fault isolation + overlay cleanup **`54956 KiB`** PSS, greeter public bundle `0644` manifest & zero secret leakage, greetd wrong-password retry + session start + clean exit.
16. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5O` (Hyprland switcher preview + 6-compositor matrix at `cf93c59`, `1m 06s`, exit 0 — **PASS**):
    - Cold boot `12s`, Hyprland switcher PSS `57394->57823 KiB` (**`+429 KiB`**), `memfd 0->0`; all 6 compositors PASS (`hyprland`, `niri`, `sway`, `labwc`, `mango`, `scroll` via sway fixture). *(Diagnostic transparency: two initial attempts during a concurrent host `load average: 26.84` spike hit transient guest timeouts — `foot` preview map after 16s cold boot on attempt 1, and nested `niri` initial ping after 19s cold boot on attempt 2 where Hyprland switcher already passed at `57765->58169 KiB`; attempt 3 passed all 6 compositors cleanly in `1m 06s`.)*
17. Prior initial Cycle 5 certification (`dc04ef9`, `/tmp/kaze-cert-c5`): also passed all headless gates (`1229` tests) + Full Cold T0 (`57.92 MiB` / `65.42 MiB` / `0.00%` CPU / `0.05 CS/s` / `none` portals) + Gates 1-7 (`-46 KiB` / `0.000%` CPU / Gate 6 `-11 KiB` / Gate 7 `+224 KiB`) + Stages 5L (`+23 KiB`, `0.167%` CPU), 5M (`-560 KiB`), 5N (`54821 KiB`), and 5O (`+216 KiB`, all 6 compositors).
18. Worktree & overlay hygiene: removed `/tmp/kaze-review-c5` and `/tmp/kaze-review-c5-xdg` and verified **`ZERO_CYCLE5_OVERLAYS_OR_WORKTREES`** (leaving unrelated concurrent Cycle 7A `/tmp/kaze-bb-*` test temp dirs untouched).

### Overnight Bug-Hunter Cycle 6 Verification (`9eb96f4` + Adversarial Review Hardening `5612c73` — Clean Worktree + KVM Stage 5N & Gates 2-7 First-Try PASS)

All executed in an isolated clean temporary `git worktree` (`/tmp/kaze-review-c6`, removed after verification) checked out at exact commit `5612c73` on `reskin` (zero contamination from pre-existing unstaged sibling files):

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`203 passed, 0 failed`)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`) + verified `kaze-launcher/src/qalculate_bridge.cc` is plain ASCII with zero comments
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `cargo fmt --all -- --check` -> **PASS** (exit 0)
8. `cargo clippy --workspace --all-targets --frozen -- -D warnings` -> **PASS** (exit 0; **`0` warnings**)
9. `XDG_CONFIG_HOME=/tmp/kaze-review-c6-xdg cargo test --workspace --frozen` -> **PASS** (**`1152 passed, 0 failed, 0 ignored`** across 87 suites — `+11` new adversarial-hardening regression tests over `9eb96f4`'s `1141`, `+29` total over `63b9133`'s `1123`: `kaze-ipc` `35`, `kaze-cli` `8`, `kaze-config` `72`, `kaze-theme` `59`, `kaze-launcher` `11` unit + `3` integration = `14`, `kaze-system` `83`, `kaze-scripting` `2` unit + `23` integration = `25`, `kaze-core` `57`, `kaze-hooks` `9`; note: without isolated `XDG_CONFIG_HOME`, pre-existing `kaze-app/tests/shell_gui_tests.rs:68` reads the host's live `~/.config/kaze-shell/config.toml` `[shell.screen_corners]` and sees `7` vs `3` surfaces — recorded for Cycle 5)
10. `cargo test -p kaze-ui --frozen` -> **PASS** (`36 unit + 15 integration = 51 passed, 0 failed`)
11. `cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper` -> **PASS** (`5m 53s`, `0` warnings)
12. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5N` (Disposable Arch KVM/VirGL plugin isolation + mock greetd QMP at `5612c73`, `1m 12s`, exit 0 — **PASS**):
    - Cold boot `12s`, plugin fault isolation + overlay cleanup **`54767 KiB`** PSS, greeter public bundle `0644` manifest & zero secret leakage, greetd wrong-password retry + session start + clean exit, guest powered off cleanly.
13. `./tests/vm/verify-kaze-shell.sh --samples 0` (Disposable Arch KVM/VirGL Gates 2-7 at `5612c73`, `2m 06s`, exit 0 — **ALL GATES 2-7 PASS first try**):
    - Cold boot `18s`, `PID=533`, `threads=4` (budget `<= 7`), `virgl (Mesa Intel(R) Graphics (ADL GT2))`, `gpuSurfaces=['kaze-bar', 'kaze-wallpaper']`, `shmCommits=0`; Gate 3 `GPU swaps=+278` / `shmCommits=+0` / `p95Us=10734` / PSS `57631->57704 KiB` (**`+73 KiB`**) / post-idle CPU **`0.000%`**; Gate 4 & Gate 5 PASS (including Launcher, Settings, dmenu, restart); Gate 6 stress PSS `58005->58036 KiB` (**`+31 KiB`**); Gate 7 GPU Lockscreen BlurRegion + QMP PAM unlock + 10x overlay PSS delta **`+273 KiB`**, `memfd=0->0`. (Note: prior pass `9eb96f4` also surfaced the pre-existing dirty-file Gate 4 OSD expiry race at `wayland_loop.rs:666-669`, recorded above for Cycle 5; Cold T0 is scheduled for Cycle 7 full re-certification.)
14. Overlay & worktree hygiene: removed `/tmp/kaze-review-c6` and `/tmp/kaze-review-c6-xdg` and verified **`CLEAN_ALL`** (zero leftover `/tmp/kaze-vm-*`, `/tmp/kaze-verify-*`, `/tmp/kaze-review-*`, `/tmp/kaze-shell-vm.*`, or `/tmp/kaze-warm-vm`).

### Overnight Bug-Hunter Cycle 4 Verification (`bbfee03` + Adversarial Review Hardening `63b9133` — Clean Worktree + KVM Gates 2-7 PASS)

All executed in an isolated clean temporary `git worktree` (`/tmp/kaze-review-c4`, removed after verification) checked out at exact commit `63b9133` on `reskin` (zero contamination from pre-existing unstaged working-tree files):

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`203 passed, 0 failed`)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`) + verified zero comments and plain ASCII across all 18 files touched in `63b9133` (`HYGIENE_ISSUES=0`) and all 40 files in `bbfee03`
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `cargo fmt --all -- --check` -> **PASS** (exit 0)
8. `cargo clippy --workspace --all-targets --frozen -- -D warnings` -> **PASS** (exit 0; **`0` warnings**)
9. `cargo test --workspace --frozen` -> **PASS** (**`1123 passed, 0 failed, 0 ignored`** across 87 suites — `+8` new adversarial-hardening tests over `bbfee03`'s `1115`, `+24` total over `d37a499`'s `1099`: `kaze-pipewire` `21`, `kaze-calendar` `18`, `kaze-notification` `12`, `kaze-wayland` `48`, `kaze-dbus` `17` unit + `11` private-bus, `kaze-app` `189` unit + `30` integration incl. hung-SNI/MPRIS & cancel-recovery private-bus tests)
10. `cargo test -p kaze-ui --frozen` -> **PASS** (`36 unit + 15 integration = 51 passed, 0 failed`)
11. `cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper` -> **PASS** (`3m 06s`, `0` warnings)
12. `./tests/vm/verify-kaze-shell.sh --samples 0` (Disposable Arch KVM/VirGL Gates 2-7 at `63b9133`, `task-338`, `2m 21s`, exit 0 — **ALL PASS first try**):
    - Cold boot `10s`, `PID=527`, `threads=4` (budget `<= 7`), `virgl (Mesa Intel(R) Graphics (ADL GT2))`, `gpuSurfaces=['kaze-bar', 'kaze-wallpaper']`, `shmCommits=0`; Gate 3 `GPU swaps=+305` / `shmCommits=+0` / `p95Us=3269` / PSS `57975->57922 KiB` (**`-53 KiB`**) / post-idle CPU **`0.000%`**; Gate 4/5 PASS; Gate 6 stress PSS `57702->57735 KiB` (**`+33 KiB`**); Gate 7 GPU Lockscreen BlurRegion + QMP PAM unlock + 10x overlay PSS delta **`-20 KiB`**, `memfd=0->0`. Cold T0 was not re-run in Cycle 4 and is scheduled for Cycle 7 full re-certification.
13. Overlay & worktree hygiene: removed `/tmp/kaze-review-c4` and verified **`FINAL_CLEAN_ALL: True []`** (zero leftover `/tmp/kaze-vm-*`, `/tmp/kaze-verify-*`, `/tmp/kaze-review-*`, `/tmp/kaze-shell-vm.*`, or `/tmp/kaze-warm-vm`).

### Focused Config Persistence & Dark/Light Mode Verification (`KZ-CFG-001` incl. Clean-Worktree Adversarial Hardening — All PASS)

All executed in an isolated clean `git worktree` checkout of the hardened `KZ-CFG-001` commit on `reskin` (zero contamination from unstaged working-tree edits):

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`203 passed, 0 failed`, including `bb.cli.smart_defaults_and_overrides` — previously failing on `324feba` due to 4 leaked font hunks in `styles.lua` — and expanded `bb.style.preserves_shell_state_dark_mode_across_style_palette_and_tui_cancel`)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`)
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `(cd kaze-shell && cargo fmt --all -- --check)` -> **PASS** (exit 0)
8. `(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)` -> **PASS** (exit 0; **`0` warnings**)
9. `(cd kaze-shell && cargo test --workspace --frozen)` -> **PASS** (**`1099 passed, 0 failed, 0 ignored`** across 87 suites — `+9` new persistence/reload tests over `25d930b`'s `1090`)
10. `(cd kaze-shell && cargo test -p kaze-ui --frozen)` -> **PASS** (`36 unit + 15 integration = 51 passed, 0 failed`)
11. `(cd kaze-shell && cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)` -> **PASS** (`3m 26s` clean build, `0` warnings)
12. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5M` (Disposable Arch KVM/VirGL Settings window, atomic overrides & PSS/memfd cleanup) -> **PASS** (`58s`; Settings close PSS `53823->54511 KiB` (**`+688 KiB`**), `memfd 0->0`, `2 atomic write(s)`, `config.toml: OK`; guest powered off cleanly)
13. `./tests/vm/verify-kaze-shell.sh --samples 0` (Disposable Arch KVM/VirGL Gates 2-7) -> **PASS** first-try (`1m 40s`; `PID=512`, `threads=4`, `virgl (Mesa Intel(R) Graphics (ADL GT2))`, `gpuSurfaces=['kaze-bar', 'kaze-wallpaper']`, `shmCommits=0`; Gate 3 `GPU swaps=+299` / `shmCommits=+0` / `p95Us=4562` / PSS `57880->57871 KiB` (**`-9 KiB`**) / post-idle CPU **`0.000%`**; Gate 4/5 PASS; Gate 6 stress PSS `57970->58018 KiB` (**`+48 KiB`**); Gate 7 GPU Lockscreen + QMP PAM unlock + 10x overlay PSS delta **`+53 KiB`**, `memfd=0->0`; Cold T0 not re-run in this focused round)
14. Dedicated live disposable Arch KVM persistence, pinned-`shell_mode`, multi-hop style, `dock-reload`, and zero-busy-spin probe -> **PASS** (`57s`; seeded `config.toml` with `mode = "light"` + `shell_mode = "dark"` -> booted cold -> verified `theme-mode-get=light` -> opened Theme Hub + injected QMP `ctrl d` + `esc` -> verified `theme-mode-get=dark`, `config-get theme.mode="dark"`, `~/.local/state/kaze-shell/settings.toml` contains `mode = "dark"` -> measured 10s post-toggle idle CPU = **`0.000%`** (`PID=516`, `dj=0`, `d_vcs=0`, zero busy-spin) -> ran `kaze-style omarchy-rail --no-reload` and multi-hop `swiss-grid -> tui-hacker -> omarchy-rail --no-reload`, verified `kaze-style --current --json` still reports `"mode": "dark"` -> persisted `dock-show`, restarted `kaze-shell.service`, verified `theme-mode-get=dark` & `dock.enabled=true` -> externally edited `settings.toml` `enabled = false` + ran `kaze-shell msg dock-reload`, verified `dock.enabled=false` immediately -> ran `theme-mode-set auto` (`dark`) + `theme-mode-toggle` (`light`), restarted `kaze-shell.service`, verified `theme-mode-get=light`; guest powered off cleanly)
15. Overlay hygiene: `CLEAN_VM_OVERLAYS` confirmed (zero leftover `/tmp/kaze-vm-*`, `/tmp/kaze-shell-vm.*`, or `/tmp/kaze-warm-vm`).

### Overnight Bug-Hunter Cycle 3 Verification (Incl. Adversarial Hardening — All PASS)

All executed locally from `/home/khoa/Projects/kaze-dots` on `reskin` after Cycle 3 fixes + adversarial review hardening (`KZ-RENDER-002`, `KZ-RENDER-003`, `KZ-CAPTURE-001`):

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`204 passed, 0 failed`)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`)
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `(cd kaze-shell && cargo fmt --all -- --check)` -> **PASS** (exit 0)
8. `(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)` -> **PASS** (exit 0; **`0` warnings**)
9. `(cd kaze-shell && cargo test --workspace --frozen)` -> **PASS** (**`1090 passed, 0 failed, 0 ignored`** across 87 suites — `+17` new Cycle 3 regression tests plus adversarial hardening assertions: `kaze-render` `65` unit + `9` integration, `kaze-capture` `20`, `kaze-shell-wayland` `14` unit + `42` wire)
10. `(cd kaze-shell && cargo test -p kaze-ui --frozen)` -> **PASS** (`36 unit + 15 integration = 51 passed, 0 failed`)
11. `(cd kaze-shell && cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)` -> **PASS** (`2m 03s`, `0` warnings)
12. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5M` (Disposable Arch KVM/VirGL Settings window, atomic overrides & PSS/memfd cleanup) -> **PASS** (`50s`; Settings close PSS `53987->54472 KiB` (**`+485 KiB`**), `memfd 0->0`, `2 atomic write(s)`, `config.toml: OK`; guest powered off cleanly)
13. `./tests/vm/verify-kaze-shell.sh --samples 0` (Disposable Arch KVM/VirGL Gates 2-7) -> **PASS** (`1m 52s`; `PID=520`, `threads=4`, `virgl (Mesa Intel(R) Graphics (ADL GT2))`, `gpuSurfaces=['kaze-bar', 'kaze-wallpaper']`, `shmCommits=0`; Gate 3 `GPU swaps=+311` / `shmCommits=+0` / `p95Us=3630` / PSS `57884->57866 KiB` (**`-18 KiB`**) / post-idle CPU `0.000%`; Gate 4/5 PASS including Wallpaper, GPU Toast/OSD, Dock, CC, Caffeine, Night Light, Clipboard, Launcher, Settings, dmenu, restart; Gate 6 GPU/SHM hot-reload + malformed config + stress PSS `57581->57605 KiB` (**`+24 KiB`**); Gate 7 GPU Lockscreen BlurRegion + QMP PAM unlock + 10x overlay PSS delta **`+179 KiB`**, `memfd=0->0`; Cold T0 was not re-run in Cycle 3 and is scheduled for Cycle 7 full re-certification)
14. Overlay hygiene: `CLEAN_VM_OVERLAYS` confirmed (zero leftover `/tmp/kaze-vm-*`, `/tmp/kaze-shell-vm.*`, or `/tmp/kaze-warm-vm`).

### Overnight Bug-Hunter Cycle 2 Verification (Incl. Adversarial Hardening — All PASS)

All executed locally from `/home/khoa/Projects/kaze-dots` on `reskin` after Cycle 2 fixes + adversarial hardening (`KZ-WL-007`, `KZ-WL-008`, `KZ-IDLE-001`, `KZ-COMP-001`):

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`202 passed, 0 failed`)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`) + verified `kaze-idle/src/wayland_native.c` is plain ASCII with zero comments
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `(cd kaze-shell && cargo fmt --all -- --check)` -> **PASS** (exit 0)
8. `(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)` -> **PASS** (exit 0; **`0` warnings**)
9. `(cd kaze-shell && cargo test --workspace --frozen)` -> **PASS** (**`1073 passed, 0 failed, 0 ignored`** across 87 suites — `+20` total new Cycle 2 regression tests across initial + hardening passes: `kaze-shell-wayland` `12` unit + `42` wire, `kaze-wayland` `47`, `kaze-idle` `8`, `kaze-compositors` `21`)
10. `(cd kaze-shell && cargo test -p kaze-ui --frozen)` -> **PASS** (`36 unit + 15 integration = 51 passed, 0 failed`)
11. `(cd kaze-shell && cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)` -> **PASS** (`1m 48s`, `0` warnings)
12. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5O` (Disposable Arch KVM/VirGL multi-compositor matrix) -> **PASS** (`55s`; Hyprland switcher PSS `57210->57642 KiB`, `memfd 0->0`; nested `niri`, `sway`, `labwc`, `mango`, and `scroll` fixture all PASS; guest powered off cleanly)
13. `./tests/vm/verify-kaze-shell.sh --samples 0` (Disposable Arch KVM/VirGL Gates 2-7) -> **PASS** (`1m 33s`; `PID=509`, `threads=5`, `virgl (Mesa Intel(R) Graphics (ADL GT2))`, `gpuSurfaces=['kaze-bar', 'kaze-wallpaper']`, `shmCommits=0`; Gate 3 `GPU swaps=+305` / `shmCommits=+0` / `p95Us=4245` / PSS `57840->57814 KiB` (`-26 KiB`) / post-idle CPU `0.000%`; Gate 4/5 PASS including Caffeine, Night Light, Clipboard, Launcher, Settings, restart; Gate 6 stress PSS `57921->57947 KiB` (`+26 KiB`); Gate 7 GPU Lockscreen BlurRegion + QMP PAM unlock + 10x overlay PSS delta `+5 KiB`, `memfd 0->0`; Cold T0 was not re-run in Cycle 2 and is scheduled for Cycle 7 full re-certification)
14. Overlay hygiene: `CLEAN_VM_OVERLAYS` confirmed (zero leftover `/tmp/kaze-vm-*`, `/tmp/kaze-shell-vm.*`, or `/tmp/kaze-warm-vm`).

### Overnight Bug-Hunter Cycle 1 Verification (All PASS)

All executed locally from `/home/khoa/Projects/kaze-dots` on `reskin` after baseline commit `7f28abb` + Cycle 1 fixes & hardening (`KZ-SEC-005`, `KZ-WL-006`, `KZ-FFI-001`):

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`202 passed, 0 failed`)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`)
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `(cd kaze-shell && cargo fmt --all -- --check)` -> **PASS** (exit 0)
8. `(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)` -> **PASS** (exit 0; **`0` warnings**)
9. `(cd kaze-shell && cargo test --workspace --frozen)` -> **PASS** (**`1053 passed, 0 failed, 0 ignored`** — `+14` new Cycle 1 + hardening regression tests)
10. `(cd kaze-shell && cargo test -p kaze-ui --frozen)` -> **PASS** (`36 unit + 15 integration = 51 passed, 0 failed`)
11. `(cd kaze-shell && cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)` -> **PASS** (`1m 39s`, `0` warnings)
12. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5N` (Disposable Arch KVM/VirGL plugin isolation + mock greetd QMP) -> **PASS** (`54868 KiB` PSS, `0644` greeter manifest, zero secret leakage, greetd wrong-password retry + session start + clean exit)
13. `./tests/vm/verify-kaze-shell.sh --samples 0` (Disposable Arch KVM/VirGL Gates 2-7) -> **PASS** (`threads=5`, `virgl`, `shmCommits=0`, Gate 3 `GPU swaps=+303` / `p95Us=3399` / `0.000%` post-idle CPU, Gate 4/5 PASS including Night Light gamma control, Gate 6 `+10 KiB`, Gate 7 QMP lock/unlock & 10x overlay `+36 KiB`, `memfd 0->0`; Cold T0 was verified at `56.39 MiB` / `0.00%` CPU / `0.05 CS/s` on baseline `7f28abb` and is scheduled for full re-certification in Cycle 7)
14. Overlay hygiene: `CLEAN_TMP` confirmed (zero leftover `/tmp/kaze-vm-*`, `/tmp/kaze-shell-vm.*`, or `/tmp/kaze-warm-vm`).

### Post-Milestone 5 Headless Verification (Baseline `7f28abb`, All PASS)

All executed locally from `/home/khoa/Projects/kaze-dots` on the exact final working tree:

1. `find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p` -> **PASS** (exit 0)
2. `lua tests/run.lua` -> **PASS** (`202 passed, 0 failed` — including all 18 installer/style tests after `scripts/apply.sh` `rmdir` -> `rm -rf` minimal-PATH fix)
3. `python3 -B -m unittest tests/vm/test_idle_sampler.py` -> **PASS** (`8 tests OK`)
4. `python3 -B tests/check_kds_chrome.py` -> **PASS** (exit 0 — confirms zero comments, plain ASCII, zero forbidden tokens across `kaze-shell/crates/**/*.rs`)
5. `find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n` -> **PASS** (exit 0)
6. `shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh` -> **PASS** (exit 0)
7. `./scripts/install-packages.sh --profile minimal --dry-run` & `--profile full --dry-run` -> **PASS** (exit 0)
8. `./scripts/install.sh --profile minimal --dry-run` & `--profile full --dry-run` -> **PASS** (exit 0)
9. `(cd kaze-shell && cargo fmt --all -- --check)` -> **PASS** (exit 0)
10. `(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)` -> **PASS** (exit 0; **`0` warnings**)
11. `(cd kaze-shell && cargo test --workspace --frozen)` -> **PASS** (**`1039 passed, 0 failed, 0 ignored`**, including `kaze-app` lib `175/175`, `private_bus.rs` `9/9`, `kaze-dbus` lib `15/15`, `kaze-ipc` `32/32`, `kaze-notification` `7/7` + `3/3`, `kaze-wayland` `40/40`, `kaze-theme` `51/51`, `kaze-render` `52/52` + `9/9`, `kaze-scripting` `18/18` + `1/1`, `kaze-ui` `51/51`, `wayland_presenter_tests.rs` `31/31`)
12. `(cd kaze-shell && cargo test -p kaze-ui --frozen)` -> **PASS** (`36 unit + 15 integration = 51 passed, 0 failed`)

### Post-Milestone 5 Live Disposable KVM/VirGL Verification

Release build `(cd kaze-shell && cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)` -> **PASS** (`1m 52s`, `0` warnings):

1. `./tests/vm/verify-kaze-shell.sh` (Cold T0 + Gates 1-7) -> **PASS** (exit 0; Cold T0 `56.39 MiB` PSS, `63.91 MiB` shell+session, `0.00%` CPU, `0.05 CS/s`, `4` threads, `0` portals, cold boot `12s`, GPU active, Gate 3 `p95Us=4889` / `-32 KiB` / `0.000%` post-idle, Gate 6 `+277 KiB`, Gate 7 QMP PAM lock/unlock + `+158 KiB`, `memfd 0->0`).
2. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5M` (Settings window close PSS + atomic writes + deep-links) -> **PASS** (exit 0; `53393->54073 KiB` / `+680 KiB`, `memfd 0->0`, 2 atomic writes, `config.toml` OK)
3. `./tests/vm/verify-kaze-shell.sh --samples 0 --stage 5O` (Hyprland switcher + nested Niri/Sway/Labwc/Mango/Scroll matrix) -> **PASS** (exit 0; Hyprland switcher `57021->57497 KiB` / `+476 KiB`, `memfd 0->0`; all 6 compositors PASS)
4. Live disposable Arch KVM guest probe of all 6 Milestone 5 fixes under real `systemd --user` + `polkit.service` + Hyprland + `wl-copy` -> **PASS** (`POLKIT_JOURNAL_CLEAN`, `clipboard-copy "hello-self-owned"` -> `clipboard-text` in `17ms`, `wl-copy --type image/png` -> empty `clipboard-text`, `wl-copy "external-Tập trung"` -> exact UTF-8, `70,000`-byte `clipboard-copy` -> `error: IPC command too large` with zero `ECONNRESET`, `timer start 5m "Tập trung"` & `"It's Focus Time"` & conflict rejection, `color-scheme-set custom Kaze-Everforest`, and 60 PNG + 80 notification churn `+683 KiB`, `memfd=0`).
5. Stages 5L and 5N: Previously verified PASS on Milestone 4; not re-run in Milestone 5.
6. Overlay hygiene: zero leftover `/tmp/kaze-vm-*`, `/tmp/kaze-shell-vm.*`, or `/tmp/kaze-warm-vm` directories and `require_vm_off` confirmed after all runs.

### Tests Not Executed & Reasons

- Post-Milestone-5 bare-metal re-soak (confirming live `PolkitAgent` registration under `systemd --user` + `polkitd`, bounded PSS under real 1,000+ PNG clipboard & 2,200+ notification churn, and visual custom-palette hover appearance), multi-hour / 72-hour continuous soak, and 14-day real daily-driver usage: Host-safety boundary / owner-controlled.
- Physical bare-metal multi-monitor hotplug, mixed fractional DPI (125%/150%/175%/200%), real `fprintd`/hardware `polkitd`/Wi-Fi/BlueZ/UPower/backlight/suspend-resume: Blocked by host-safety rules (never disrupt live host session or hardware) and VM virtualization boundaries.
- Stages 5L and 5N on the Milestone 5 binary (unchanged wallpaper/plugin subsystems; passed in Milestone 4).
- Live interactive eyedropper/region/annotate pixel capture inside KVM (unit/subprocess verified, not a live compositor screenshot stage).
- `cargo-audit`, `cargo-deny`, `cargo-geiger`: Tools not installed on host.

## H. Daily-Driver Readiness

### Release Gates

1. Zero open P0 security/protocol/disconnect/agent-registration defects (`KZ-SEC-001`, `KZ-WL-001`, `KZ-SEC-002`, `KZ-SEC-003`, `KZ-SVC-002`, `KZ-SEC-004`) -> **MET** (all fixed and verified, including `systemd --user` `PolkitAgent` `User.Display`/`unix-user` resolution)
2. Zero open P1 lifecycle/renderer/IPC/D-Bus-recovery/memory-reclamation/hook-timeout/capture-flake/theme defects (`KZ-UI-001`, `KZ-WL-002`, `KZ-RENDER-001`, `KZ-WL-003`, `KZ-IPC-001`, `KZ-SVC-001`, `KZ-PERF-001`, `KZ-WL-004`, `KZ-HOOK-001`, `KZ-WL-005`, `KZ-IPC-002`, `KZ-IPC-003`, `KZ-PERF-002`, `KZ-UI-002`) -> **MET**
3. Milestone 4 build hygiene & non-blocking capture hardening (`KZ-BUILD-001`, `KZ-ARCH-001`) -> **MET** (`0` clippy/rustc warnings, zero main-loop capture sleeps/blocking `grim`)
4. Gate 1 + Rust workspace gates green with regression tests (`1233` workspace tests, `62` `kaze-ui` tests, `209` clean-worktree Lua tests, `0` warnings, `check_kds_chrome.py`) -> **MET**
5. Disposable Arch KVM/VirGL VM verification (`verify-kaze-shell.sh` FULL Cold T0 `56.72 MiB` PSS / `64.27 MiB` shell+session / `0.02%` CPU / `0.07 CS/s` / `4` threads / `0` portals + Gates 1-7 + ALL FOUR stages 5L/5M/5N/5O certified on `cf93c59`, plus Cycle 1-6 per-cycle KVM runs and `KZ-CFG-001` live persistence probe) -> **MET** (zero leftover overlays)
6. Post-Milestone-5 bare-metal re-soak, dirty sibling-file P0 lockscreen follow-ups (`mod.rs`/`input.rs`/`application_ipc.rs`), hardware daemons & owner multi-day soak -> **PENDING (owner-controlled / concurrent sibling edits)**

### Confirmed Capabilities (Headless + Live KVM/VirGL Evidence)

- Cold 1920x1080 Arch KVM/VirGL session on `cf93c59` boots cleanly in `10s`, runs strictly on GPU (`virgl`, `0` SHM commits), sits at `56.72 MiB` PSS (`64.27 MiB` shell+session), `0.02%` CPU, `0.07 CS/s`, `4` threads, and `0` early portals.
- Idle memory reclamation (`KZ-PERF-001` font mmap unsharing + `KZ-PERF-002` `NotificationManager::events` drain/cap, base64 clipboard persistence, `4 MiB` clipboard cap, on-demand 128x128 zero-copy thumbnails, narrowed `idle_trim_needed` triggers, `trim_idle_state()`, and `libc::malloc_trim(0)`) keeps Stage 5M Settings close delta at `+397 KiB` (`<= +1536 KiB`, `memfd 0->0`), Gate 3 animation delta at `-72 KiB` (`p95Us=2703`, `0.000%` post-idle), Stage 5L 10-cycle wallpaper delta at `+12 KiB` (`0.000%` idle), Gate 6 10x hotplug at `+26 KiB`, Gate 7 10x overlay delta at `+398 KiB` (`memfd 0->0`), Stage 5N plugin fault isolation at `54956 KiB`, and Stage 5O all-6-compositors at `+429 KiB`.
- Custom v2 palettes without explicit `hover`/`on_hover` keys (including all 8 bundled `Kaze-*.json` palettes such as `Kaze-Everforest.json`) derive non-black `hover` from `tertiary` (or `surface_container_high`) with `>= 4.5:1` readable `on_hover` and parse flat `"terminal"` ANSI keys (`KZ-UI-002`), while `KZ-CFG-001` persists dark/light mode, pinned `shell_mode`, dock visibility, JSON array/object overrides, and wallpaper fill-mode/favorites cleanly across restarts and `kaze-style` transitions with `0.000%` post-toggle idle CPU.
- Fail-closed `ext_session_lock_v1` lifecycle (`Drop`, `Finished`, live QMP PAM unlock, generation-guarded auth, locked-state D-Bus prompt/IPC/action/panel/tray/bar rejection, unconditional `begin_lock()` prompt cancellation) and volatile-zeroized bounded password buffers (`SecretString`, `SecureBuffer`, `Zeroizing<String>`, `kaze-ui` `TextInput`/`InputLayout`/`Widget`, `CcNetworkPrompt`, revealed lockscreen/network render paths) are verified across unit, wire-level, and live VM tests.
- All system-bus agents (`PolkitAgent` now handling `systemd --user` `org.freedesktop.login1.NoSessionForPID` -> `User.Display` -> `unix-user` fallback per `KZ-SEC-004`, `NetworkSecretAgent`, `BluetoothAgent`, `IwdSecretAgent`), power services (`UPower`, `PowerProfiles`, `logind`), and session services (`Notifications`, `StatusNotifierWatcher`, `ScreenSaver`, `MPRIS`) recover event-driven across individual daemon restarts AND full session/system D-Bus socket drops with bounded exponential backoff, concurrent SNI/MPRIS starvation isolation, zero idle polling, and zero duplicate listeners/registrations.
- IPC, CLI, theming, launcher, Luau scripting, PipeWire, calendar, Lua modules, and shell scripts are hardened across Cycles 1-7A (`1233` Rust workspace tests, `62` `kaze-ui` tests, `209` clean-worktree Lua tests, `0` warnings).
- Multi-compositor support (Hyprland, Niri, Sway, Labwc, Mango, Scroll) with synchronized/retried switcher preview capture (`KZ-WL-004`), atomic `scripts/apply.sh` symlinks (minimal-PATH safe), Settings window + atomic writes, hotplug/reload stress, and malformed-config LKG recovery all pass in live KVM overlays.

### Remaining Blockers & Honest Assessment

Kaze Shell has cleared every confirmed P0, P1, Milestone 4 P2, Milestone 5 post-54m-soak defect, `KZ-CFG-001`, and Overnight Bug-Hunter Cycles 1–7A clean-scope defect (`KZ-SEC-005`, `KZ-WL-006`, `KZ-FFI-001`, `KZ-WL-007`, `KZ-WL-008`, `KZ-IDLE-001`, `KZ-COMP-001`, `KZ-RENDER-002`, `KZ-RENDER-003`, `KZ-CAPTURE-001`, `KZ-CFG-001`, `KZ-PW-001`, `KZ-CAL-001`, `KZ-NOTIF-001`, `KZ-CLIP-001`, `KZ-SVC-003`, `KZ-IPC-004`, `KZ-CLI-001`, `KZ-CFG-002`, `KZ-THEME-001`, `KZ-LAUNCH-001`, `KZ-SCRIPT-001`, `KZ-CORE-001`, `KZ-UI-003`, `KZ-BAR-001`, `KZ-SESSION-001`, `KZ-PANEL-001`, `KZ-GUI-001`, `KZ-DOTS-001`) and passes **all** headless CI checks (`0` warnings, **`1233`** Rust workspace tests, **`62`** `kaze-ui`, **`209`** clean-worktree Lua tests) and **FULL disposable Arch KVM/VirGL certification** at `cf93c59` (Cold T0 `56.72 MiB` PSS / `64.27 MiB` shell+session / `0.02%` CPU / `0.07 CS/s` / `4` threads / `0` portals + Gates 1–7 + ALL FOUR stages 5L/5M/5N/5O PASS), making it **ready for cautious owner-controlled personal validation on Hyprland with Noctalia retained as fallback**, while **not yet certified final real-world daily-driver complete** until:
1. The 3 READ-ONLY P0 lockscreen follow-ups in dirty sibling files (`mod.rs`, `input.rs`, `application_ipc.rs`), the dirty-file `wayland_loop.rs:666` OSD expiry timeout race, and `shell_gui_tests.rs:68` `XDG_CONFIG_HOME` isolation are resolved once the concurrent sibling edits land;
2. Owner-controlled bare-metal re-validation (confirming live `PolkitAgent` registration under `systemd --user` + `polkitd`, live PSS boundedness under heavy PNG clipboard & notification churn, visual non-black hover & dark-mode persistence on host, plus AMD/Intel/NVIDIA drivers, physical multi-monitor hotplug, mixed fractional DPI, real `fprintd`/Wi-Fi/BlueZ/`upowerd`/suspend-resume, live capture, and multi-day soak) is completed; and
3. Non-blocking deferred items (auxiliary Wayland auto-reconnection after aux-only disconnect, Gate 3 clock-phase sensitivity after cold `ExactTextEngine::trim_idle()`, further `wayland_loop.rs` modularity splits only when motivated by future changes, and optional `// SAFETY:` policy decision `KZ-POLICY-001`) are evaluated by the owner.
