# Spec 01 — Architecture & Runtime Model (`kaze-shell` Native)

## 1. High-Level Model

`kaze-dots` separates **native Rust Wayland shell rendering (`kaze-shell`)** from **lightweight Hyprland Lua configuration and on-demand CLI helpers**:

```text
  ~/.config/kaze-shell/config.toml        (Layer 1 defaults; user-editable)
  ~/.local/state/kaze-shell/settings.toml (Layer 2 GUI/IPC overrides; atomic writes)
  ~/.local/state/kaze/layout-state.toml   (Active preset: island | zentui | swiss | ghost)
         │
         ▼  [kaze-shell (Rust, kaze-shell.service)]
         │   ├─ Bar, Dynamic Island (live activities + Focus Timer), Dock, Switcher, Launcher (dmenu), Control Center
         │   ├─ Notifications, OSD, Wallpaper, Idle/DPMS, Lockscreen, Night Light, Polkit, Capture (`kaze-pin`, OCR, QR, OKLCH picker)
         │   └─ Built-in Theme Templates:
         │        ├─ ~/.config/hypr/kaze-theme.lua        (required live by hypr/hyprland.lua)
         │        ├─ ~/.config/foot/themes/kaze-shell     (included by foot.ini & kaze-footclient)
         │        ├─ ~/.config/gtk-{3,4}.0/kaze-shell.css (imported without waking portals)
         │        ├─ ~/.config/btop/themes/kaze-shell.theme
         │        ├─ ~/.config/zathura/kaze-theme         (included by zathurarc)
         │        ├─ ~/.config/imv/kaze-theme             (loaded via $imv_config)
         │        └─ optional firefox (kaze-shell firefox-theme / firefox-native-host)

  ~/.config/hypr/user.lua          (Optional per-machine Hyprland overrides)
         +
  ~/.config/kaze/profile           ("minimal" or "full")
         │
         ▼  [Hyprland 0.57+ native Lua engine: hypr/hyprland.lua]
             ├─ env.lua      (Wayland/toolkit env, UTF-8 locale, optional fcitx5 & hybrid GPU)
             ├─ core.lua     (dwindle, 0px rounding, 2px border, animations, input, 3-finger swipe)
             ├─ rules.lua    (window/workspace rules, smart_gaps, kaze-shell-no-anim layer rule)
             ├─ execs.lua    (kaze-session start/stop, monitor.added/removed hotplug hooks)
             └─ keybinds.lua (single-source bindings from lua/kaze/keybinds_data.lua)
```

### Key Architectural Invariant
- **Zero persistent Lua, Python, or Node processes run in the background.**
- Lua runs only inside Hyprland 0.57+ during config load/reload and as short-lived CLI commands (`bin/kaze-*`).
- `kaze-shell` runs offline/zero-telemetry by default, rendering via dynamic EGL/GLES2 (`wl_egl_window`) with software `wl_shm` fallback, using a single shared `current_thread` Tokio runtime + shared Session/System D-Bus connections, and zero Qt/GTK/Electron/wgpu runtime dependencies.

## 2. Runtime Process Graph (Steady-State Idle)

In the `minimal` profile, `kaze-session.target` runs **2 resident native daemons**:

| Service / Unit | Process | Role | Notes |
|---|---|---|---|
| `kaze-shell.service` | `kaze-shell daemon` | Native Rust Wayland shell (bar, island, dock, launcher, notifications, OSD, idle, lock, wallpaper, capture, clipboard, Control Center, Settings) | EGL/GLES2 GPU + `wl_shm` fallback; single Tokio runtime; zero early portals |
| `foot-server.service` + `foot-server.socket` | `foot --server=3` | Shared terminal daemon for instant `kaze-footclient` and `kaze-tui` windows | Uses Arch's packaged unit via systemd drop-ins; never restarted on theme switches |

Optional / on-demand units:
- `kaze-fcitx5.service`: enabled via `ExecCondition` when `profile = "full"` (or `fcitx5 = true` in `user.lua`). Fcitx5 uses native Wayland `text-input-v3` where supported and `XMODIFIERS=@im=fcitx` for X11. It seeds `fcitx5/config` (`Ctrl+Space` and `Ctrl+Shift` toggle, `ShareInputState=All`) only when absent. The choice of input method stays with the user. Adds `0 MiB` in `minimal`.
- `kaze-record.service`: on-demand `wf-recorder` unit started/stopped by `bin/kaze-record`, bound to `kaze-session.target` and finalized gracefully with `SIGINT` on logout.
- Portal services (`xdg-desktop-portal`, `xdg-desktop-portal-hyprland`, `xdg-desktop-portal-gtk`): strictly D-Bus-activatable on demand (`0` early portals at `T0`). Hyprland sets `HYPRLAND_NO_SD_VARS=1` so `kaze-session start` exports only the minimal Wayland activation variables (`WAYLAND_DISPLAY`, `XDG_CURRENT_DESKTOP=Hyprland`, `HYPRLAND_INSTANCE_SIGNATURE`) to `systemd --user` / D-Bus.

