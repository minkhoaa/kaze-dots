# kaze-dots

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Lightweight, keyboard-first dotfiles for **Hyprland 0.57+ (Lua)** + **`kaze-shell` (native Rust Wayland shell)** + **Foot** + **Zsh** on Arch Linux / CachyOS.

Built around Arch `[core]`/`[extra]` packages plus **`ttf-rubik-vf` (AUR)** (offline at runtime, zero-telemetry) with a clean one-command TUI installer, atomic conflict replacement, optional Btrfs/Snapper snapshots, reversible rollback, **4 native layout presets**, **built-in + 8 custom palettes + Material 3 wallpaper themes**, **10 curated 4K wallpapers**, and **`kaze-shell greeter`** (`greetd`) styled to match out of the box.

![kaze-dots default Island preset with Kanagawa theme](assets/screenshots/island.webp)

- `main` — current setup powered by **`kaze-shell`** (native Rust Wayland shell & greeter)
- `legacy-noctalia` — previous Noctalia Shell v5.x (C++) setup
- `legacy-waybar` — previous Waybar / swaybg / Fnott / Fuzzel / Hyprlock setup

## Quick Start

Fresh Arch Linux / CachyOS one-liner (installs `git` if missing, clones cleanly, and launches the interactive TUI installer):

```sh
bash <(curl -fsSL https://raw.githubusercontent.com/minkhoaa/kaze-dots/main/scripts/bootstrap.sh)
```

To install from a specific branch or tag, pass `--branch <ref>` (e.g. `--branch v0.1.0`):

```sh
bash <(curl -fsSL https://raw.githubusercontent.com/minkhoaa/kaze-dots/main/scripts/bootstrap.sh) --branch v0.1.0
```

Or pass flags directly through to `install.sh`:

```sh
# Preview exact packages, GPU detection, Snapper availability, and actions without writing anything
./scripts/install.sh --profile full --dry-run

# Default installs: island preset + Kanagawa (4K wallpaper & theme) + kaze greeter + yay-bin
./scripts/install.sh --profile minimal --style island
./scripts/install.sh --profile full --style island

# Customize Display Manager (--dm kaze|ly|greetd|none), AUR helper (--aur yay-bin|paru-bin|none), or snapshots (--snapshot|--no-snapshot)
./scripts/install.sh --profile full --dm ly --aur paru-bin
./scripts/install.sh --profile minimal --dm none --aur none --no-snapshot

# Apply dotfiles only (skip pacman, system setup, DM, and AUR helper)
./scripts/install.sh --skip-packages
```

### Rollback & OS Snapshots

```sh
# Restore user dotfiles/symlinks/seeded configs (unprivileged; preserves ~/.config/hypr/user.lua)
"$(cat ~/.config/kaze/last-backup)/rollback.sh"

# Also revert recorded system changes (login shell, newly enabled systemd/DM units, greetd config backup)
"$(cat ~/.config/kaze/last-backup)/rollback.sh" --system
```

- **Scope:** Default `rollback.sh` restores only user configuration files under `$HOME`/`$XDG_CONFIG_HOME` (never touches `hypr/user.lua`). Adding `--system` reverts recorded shell, service, and Display Manager changes while **never** auto-removing packages (newly installed packages are recorded in `packages-added.list`).
- **Full OS Rollback (Btrfs / Snapper):** If `snapper` is configured for `root`, `install.sh` automatically creates a `pre`/`post` snapshot pair around installation (disable with `--no-snapshot`, require with `--snapshot`) and prints the exact `sudo snapper -c root undochange <pre>..<post>` command.

## Layout Presets (4 Native Presets)

Switch live anytime with `Super + Alt + L` (`kaze-shell msg layout-next`), `kaze-shell msg layout-set <preset>`, `Super + Shift + I` (`kaze-style --menu`), or `kaze-style <preset>` (persisted in `$XDG_STATE_HOME/kaze/layout-state.toml`, 0 extra daemons, 0 polling). Presets update `kaze-shell`'s bar/island/overlay styling and Hyprland borders/corners/gaps cleanly (old aliases like `dynamic-island`, `omarchy`, `omarchy-rail`, `swiss-grid`, `ghost-zero` map to these 4 presets). Dynamic Island expands on media, recording, display sharing, and the built-in focus/Pomodoro timer (`kaze-shell msg timer ...`), with opt-in OSD absorption (`island.absorb_osd = true`):

