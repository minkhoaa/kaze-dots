# Rust shell

## Architecture and invariants

- Inherit [workspace lints](Cargo.toml), including `deny(clippy::unwrap_used)`.
  Return errors at config and protocol boundaries; a failed reload must leave the active config intact.
- Core workspace layout: `kaze-core` -> `kaze-render` -> `kaze-ui` -> `kaze-shell-{bar,panels,session,wayland}` -> `kaze-app`.
  Binaries produced: `kaze-shell` (daemon + CLI + IPC client), `kaze-dmenu`, `kaze-pam-helper`.
- Render `PaintScene` directly to GPU via dynamically loaded EGL + OpenGL ES (`wl_egl_window`) when enabled, keeping software `wl_shm` rendering (`tiny-skia` and `cosmic-text`) as the mandatory fallback; never link GTK, Qt or wgpu.
- Keep the idle event loop in [shell_gui/wayland_loop.rs](crates/kaze-app/src/shell_gui/wayland_loop.rs) (with modular `shell_gui/` submodules: [mod.rs](crates/kaze-app/src/shell_gui/mod.rs), [bar_dock.rs](crates/kaze-app/src/shell_gui/bar_dock.rs), [bar_dock_input.rs](crates/kaze-app/src/shell_gui/bar_dock_input.rs), [capture.rs](crates/kaze-app/src/shell_gui/capture.rs), [capture_overlays.rs](crates/kaze-app/src/shell_gui/capture_overlays.rs), [hubs.rs](crates/kaze-app/src/shell_gui/hubs.rs), [panel_escape.rs](crates/kaze-app/src/shell_gui/panel_escape.rs), [system_helpers.rs](crates/kaze-app/src/shell_gui/system_helpers.rs), [timer_notifications.rs](crates/kaze-app/src/shell_gui/timer_notifications.rs), and [tray_menu_input.rs](crates/kaze-app/src/shell_gui/tray_menu_input.rs)) strictly event-driven; route all panel dismissals through unified `close_active_panel_with_cleanup` in [panel_escape.rs](crates/kaze-app/src/shell_gui/panel_escape.rs) so in-flight D-Bus prompts, session countdowns, overlays, and file dialogs never linger.
  Run async D-Bus services on the single shared `current_thread` Tokio runtime (`kaze-async`) and shared Session/System `zbus` connections in [live_runtime.rs](crates/kaze-app/src/live_runtime.rs) so idle thread count stays `<= 7`.
  Drive animations in [motion.rs](crates/kaze-app/src/motion.rs) with Material 3 Expressive curves and `wl_surface::frame` callbacks only while active; stop requesting frames immediately at rest so idle CPU and context switches stay near zero.
- Use `KAZE_SHELL_ASSET_DIR` (falling back to `~/.local/share/kaze-shell` and `/usr/share/kaze-shell`) for bundled templates, translations, and icons. Built-in templates live-theme `hyprland`, `foot`, `gtk3`, `gtk4`, `btop`, `zathura`, `imv`, and optional `firefox` (`firefox-theme` / `firefox-native-host`).
- Support both native `kaze-shell msg ...` commands (including `layout-next`/`layout-set`/`layout-status`/`bar-peek` persisted in `$XDG_STATE_HOME/kaze/layout-state.toml`, `timer`, `island-activity`/`island-clear` + opt-in `island.absorb_osd`, `clipboard-pause`, `clipboard-search`, `vm-status`, `panel-toggle vm`, `/p`/`/pan` (complete 16-panel `PanelCatalog::BUILTIN`)/`/clip`/`/k`/`/theme`/`/ssh`/`/kill`/`/svc`/`/vm` launcher providers + expanded `=` dev utils) and `kaze-dots` CLI compatibility aliases (`kaze-shell daemon`, `kaze-shell capture [--help]`, `kaze-shell doctor [--offline] [--json]`, `kaze-shell storage-key-init [--path <file>] [--from-keyring]`, `kaze-dmenu [--prompt TEXT] [--timeout SECS]`, `launcher-toggle`, `cc-toggle`, `overview-toggle`, `keybinds-toggle`, `calendar-toggle`, `theme-hub-toggle`, `vm-hub-toggle`, `wallpaper-toggle`, `lock`, `dnd-*`, `reload`, `switcher-open`) via [cli_dispatch.rs](crates/kaze-app/src/cli_dispatch.rs).
- Keep multi-monitor bar `workspaces` `only_monitor` scoping synced per output, bound IPC/event streams (`kaze-ipc` 4 MiB response cap, exact `MAX_COMMAND_BYTES`, symlink/UID-safe runtime dir fallback; 256 KiB compositor/session event-stream caps), harden native `greeter` (bounded greetd auth rounds/timeouts, volatile secret scrub, exact minute-boundary wakeups), and keep theme `HookRunner` panic-safe with `30s` process-group timeouts and null stdin.
- Keep the interactive capture pipeline (`ScreenshotRegionOverlay` direct `ANNOTATE`/`PIN`/`OCR`/`QR` + 1px/10px keyboard nudge/resize, 2-tier Annotation Studio, and transient `kaze-pin` toolbar/OCR/atomic PNG save) non-blocking on background worker threads, enforce `KAZE_HOOK_DEPTH < 3` recursion guard and `6s` process-group timeout reaping for `[hooks]` (`on_dnd_change`, `on_layout_change`, etc.), keep `kaze-pin` and `kaze-submap` strictly transient on demand, and keep opt-in reference Luau plugins (`plugin_api = 60`) in `examples/plugins/` validated by `kaze-scripting` `plugin_lint`.

## History and inspection contracts

- [Clipboard retention](crates/kaze-wayland/src/shell_wl/clipboard_service.rs) gates restoration, saves and archive capture. Pins do not consume unpinned budgets. [Archive records](crates/kaze-app/src/clipboard_archive.rs) are bounded by `6 * MAX_CLIPBOARD_TEXT_BYTES + 1024` including the newline; `MAX_SEARCH_RESPONSE_BYTES` is 1 MiB including metadata. Archive searches wake deferred IPC on completion.
- [Encrypted history](crates/kaze-app/src/application_services.rs) requires a successful load or confirmed absence for the active storage key generation before writing. Retry failed saves from the authoritative in-memory snapshot. [NotificationManager](crates/kaze-notification/src/notification_manager.rs) owns notification history, including deletion and retention.
- [Inspection commands](crates/kaze-app/src/cli_dispatch.rs) use `ConfigService::new_readonly`. Credential-redacted exports require readable manifests for configured plugin settings and widgets, even when disabled.

## Headless checks

Run from `kaze-shell/` with the [pinned toolchain](rust-toolchain.toml) and committed [lockfile](Cargo.lock) (`--frozen` in CI, `--offline` locally):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --frozen -- -D warnings
cargo test --workspace --frozen
cargo test -p kaze-ui --frozen
```
