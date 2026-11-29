# Spec 02 — Bar Layout & Geometry (`kaze-shell` Native)

## 1. Visual System (Omarchy-Inspired Flat Geometry)

Layout geometry is unified across `kaze-shell` (`config/kaze-shell/config.toml` + `LayoutPreset`) and Hyprland (`hypr/core.lua`, `hypr/rules.lua`):

- **Default (`omarchy`) sharp corners (`0px`):** `corner_radius = 0.0` in `config/kaze-shell/config.toml`; `rounding = 0` in `hypr/core.lua`. Switching presets live updates Hyprland geometry via `LayoutPreset::hypr_geometry()`.
- **Crisp `2px` borders, zero shadows:** `border_width = 2.0` in `config/kaze-shell/config.toml`; `border_size = 2`, `decoration.shadow.enabled = false` in `hypr/core.lua`.
- **No double animations:** `hypr/rules.lua` applies `no_anim = true` to `kaze-shell` animated layer namespaces (`^kaze-(bar|island|notify|notify-group|osd|launcher|cc|session|dock|switcher|lock|greeter|capture|canvas|corners).*$`).
- **Hyprland framing grid:** `gaps_in = 4`, `gaps_out = 8` matching `margin_edge = 8`, `margin_ends = 8`. Optional native single-window smart gaps (`smart_gaps = true` in `user.lua`) collapse gaps/borders on `w[tv1]` and `f[1]`.

## 2. Config Default: Vertical Left Rail (`omarchy`, `42px`)

```text
 ┌────┐
 │ 󰀻  │  start:   launcher, workspaces (1..5, square capsules, 0px radius)
 │ 1  │
 │[2] │
 │ 3  │
 │ 4  │
 │ 5  │
 │    │
 │ 14 │  center:  clock (stacked 24h vertical clock)
 │ 32 │
 │    │
 │ 󰍹  │  end:     tray, display, net, vol, bat, notifications, cc
 │ 󰤨  │
 │ 󰕾  │
 │ 󰁹  │
 │ 󰂚  │
 │ 󰒓  │
 └────┘
  position = "left", thickness = 42, margin_edge = 8, margin_ends = 8,
  background_opacity = 0.94
```

### Display Slot (`[display]`)
- `left_click_cmd = ["kaze-display", "--menu"]` (Mirror / Present Workspace / Virtual Share 1080p / Extend & Layout)
- `right_click_cmd = ["kaze-display", "toggle-window-share"]` (push/pull focused window to shared workspace)

### Floating Panels & Overlays
- **Notifications & OSD:** anchored `top_right` (`offset_x = 12`, `offset_y = 12`, `width = 340` / `224`).
- **Control Center:** `width = 480`, `height = 560`, `sidebar_mode = "full"`.
- **Launcher, Clipboard, Session:** floating centered (`launcher.width = 560`).
- **`kaze-shell` Settings (`kaze-settings`):** floats centered (`72% × 82%` of the active monitor).
- **Floating TUI Drawer (`^kaze-tui$`):** slides in from the left edge (`x = 58`, `y = 12`, `42%` width × `monitor_h - 24`), flush next to the `42px` bar (`8px + 42px + 8px = 58px`).
- **Mirror Optimizer TUI (`^kaze-mirror-tui$`):** centered floating Foot window (`62% × 78%`, `center = true`) with responsive wide/medium/compact table breakpoints.
- **Virtual Share Preview (`^at\.yrlf\.wl_mirror$`):** pinned bottom-right PiP (`28% × 28%`, `keep_aspect_ratio = true`, `opaque = true`, `no_blur = true`).

## 3. 4-Preset Native Layout Suite (`LayoutPreset` + `kaze-style`)

`kaze-shell` owns **4 native layout presets** (`kaze-shell msg layout-set <preset>` / `layout-next`, persisted in `$XDG_STATE_HOME/kaze/layout-state.toml`, with `bin/kaze-style` providing a thin CLI/dmenu wrapper and legacy alias mapping):

| Preset ID | Legacy Aliases | Bar / Dock / Hyprland Geometry |
|---|---|---|
| `island` *(Installer default)* | `dynamic-island`, `hardware-notch`, `glass-studio`, `concave-notch`, `glass`, `macos` | Centered Dynamic Island pill expanding on media, record & share; `gaps_in = 6`, `gaps_out = 10`, `border_size = 2`, `rounding = 12`, `blur_enabled = true`, overlay radius `14px` |
| `omarchy` *(Config default)* | `omarchy-rail`, `rail`, `brutalist`, `tui-hacker`, `floating-rail` | Flush left `42px` industrial rail, `gaps_in = 4`, `gaps_out = 8`, `border_size = 2`, `rounding = 0`, `blur_enabled = false`, solid `>= 0.96` overlay opacity |
| `swiss` | `swiss-grid`, `notion`, `corner-hud`, `floating-islands`, `retro-90s`, `cinema-frame` | `30px` paper-light text strip, `gaps_in = 6`, `gaps_out = 12`, `border_size = 1`, `rounding = 0`, `blur_enabled = false`, `1px` overlay borders |
| `ghost` | `ghost-zero`, `zero-bar` | Auto-hide zero-chrome edge-to-edge workspace (`gaps_in = 0`, `gaps_out = 0`, `border_size = 1`, `rounding = 0`, `blur_enabled = false`) |

Users who prefer manual adjustments edit in **`kaze-shell` Settings** (`kaze-shell msg settings-open appearance` / `Super + Alt + T`), `~/.config/kaze-shell/config.toml`, and `~/.config/hypr/user.lua`:
- `scripts/apply.sh` preserves `~/.config/kaze-shell/config.toml` and `~/.config/hypr/user.lua` across re-applies.
- `kaze-doctor --diff` reports newly added upstream sections, keys, or list items from `config/kaze-shell/config.toml` without overwriting user choices.
- Per-machine Hyprland overrides (`kb_layout`, `monitors`, `smart_gaps`, `persistent_workspaces`, `focus_mode`, `scratchpads`) live in `~/.config/hypr/user.lua`.
