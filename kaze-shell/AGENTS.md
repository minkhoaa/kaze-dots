# Rust shell

## Architecture and invariants

- Inherit [workspace lints](Cargo.toml), including `deny(clippy::unwrap_used)`.
  Return errors at config and protocol boundaries; a failed reload must leave the active config intact.
- Core workspace layout: `kaze-core` -> `kaze-render` -> `kaze-ui` -> `kaze-shell-{bar,panels,session,wayland}` -> `kaze-app`.
  Binaries produced: `kaze-shell` (daemon + CLI + IPC client), `kaze-dmenu`, `kaze-pam-helper`.
- Render `PaintScene` directly to GPU via dynamically loaded EGL + OpenGL ES (`wl_egl_window`) when enabled, keeping software `wl_shm` rendering (`tiny-skia` and `cosmic-text`) as the mandatory fallback; never link GTK, Qt or wgpu.
- Keep the idle event loop in [shell_gui.rs](crates/kaze-app/src/shell_gui.rs) strictly event-driven.
  Drive animations in [motion.rs](crates/kaze-app/src/motion.rs) with Material 3 Expressive curves and `wl_surface::frame` callbacks only while active; stop requesting frames immediately at rest so idle CPU and context switches stay near zero.
- Use `KAZE_SHELL_ASSET_DIR` (falling back to `~/.local/share/kaze-shell` and `/usr/share/kaze-shell`) for bundled templates, translations, and icons.
- Support both native `kaze-shell msg ...` commands (including `vm-status`, `panel-toggle vm`, and `/vm` launcher provider) and `kaze-dots` CLI compatibility aliases (`kaze-shell daemon`, `kaze-shell capture`, `kaze-shell doctor`, `launcher-toggle`, `cc-toggle`, `lock`, `dnd-*`, `reload`, `switcher-open`) via [cli_dispatch.rs](crates/kaze-app/src/cli_dispatch.rs).

## Headless checks

Run from `kaze-shell/` with the [pinned toolchain](rust-toolchain.toml) and committed [lockfile](Cargo.lock) (`--frozen` in CI, `--offline` locally):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --frozen -- -D warnings
cargo test --workspace --frozen
cargo test -p kaze-ui --frozen
```
