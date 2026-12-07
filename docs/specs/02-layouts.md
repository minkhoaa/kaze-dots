# Spec 02 — Bar Layout & Geometry (`kaze-shell` Native)

## 1. Visual System

Layout geometry is unified across `kaze-shell` (`config/kaze-shell/config.toml` + `LayoutPreset`) and Hyprland (`hypr/core.lua`, `hypr/rules.lua`):

- **New installs default to `island`:** the top bar has two tonal pills and a Dynamic Island at the center. The optional notch style replaces the floating treatment with a continuous top bezel.
- **Bar styling is separate from window styling:** the seeded rail uses `corner_radius = 8.0`. `LayoutPreset::hypr_geometry()` still controls Hyprland gaps, borders, rounding and blur separately from shell styling.
- **No double animations:** `hypr/rules.lua` applies `no_anim = true` to `kaze-shell` animated layer namespaces (including `kaze-bar`, `kaze-island`, `kaze-notify`, `kaze-toast`, `kaze-osd`, `kaze-launcher`, `kaze-cc`, `kaze-session`, `kaze-dock`, `kaze-switcher`, `kaze-lock`, `kaze-capture`, `kaze-color-picker`, `kaze-pin`, `kaze-submap`, `kaze-wallpaper`, etc.).
- **Hyprland framing grid:** `gaps_in = 4`, `gaps_out = 8` matching `margin_edge = 8`, `margin_ends = 8`. Optional native single-window smart gaps (`smart_gaps = true` in `user.lua`) collapse gaps/borders on `w[tv1]` and `f[1]`.

## 2. Optional Vertical Left Rail (`zentui`, `42px`)

- Start: launcher and workspaces (1 through 5, spring-animated pills).
- Center: stacked 24-hour clock.
- End: tray, display, network, volume, battery, notifications and Control Center.
- Geometry: `position = "left"`, `thickness = 42`, `margin_edge = 8`, `margin_ends = 8`, `background_opacity = 0.94`.

### Display Slot (`[display]`)
- `left_click_cmd = ["kaze-display", "--menu"]` (Mirror / Present Workspace / Virtual Share 1080p / Extend & Layout)
- `right_click_cmd = ["kaze-display", "toggle-window-share"]` (push/pull focused window to shared workspace)

### Floating Panels & Overlays
- **Unified Bar/Dock Anchor Contract (`POPOVER_GAP = 8px`, `EDGE_MARGIN = 12px`):**
  - Bar-anchored overlays (`kaze-cc`, `kaze-tray-menu`, `kaze-bar-menu`) use `exclusive_zone = 0` and compute `(Anchor, EdgeInsets)` through the shared `bar_anchored_placement` helper from `AppState::primary_bar_edge()`, placing popovers `8px` outside exclusive bars (`12px` from screen edges in `ghost`, or compensating for bar thickness only when the bar is non-exclusive).
  - `kaze-dock-menu` uses `exclusive_zone = -1` at `dock_depth + dock.margin_edge + 6` (`6px` outside the actual dock panel) and aligns along the clicked app icon clamped within `[12, output_span - menu_span - 12]`.
  - Context menus (`kaze-tray-menu`, `kaze-bar-menu`, `kaze-dock-menu`) share concentric popover geometry: outer radius `card_radius.min(14)` (`12px` on `island`/`zentui`/`ghost`, `0px` on `swiss`), `pad = 6px`, `MENU_ROW_GAP = 2px`, inner `ListRow` radius `concentric(r_outer, pad)`, and `ACTIVE_PILL_CLEARANCE = 13px`.
- **Notifications & OSD:** both use `exclusive_zone = 0` anchored `top_right` (`offset_x = 12`, `offset_y = 12`, `width = 340` / `224`) so matching offsets align identically relative to any top bar.
- **Control Center:** `width = 700`, `height = 560`, `sidebar = "compact"`.
- **Launcher, Clipboard, Session:** floating centered (`launcher.width = 560`); `Launcher` and `Clipboard` subtract the top bar's reserved exclusive height from `offset_y` (clamped at `>= 8px`).
- **`kaze-shell` Settings (`kaze-settings`):** floats centered (`980 × 680`).
- **Floating TUI Drawer (`^kaze-tui$`):** slides in from the left edge (`x = 58`, `y = 12`, `42%` width × `monitor_h - 24`), flush next to the `42px` bar (`8px + 42px + 8px = 58px`).
- **Mirror Optimizer TUI (`^kaze-mirror-tui$`):** centered floating Foot window (`62% × 78%`, `center = true`) with responsive wide/medium/compact table breakpoints.
- **Virtual Share Preview (`^at\.yrlf\.wl_mirror$`):** pinned bottom-right PiP (`28% × 28%`, `keep_aspect_ratio = true`, `opaque = true`, `no_blur = true`).

## 3. 4-Preset Native Layout Suite (`LayoutPreset` + `kaze-style`)

`kaze-shell` owns **4 native layout presets** (`kaze-shell msg layout-set <preset>` / `layout-next`, persisted in `$XDG_STATE_HOME/kaze/layout-state.toml`, with `bin/kaze-style` providing a thin CLI/dmenu wrapper and legacy alias mapping):

| Preset ID | Legacy Aliases | Bar / Dock / Hyprland Geometry |
|---|---|---|
| `island` *(New installs)* | `dynamic-island`, `hardware-notch`, `glass-studio`, `concave-notch`, `glass`, `macos` | Centered Dynamic Island pill expanding on media, record & share; `gaps_in = 6`, `gaps_out = 10`, `border_size = 2`, `rounding = 12`, `blur_enabled = true`; overlays use the shared tonal styling in all presets |
| `zentui` | `omarchy`, `omarchy-rail`, `rail`, `brutalist`, `tui-hacker`, `floating-rail` | Left `42px` Material 3 rail (`panel = 16px`, `card = 12px`, `control = 8px`, full-pill active workspace), `gaps_in = 4`, `gaps_out = 8`, `border_size = 2`, `rounding = 0`, `blur_enabled = false`, solid `>= 0.96` overlay opacity |
| `swiss` | `swiss-grid`, `notion`, `corner-hud`, `floating-islands`, `retro-90s`, `cinema-frame` | `30px` paper-light text strip, `gaps_in = 6`, `gaps_out = 12`, `border_size = 1`, `rounding = 0`, `blur_enabled = false`, `1px` overlay borders |
| `ghost` | `ghost-zero`, `zero-bar` | Auto-hide zero-chrome edge-to-edge workspace (`gaps_in = 0`, `gaps_out = 0`, `border_size = 1`, `rounding = 0`, `blur_enabled = false`) |

Users who prefer manual adjustments edit in **`kaze-shell` Settings** (`kaze-shell msg settings-open appearance` / `Super + Alt + T`), `~/.config/kaze-shell/config.toml`, and `~/.config/hypr/user.lua`:
- `scripts/apply.sh` preserves `~/.config/kaze-shell/config.toml` and `~/.config/hypr/user.lua` across re-applies.
- `kaze-doctor --diff` reports newly added upstream sections, keys, or list items from `config/kaze-shell/config.toml` without overwriting user choices.
- Per-machine Hyprland overrides (`kb_layout`, `monitors`, `smart_gaps`, `persistent_workspaces`, `focus_mode`, `scratchpads`) live in `~/.config/hypr/user.lua`.
