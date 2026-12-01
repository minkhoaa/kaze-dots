# Rust shell

## Daemon and IPC

- Inherit the [workspace lints](Cargo.toml), including `deny(clippy::unwrap_used)`.
  Return errors at config and protocol boundaries; a bad reload must leave the active config in use.
- Register Wayland, socket readiness, timers and channels on the daemon's single
  [`calloop` loop](crates/kaze-cli/src/daemon.rs). Reuse the shared filesystem watcher and system-service channel.
- Keep [compositor integration](crates/kaze-wm/src/lib.rs) behind `CompositorBackend` and typed `WmAction`s.
  Reflect available operations in `inspect`; keep compositor-specific commands out of extensions.
- Register non-blocking compositor streams on `calloop`. On EOF, clear native state and fall back to
  available Wayland protocols; reconnect with backoff and a fresh snapshot, never polling for state.
- Prefer `ext-workspace-v1` and wlroots foreign toplevel when available. Preserve Hyprland's native
  workspace/address IDs and geometry for display/sharing, and Sway/Scroll's native window IDs for
  typed IPC actions. See the [backend matrix](../docs/kaze-shell-compositors.md).
- Keep the [IPC listener](crates/kaze-ipc/src/lib.rs) non-blocking and frames size-limited.
  Bound synchronous reads/writes; defer the responder when waiting for user input, as `dmenu` does.
- Keep framing independent of command behavior. Test wire changes at both ends with a private socket.
- Have [extensions](crates/kaze-core/src/extension.rs) return surface specs and dirty flags and request actions;
  let the daemon execute actions and the UI own Wayland objects. Keep layout tests display-free.
- The idle extension removes Wayland idle notifications while inhibited and rearms them on release.
  Audio inhibition combines running native PipeWire playback with uncorked Pulse sink inputs.
  If present, `idle.lock_secs` overrides both AC and battery lock stages (`0` disables the lock stage).
- Before launching the independent lock worker, release the shell's keyboard layers on the compositor.
  Launch the worker in its own transient scope under systemd so the daemon unit cannot reap it.
  The worker reports `ext_session_lock_v1.locked` and closes its control stream for writing after
  the compositor's unlock roundtrip. `SIGCHLD` is the exit fallback. Canvas edit IPC racing resume
  waits at most one second for both resume and unlock; a new sleep or explicit close cancels the request.
  For the daemon, `lockscreen.background_color = "auto"` selects KDS `bg.base` when there is no wallpaper.
  Explicit hex values remain solid background overrides.
- Power capabilities are refreshed off the UI loop only at startup and while the session menu is open.
  Polkit queues requests in the service coordinator; cancel only that request's socket or owned child.
  The system authority receives its response from the privileged helper. An explicit local
  `DBUS_SYSTEM_BUS_ADDRESS` with a same-UID non-root authority (or a root authority on the agent's
  own Unix bus socket) uses a short-lived PAM worker for the agent's UID only, and sends Response2
  on that bus after the worker exits successfully using the lock's PAM stack (`kaze-shell`, fallback
  `login`). Only acknowledge BeginAuthentication after the authority acknowledges Response2.
  An untrusted custom bus never falls back to the system helper. Requests with no usable identity
  can be cancelled in the modal. The protocol test uses a private `dbus-daemon` and a simulated PAM worker.
  Audio reconnects via connection errors, bounded backoff and shared socket notifications. A recovered
  native PipeWire registry and later sink additions trigger fresh Pulse subscriptions. If the advertised
  default is temporarily missing, try Pulse's default alias, then a sole sink. Keep the last known
  volume for the same sink across reconnects so a change in the recovered snapshot can trigger the OSD.
  Publish a changed default-sink sample before waiting for the remaining Pulse lists; notifications
  seen during a tagged request keep the snapshot dirty for the next read.
- [Weather](crates/kaze-sys/src/weather.rs) and [calendar](crates/kaze-sys/src/calendar.rs) use the
  existing system-service runtime. Calendar source lists enable it unless `[calendar].enabled` is
  explicitly false. Optional `ca_cert`, `client_cert` and `client_key` configure verified TLS for
  HTTPS feeds without caching credentials or forwarding the client identity via redirects.
  `reload` and opening the Calendar tab refresh configured sources without replacing in-flight requests. Offline mode cancels remote jobs but keeps vdir updates on the shared filesystem
  watcher and a single next-reminder timer feeding the internal notification center. [Screen Time](crates/kaze-sys/src/screentime.rs) measures
  monotonic focus deltas; take snapshots on events or `inspect`, not a polling timer.

## Rendering and lifetime

- Render in software into `wl_shm`; do not link GTK, Qt, EGL or wgpu into the shell.
- Keep a `SlotPool` per managed surface in the [UI backend](crates/kaze-ui/src/backend.rs).
  Keep layout and hit testing in logical coordinates; scale buffer dimensions and damage in pixels.
