# Kaze Shell controls and settings

`kaze-shell msg --help` lists the IPC commands without connecting to the shell.

- The shell, lock screen, and greeter use English regardless of the system locale.
  The shell ignores legacy `[general].locale` settings without rewriting user files.
  `locale-status` and `inspect` report `en`. App names, media metadata, notifications,
  and user input retain their original Unicode text.
- In the launcher, `Ctrl+G` (also `Tab`) switches between list and grid. Start a
  query with `=` for arithmetic/unit conversion (`= 10 km to mi`) or pure-Rust dev
  utilities (`=uuid`, `=epoch [ts|ISO]`, `=b64 <text>`, `=b64d <text>`, `=#hex`,
  `=rgb(...)`, `=hsl(...)`). Prefix providers (loaded lazily on demand and cleared
  on close): `/p` (projects), `/clip` (clipboard history), `/k` (keybinds),
  `/theme` (color schemes & dark/light mode), `/ssh` (`~/.ssh/config` hosts),
  `/kill` (user processes with PID+starttime verification), `/svc` (systemd user
  services), `/vm` (KVM VMs), `/win` (windows), `/wall` (wallpapers), `/pan`
  (shell panels), `/session` (power actions). Enter activates the selected result
  or copies the utility/calculator value. Legacy `emoji` provider entries are ignored.
- In `dmenu`, `Ctrl+A` selects the filter text, `Ctrl+C` copies it, and `Ctrl+V`
  pastes the current clipboard. Home/End move the caret when editing; Delete and
  Backspace remove whole characters, including joined emoji. Escape cancels.
- `kaze-shell msg clipboard-clear` clears unpinned history; add `--all` to include
  pinned entries. It does not clear the current clipboard selection.
  `kaze-shell msg clipboard-pause [on|off|toggle|status]` pauses or resumes
  clipboard history recording independently of `config.toml` reloads (also
  available as a header button in the Clipboard panel). The Clipboard preview pane
  shows content-aware quick actions for the selected text entry: CSS color swatch,
  Open URL, Open Path (local non-FUSE paths), and Single Line copy.

`config.toml` in `$XDG_CONFIG_HOME/kaze-shell/` is the base config. The Settings window
and `config-set` write to `$XDG_STATE_HOME/kaze-shell/settings.toml` (the default XDG state
home is `~/.local/state`). Both validate the combined configuration before saving.
Active layout preset state persists in `$XDG_STATE_HOME/kaze/layout-state.toml`
(`layout-next`, `layout-set <preset>`, `layout-status`, and `bar-peek [on|off|toggle]`
for auto-hidden/ghost bars).
Reset on a setting, including in search results, removes only its override. The
setting then uses `config.toml` or its built-in default.
`accessibility.font_scale` accepts `0.75` to `2.0` and updates the open shell and bar
without a restart. Set `accessibility.sync_gnome_text_scale` only if the GNOME text
multiplier should take precedence. The shell loads the installed CJK font collection
only when rendering CJK text.

`network.offline_mode` defaults to `false`; to restrict network-capable shell features,
set it to `true`. The top-level `offline_mode` is also accepted. `kaze-shell msg reload`
refreshes the session account. The lock screen uses the AccountsService icon, then
`~/.face`, then initials. A missing or unreadable avatar never blocks the fallback.

`[widget.clock]` customizes the implicit bar clock, for example `format = "%H:%M:%S"`.
Named bars use their own slot lists. The bar notification button opens Control Center's
Notifications tab; right-click clears notifications. Grouped toasts stay separate from Island.
Set `island.absorb_osd = true` to route volume and brightness OSDs into the
Dynamic Island pill, or `false` for standalone OSDs. If omitted, `absorb_osd`
falls back to `island.enabled` (which defaults to `false`, so OSD absorption is
opt-in). Keyboard layout OSDs follow `osd.position`.

## Dynamic Island activities & Focus Timer

- Publish custom live pills with `kaze-shell msg island-activity <id> <json>` and
  clear them with `kaze-shell msg island-clear [id]`.
- Built-in Focus / Pomodoro countdown timer (zero idle wakeups when idle):
  `kaze-shell msg timer start <duration> [--label <text>] [--dnd]` (supports
  `25m`, `90s`, `1h30m`, `05:00`), `pause`, `resume`, `stop`, and `status` (JSON).
  Passing `--dnd` enables Do Not Disturb while running and restores the prior
  state when the timer finishes or stops.

## Capture & Color Picker

- Interactive region capture (`kaze-shell msg screenshot-region` / `Super + Shift + S`)
  supports confirm actions: `P` pin floating `kaze-pin` overlay (drag to move,
  scroll to zoom, `Shift+Scroll` opacity, `C` copy PNG, right-click/`Esc`/`Q`
  close), `T` OCR text extraction via `tesseract`, `Q` QR/barcode decode via
  `zbarimg`, `C` copy, and `S` save.
- Screen color picker (`kaze-shell msg color-pick` / `Super + Shift + C`) cycles
  output formats with `Tab`/`Shift+Tab` or jumps directly with `1` (HEX), `2`
  (RGB), `3` (HSL), and `4` (OKLCH).

Hot corners accept `[corners]` or `[hot_corners]`. For example, `top_left = "cc-toggle"`
sets an IPC action. The section's `dwell_ms`, `cooldown_ms`, and `disable_on_fullscreen`
provide defaults for each corner. Use a corner table with `command` for a shell command;
a string containing shell operators, such as `echo 1 >> /tmp/corner`, also runs through
`sh`. `[screen_corners]` with `enabled` and `radius` controls the separate click-through
corner masks.

## Session hooks

Only put trusted shell commands in `[hooks]`. Commands run as the session user, in
order on the existing hook worker, without blocking the Wayland loop, with a
built-in 6-second process-group timeout reaper (`kaze-reap`). Use a string or an
array of strings per event. A failed or timed-out command does not stop later
commands. The queue is bounded. For example:

```toml
[hooks]
on_dnd_change = 'printf "%s\n" "$KAZE_HOOK_DND"'
on_layout_change = 'logger -t kaze-layout "$KAZE_HOOK_LAYOUT"'
```

Every hook receives `KAZE_HOOK_EVENT` (the event key, e.g. `on_dnd_change` or
`on_layout_change`) and `KAZE_HOOK_DEPTH`; `on_dnd_change` also receives
`KAZE_HOOK_DND` (`on`/`off`), and `on_layout_change` receives `KAZE_HOOK_LAYOUT`
(canonical preset ID). IPC sent from inside a hook propagates `KAZE_HOOK_DEPTH`,
and hooks are suppressed at depth `>= 3` to prevent infinite recursion.

Supported `[hooks]` keys: `on_dnd_change` (alias `dnd_changed`),
`on_layout_change` (alias `layout_changed`), `started`, `wallpaper_changed`,
`colors_changed`, `theme_mode_changed`, `session_locked`, `session_unlocked`,
`logging_out`, `rebooting`, `shutting_down`, `wifi_enabled`, `wifi_disabled`,
`bluetooth_enabled`, `bluetooth_disabled`, `battery_charging`,
`battery_discharging`, `battery_plugged`, `battery_percentage_changed`, and
`power_profile_changed`.