| Preset | Preview | Summary |
| --- | --- | --- |
| `island` *(New installs)* | ![island](assets/screenshots/island.webp) | Centered Dynamic Island pill expanding on media, record & share; `12px` corners & compositor blur |
| `zentui` | ![zentui](assets/screenshots/zentui.webp) | Left `42px` Material 3 rail with pill active workspace and rounded shell chrome; square Hyprland windows |
| `swiss` | ![swiss](assets/screenshots/swiss.webp) | Warm paper-light `30px` text strip, `1px` hairline borders, `0px` corners |
| `ghost` | ![ghost](assets/screenshots/ghost.webp) | Auto-hide zero-chrome edge-to-edge workspace (`kaze-shell msg bar-peek` to reveal) |

## Benchmarks & Resource Budgets

For the native shell, see the [controls and settings](docs/kaze-shell-controls.md),
[compositor guide](docs/kaze-shell-compositors.md), and
[VM verification protocol](docs/specs/05-verification-and-benchmarks.md).

`tests/vm/verify-kaze-shell.sh` enforces the following cold **T0** idle budgets on a 1920×1080 Arch Linux KVM guest (`45s` settle, `60s` sample, zero early portals):

| Metric | T0 Budget (`kaze-shell`) |
| --- | --- |
| **Shell daemon PSS** (`kaze-shell.service`) | **≤ 65 MiB** (**≤ 80 MiB** with wallpaper + plugin) |
| **Shell + Session PSS** (`kaze-shell` + `foot --server` + passive session) | **≤ 95 MiB** |
| **Idle CPU** | **≤ 0.20%** |
| **Context switches** | **≤ 5.0 CS/s** |
| **Early XDG portals at T0** | **0** |
| **Shell daemon threads** | **≤ 7** |
| **Resident shell daemons (`minimal` / `full`)** | **2** (`kaze-shell`, `foot`) / **3** (+ `fcitx5`) |

## GPU Compatibility

`install.sh` automatically classifies DRM hardware via `/sys/class/drm` and adapts Hyprland/greeter settings without touching existing `~/.config/hypr/user.lua`:

| Hardware | Status | Installer & Runtime Behavior | Notes / Prerequisites |
| --- | --- | --- | --- |
| **Intel iGPU** | Tested | Works out of the box (Mesa `iris`/`crocus`) | Zero extra configuration required |
| **AMD (iGPU / dGPU)** | Supported | Works out of the box (Mesa `radeonsi`) | Zero extra configuration required |
| **Hybrid Laptop (Intel/AMD + NVIDIA)** | Tested | Auto-seeds `drm_devices` (iGPU) + `prefer_mesa_egl = true` into new `~/.config/hypr/user.lua` | Append `:/dev/dri/cardX` if an external port is wired to dGPU; pin a colon-free udev symlink if card numbers swap across reboots |
| **Desktop Single NVIDIA** | Supported | Prints preflight reminder; leaves `user.lua` clean | Requires `nvidia-open` (or `nvidia`) driver and `nvidia_drm.modeset=1` kernel parameter |
| **VM (QEMU/KVM VirGL)** | Tested (CI/VM) | Auto-adds `WLR_NO_HARDWARE_CURSORS=1` to `kaze-greeter` | Verified headless & GTK GL at `1920×1080` (single & dual monitor) |

## Highlights