- Draw configured, dirty surfaces. Drive animation with frame callbacks and stop requesting frames at rest.
  Use the unit/effect springs in [`anim.rs`](crates/kaze-core/src/anim.rs) for normalized values and spatial springs for pixels.
  The [Wayland backend](crates/kaze-ui/src/backend.rs) owns layer overlay presence, while extensions close logical state immediately.
  A closing overlay releases keyboard, pointer and IME before fading. The daemon schedules one deadline
  for blocked frame callbacks; compositor teardown, lock handoff, authentication prompts and committing
  the switcher bypass visual retention. Keep raster transforms and pointer hit coordinates in sync.
  Set `accessibility.reduced_motion = true` to open backend popups at their final geometry and close
  them immediately.
  The lock shake starts on PAM rejection, before any PAM retry delay has elapsed, and uses a bounded
  timer because compositors can withhold session-lock frame callbacks.
- Paint directly into the SHM slot and convert to Wayland channel order in place. On close or output
  removal, stop the frame clock, clear input references, drop the surface and pool, release the lazy
  rich-text engine when no rich-text surface stays mapped, and trim renderer scratch and free glibc
  pages. Keep base font mappings reusable. Check retained PSS after repeated popup or hotplug cycles,
  not just after the first draw.
- Build shell chrome with the display-free [KDS primitives](crates/kaze-ui/src/primitives.rs) and
  [design tokens](crates/kaze-core/src/design.rs). Extensions inherit `kaze-ui` with default features
  disabled. CLI, Lock and Greeter explicitly enable `backend`. Keep baseline text ASCII fast and numbers tabular. Rich text stays
  lazy, with bounded shaped-layout and glyph caches. [Material Symbols](crates/kaze-ui/src/icons.rs)
  are embedded and parsed on demand, not loaded via icon fonts or the network.
- Keep bar and panel shells below tonal cards in both modes. Apply Island glass only to
  compositor-blurred layers and use opaque chrome for high contrast, embedded panels and
  authentication. Read Hyprland blur state on connection, preset changes and config reloads.
  Floating and notch Island chrome share elevation, opacity and one-device-pixel borders.
  [Elevation and color tokens](crates/kaze-core/src/design/metrics.rs) ·
  [Frame primitives](crates/kaze-ui/src/primitives.rs)
- [Capture](crates/kaze-ext-capture/src/lib.rs) uses Wayland output geometry and native clipboard actions.
  Normalize SHM row order and transform at the UI boundary. Use the panel mode to recognize exact
  already-upright quarter turns; use fresh Hyprland transform and scale when available.
  Full capture stitches physical outputs only; annotation edits source pixels, not layer coordinates.
  Region capture reuses opaque frozen pixels for its preview and drops both on cancellation; cancelled
  in-flight batches release their SHM buffers before trimming.
  Screencopy never requests cursor compositing. On Hyprland the picker first hides the software cursor
  on a transparent layer, then maps the visible picker and samples the frozen frame, not its loupe.

## Bars, overlays and input

- `[widget.<id>]` defines a named instance; `inspect.widget_instances` lists those IDs.
  Explicit `[[bar.bars]]` instances keep their own edges and slots across layout presets; slot aliases
  (`widgets_left`, `widgets_center`, `widgets_right`) normalize per config layer before merging.
  Named clocks open Calendar on their bar's output; the default notification slot toggles DND.
  Commit `layer = "auto"` elevations before mapping the Control Center; closing it returns them to
  Top. Shift-scroll falls back to Hyprland's Shift transitions when the shell has no keyboard focus.
  For multi-bar layouts, horizontal
  bars own the corners. Reflow stretched bars to the compositor-configured length before
  painting or hit testing. Middle-click a bar or widget to open Settings.
  Even the stock Swiss text bar renders individual tray items, with separate SNI click targets.
- Canvas edit fits the compositor-configured logical layer size and takes exclusive keyboard input.
  Return or Done unmaps the edit layers and saves through the Layer 2 settings transaction;
  Escape, lock or sleep discard uncommitted changes. Occluded desktops unmap and unsubscribe from
  sysmon when no other canvas widget needs it; minute ticks do not redraw hidden canvas surfaces.
- `kaze-share` keeps a flush, non-exclusive bar unless hidden with `bar-hide kaze-share`.
  Do not attach wallpaper, Island, dock or corner surfaces to that output; shell capture still excludes it.
- Align visible `%S`, `%T` and `%r` clocks to second boundaries; otherwise use the shared minute clock.
  Open the [passive sink-monitor stream](crates/kaze-sys/src/pulse_native/spectrum.rs) only with spectrum
  demand and active playback, using the resolved sink name rather than PipeWire's `@DEFAULT_SINK@`
  placeholder. If the server cannot resolve that alias, only a sole playback sink is an unambiguous fallback.
  PCM drives visualizer frames, not an independent animation timer; silence stops redraws.
