# Kaze Shell controls and settings

`kaze-shell msg --help` lists the IPC commands without connecting to the shell.

- The shell defaults to English even when the system locale differs. Set `[general].locale`
  to `"vi"` to opt into Vietnamese or `""` to follow the system. Change the saved value in
  Settings (`kaze-shell msg settings-open general:locale`) or with
  `kaze-shell msg config-set general.locale '"en"'`.
  `kaze-shell msg locale-set en` (or `vi`) changes only the running shell and survives
  unrelated reloads. `locale-status` and `inspect` show the live locale.
  Shell translations are compiled from the [English](../kaze-shell/crates/kaze-core/locales/en.tsv)
  and [Vietnamese](../kaze-shell/crates/kaze-core/locales/vi.tsv) catalogs. The shell does not
  translate app names, media metadata, notification text, or user input.
- In the launcher, `Ctrl+G` (also `Tab`) switches between list and grid. Start a
  query with `=` for arithmetic or a unit conversion (`= 10 km to mi`), `:smile`
  or `/emoji` for emoji, `/pan` for shell panels, or `/wall` for wallpaper files.
  Enter activates the selected result or copies the calculator result or emoji.
  Emoji search matches aliases from both catalogs, but result labels use only the selected language.
- In `dmenu`, `Ctrl+A` selects the filter text, `Ctrl+C` copies it, and `Ctrl+V`
  pastes the current clipboard. Home/End move the caret when editing; Delete and
  Backspace remove whole characters, including joined emoji. Escape cancels.
- `kaze-shell msg clipboard-clear` clears unpinned history; add `--all` to include
  pinned entries. It does not clear the current clipboard selection.

`config.toml` in `$XDG_CONFIG_HOME/kaze-shell/` is the base config. The Settings window
and `config-set` write to `$XDG_STATE_HOME/kaze/settings.toml` (the default XDG state
home is `~/.local/state`). Both validate the combined configuration before saving.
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
Set `island.absorb_osd = true` to route volume and brightness OSDs to Island even when it
isn't always visible, or `false` for standalone OSDs. If omitted, absorption follows the
Island preset or `island.enabled`. Keyboard layout OSDs follow `osd.position`.

Hot corners accept `[corners]` or `[hot_corners]`. For example, `top_left = "cc-toggle"`
sets an IPC action. The section's `dwell_ms`, `cooldown_ms`, and `disable_on_fullscreen`
provide defaults for each corner. Use a corner table with `command` for a shell command;
a string containing shell operators, such as `echo 1 >> /tmp/corner`, also runs through
`sh`. `[screen_corners]` with `enabled` and `radius` controls the separate click-through
corner masks.

## Session hooks

Only put trusted shell commands in `[hooks]`. Commands run as the session user, in
order on the existing system worker, without blocking the Wayland loop. Use a string
or an array of strings per event. A failed or timed-out command does not stop later
commands. The queue is bounded. For example:

```toml
[hooks]
timeout_secs = 2
on_dnd_change = 'printf "%s\n" "$KAZE_HOOK_NEW"'
on_layout_change = 'logger -t kaze-layout "$KAZE_HOOK_OLD -> $KAZE_HOOK_NEW"'
```

The command receives `KAZE_HOOK_EVENT` (e.g. `dnd_changed` or `layout_changed`),
`KAZE_HOOK_OLD`, `KAZE_HOOK_NEW` and `KAZE_HOOK_VALUE` when applicable, and
`KAZE_HOOK_DEPTH`. IPC from a hook carries its depth; another hook is suppressed
at depth 3 or more. DND values are `on`/`off`; layout values are preset IDs.

Other keys: `on_start`, `on_stop`, `on_wallpaper_change`, `on_theme_mode_change`,
`on_session_lock`, `on_session_unlock`, `on_battery_percentage_change`,
`on_ac_state_change`, `on_power_profile_change`, `on_reboot` and `on_suspend`.
The original event names (`started`, `wallpaper_changed`, and so on) are also
accepted as config keys. If both spellings are in one layer, the `on_` key wins.