## 3. Configuration Resolution & Ownership

1. **`kaze-shell` (`~/.config/kaze-shell/config.toml` + `settings.toml`)**:
   - `config.toml` is seeded once as an editable copy from `config/kaze-shell/config.toml` on first `scripts/apply.sh`.
   - GUI/IPC edits persist atomically into `settings.toml` without rewriting `config.toml`; active layout preset persists in `$XDG_STATE_HOME/kaze/layout-state.toml`.
   - Run `kaze-doctor --diff` after updating the repo to inspect newly added upstream sections, keys, or list items in `config/kaze-shell/config.toml`.
2. **Hyprland Settings (`lua/kaze/hypr_user.lua` & `hypr/hyprland.lua`)**:
   - Deep-merges built-in defaults → `~/.config/kaze/profile` → optional `~/.config/hypr/user.lua` (loaded in an isolated environment via `loadfile(..., "t", {})` with `pcall` fallback so syntax errors never break Hyprland startup).
   - `hypr/hyprland.lua` registers an early rescue terminal bind (`Super + Shift + Return` → `foot`) immediately after loading `cfg`, and wraps each sub-module (`env`, `core`, `rules`, `execs`, `keybinds`) plus `kaze_theme.apply_theme()` in `pcall`, logging failures to `stderr` so a broken module never blocks `keybinds`.
   - Runtime display overrides (from `kaze-display`) are persisted per session in `$XDG_RUNTIME_DIR/kaze/monitors.lua` and re-applied on `hyprctl reload`.
3. **Zsh & Daily-Driver Apps (`config/zsh/`, `config/starship/`, `config/yazi/`, `config/zathura/`, `config/imv/`, `config/mimeapps.list`)**:
   - Modular `conf.d/*.zsh` (`10-options`, `20-completion`, `30-keybinds`, `40-tools`, `50-aliases`, `60-prompt`, `70-greet`) with atomic `$XDG_CACHE_HOME/zsh/` init caching (`_kaze_cache_source`) for guarded optional tools (`fzf`, `zoxide`, `dircolors`, `starship`) plus `eza`, `bat`, `ripgrep`, `fd`.
   - Personal machine overrides live in `~/.config/zsh/user.zsh` and `~/.config/zsh/zprofile.local` (never overwritten by `apply.sh`).
   - Omarchy-sharp flat configs for `yazi` (Foot Sixel previews, ANSI theme, Vim keymap), `zathura`, `imv`, `mimeapps.list`, and `applications/yazi.desktop`.

## 4. Module Boundaries

```text
lua/kaze/
├── capture.lua        # Output/region geometry & XDG target path helpers for kaze-record
├── display.lua        # Pure-Lua monitor/workspace parser, hl.monitor planner, hotplug guards
├── fs.lua             # Atomic writes (.tmp -> os.rename), mkdir_p, shell_quote, UTF-8 locale
├── hypr_user.lua      # Defaults + ~/.config/kaze/profile + safe ~/.config/hypr/user.lua loader
├── json.lua           # Strict pure-Lua JSON decoder (UTF-16 surrogates) & deterministic encoder
├── keybinds_data.lua  # Single pure-Lua shortcut registry shared by hypr/keybinds.lua & kaze-keys
├── mirror.lua         # Pure-Lua pacman.conf parser, saturation math (Q1..Q4, B1/B4), validators
├── mirror_tui.lua     # Pure-Lua 5-screen Omarchy ANSI TUI & sudo TTY handoff adapter
├── popups.lua         # Shared `kaze-shell dmenu` picker wrapper
├── projects.lua       # Pure-Lua zoxide/fd project discovery & launch command builder
├── session.lua        # kaze-session.target lifecycle, session.env renderer, lock/DPMS helpers
├── styles.lua         # Layout preset aliases, template rendering, and style metadata
├── theme_hub_tui.lua  # Pure-Lua theme/style hub TUI helper
├── toml_diff.lua      # Pure-Lua kaze-shell config.toml section/key/list drift checker
├── tune.lua           # Pure-Lua hardware/network sysctl, udev, and NM planner
├── utility.lua        # Shared systemd user unit query/start/stop helpers
└── vm.lua             # Pure-Lua multi-distro QEMU/KVM, port-forward, and cloud-init planner
```

## 5. Installation & Symlink Map

`scripts/apply.sh` backs up any overwritten pre-existing files into `$XDG_CONFIG_HOME/.kaze-backup-<timestamp>/`, writes a manifest (`installed.list`, `backed_up.list`) and a reversible `rollback.sh`, and updates `$XDG_CONFIG_HOME/kaze/last-backup`.

