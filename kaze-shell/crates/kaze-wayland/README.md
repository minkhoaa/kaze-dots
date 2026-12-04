# kaze-wayland

`core_wl` contains the display-free protocol models and the live connection
adapter. `shell_wl` binds optional desktop protocols; `ShellWayland` is its
queue adapter for a primary connection. Neither owns a renderer or starts a
session process.

Drive both queues from the same display fd. After reading, dispatch the core
queue and then the shell queue, then call `ShellWayland::synchronize` to pick up
registry and output changes. Use `ClipboardPollSource` or the shell queue
adapter to add only active clipboard descriptors and deadlines to the caller's
event loop. Clipboard history persistence is supplied by the caller through
`ClipboardPersistence`; there is no plaintext fallback. Thumbnail jobs run on
demand and report completion through pollable descriptors.

Apply surface creation and pending surface properties before role creation.
Apply initial commits after creating the role. For teardown, destroy the role
before applying the surface destruction command. Dispatch surface, role and
text-input events back to their corresponding models before submitting the
next batch. For an xdg popup with a layer-surface parent, attach the popup from
the callback in `wire_popup_commands` before its first commit. When a Hyprland
focus grab is available, `PopupFocusGrab` reconciles the popup model's surface
registrations against the live connection. Drop the grab on dismissal, or
respond to the compositor's `cleared` event to close the popup tree.

Activation requests are asynchronous. `request_activation_token` returns a
request identifier, not the compositor token; `take_activation_tokens` yields
the response with that identifier.

Run `cargo test -p kaze-wayland --offline` from `kaze-shell/`. No display is
required; the Hyprland focus grab wire test uses a Unix socket pair.
