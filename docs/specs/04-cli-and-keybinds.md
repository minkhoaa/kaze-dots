# Spec 04 — Helper CLIs & Hyprland Keybind Matrix

## 1. Helper CLIs (`bin/kaze-*`)

All 14 executables in `bin/` (`#!/usr/bin/env lua`, except `kaze-capture` POSIX `sh`) share `lua/kaze/*`, run strictly on demand (`0 MiB` resident background RAM), and follow POSIX exit codes (`0` success, `2` invalid CLI args, non-zero + `stderr` message on runtime errors).

### `kaze-session <start|stop|lock|wake-displays>`
- `start`: renders `$XDG_RUNTIME_DIR/kaze/session.env` from `hypr_user.load()`, imports only `WAYLAND_DISPLAY`, `XDG_CURRENT_DESKTOP`, and `HYPRLAND_INSTANCE_SIGNATURE` to `systemd --user` / D-Bus, and starts `kaze-session.target`.
- `stop`: tears down active virtual-share/presentation state (`kaze-display cleanup`), stops any running `kaze-record.service` gracefully, stops `kaze-session.target`, and unsets session Wayland vars.
- `lock`: triggers `kaze-shell` lockscreen (`kaze-shell msg lock`), falling back to `loginctl lock-session`.
- `wake-displays`: re-enables display power via Hyprland 0.57 `hl.dsp.dpms({ action = "on" })`.

### `kaze-capture [--annotate FILE]`
- Forwards capture requests to `kaze-shell capture` (region capture with no args, or annotation editor via `--annotate FILE`).

### `kaze-footclient [footclient-args...]`
- Connects to the packaged `foot-server.socket` (`footclient -E --server-socket=...`), reads live color overrides from `~/.config/foot/themes/kaze-shell`, passes them via `-o`, and propagates the exact child exit status.

### `kaze-display [COMMAND]`
- Zero-daemon Hyprland 0.57 multi-monitor, presentation, and virtual-share orchestrator powered by `lua/kaze/display.lua` and `kaze-shell dmenu` (`kaze.popups`), guarded by split `flock` locks (`display-menu.lock` for popups, `display.lock` for state/Hyprland mutations with bounded wait for `--on-disconnect`/`cleanup`).
- Interactive menu (`--menu`, bound to `Super + Shift + P` / `XF86Display` and bar display slot):
  1. **Mirror Full Screen** (`mirror`, `mirror-scaled` via `wl-mirror`, `stop-mirror`)
  2. **Present Workspace** (`present [ws_id]`, `toggle-control` on `Ctrl + Super + P`, `stop-present`) — hides `kaze-shell` bar on the external monitor and manages DND safely
  3. **Virtual Share (Meet/Discord 1080p)** (`virtual-share [ws_id]`, `switch-share [ws_id]`, `toggle-window-share` on `Super + Alt + P`, `toggle-control` / `toggle-virtual-control` for fullscreen `wl-mirror` + direct focus/cursor control without moving windows or reloading Hyprland, `toggle-preview`, `stop-virtual`) — creates a `1920x1080@60` headless `kaze-share` output at `9999x0` and safely rescues windows on stop/logout
  4. **Extend / Layout** (`extend-right`, `extend-left`, `extend-up`, `external [--no-confirm]` with 15-second auto-revert confirmation against EDID-present/no-signal displays, `internal`, `auto`)
- Lifecycle hooks: `--hotplug <monitor>`, `--on-disconnect <monitor>`, `--list`, `cleanup`. Persists active monitor rules in `$XDG_RUNTIME_DIR/kaze/monitors.lua` so `hyprctl reload` preserves runtime layouts.

### `kaze-keys [--list]`
- Reads `lua/kaze/keybinds_data.lua` directly (single pure-Lua source of truth shared with `hypr/keybinds.lua`, zero compositor IPC needed for `--list`).
- Default mode opens `kaze-shell dmenu` (`Super + /`, Esc-safe).

### `kaze-project [--list] [--mode shell|nvim|split | --shell | --nvim | --split] [DIR]`
- Discovers project directories from `zoxide query -l` (frecent first) and `fd` across `cfg.project_dirs` (defaulting to existing `~/Projects`, `~/Code`, `~/src`, `~/dev`, `~/Workspace`), then prompts via `kaze-shell dmenu` (`Project > `).
- Updates `zoxide` frecency and opens the selected directory in `kaze-footclient` (`shell`, `nvim`, or `split` for Neovim + companion terminal split).

