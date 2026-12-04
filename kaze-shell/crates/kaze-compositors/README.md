# Kaze Shell compositor backends

The 85 upstream C++ files correspond to 45 implementation and interface stems. Each stem has a Rust module in `src/`; paired headers and implementations share a module. The upstream snapshot has no River backend. `hyprland_window_backend.rs` separates Hyprland window actions from workspace state.

- `compositor_platform::Platform` combines compositor detection, event streams, asynchronous snapshot requests, workspace state, and subscriptions. The caller adds its file descriptors and deadline to the existing event loop. Idle connected backends do not poll for snapshots.
- `wayland_workspaces::WaylandWorkspaces` holds ext-workspace, dwl and KWin desktop protocol state and exposes activation requests for the caller to execute. Labwc workspace tracking consumes foreign toplevel snapshots supplied by the caller.
- `hyprland_toplevel_mapping::MappingManager` drives the exact ext/wlr mapping request opcodes and consumes mapping handle events. Its `MappingWire` adapter must use the caller's existing Wayland object table. The two foreign handle types have independent identities; neither app IDs nor titles are used to map them.
- `kde::kwin_active_window::ScriptSession` implements the script lifecycle against a caller-supplied `ScriptingBus`. `ActiveWindow` consumes the corresponding notification method arguments.

The crate does not register a Wayland queue, export a concrete KWin D-Bus object, or integrate the platform with a running shell. The upstream shell-level platform facade includes Wayland surface/input operations and session exit fallbacks that are not provided by this crate.

Run `cargo test -p kaze-compositors --offline` from the Rust workspace to exercise the models and wire framing with synthetic events and disposable Unix sockets. No tests require a display, compositor, or session bus.