| Target Path | Source / Type |
|---|---|
| `$XDG_DATA_HOME/kaze-dots/lua/kaze` | Symlink → `<repo>/lua/kaze` |
| `$XDG_DATA_HOME/applications/yazi.desktop` | Symlink → `<repo>/config/applications/yazi.desktop` |
| `$XDG_CONFIG_HOME/hypr/{hyprland,env,core,rules,execs,keybinds}.lua` | Symlink → `<repo>/hypr/*.lua` |
| `$XDG_CONFIG_HOME/hypr/xdph.conf` | Symlink → `<repo>/config/hypr/xdph.conf` |
| `$XDG_CONFIG_HOME/hypr/user.lua` | Seeded once from `templates/hypr-user.lua.example` (auto-seeding `drm_devices` + `prefer_mesa_egl` on hybrid laptops when absent); never overwritten or deleted on rollback |
| `$XDG_CONFIG_HOME/kaze-shell/config.toml` | Seeded editable file from `config/kaze-shell/config.toml`; preserved across re-applies |
| `$XDG_CONFIG_HOME/kaze-shell/palettes/*.json` | Symlinks → `<repo>/config/kaze-shell/palettes/*.json` (8 Version-2 custom palettes) |
| `~/Pictures/Wallpapers/*.jpg` | Symlinks → `<repo>/assets/wallpapers/*.jpg` (10 bundled 4K MIT-licensed wallpapers; user-owned wallpapers preserved) |
| `$XDG_CONFIG_HOME/foot/foot.ini` | Symlink → `<repo>/config/foot/foot.ini` |
| `$XDG_CONFIG_HOME/foot/themes/kaze-shell` | Empty placeholder created on first apply (plus symlink at `~/.config/foot/themes/kaze-shell` when `XDG_CONFIG_HOME` is customized); populated live by `kaze-shell`'s `foot` template |
| `$XDG_CONFIG_HOME/gtk-3.0/{settings.ini,kaze-thunar.css,gtk.css,kaze-shell.css}` & `$XDG_CONFIG_HOME/gtk-4.0/kaze-shell.css` | Symlinks + managed `gtk.css` imports (`kaze-shell.css`, `kaze-thunar.css`) |
| `$XDG_CONFIG_HOME/Thunar/{uca.xml,accels.scm}` & `$XDG_CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml/thunar.xml` | Symlinked custom actions (`uca.xml`) + editable seeded shortcuts & xfconf defaults |
| `$XDG_CONFIG_HOME/starship.toml` | Symlink → `<repo>/config/starship/starship.toml` |
| `$XDG_CONFIG_HOME/fastfetch/config.jsonc` | Symlink → `<repo>/config/fastfetch/config.jsonc` |
| `$XDG_CONFIG_HOME/yazi/{yazi,theme,keymap}.toml` | Symlinks → `<repo>/config/yazi/*.toml` |
| `$XDG_CONFIG_HOME/zathura/zathurarc` | Symlink → `<repo>/config/zathura/zathurarc` |
| `$XDG_CONFIG_HOME/imv/config` | Symlink → `<repo>/config/imv/config` |
| `$XDG_CONFIG_HOME/mimeapps.list` | Symlink → `<repo>/config/mimeapps.list` |
| `$XDG_CONFIG_HOME/xdg-terminals.list` | Symlink → `<repo>/config/xdg-terminals.list` |
| `$XDG_CONFIG_HOME/{chrome,chromium,brave,microsoft-edge-stable}-flags.conf`, `vivaldi-stable.conf` | Symlinks → `<repo>/config/browsers/chromium-flags.conf` (comment-free `ParallelDownloading`, `QUIC`, and `--ozone-platform-hint=auto`) |
| `~/.zshrc`, `~/.zprofile`, `$XDG_CONFIG_HOME/zsh/conf.d` | Symlinks → `<repo>/config/zsh/{zshrc,zprofile,conf.d}` |
| `$XDG_CONFIG_HOME/systemd/user/` | Symlinks → `<repo>/config/systemd/user/` units and `foot-server` drop-ins |
| `~/.local/bin/kaze-*` | Symlinks → `<repo>/bin/kaze-*` (14 helper CLIs) + `<repo>/kaze-shell/target/release/kaze-shell` |
| `$XDG_CONFIG_HOME/kaze/profile` & `$XDG_STATE_HOME/kaze/layout-state.toml` | Active profile (`minimal`/`full`) and active `kaze-shell` layout preset (`island`, `zentui`, `swiss`, `ghost`) |
| `$XDG_RUNTIME_DIR/kaze/` | Private (`0700`) per-session runtime state (`session.env`, `display-state.json`, `monitors.lua`, `record.*`) |