- **Compositor & Session:** Hyprland 0.57+ configured natively in Lua (`hypr/*.lua`, hardened with per-module `pcall` isolation and an early `Super + Shift + Return` rescue terminal bind), systemd user session (`kaze-session.target`), automatic hybrid-GPU `user.lua` seeding, and on-demand XDG portals.
- **`kaze-shell` & Greeter:** Native Rust Wayland shell (`kaze-shell`, EGL/GLES2 GPU renderer with `wl_shm` fallback, single shared Tokio runtime + shared Session/System D-Bus connections, offline/zero-telemetry, unified KDS concentric radii & `8px` bar-anchored popovers) plus **`kaze-shell greeter`** (via `greetd`, 0 Qt/GTK/Xorg) pre-seeded with the **Kanagawa** theme & 4K wallpaper. Built-in templates live-theme Hyprland, Foot, GTK3/4, `btop`, `zathura`, `imv`, and optional `firefox`.
- **Palettes & 10 Curated 4K Wallpapers:** Built-in schemes (default **Kanagawa**) + 8 bundled Version-2 custom palettes (`Kaze-Swiss`, `Kaze-Phosphor`, `Kaze-Amber`, `Kaze-Retro90s`, `Kaze-RosePine`, `Kaze-Everforest`, `Kaze-Monochrome`, `Kaze-Sakura`) + Material 3 dynamic wallpaper palettes + 10 MIT-licensed 4K wallpapers in [assets/wallpapers/](assets/wallpapers/) linked into `~/Pictures/Wallpapers/` (`Super + Shift + W`).
- **Terminal & Shell:** Foot (`foot --server` + live-themed `kaze-footclient`), modular Zsh (`~/.zprofile`, `~/.zshrc`, `conf.d/*.zsh`) with atomic init caching (`$XDG_CACHE_HOME/zsh/` for `starship`, `fzf`, `zoxide`, `dircolors`), and pure-ANSI single-line Starship prompt.
- **Input methods (`full` profile):** Fcitx5 supports user-configured input methods. `Ctrl + Shift` and `Ctrl + Space` toggle the active input method.
- **Safe, Coexistence-Aware Installer:** Syncs via `pacman -Syu --needed`, resolves hard audio conflicts (`pulseaudio` / `pipewire-media-session`) **atomically** inside one `pacman` transaction via `--ask=4` (zero `pacman -Rdd`), refuses to overwrite existing Display Managers (`sddm`, `gdm`, `lightdm`, etc.) or active network stacks (`systemd-networkd`, `iwd`, `dhcpcd`, `netctl`), creates optional Snapper pre/post snapshots, records system changes for `rollback.sh --system`, builds `kaze-shell` and **`yay-bin`** cleanly, and verifies with `kaze-doctor --offline`. Progress and errors go to the terminal; the installer does not write log files.

## Profiles

| Profile | Official Packages | Included |
| --- | --- | --- |
| `minimal` | 29 official + `ttf-rubik-vf` (AUR) | Hyprland, Foot, Zsh (+ plugins), PipeWire/WirePlumber, NetworkManager, BlueZ, `btop`, CaskaydiaCove Nerd Font, Rubik (UI & clock), Noto CJK font collection, Lua, XDG portals (+ `kaze-shell` built from `kaze-shell/`) |
| `full` | 53 official + `ttf-rubik-vf` (AUR) | Everything in `minimal` + Thunar, `papirus-icon-theme`, `xdg-user-dirs`, Yazi (Sixel), Zathura, `imv`, `wf-recorder`/`ffmpeg`/`wl-mirror`, `gnome-keyring`, `fcitx5`, Noto fonts (Latin/Emoji), `fzf`, `zoxide`, `eza`, `bat`, `ripgrep`, `fd`, `starship`, `fastfetch` |

*(Default add-ons: `greetd` + `kaze-shell greeter` for login screen and `base-devel` + `git` for `yay-bin` + AUR fonts; pass `--dm none --aur none` to skip the DM and AUR helper.)*

## Repo Layout

