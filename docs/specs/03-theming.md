# Spec 03 — Theming Pipeline (`kaze-shell` Native Templates)

## 1. Single Source of Truth

`kaze-dots` uses **`kaze-shell`'s native Rust template engine** (`[theme.templates]` `builtin_ids = ["hyprland", "foot", "gtk3", "gtk4", "btop", "zathura", "imv"]`, plus optional `firefox`) as the sole color source across the desktop.

Default theme seed in [config/kaze-shell/config.toml](../../config/kaze-shell/config.toml):
- `[theme]` `mode = "dark"` (instant Dark/Light toggle via `Super + Shift + T` → `kaze-shell msg theme-mode-toggle`)
- `[theme]` `builtin = "Kanagawa"` (switch anytime via `Super + Alt + T` → `kaze-style --hub`, `kaze-shell msg color-scheme-set builtin <name>`, launcher `/theme`, or `kaze-style --theme <name>` across built-in palettes, dynamic Material 3 wallpaper extraction, or the 8 bundled Version-2 custom palettes — `Kaze-Swiss`, `Kaze-Phosphor`, `Kaze-Amber`, `Kaze-Retro90s`, `Kaze-RosePine`, `Kaze-Everforest`, `Kaze-Monochrome`, and `Kaze-Sakura` — symlinked into `~/.config/kaze-shell/palettes/`).
- `[wallpaper.default]`: `directory = "~/Pictures/Wallpapers"`, `path = "~/Pictures/Wallpapers/05-kanagawa.jpg"`. Ten curated 4K sRGB wallpapers curated from MIT-licensed `omacom/omarchy` live in [assets/wallpapers/](../../assets/wallpapers/) and are symlinked into `~/Pictures/Wallpapers/` for `kaze-shell`'s Wallpaper Picker (`Super + Shift + W`).

## 2. Built-in App Theming Matrix

| Target App | Template ID | Generated Output | How `kaze-dots` Integrates It |
|---|---|---|---|
| **Hyprland** | `hyprland` | `~/.config/hypr/kaze-theme.lua` | Loaded dynamically by [hypr/hyprland.lua](../../hypr/hyprland.lua) via `pcall(require, "kaze-theme")` and `kaze_theme.apply_theme()`. Fallback Tokyo-Night borders live in `hypr/core.lua` before the first template run. State borders in `hypr/rules.lua` read `kaze_colors.error` (pinned) and `kaze_colors.secondary` (fullscreen). |
| **Foot** | `foot` | `~/.config/foot/themes/kaze-shell` | Static `include=~/.config/foot/themes/kaze-shell` in [config/foot/foot.ini](../../config/foot/foot.ini) (seeded empty on first apply so `foot --check-config` always passes), plus live per-window `-o` overrides passed by [bin/kaze-footclient](../../bin/kaze-footclient) so open `foot --server` sessions stay intact while new windows pick up theme changes immediately. |
| **GTK 3 / 4** | `gtk3`, `gtk4` | `~/.config/gtk-{3,4}.0/kaze-shell.css` | Managed natively by `kaze-shell` templates without triggering early portal startup. `gtk-3.0/gtk.css` imports `kaze-shell.css` and `kaze-thunar.css`. |
| **btop** | `btop` | `~/.config/btop/themes/kaze-shell.theme` | Auto-configured and live-reloaded (`SIGUSR2`) when opened via `Ctrl + Shift + Esc` (`kaze-tui sysmon`). |
| **Zathura** | `zathura` | `~/.config/zathura/kaze-theme` | Included at the end of [config/zathura/zathurarc](../../config/zathura/zathurarc) (`include kaze-theme`); seeded empty on first apply by `scripts/apply.sh`. |
| **imv** | `imv` | `~/.config/imv/kaze-theme` | Loaded via `$imv_config` exported in [hypr/env.lua](../../hypr/env.lua), merging the base `config/imv/config` without rewriting the symlink. |
| **Firefox** *(opt-in)* | `firefox` | `$XDG_CACHE_HOME/wal/colors.json` + native host | Add `"firefox"` to `builtin_ids` or run `kaze-shell firefox-theme` / `firefox-native-host` for Pywalfox-compatible live colors. |

## 3. Terminal Prompt & Shell Palette Alignment

- [config/starship/starship.toml](../../config/starship/starship.toml) uses **ANSI named colors only** (zero hardcoded `#RRGGBB` hex values), verified by `tests/run.lua`.
- Because Starship and Zsh (`config/zsh/`) inherit the terminal's 16-color ANSI palette from Foot, switching themes or toggling Dark/Light mode in `kaze-shell` automatically harmonizes the shell prompt and CLI tools (`eza`, `bat`, `fzf`, `btop`) with zero extra config generation.
