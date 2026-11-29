# Running kaze-shell on a Wayland compositor

Hyprland uses the installed `kaze-session.target`; do not also start `kaze-shell daemon`
from Hyprland config. On another compositor, run `kaze-shell daemon` from its session
startup (or arrange for your session manager to run the installed shell service with the
compositor's environment). Start it once per login. The installer, `kaze-session` helper,
and display/sharing scripts still target Hyprland. Desktop mode requires `zwlr_layer_shell_v1`;
a compositor without it cannot host the shell's desktop surfaces.

At startup the shell uses compositor socket variables and `XDG_CURRENT_DESKTOP`.
Set `[compositor].backend` in `~/.config/kaze-shell/config.toml` to override detection;
changes take effect at the next shell start.

| Backend | Integration |
| --- | --- |
| `hyprland` | Socket and socket2 (`HYPRLAND_INSTANCE_SIGNATURE`), native workspaces/window geometry, `/eval` layout/theme rules and `noscreenshare`. `kaze-share` gets an edge-to-edge bar but no wallpaper or popup surfaces bound to it, and shell capture excludes it. Current Hyprland offers SHM previews through the standard toplevel capture protocols. Change monitor transforms with `hl.monitor(...)`; the old `hyprctl keyword monitor …` command is not supported in Lua mode. |
| `niri` | `$NIRI_SOCKET` snapshots and actions, including Overview Backdrop on native overview events. |
| `sway` | `$SWAYSOCK` (i3 IPC) snapshots and actions. |
| `scroll` | `$SCROLLSOCK` or `$SWAYSOCK` (i3 IPC), using the Sway adapter. |
| `labwc` | `ext-workspace-v1` and wlroots foreign-toplevel where advertised. |
| `mango` | Standard Wayland protocols when advertised, otherwise the dwl IPC tag protocol. The workspace bar respects Mango's hidden tags. |
| `dwl` | Tags and counts with the IPC v2 patch; focus and close require a foreign-toplevel manager. |
| `umbriel` | Standard Wayland workspaces and toplevels, plus overview and keyboard events on `$UMBRIEL_SOCKET`. |
| `generic` | Layer-shell UI, and only the workspace/toplevel controls the server advertises. An ext toplevel list without a management protocol is read-only. |

`kaze-shell inspect` reports `compositor.detected`, `socket_connected`, and
`capabilities`, together with workspace/window IDs. A false `socket_connected` is expected
for a Wayland-only adapter. If a native stream fails, the shell keeps using available
Wayland protocols and reconnects with backoff. While Sway/Scroll IPC is connected,
window IDs come from its native tree (`i3:CON_ID`), and focus/close use `RUN_COMMAND`
on its socket even if a foreign-toplevel manager is advertised. Those commands also accept
bare numeric container IDs. Non-Hyprland layout
presets change the shell surfaces only; they do not rewrite compositor rules.

Compositor bindings can use `kaze-shell msg workspace-switch ID`, `window-focus ID`,
`window-close ID`, `launcher-open /wall`, `wallpaper-next`, `theme-mode-toggle`, and
`settings-open appearance`. Get IDs from `inspect`; the displayed workspace name is not
necessarily its ID. For a custom overview on a backend without overview events, call
`kaze-shell msg overview-backdrop on` and `off` on entry and exit.