```text
kaze-shell/              Native Rust Wayland desktop shell, lock worker, greeter & Luau plugin runtime
hypr/                    Hyprland Lua config (env, core, rules, execs, keybinds)
config/kaze-shell/       Default kaze-shell config (Kanagawa, offline, templates) + 8 custom palettes
assets/wallpapers/       10 curated 4K MIT-licensed wallpapers (linked into ~/Pictures/Wallpapers/)
assets/screenshots/      WebP showcase gallery
config/foot/             Foot terminal config (includes live kaze-shell theme)
config/gtk-3.0/          GTK3 settings (adw-gtk3-dark) & kaze-shell CSS for Thunar
config/Thunar/           Thunar custom actions (uca.xml) & keyboard shortcuts (accels.scm)
config/xfce4/            Seeded minimal Thunar xfconf defaults (thunar.xml)
config/yazi/             Yazi config (Foot Sixel previews, ANSI theme, Vim keymap)
config/zathura/          Minimal flat Zathura PDF viewer config (includes live kaze-theme)
config/imv/              Minimal Wayland imv image viewer config (live-themed via imv_config)
config/mimeapps.list     Default XDG file associations (thunar, imv, zathura)
config/xdg-terminals.list Default XDG terminal priority (footclient, foot)
config/browsers/         Shared Chromium-family flags (Wayland ozone-platform-hint=auto, ParallelDownloading, QUIC)
config/starship/         Single-line ANSI Starship prompt config
config/fastfetch/        Minimal ANSI-colored Fastfetch system info config
config/zsh/              Modular Zsh config (~/.zprofile, ~/.zshrc, conf.d/*.zsh)
config/systemd/user/     Session target and user service units (kaze-shell, Foot, Fcitx5, Recorder)
examples/plugins/        Opt-in reference Luau plugins (quick-notes, arch-updates; plugin_api = 60)
lua/kaze/                Pure-Lua helper modules (hypr_user, display, projects, mirror, session, styles, tune, vm, toml_diff)
bin/                     14 small Lua helper CLIs for compositor/system workflows
scripts/                 Bootstrap, modular installer (install.sh, install-lib.sh, install-tui.sh, packages.sh), apply/rollback, nested dev session (dev-nested.sh), and VM launcher
templates/               Example ~/.config/hypr/user.lua override file
tests/                   Unit, integration, and isolated VM verification suites
docs/specs/              Architecture, layout presets, theming, CLI/keybinds, and benchmark specs
```

### Helper CLIs (`bin/`)

- `kaze-session` — start/stop `kaze-session.target`, lock screen, wake displays
- `kaze-capture` — forward region/annotated capture to `kaze-shell capture`
- `kaze-footclient` — launch `footclient` with live `kaze-shell` theme overrides
- `kaze-style` — thin wrapper over `kaze-shell`'s 4 layout presets (`island`, `zentui`, `swiss`, `ghost` + legacy aliases), `layout-state.toml`, and `kaze-shell` Appearance Settings
- `kaze-display` — multi-monitor layout picker, HDMI presentation, and Virtual Share 1080p (Meet/Discord)
- `kaze-record` — full/region screen, audio & GIF recording (`wf-recorder` + `ffmpeg`, `kaze-shell dmenu`)
- `kaze-mirror` — Arch/CachyOS HTTPS mirror ranker & `ParallelDownloads` benchmark (`--tui-window`, `--apply`, `--rollback`)
- `kaze-tune` — hardware-aware sysctl, udev I/O scheduler & NetworkManager tuning with dry-run JSON and rollback
- `kaze-vm` — lightweight QEMU/KVM fast VM provisioner & manager (`up`, `--forward <host>:<guest>`, offline `snapshot save|restore|list|rm`, ephemeral `sandbox [distro]`, `ssh-window`, `up-window`, `--menu`, `kaze-shell` VM Hub + `/vm` launcher)
- `kaze-project` — `zoxide`/`fd` project switcher (Foot shell, Neovim + terminal split, `--snapshot-save`/`--snapshot-restore`)
- `kaze-keys` — searchable Hyprland shortcut list (`kaze-shell dmenu`)
- `kaze-tui` — toggle floating `btop` window
- `kaze-thunar-action` — Thunar custom actions (`terminal`, `yazi`, `editor`, `copy-path`, `copy-image`, `wallpaper`, tarbomb-safe `extract`, `compress`, `checksum`)
- `kaze-doctor` — health check for binaries, symlinks, configs, portals, services, `kaze-shell` config drift (`--diff`), and passive `/proc` PSS/thread/portal snapshot (`--resources`)

## Main Keybinds

Press `Super + /` anytime to open the `kaze-shell` Keybinds panel (or run `kaze-keys` / launcher `/k`).