### `kaze-style [PRESET | --menu | --hub | --theme [NAME] | --themes | --current | --list] [--no-reload]`
- Thin wrapper over `kaze-shell`'s 4 native layout presets (`island`, `zentui`, `swiss`, `ghost`, plus legacy aliases such as `dynamic-island` → `island`, `omarchy` / `omarchy-rail` → `zentui`, `swiss-grid` → `swiss`, `ghost-zero` → `ghost`).
- Persists selection in `$XDG_STATE_HOME/kaze/layout-state.toml`, invokes `kaze-shell msg layout-set <preset>` live (unless `--no-reload`), opens the `kaze-shell dmenu` preset picker (`--menu`, bound to `Super + Shift + I`), routes `--hub` to `kaze-shell msg settings-open appearance`, and forwards `--themes` / `--theme <name>` to `kaze-shell msg theme-list` / `theme-set`.

### `kaze-tui <sysmon|wifi|bluetooth|audio>`
- Toggles a floating left-edge drawer (`-a kaze-tui`, matched by `hypr/rules.lua`) inside `kaze-footclient`. Primary hotkey is `Ctrl + Shift + Esc` → `kaze-tui sysmon` (`btop`, fallback `htop`/`top`). Focuses or closes an existing drawer cleanly on repeat press.

### `kaze-record [toggle|start|stop|status|--menu|--bar] [--region] [--audio[=desktop|mic|off]] [--gif]`
- `wf-recorder` capture managed via on-demand `kaze-record.service` with `flock` concurrency protection (`$XDG_RUNTIME_DIR/kaze/record.lock`).
- `--menu` opens `kaze-shell dmenu` (`Record > `) for Fullscreen/Region video, system audio (`desktop` sink monitor via `pactl`), mic input, and `ffmpeg` palettegen GIF export (or converting the last MP4 to GIF). `--bar` stops immediately when active or opens `--menu` when idle.
- Updates `kaze-shell` live status (`display-status recording|idle`, `island-activity record ...` / `island-clear record`, reset cleanly via `ExecStopPost` in `kaze-record.service`).
- Writes unique `.mp4` / `.gif` files under XDG Videos `Recordings/`, stops cleanly via `SIGINT` with `ffprobe` packet verification, and notifies on completion.

### `kaze-doctor [--offline] [--profile minimal|full] [--diff [--template PATH]] [--resources]`
- Validates required `PATH` binaries for the active profile (`minimal` vs `full`), deployed XDG symlinks (zero broken links), `kaze-shell config validate`, `kaze-shell doctor --offline`, `kaze-shell plugin list`, `foot --check-config`, `zsh -n` across `~/.zshrc`/`~/.zprofile`/`conf.d/*.zsh`, UTF-8 locale, empty `hyprctl configerrors`, matching `systemd --user` Wayland env, passive `busctl --user --activatable` portal check (never wakes portals), active PipeWire/WirePlumber, singleton daemon counts (`kaze-shell`, `foot`, plus `fcitx5` on `full`), and `0` orphan `noctalia` processes.
- `--diff`: pure-Lua drift check (`lua/kaze/toml_diff.lua`) comparing `~/.config/kaze-shell/config.toml` against `<repo>/config/kaze-shell/config.toml` to surface newly added upstream sections, keys, and list items without flagging user edits. Normal `kaze-doctor` runs also emit a `[WARN]` hint when drift exists.
- `--resources`: standalone passive `/proc` snapshot printing `kaze-shell` PSS/threads, session process PSS, active render backend telemetry (`kaze-shell inspect`), and passive portal process scan (zero D-Bus activation).

### `kaze-tune [status|apply|rollback] [--dry-run] [--json]`
- Hardware-aware sysctl, udev I/O scheduler, and NetworkManager tuner powered by pure-Lua `lua/kaze/tune.lua` with atomic apply and reversible rollback.

### `kaze-vm <up|create|start|ssh|exec|stop|rm|list|images|snapshot|sandbox|doctor|ssh-window|up-window|doctor-window|--menu>`
- Lightweight QEMU/KVM fast VM provisioner & manager (`lua/kaze/vm.lua`) with multi-distro cloud images (`alpine`, `arch`, `debian`, `ubuntu`, `fedora`, `custom`), repeatable `--forward <host>:<guest>` localhost TCP forwarding, offline qcow2 `snapshot <save|restore|list|rm> <vm> [name] [--json]`, ephemeral `sandbox [distro]` (auto-cleaned on exit unless `--keep`), `kaze-shell` VM Hub (`Super + Alt + V`), and `/vm` launcher integration.
- Open **Settings > Virtual Machines** from the System group, or choose **Control Center > Dashboard > Quick Tools > VMs**. `kaze-shell msg settings-open vm` opens Instances; `kaze-shell msg panel-open vm create` opens Quick Create in the same window.

