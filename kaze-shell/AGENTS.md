# Rust shell

## Architecture and invariants

- Inherit [workspace lints](Cargo.toml), including `deny(clippy::unwrap_used)`.
  Return errors at config and protocol boundaries; a failed reload must leave the active config intact.
- Core workspace layout: `kaze-core` -> `kaze-render` -> `kaze-ui` -> `kaze-shell-{bar,panels,session,wayland}` -> `kaze-app`.
  Binaries produced: `kaze-shell` (daemon + CLI + IPC client), `kaze-dmenu`, `kaze-pam-helper`.
- Render `PaintScene` directly to GPU via dynamically loaded EGL + OpenGL ES (`wl_egl_window`) when enabled, keeping software `wl_shm` rendering (`tiny-skia` and `cosmic-text`) as the mandatory fallback; never link GTK, Qt or wgpu.
- Keep the idle event loop in [shell_gui/wayland_loop.rs](crates/kaze-app/src/shell_gui/wayland_loop.rs) (and core state in [shell_gui/mod.rs](crates/kaze-app/src/shell_gui/mod.rs)) strictly event-driven.
  Run async D-Bus services on the single shared `current_thread` Tokio runtime (`kaze-async`) and shared Session/System `zbus` connections in [live_runtime.rs](crates/kaze-app/src/live_runtime.rs) so idle thread count stays `<= 7`.
  Drive animations in [motion.rs](crates/kaze-app/src/motion.rs) with Material 3 Expressive curves and `wl_surface::frame` callbacks only while active; stop requesting frames immediately at rest so idle CPU and context switches stay near zero.
- Use `KAZE_SHELL_ASSET_DIR` (falling back to `~/.local/share/kaze-shell` and `/usr/share/kaze-shell`) for bundled templates, translations, and icons. Built-in templates live-theme `hyprland`, `foot`, `gtk3`, `gtk4`, `btop`, `zathura`, `imv`, and optional `firefox` (`firefox-theme` / `firefox-native-host`).
- Support both native `kaze-shell msg ...` commands (including `layout-next`/`layout-set`/`layout-status`/`bar-peek` persisted in `$XDG_STATE_HOME/kaze/layout-state.toml`, `timer`, `island-activity`/`island-clear` + opt-in `island.absorb_osd`, `clipboard-pause`, `vm-status`, `panel-toggle vm`, `/p`/`/clip`/`/k`/`/theme`/`/ssh`/`/kill`/`/svc`/`/vm` launcher providers + `=` dev utils) and `kaze-dots` CLI compatibility aliases (`kaze-shell daemon`, `kaze-shell capture`, `kaze-shell doctor`, `launcher-toggle`, `cc-toggle`, `lock`, `dnd-*`, `reload`, `switcher-open`) via [cli_dispatch.rs](crates/kaze-app/src/cli_dispatch.rs).
- Enforce `KAZE_HOOK_DEPTH < 3` recursion guard and `6s` process-group timeout reaping for `[hooks]` (`on_dnd_change`, `on_layout_change`, etc.), keep `kaze-pin` and `kaze-submap` strictly transient on demand, and keep opt-in reference Luau plugins (`plugin_api = 60`) in `examples/plugins/` validated by `kaze-scripting` `plugin_lint`.

## Headless checks

Run from `kaze-shell/` with the [pinned toolchain](rust-toolchain.toml) and committed [lockfile](Cargo.lock) (`--frozen` in CI, `--offline` locally):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --frozen -- -D warnings
cargo test --workspace --frozen
cargo test -p kaze-ui --frozen
```
