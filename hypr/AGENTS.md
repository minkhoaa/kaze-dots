# Hyprland Lua

## Reload and precedence

- Use the native `hl.*` API. Write class, title and layer matches as compositor regexes, not Lua patterns.
- [hyprland.lua](hyprland.lua) clears cached modules before rebuilding `kaze._ctx`, registers an early rescue terminal bind (`Super + Shift + Return` -> `foot`), and loads each sub-module (`env`, `core`, `rules`, `execs`, `keybinds`) plus `kaze_theme.apply_theme` via `pcall` so one failing module warns to `stderr` without blocking keybinds.
  Include new reloadable config modules in that reset or edits may take effect only on a new login.
- Use the [settings loader](../lua/kaze/hypr_user.lua): defaults, style preset (`kaze-style.lua`), profile, then user overrides.
  Keep `user.lua` optional and user-owned; edit the [seed template](../templates/hypr-user.lua.example), never the installed override.
- Load the generated `kaze-theme` with `pcall`; login must work before the first template exists.
  Apply the theme after base config and apply the user's `border_override` last.
- Replay `$XDG_RUNTIME_DIR/kaze/monitors.lua` **after** the base monitor rules. This is session state
  written by [kaze-display](../bin/kaze-display), not a file to install. Skip it if absent or the runtime root isn't absolute.

## Events and rules

- Keep session start/stop in the [compositor lifecycle hooks](execs.lua), not at module load:
  a reload is not a login. Pass the originating instance signature on shutdown.
- Keep the startup grace across reloads and filter virtual outputs before opening the hotplug menu;
  creating `kaze-share` must not prompt the user to configure a physical monitor.
- Define bindings in the [shared binding data](../lua/kaze/keybinds_data.lua) so the compositor and
  [key lookup](../bin/kaze-keys) agree. Map their actions to `hl` dispatchers in [keybinds.lua](keybinds.lua).
  Keep the `resize` submap (`Ctrl + Super + R`, repeating `H/J/K/L`/Arrows ±5%, `Esc`/`Return`/`Ctrl + Super + R` to reset) paired with `kaze-shell`'s native `kaze-submap` HUD pill, and keep the lock-key and Shift socket2 bindings non-consuming so applications still receive those keys.
- Export `imv_config` in [env.lua](env.lua) pointing to `$XDG_CONFIG_HOME/imv/kaze-theme` so `imv` picks up live theme updates without modifying the symlinked `config/imv/config`.
- Keep `kaze-shell-no-anim` in [rules.lua](rules.lua) matched to the shell's animated layer namespaces (including `kaze-pin` and `kaze-submap`).
  The shell drives its own frames. Keep `kaze-shell-blur` at `ignore_alpha = 0.25` so translucent
  shell surfaces do not bring a rectangular blur halo; opt-in compositor window shadows run via `decoration.shadow` in [core.lua](core.lua) when `cfg.shadow` is enabled.
  Keep password vault windows and sensitive shell layers (`kaze-polkit`, `kaze-notify`, `kaze-toast`) guarded with `no_screen_share = true`,
  and validate `cfg.layout` (`dwindle` default, `master`, `scrolling`, `monocle`) through [hypr_user.lua](../lua/kaze/hypr_user.lua).
  Overview integrations can emit custom socket2 events
  with payloads `kaze-overview:on` and `kaze-overview:off` for the backdrop.
- `kaze-settings` is an `xdg_toplevel` app ID, not a layer namespace; keep its floating rule separate.

## Verify

- Exercise config loading with the mock `hl` in [the Lua suite](../tests/run.lua); syntax checks alone don't exercise reload order.
- In the isolated guest, require empty `hyprctl configerrors` and inspect `hyprctl layers` for the affected surface.
- For monitor changes, reload with a display plan active and confirm it survives; disconnect and confirm recovery.