### `kaze-mirror [--dry-run|--apply] [--fast] [--bench] [--rollback] [--menu|--tui|--tui-window] [--json] [--force]`
- Pure-Lua + `curl`/`bsdtar`/`pacman` Arch & CachyOS mirror optimizer (`lua/kaze/mirror.lua`, `lua/kaze/mirror_tui.lua`, `0` Python, `0` AUR, `0` background daemons).
- Parses active `Include = /etc/pacman.d/...` groups directly from `/etc/pacman.conf` (strictly skips unmanaged third-party repos, globs, and inline `Server`/`CacheServer` conflicts).
- **3-stage saturation protocol:** Phase 1A (`128 KiB` single `curl -Z` screen, high-RTT safe) → dynamic large stable `.pkg.tar.zst` discovery via `bsdtar` → Phase 1B (`8 MiB` warm-up) → Phase 2A (sustained single-stream `256 KiB` Lua pipe with `Q1..Q4` slow-start discard & burst-shaping detection) → Phase 2B (`4×` parallel aggregate saturation via `curl -Z`) + secondary repo freshness/size check.
- **Stage 3 (`--bench`):** adaptive mixed-size real-package `ParallelDownloads` A/B (`{3, 5, 8, 12}`) via isolated `fakeroot pacman -Sw` against staged winning mirrorlists + Pre/Post comparison.
- **Security & rollback:** zero-network `root` boundary (`--commit-plan` / `--commit-rollback`), two-layer `flock`, `db.lck` & active-service guard, symlink/allowlist enforcement, same-filesystem atomic `mktemp` + `sync` + `0644` + `rename`, `pacman-conf` post-commit verification with auto-revert, backup rotation (last 5 `.kaze-bak-*`), and transactional manifest preventing double-rollback.
- **UI integration:** The bar Mirror button opens **Settings > Optimizer > Mirror Optimizer** (`kaze-shell msg settings-open mirror`) on left click and keeps the floating TUI on right click. The standalone `--menu`, `--tui-window`, and `Ctrl + Alt + M` routes remain available. Pass `--tui --dry-run` to preview without committing.

### `kaze-thunar-action <terminal|yazi|editor|copy-path|copy-image|wallpaper|extract|compress|checksum> <path> [paths...]`
- Stateless pure-Lua Thunar custom-action helper invoked by `config/Thunar/uca.xml`: launches `kaze-footclient` / `yazi` / configured editor, copies paths or image MIME bytes via `wl-copy`, sets live `kaze-shell` wallpaper (`kaze-shell msg wallpaper-set`), compresses to `.tar.zst`, performs tarbomb/traversal-safe `bsdtar` extraction, and computes SHA256 checksums.

---

## 2. Hyprland Keybind Matrix (`lua/kaze/keybinds_data.lua`)