- `kaze-shell msg switcher-open --help` lists layout and scope options. Use keyboard text or
  `switcher-filter` to filter; release a held modifier or press Enter to commit, Escape to cancel.
- Keep a grouped notification stack (`notifications.group_by_app`) on one stable `kaze-notify-group`
  layer; card actions use the D-Bus action key and critical toasts ignore expiry. Route both explicit
  `osd-show` and hardware OSD events through the same Island absorption rules. Keyboard layout
  OSDs stay standalone so they follow `osd.position`; the initial compositor layout snapshot is silent.
  Track Hyprland layout events per keyboard so a duplicate report from another device cannot mask a switch.
  `island.absorb_notify = true` allows transient
  Island notifications outside its preset, while critical alerts and explicit grouping stay standalone.
  Derive Expanded Island's spring height and card positions from the same row layout. Put media first
  so recording and display activity cannot move the centered playback controls below progress.
  Keep those controls at fixed logical coordinates during morphs. Enable scrubbing only when MPRIS
  advertises a seekable track; preview locally during drag and send one track-scoped `SetPosition`
  on release. Active recording is allowed on the presentation output, never on `kaze-share`.
- The enabled dock defaults to `hide_mode = "dodge_active"`; set `hide_mode = "never"` to opt out.
  Dodge drops the panel immediately; the separate `kaze-edge-trigger-*` layer owns the reveal dwell.
  Hyprland refreshes geometry on compositor events, with two one-shot settle reads after
  open/float events while dodge is enabled. Stock socket2 cannot report later geometry-only changes.

## Wallpaper and templates

- Decode wallpaper and precompute the overview backdrop on the wallpaper worker.
  Keep one resident SHM frame per output (a viewport-scaled pixel for uniform wallpapers) and release
  transition slots and CPU copies when the frame clock stops. Reclaim idle glibc pages after large
  teardown events, not from a recurring timer.
- Serialize template application and hooks off the UI loop. Keep managed output paths
  inside the configured home or XDG directories unless the template opts out explicitly.
  Lifecycle hook IPC carries its recursion depth through deferred jobs. See the
  [config and hook contract](../docs/kaze-shell-controls.md#session-hooks).
- `firefox-native-host` sends the current atomic color snapshot on connection and pushes subsequent changes.
  Browser launch must use this binary's installed manifest and its single configured extension ID.

## Settings window

- Keep `settings-open`/`settings-toggle` and bar widget deep links on the same Settings view.
  Drop the `xdg_toplevel`, its SHM pool and its renderer together on close.
- Use the [validated overlay transaction](crates/kaze-core/src/config/settings.rs) for GUI edits,
  reset and undo. Reuse it for `config-set` and `config-unset`. Never write `config.toml`;
  slider previews stay in memory until the 150 ms timer.
- Keep built-in labels in plain English; use typed keys from the [English catalog](crates/kaze-core/locales/en.tsv)
  for shared labels. The build rejects non-ASCII labels. Ignore legacy `[general].locale` and `emoji`
  launcher entries when reading config, without rewriting either layer. Leave app-supplied labels and Unicode input unchanged.
  Use Material Symbols for native controls rather than emoji or font glyphs.

## Plugins and greeter

- [Luau plugins](crates/kaze-plugin-rt/) use one demand-started worker and bounded channels.
  Grant declared capabilities explicitly with `plugin enable ID --grant ...`; never call blocking host APIs in a VM tick.
  Plugin fault or disable releases its timers, requests and views; offline mode cancels HTTP and exec work.
  A fault emits a standalone critical notification. Explicit reload acknowledges the applied worker
  snapshot; `inspect` and `plugin list --json` expose its `source_revision`.
- `greeter` uses greetd only for authentication; it does not read private session state.
  [`greeter-sync`](crates/kaze-greeter/src/sync.rs) exports a typed public bundle and re-encoded images.
  Provision the default public cache directory for the designated exporter; do not run sync with elevated privileges.

## Headless checks

- From this directory, use `cargo fmt --all -- --check` and `cargo check --workspace --frozen`.
- Use `cargo test -p kaze-ui --no-default-features --frozen` to check the primitives without Wayland.
- Run the workspace tests and all-target Clippy commands in the [root gates](../AGENTS.md#local-verification);
  a passing leaf-crate test does not check consumers of shared state or protocol changes.
- For renderer timing, run `cargo test --release -p kaze-cli --test render_budget --frozen -- --ignored --nocapture`.
  This measures warm Control Center and Launcher rasterization, not Wayland presentation or the VM idle budget.
  Optimize the CLI release target for throughput too: its final LTO pass affects the linked software renderer.
- `--frozen` requires the existing [lockfile](Cargo.lock) and cached dependencies. Use the
  [pinned toolchain](rust-toolchain.toml); do not regenerate the lockfile to get a lint run to pass.