| Keybind | Action |
| --- | --- |
| `Super` (tap) / `Super + Space` | App launcher (providers: `/p`, `/clip`, `/k`, `/theme`, `/ssh`, `/kill`, `/svc`, `/vm`, `/win`, `/wall`, `/pan`; dev utils: `=uuid`, `=epoch`, `=b64`, `=b64d`, `=#hex`/`=rgb()`/`=hsl()`) |
| `Super + Return` / `Super + T` (`Super + Shift + Return`) | Terminal (`foot`; `Super + Shift + Return` rescue bind registered before config modules) |
| `Super + O` / `Super + Shift + O` | Project switcher (`zoxide`/`fd`) / Neovim + terminal split |
| `Super + Shift + Z` | Focus / Game Mode (0 animations/blur/gaps + DND) |
| `Super + A` / `Super + I` / `Super + N` | Control Center / Notifications panel |
| `Super + Alt + T` / `Super + Shift + I` | Visual style hub (`kaze-style --hub`) / Layout preset menu (`kaze-style --menu`) |
| `Super + Shift + T` / `Super + Alt + L` | Toggle Dark / Light mode / Cycle layout preset |
| `Super + Shift + W` | Wallpaper picker |
| `Super + V` | Clipboard history (pause toggle / `clipboard-pause`, color swatch, Open URL/Path, Single Line) |
| `Super + /` | Keybinds panel (`kaze-shell msg panel-toggle keybinds`) |
| `Ctrl + Super + R` | Enter `resize` submap (`H/J/K/L`/Arrows ±5%, `Esc`/`Return` exit; shows native `kaze-submap` HUD pill) |
| `Super + Shift + P` | Display / Present Workspace / Virtual Share (1080p) menu |
| `Ctrl + Super + P` / `Super + Alt + P` | Toggle control on presented workspace / Push-pull window to share |
| `Ctrl + Shift` / `Ctrl + Space` | Toggle the configured input method (Fcitx5, `full` profile) |
| `Ctrl + Shift + Esc` | Floating `btop` |
| `Ctrl + Alt + M` | Mirror Optimizer TUI (`kaze-mirror --tui-window`) |
| `Super + Alt + V` / `Super + Shift + V` | Virtual Machines Hub (`kaze-shell`) / Quick VM menu (`kaze-vm --menu`) |
| `Print` / `Super + Shift + S` / `Super + Shift + Alt + S` | Full / Region / Window screenshot (region confirm: `P` floating `kaze-pin`, `T` OCR via `tesseract`, `Q` QR via `zbarimg`, `C` copy, `S` save) |
| `Super + Shift + C` | Color picker (`Tab`/`1-4` cycles `HEX` / `RGB` / `HSL` / `OKLCH`) |
| `Ctrl + Alt + R` / `Super + Shift + Alt + R` / `Super + Shift + R` | Full / Region recording / Recording menu (`kaze-record`) |
| `Super + L` / `Ctrl + Alt + Del` | Lock / Session menu |
| `Ctrl + Super + Alt + R` | Reload `kaze-shell` & Hyprland |

## Customization & Maintenance

- **Bar, themes, wallpaper, widgets:** edit directly in `kaze-shell` Settings (`kaze-shell msg settings-toggle`) or `~/.config/kaze-shell/config.toml` (`settings.toml` stores GUI overrides) — re-running `apply.sh` preserves your edits.
- **Per-machine Hyprland overrides:** edit `~/.config/hypr/user.lua` (see [templates/hypr-user.lua.example](templates/hypr-user.lua.example)) for monitors, default apps, hybrid GPU settings, or disabling `fcitx5`.
- **Per-machine Zsh overrides:** put aliases/env vars in `~/.config/zsh/user.zsh` (login-only tweaks in `~/.config/zsh/zprofile.local`).
- **Diagnostics & Config Drift:** run `kaze-doctor` inside a session or `kaze-doctor --diff` after pulling updates to inspect newly added upstream `kaze-shell` config sections without clobbering your edits.

## License & Credits

- Licensed under the [MIT License](LICENSE).
- Built around `kaze-shell` and [Hyprland](https://hypr.land/).
- Bundled 4K wallpapers in [assets/wallpapers/](assets/wallpapers/) are curated from [omacom/omarchy](https://github.com/omacom/omarchy) (MIT License).