| Group | Keybind | Action |
|---|---|---|
| **Launchers** | `Super` (tap) / `Super + Space` | Toggle `kaze-shell` app launcher |
| **Launchers** | `Super + A` / `Super + I` | Control Center (`kaze-shell msg cc-toggle`) |
| **Launchers** | `Super + N` | Notifications panel (`kaze-shell msg panel-toggle notifications`) |
| **Launchers** | `Super + Alt + T` / `Super + Shift + I` | Visual Style Hub (`kaze-style --hub`) / Layout menu (`kaze-style --menu`) |
| **Launchers** | `Super + /` | Keybinds panel (`kaze-shell msg panel-toggle keybinds`) |
| **Launchers** | `Super + Shift + T` / `Super + Alt + L` | Toggle Dark / Light mode / Cycle layout preset (`kaze-shell msg layout-next`) |
| **Launchers** | `Super + Alt + I` | Toggle Dynamic Island (`kaze-shell msg island-toggle`) |
| **Launchers** | `Super + Shift + W` | Open native wallpaper picker (`kaze-shell msg launcher-open /wall`) |
| **Launchers** | `Super + V` | Clipboard history (`kaze-shell msg clipboard-toggle`) |
| **System** | `Ctrl + Alt + Delete` | Session power menu (`kaze-shell msg session-menu-toggle`) |
| **System** | `Super + L` | Lock screen (`kaze-session lock`) |
| **System** | `Ctrl + Alt + C` | Dismiss active notifications (`locked`) |
| **System** | `Super + Shift + N` | Toggle Do Not Disturb (`kaze-shell msg dnd-toggle`) |
| **System** | `Super + Shift + D` | Toggle Night Light (`kaze-shell msg nightlight-toggle`) |
| **System** | `Super + Shift + E` / `Super + Shift + B` | Toggle Canvas edit / Dock (`kaze-shell msg canvas-edit-toggle` / `dock-toggle`) |
| **System** | `Super + Shift + Z` | Toggle Focus / Game Mode (`hl.config` + DND, `0` extra processes) |
| **System** | `Super + Esc` | Enter/exit VM keybind `passthrough` submap |
| **System** | `Super + Shift + P` / `XF86Display` | Display / Present / Virtual Share menu (`kaze-display --menu`) |
| **System** | `Super + Alt + P` | Push/pull window to shared workspace (`kaze-display toggle-window-share`) |
| **System** | `Ctrl + Super + P` | Toggle control presented / virtual-share workspace (`kaze-display toggle-control`) |
| **System** | `Ctrl + Super + Alt + R` | Reload `kaze-shell` & Hyprland (`kaze-shell msg reload && hyprctl reload`) |
| **Apps** | `Super + Return` / `Super + T` | Terminal (`kaze-footclient -N`) |
| **Apps** | `Super + W` / `Super + C` / `Super + E` | Browser / Editor (`codium`/`code`/`nvim`) / File manager (`thunar`, fallback `yazi`) |
| **Apps** | `Super + O` / `Super + Shift + O` | Project switcher (`kaze-project`) / Neovim + terminal split |
| **Tools** | `Super + Alt + W` | Cycle next wallpaper (`kaze-shell msg wallpaper-next`) |
| **Tools** | `Super + Alt + B` / `Ctrl + Alt + V` / `Super + Alt + A` | Bluetooth / Audio TUI drawer (`kaze-tui bluetooth` / `kaze-tui audio`) |
| **Tools** | `Ctrl + Shift + Esc` | Floating `btop` drawer (`kaze-tui sysmon`) |
| **Tools** | `Ctrl + Alt + M` | Mirror Optimizer TUI (`kaze-mirror --tui-window`) |
| **Tools** | `Super + Alt + V` / `Super + Shift + V` | Virtual Machines Hub (`kaze-shell msg panel-toggle vm`) / Quick VM menu (`kaze-vm --menu`) |
| **Capture** | `Print` / `Super + Shift + S` / `Super + Shift + Alt + S` | Full / Region / Window capture (`kaze-shell msg capture ...`) |
| **Capture** | `Super + Shift + C` | Pick screen color (`kaze-shell msg color-picker`) |
| **Capture** | `Ctrl + Alt + R` / `Super + Shift + Alt + R` / `Super + Shift + R` | Toggle Full / Region recording / Recording menu (`kaze-record`) |
| **Windows** | `Super + Q` | Close active window |
| **Windows** | `Super + F` / `Super + Alt + F` | Toggle fullscreen / maximize |
| **Windows** | `Super + Alt + Space` / `Super + P` | Toggle float / pin |
| **Windows** | `Ctrl + Super + \` / `Ctrl + Super + Alt + \` / `Super + Alt + \` | Center / Normalize (55%×70%) / Pin as PiP |
| **Windows** | `Super + Tab` / `Alt + Tab` (`Shift + Alt + Tab`) | Workspace Overview (`panel-toggle overview`) / Window Switcher (`switcher-open --hold next\|prev`) |
| **Windows** | `Super + ,` / `Super + Alt + ,` | Kaze Settings (`settings-toggle`) / Reload plugins (`plugin reload all`) |
| **Windows** | `Super + Ctrl + ,` / `Super + Shift + ,` / `Super + U` / `Ctrl + Alt + Tab` | Toggle / Lock / Ungroup / Cycle window group |
| **Windows** | `Ctrl + Super + R` | Enter `resize` submap (`H/J/K/L`/Arrows ±5%, `Esc`/`Return` exit; shows `kaze-submap` HUD pill) |
| **Windows** | `Super + -/=` / `Super + Shift + -/=` / `Super + Alt + Arrows` | Resize active window (±10%) |
| **Windows** | `Super + Arrows / H J K` · `Super + Shift + Arrows` | Focus / Move window direction |
| **Windows** | `Super + LMB / Z` · `Super + RMB / X` | Drag / Resize window |
| **Workspaces** | `Super + 1..0` · `Super + Shift / Alt + 1..0` | Switch / Move window to workspace `1..10` |
| **Workspaces** | `Super + Scroll` / `Ctrl + Super + Left/Right` / `Super + Page_Up/Down` | Cycle workspaces (and `+Shift`/`+Alt` to move window) |
| **Workspaces** | `Super + S` / `Super + Alt + S` / `Ctrl + Super + Shift + Up/Down` | Toggle / Move in & out of `special:scratch` |
| **Workspaces** | `Super + M` / `Super + D` / `Super + R` (+ `Super + Alt + M/D/R`) | Toggle / move window to special workspaces (`music`, `communication`, `todo`) |
| **Media** | `XF86AudioRaise/LowerVolume`, `XF86AudioMute` (`Super + Shift + M`), `XF86AudioMicMute` | `kaze-shell` volume/mic OSD (`locked`) |
| **Media** | `XF86MonBrightnessUp/Down` | `kaze-shell` brightness OSD (`locked`) |
| **Media** | `XF86AudioPlay/Next/Prev/Stop` (`Ctrl + Super + Space / = / - / Backspace`) | `kaze-shell` media controls (`locked`) |
