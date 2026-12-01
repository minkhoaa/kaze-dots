# Rust shell

## Architecture and invariants

- Inherit [workspace lints](Cargo.toml), including `deny(clippy::unwrap_used)`.
  Return errors at config and protocol boundaries; a failed reload must leave the active config intact.
- Enforce a one-way crate DAG: `kaze-ext-*` -> `kaze-ui` (`default-features = false`) -> `kaze-core`.
  Only `kaze-cli`, `kaze-lock` and `kaze-greeter` enable `kaze-ui/backend`.
  Extensions return `SurfaceSpec`, dirty flags and actions; the daemon executes actions and `kaze-ui` owns Wayland objects.
- Drive Wayland, IPC, compositor streams, timers, shared filesystem watcher and system-service channels from the single [`calloop` loop](crates/kaze-cli/src/daemon.rs).
  Never poll; on stream EOF, clear native state, fall back to Wayland protocols and reconnect with backoff.
- Keep [compositor integration](crates/kaze-wm/src/lib.rs) behind `CompositorBackend` and typed `WmAction`s; keep compositor-specific commands out of extensions.
- Keep the [IPC listener](crates/kaze-ipc/src/lib.rs) non-blocking and frames size-limited; defer responders when waiting for user input.
- Render in software into `wl_shm` only; never link GTK, Qt, EGL or wgpu.
  Build chrome with display-free [KDS primitives](crates/kaze-ui/src/primitives.rs), [design tokens](crates/kaze-core/src/design.rs) and embedded Material Symbols (no icon fonts, emoji or network fetches).
  Keep built-in labels plain ASCII English in [`en.tsv`](crates/kaze-core/locales/en.tsv).
- Keep one `SlotPool` per managed surface in [`backend.rs`](crates/kaze-ui/src/backend.rs); keep layout and hit-testing logical and buffers/damage in physical pixels.
  Drive animations with frame callbacks and stop requesting frames at rest.
- On close, hide or output removal, stop the frame clock, clear input references, drop surface and `SlotPool` (reclaiming memfds), release lazy rich-text state when unused, and trim scratch/glibc pages.
  Never attach wallpaper, Island, dock or corner surfaces to `kaze-share`.
- Before launching [`lock-worker`](crates/kaze-lock/src/lib.rs), release shell keyboard layers on the compositor and run it in its own transient systemd scope so daemon restarts cannot reap an active `ext_session_lock_v1` lock.
- Persist GUI and CLI config edits only through the [validated overlay transaction](crates/kaze-core/src/config/settings.rs); never write `config.toml`.
  Serialize template application and hooks off the UI loop.
- Run [Luau plugins](crates/kaze-plugin-rt/src/lib.rs) in one demand-started worker with bounded channels and explicit capability grants; faults or disable must release all timers, requests and views without disrupting the daemon.
- Keep `greeter` isolated to greetd and public [`greeter-sync`](crates/kaze-greeter/src/sync.rs) bundles; never read private session state or run sync with elevated privileges.

## Headless checks

Run from `kaze-shell/` with the [pinned toolchain](rust-toolchain.toml) and committed [lockfile](Cargo.lock) (`--frozen`; never regenerate `Cargo.lock` to make lint pass):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --frozen -- -D warnings
cargo test --workspace --frozen
cargo test -p kaze-ui --no-default-features --frozen
```

For warm renderer timing (not Wayland presentation or VM idle budgets), run:

```sh
cargo test --release -p kaze-cli --test render_budget --frozen -- --ignored --nocapture
```
