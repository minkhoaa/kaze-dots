#!/usr/bin/env bash
if [ -z "${BASH_VERSION:-}" ]; then
    exec bash "$0" "$@"
fi
set +o posix 2>/dev/null || true
set -euo pipefail

if [ "$(id -u)" -eq 0 ]; then
    if [ -z "${SUDO_USER:-}" ] || [ "$SUDO_USER" = "root" ]; then
        echo "apply.sh: do not run directly as root; run as your regular desktop user." >&2
        exit 1
    fi
    target_home="$(getent passwd "$SUDO_USER" 2>/dev/null | cut -d: -f6 || true)"
    if [ -z "$target_home" ] || [ ! -d "$target_home" ]; then
        echo "apply.sh: could not determine home directory for user '$SUDO_USER'." >&2
        exit 1
    fi
    target_uid="$(id -u "$SUDO_USER")"
    user_env=(HOME="$target_home" USER="$SUDO_USER" LOGNAME="$SUDO_USER")
    if [ -d "/run/user/$target_uid" ]; then
        user_env+=(XDG_RUNTIME_DIR="/run/user/$target_uid")
    fi
    exec sudo -u "$SUDO_USER" -H env "${user_env[@]}" bash "$0" "$@"
fi

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AUTO_YES=false

for arg in "$@"; do
    case "$arg" in
        --yes|-y)
            AUTO_YES=true
            ;;
        -h|--help)
            echo "Usage: $0 [--yes]"
            echo "Backs up existing configs, writes a reversible rollback.sh, installs Hyprland/Foot/Zsh/Starship/App/MIME/systemd/CLI files and compiled binaries directly, and seeds editable configs."
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

if [ "$AUTO_YES" = false ]; then
    read -r -p "Install kaze-dots configs, binaries, and default kaze-shell config in $HOME? [y/N] " reply
    case "$reply" in
        [yY]|[yY][eE][sS]) ;;
        *)
            echo "Aborted."
            exit 1
            ;;
    esac
fi

DATA_HOME=$(realpath -ms -- "${XDG_DATA_HOME:-$HOME/.local/share}")
CONFIG_HOME=$(realpath -ms -- "${XDG_CONFIG_HOME:-$HOME/.config}")
BIN_HOME="$HOME/.local/bin"
LAST_BACKUP="$CONFIG_HOME/kaze/last-backup"

BASE_BACKUP="$CONFIG_HOME/.kaze-backup-$(date +%Y%m%d-%H%M%S)"
BACKUP_DIR="$BASE_BACKUP"
suffix=2
while [ -e "$BACKUP_DIR" ]; do
    BACKUP_DIR="${BASE_BACKUP}-${suffix}"
    suffix=$((suffix + 1))
done

mkdir -p "$BACKUP_DIR/files" "$DATA_HOME/kaze-dots/lua" "$CONFIG_HOME/hypr" "$CONFIG_HOME/kaze" "$BIN_HOME"
INSTALLED_LIST="$BACKUP_DIR/installed.list"
BACKED_UP_LIST="$BACKUP_DIR/backed_up.list"
: > "$INSTALLED_LIST"
: > "$BACKED_UP_LIST"

REAPPLY=false
if [ -f "$LAST_BACKUP" ]; then
    previous=$(<"$LAST_BACKUP")
    if [[ "$(dirname -- "$previous")" == "$CONFIG_HOME" && "$(basename -- "$previous")" == .kaze-backup-* ]] &&
        [ -f "$previous/installed.list" ] && [ -f "$previous/backed_up.list" ] && [ -d "$previous/files" ] &&
        { [ -f "$previous/active-install" ] || [ -e "$BIN_HOME/kaze-session" ] || [ -L "$BIN_HOME/kaze-session" ]; }; then
        cp -a -- "$previous/files/." "$BACKUP_DIR/files/"
        cp -- "$previous/installed.list" "$INSTALLED_LIST"
        cp -- "$previous/backed_up.list" "$BACKED_UP_LIST"
        [ -f "$previous/system-changes.env" ] && cp -- "$previous/system-changes.env" "$BACKUP_DIR/system-changes.env"
        [ -f "$previous/packages-added.list" ] && cp -- "$previous/packages-added.list" "$BACKUP_DIR/packages-added.list"
        REAPPLY=true
    fi
fi

record_installed() {
    local dst="$1"
    if ! grep -Fxq "$dst" "$INSTALLED_LIST" 2>/dev/null; then
        printf '%s\n' "$dst" >> "$INSTALLED_LIST"
    fi
}

backup_existing() {
    local dst="$1"
    if [ ! -e "$dst" ] && [ ! -L "$dst" ]; then
        return 0
    fi
    local rel="${dst#"$HOME"/}"
    if [ "$rel" = "$dst" ]; then
        rel="_abs/${dst#/}"
    fi
    local saved="$BACKUP_DIR/files/$rel"
    if [ -e "$saved" ] || [ -L "$saved" ]; then
        saved="$BACKUP_DIR/reapply/$rel"
        mkdir -p -- "$(dirname -- "$saved")"
        mv -- "$dst" "$saved"
        return 0
    fi
    mkdir -p -- "$(dirname -- "$saved")"
    mv -- "$dst" "$saved"
    printf '%s\t%s\n' "$rel" "$dst" >> "$BACKED_UP_LIST"
}

backup_existing_copy() {
    local dst="$1"
    if [ ! -e "$dst" ] && [ ! -L "$dst" ]; then
        return 0
    fi
    local rel="${dst#"$HOME"/}"
    if [ "$rel" = "$dst" ]; then
        rel="_abs/${dst#/}"
    fi
    local saved="$BACKUP_DIR/files/$rel"
    if [ -e "$saved" ] || [ -L "$saved" ]; then
        saved="$BACKUP_DIR/reapply/$rel"
        mkdir -p -- "$(dirname -- "$saved")"
        rm -rf -- "$saved"
        cp -aT -- "$dst" "$saved"
        return 0
    fi
    mkdir -p -- "$(dirname -- "$saved")"
    cp -aT -- "$dst" "$saved"
    printf '%s\t%s\n' "$rel" "$dst" >> "$BACKED_UP_LIST"
}

atomic_copy_file() {
    local src="$1"
    local dst="$2"
    local mode="${3:-}"
    local dst_dir tmp_file
    dst_dir="$(dirname -- "$dst")"
    mkdir -p -- "$dst_dir"
    tmp_file="$(mktemp -- "$dst_dir/.kaze-copy.XXXXXXXX")"
    if ! cp -- "$src" "$tmp_file"; then
        rm -f -- "$tmp_file"
        return 1
    fi
    if [ -n "$mode" ]; then
        chmod "$mode" -- "$tmp_file"
    elif [ -x "$src" ]; then
        chmod 0755 -- "$tmp_file"
    else
        chmod 0644 -- "$tmp_file"
    fi
    mv -fT -- "$tmp_file" "$dst"
}

backup_and_install_file() {
    local src="$1"
    local dst="$2"
    local mode="${3:-}"
    local already_managed=false
    if [ "$REAPPLY" = true ] && grep -Fxq "$dst" "$INSTALLED_LIST" 2>/dev/null; then
        already_managed=true
    fi
    record_installed "$dst"

    if [ "$already_managed" = true ] && [ -f "$dst" ] && [ ! -L "$dst" ] && cmp -s -- "$src" "$dst" 2>/dev/null; then
        if [ "$mode" = "0755" ] || { [ -z "$mode" ] && [ -x "$src" ]; }; then
            if [ -x "$dst" ]; then
                return 0
            fi
        elif [ ! -x "$dst" ]; then
            return 0
        fi
    fi

    mkdir -p -- "$(dirname -- "$dst")"
    if [ -d "$dst" ] && [ ! -L "$dst" ]; then
        if [ "$already_managed" = false ]; then
            backup_existing "$dst"
        else
            rm -rf -- "$dst"
        fi
        atomic_copy_file "$src" "$dst" "$mode"
        return 0
    fi
    if [ "$already_managed" = false ]; then
        backup_existing_copy "$dst"
    fi
    atomic_copy_file "$src" "$dst" "$mode"
}

backup_and_install_dir() {
    local src="$1"
    local dst="$2"
    local already_managed=false
    if [ "$REAPPLY" = true ] && grep -Fxq "$dst" "$INSTALLED_LIST" 2>/dev/null; then
        already_managed=true
    fi
    record_installed "$dst"

    local dst_parent tmp_dir
    dst_parent="$(dirname -- "$dst")"
    mkdir -p -- "$dst_parent"
    tmp_dir="$(mktemp -d -- "$dst_parent/.kaze-dir.XXXXXXXX")"
    if ! cp -RL -- "$src/." "$tmp_dir/"; then
        rm -rf -- "$tmp_dir"
        return 1
    fi
    chmod 0755 -- "$tmp_dir"

    if [ "$already_managed" = false ] && { [ -e "$dst" ] || [ -L "$dst" ]; }; then
        backup_existing "$dst"
    elif [ -L "$dst" ] || [ -f "$dst" ]; then
        rm -f -- "$dst"
    elif [ -d "$dst" ]; then
        rm -rf -- "$dst"
    fi
    mv -fT -- "$tmp_dir" "$dst"
}

atomic_symlink() {
    local src="$1"
    local dst="$2"
    local dst_dir tmp_dir
    dst_dir="$(dirname -- "$dst")"
    tmp_dir="$(mktemp -d -- "$dst_dir/.kaze-link.XXXXXXXX")"
    ln -s -- "$src" "$tmp_dir/link"
    mv -fT -- "$tmp_dir/link" "$dst"
    rm -rf -- "$tmp_dir"
}

backup_and_link() {
    local src="$1"
    local dst="$2"
    local already_managed=false
    if [ "$REAPPLY" = true ] && grep -Fxq "$dst" "$INSTALLED_LIST" 2>/dev/null; then
        already_managed=true
    fi
    record_installed "$dst"
    if [ -L "$dst" ] && [ "$(readlink -f "$dst" 2>/dev/null || true)" = "$(readlink -f "$src")" ]; then
        return 0
    fi

    mkdir -p -- "$(dirname -- "$dst")"
    if [ -d "$dst" ] && [ ! -L "$dst" ]; then
        backup_existing "$dst"
        ln -s -- "$src" "$dst"
        return 0
    fi
    if [ "$already_managed" = false ] || [ ! -L "$dst" ]; then
        backup_existing_copy "$dst"
    fi
    atomic_symlink "$src" "$dst"
}

seed_editable_file() {
    local src="$1"
    local dst="$2"
    local already_managed=false
    if [ "$REAPPLY" = true ] && grep -Fxq "$dst" "$INSTALLED_LIST" 2>/dev/null; then
        already_managed=true
    fi
    record_installed "$dst"
    if [ "$already_managed" = true ] && [ -f "$dst" ] && [ ! -L "$dst" ]; then
        return 0
    fi
    mkdir -p -- "$(dirname -- "$dst")"
    if [ "$already_managed" = false ]; then
        backup_existing "$dst"
    elif [ -L "$dst" ] || [ -f "$dst" ]; then
        rm -f -- "$dst"
    elif [ -d "$dst" ]; then
        rm -rf -- "$dst"
    fi
    atomic_copy_file "$src" "$dst" 0644
}

ensure_gtk3_css_imports() {
    local dst="$CONFIG_HOME/gtk-3.0/gtk.css"
    local already_managed=false
    if [ "$REAPPLY" = true ] && grep -Fxq "$dst" "$INSTALLED_LIST" 2>/dev/null; then
        already_managed=true
    fi
    record_installed "$dst"
    mkdir -p -- "$(dirname -- "$dst")"

    local tmp_css
    tmp_css=$(mktemp -- "$dst.XXXXXXXX")
    if [ -f "$dst" ]; then
        cat -- "$dst" > "$tmp_css"
    else
        : > "$tmp_css"
    fi

    if [ "$already_managed" = false ] && { [ -e "$dst" ] || [ -L "$dst" ]; }; then
        backup_existing "$dst"
    elif [ -L "$dst" ]; then
        backup_existing "$dst"
    fi

    if ! grep -Fq 'kaze-shell.css' "$tmp_css" 2>/dev/null; then
        local tmp_pre
        tmp_pre=$(mktemp -- "$dst.XXXXXXXX")
        {
            printf '@import url("kaze-shell.css");\n'
            cat -- "$tmp_css"
        } > "$tmp_pre"
        mv -fT -- "$tmp_pre" "$tmp_css"
    fi
    if [ -s "$tmp_css" ] && [ -n "$(tail -c 1 "$tmp_css")" ]; then
        printf '\n' >> "$tmp_css"
    fi
    if ! grep -Fq 'kaze-thunar.css' "$tmp_css" 2>/dev/null; then
        printf '@import url("kaze-thunar.css");\n' >> "$tmp_css"
    fi
    if ! grep -Fq 'kaze-style.css' "$tmp_css" 2>/dev/null; then
        printf '@import url("kaze-style.css");\n' >> "$tmp_css"
    fi
    chmod 0644 -- "$tmp_css"
    mv -fT -- "$tmp_css" "$dst"
}

seed_placeholder_file() {
    local dst="$1"
    local already_managed=false
    if [ "$REAPPLY" = true ] && grep -Fxq "$dst" "$INSTALLED_LIST" 2>/dev/null; then
        already_managed=true
    fi
    if [ -L "$dst" ] && [ ! -e "$dst" ]; then
        if [ "$already_managed" = false ]; then
            backup_existing "$dst"
        else
            rm -f -- "$dst"
        fi
    fi
    if [ ! -e "$dst" ] && [ ! -L "$dst" ]; then
        mkdir -p -- "$(dirname -- "$dst")"
        : > "$dst"
        record_installed "$dst"
    fi
}

backup_and_install_dir "$REPO_DIR/lua/kaze" "$DATA_HOME/kaze-dots/lua/kaze"
backup_and_install_file "$REPO_DIR/config/kaze-shell/config.toml" "$DATA_HOME/kaze-dots/config/kaze-shell/config.toml" 0644

for f in env.lua core.lua rules.lua execs.lua keybinds.lua hyprland.lua; do
    backup_and_install_file "$REPO_DIR/hypr/$f" "$CONFIG_HOME/hypr/$f" 0644
done
backup_and_install_file "$REPO_DIR/config/hypr/xdph.conf" "$CONFIG_HOME/hypr/xdph.conf" 0644

backup_and_install_file "$REPO_DIR/config/foot/foot.ini" "$CONFIG_HOME/foot/foot.ini" 0644
backup_and_install_file "$REPO_DIR/config/fontconfig/conf.d/60-kaze-fonts.conf" "$CONFIG_HOME/fontconfig/conf.d/60-kaze-fonts.conf" 0644
seed_editable_file "$REPO_DIR/config/btop/btop.conf" "$CONFIG_HOME/btop/btop.conf"
seed_placeholder_file "$CONFIG_HOME/btop/themes/kaze-shell.theme"
backup_and_install_file "$REPO_DIR/config/starship/starship.toml" "$CONFIG_HOME/starship.toml" 0644
backup_and_install_file "$REPO_DIR/config/fastfetch/config.jsonc" "$CONFIG_HOME/fastfetch/config.jsonc" 0644
backup_and_install_file "$REPO_DIR/config/zsh/zshrc" "$HOME/.zshrc" 0644
backup_and_install_file "$REPO_DIR/config/zsh/zprofile" "$HOME/.zprofile" 0644
backup_and_install_dir "$REPO_DIR/config/zsh/conf.d" "$CONFIG_HOME/zsh/conf.d"

for yazi_cfg in yazi.toml theme.toml keymap.toml; do
    backup_and_install_file "$REPO_DIR/config/yazi/$yazi_cfg" "$CONFIG_HOME/yazi/$yazi_cfg" 0644
done
backup_and_install_file "$REPO_DIR/config/zathura/zathurarc" "$CONFIG_HOME/zathura/zathurarc" 0644
seed_placeholder_file "$CONFIG_HOME/zathura/kaze-theme"
backup_and_install_file "$REPO_DIR/config/imv/config" "$CONFIG_HOME/imv/config" 0644
seed_editable_file "$REPO_DIR/config/mimeapps.list" "$CONFIG_HOME/mimeapps.list"
backup_and_install_file "$REPO_DIR/config/xdg-terminals.list" "$CONFIG_HOME/xdg-terminals.list" 0644
for browser_flags in chrome-flags.conf chromium-flags.conf brave-flags.conf microsoft-edge-stable-flags.conf vivaldi-stable.conf; do
    backup_and_install_file "$REPO_DIR/config/browsers/chromium-flags.conf" "$CONFIG_HOME/$browser_flags" 0644
done
backup_and_install_file "$REPO_DIR/config/applications/yazi.desktop" "$DATA_HOME/applications/yazi.desktop" 0644

backup_and_install_file "$REPO_DIR/config/gtk-3.0/settings.ini" "$CONFIG_HOME/gtk-3.0/settings.ini" 0644
backup_and_install_file "$REPO_DIR/config/gtk-3.0/kaze-thunar.css" "$CONFIG_HOME/gtk-3.0/kaze-thunar.css" 0644
backup_and_install_file "$REPO_DIR/config/Thunar/uca.xml" "$CONFIG_HOME/Thunar/uca.xml" 0644
seed_editable_file "$REPO_DIR/config/Thunar/accels.scm" "$CONFIG_HOME/Thunar/accels.scm"
seed_editable_file "$REPO_DIR/config/xfce4/xfconf/xfce-perchannel-xml/thunar.xml" "$CONFIG_HOME/xfce4/xfconf/xfce-perchannel-xml/thunar.xml"
ensure_gtk3_css_imports

GTK3_KAZE_CSS="$CONFIG_HOME/gtk-3.0/kaze-shell.css"
seed_placeholder_file "$GTK3_KAZE_CSS"

GTK3_STYLE="$CONFIG_HOME/gtk-3.0/kaze-style.css"
seed_placeholder_file "$GTK3_STYLE"

GTK4_KAZE_CSS="$CONFIG_HOME/gtk-4.0/kaze-shell.css"
seed_placeholder_file "$GTK4_KAZE_CSS"

FOOT_THEME="$CONFIG_HOME/foot/themes/kaze-shell"
seed_placeholder_file "$FOOT_THEME"
DEFAULT_FOOT_THEME="$(realpath -ms -- "$HOME/.config/foot/themes/kaze-shell")"
if [ "$FOOT_THEME" != "$DEFAULT_FOOT_THEME" ]; then
    backup_and_link "$FOOT_THEME" "$DEFAULT_FOOT_THEME"
fi

if [ -d "$REPO_DIR/config/kaze-shell/palettes" ]; then
    for pal_file in "$REPO_DIR"/config/kaze-shell/palettes/*.json; do
        [ -e "$pal_file" ] || continue
        backup_and_install_file "$pal_file" "$CONFIG_HOME/kaze-shell/palettes/$(basename "$pal_file")" 0644
    done
fi

if [ -d "$REPO_DIR/assets/fonts/google-sans-flex" ]; then
    for font_file in "$REPO_DIR"/assets/fonts/google-sans-flex/*; do
        [ -f "$font_file" ] || continue
        backup_and_install_file "$font_file" "$DATA_HOME/fonts/kaze-dots/$(basename "$font_file")" 0644
    done
fi

if [ -d "$REPO_DIR/assets/wallpapers" ]; then
    for wall_file in "$REPO_DIR"/assets/wallpapers/*; do
        [ -f "$wall_file" ] || continue
        backup_and_install_file "$wall_file" "$HOME/Pictures/Wallpapers/$(basename "$wall_file")" 0644
    done
fi

UNIT_SRC="$REPO_DIR/config/systemd/user"
while IFS= read -r -d '' unit; do
    backup_and_install_file "$unit" "$CONFIG_HOME/systemd/user/${unit#"$UNIT_SRC"/}" 0644
done < <(find "$UNIT_SRC" -type f -print0)

DBUS_SVC_SRC="$REPO_DIR/config/dbus-1/services/org.freedesktop.secrets.service"
if [ -f "$DBUS_SVC_SRC" ] && [ "${KAZE_INSTALL_KEYRING_DBUS_SERVICE:-auto}" != "0" ]; then
    if [ "${KAZE_INSTALL_KEYRING_DBUS_SERVICE:-auto}" = "1" ] || [ -x /usr/bin/gnome-keyring-daemon ]; then
        backup_and_install_file "$DBUS_SVC_SRC" "$DATA_HOME/dbus-1/services/org.freedesktop.secrets.service" 0644
    fi
fi

for bin_file in "$REPO_DIR"/bin/kaze-*; do
    backup_and_install_file "$bin_file" "$BIN_HOME/$(basename "$bin_file")" 0755
done

if [ -x "$REPO_DIR/kaze-shell/target/release/kaze-shell" ]; then
    backup_and_install_file "$REPO_DIR/kaze-shell/target/release/kaze-shell" "$BIN_HOME/kaze-shell" 0755
fi
for helper_bin in kaze-dmenu kaze-pam-helper; do
    if [ -x "$REPO_DIR/kaze-shell/target/release/$helper_bin" ]; then
        backup_and_install_file "$REPO_DIR/kaze-shell/target/release/$helper_bin" "$BIN_HOME/$helper_bin" 0755
    fi
done

seed_editable_file "$REPO_DIR/config/kaze-shell/config.toml" "$CONFIG_HOME/kaze-shell/config.toml"

if [ ! -e "$CONFIG_HOME/hypr/user.lua" ] && [ ! -L "$CONFIG_HOME/hypr/user.lua" ]; then
    cp "$REPO_DIR/templates/hypr-user.lua.example" "$CONFIG_HOME/hypr/user.lua"
fi

cat <<'ROLLBACK_EOF' > "$BACKUP_DIR/rollback.sh"
#!/usr/bin/env bash
if [ -z "${BASH_VERSION:-}" ]; then
    exec bash "$0" "$@"
fi
set +o posix 2>/dev/null || true
set -euo pipefail

if [ "$(id -u)" -eq 0 ]; then
    if [ -z "${SUDO_USER:-}" ] || [ "$SUDO_USER" = "root" ]; then
        echo "rollback.sh: do not run directly as root; run as your regular desktop user." >&2
        exit 1
    fi
    target_home="$(getent passwd "$SUDO_USER" 2>/dev/null | cut -d: -f6 || true)"
    if [ -z "$target_home" ] || [ ! -d "$target_home" ]; then
        echo "rollback.sh: could not determine home directory for user '$SUDO_USER'." >&2
        exit 1
    fi
    target_uid="$(id -u "$SUDO_USER")"
    user_env=(HOME="$target_home" USER="$SUDO_USER" LOGNAME="$SUDO_USER")
    if [ -d "/run/user/$target_uid" ]; then
        user_env+=(XDG_RUNTIME_DIR="/run/user/$target_uid")
    fi
    exec sudo -u "$SUDO_USER" -H env "${user_env[@]}" bash "$0" "$@"
fi

BACKUP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
LAST_BACKUP="$(dirname -- "$BACKUP_DIR")/kaze/last-backup"
AUTO_YES=false
ROLLBACK_SYSTEM=false

for arg in "$@"; do
    case "$arg" in
        --yes|-y)
            AUTO_YES=true
            ;;
        --system)
            ROLLBACK_SYSTEM=true
            ;;
        -h|--help)
            echo "Usage: $0 [--yes] [--system]"
            echo "Removes kaze-dots installed/seeded files and restores backed-up configs from $BACKUP_DIR."
            echo "Pass --system to also revert recorded login shell, systemd/DM units, and greetd config (uses sudo)."
            echo "Packages are never auto-removed; use Snapper undochange or packages-added.list for package changes."
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

if [ "$AUTO_YES" = false ]; then
    prompt_msg="Rollback kaze-dots and restore configs from $BACKUP_DIR? [y/N] "
    if [ "$ROLLBACK_SYSTEM" = true ]; then
        prompt_msg="Rollback kaze-dots configs AND recorded system changes (shell/services/DM via sudo) from $BACKUP_DIR? [y/N] "
    fi
    read -r -p "$prompt_msg" reply
    case "$reply" in
        [yY]|[yY][eE][sS]) ;;
        *)
            echo "Aborted."
            exit 1
            ;;
    esac
fi

if [ -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/bus" ] && systemctl --user is-active --quiet kaze-session.target; then
    echo "Log out of Kaze and run rollback from a TTY or SSH session." >&2
    exit 1
fi

DO_DOTFILES=true
if [ ! -f "$LAST_BACKUP" ] || [[ "$(<"$LAST_BACKUP")" != "$BACKUP_DIR" ]]; then
    if [ "$ROLLBACK_SYSTEM" = true ] && [ -f "$BACKUP_DIR/system-changes.env" ] && [ ! -f "$BACKUP_DIR/system-rolled-back" ]; then
        DO_DOTFILES=false
    else
        echo "This is not the current Kaze backup. Use the path recorded in $LAST_BACKUP." >&2
        exit 1
    fi
fi

if [ "$DO_DOTFILES" = true ]; then
    if [ -f "$BACKUP_DIR/installed.list" ]; then
        while IFS= read -r target; do
            [ -n "$target" ] || continue
            [ "$target" != "/" ] && [ "$target" != "$HOME" ] || continue
            if [ -L "$target" ] || [ -f "$target" ]; then
                rm -f -- "$target"
            elif [ -d "$target" ]; then
                rm -rf -- "$target"
            fi
        done < "$BACKUP_DIR/installed.list"
    fi

    if [ -f "$BACKUP_DIR/backed_up.list" ]; then
        while IFS=$'\t' read -r rel dst; do
            [ -n "$rel" ] && [ -n "$dst" ] || continue
            src="$BACKUP_DIR/files/$rel"
            if [ -e "$src" ] || [ -L "$src" ]; then
                mkdir -p -- "$(dirname -- "$dst")"
                if [ -L "$dst" ] || [ -f "$dst" ]; then
                    rm -f -- "$dst"
                elif [ -d "$dst" ]; then
                    rm -rf -- "$dst"
                fi
                cp -aT -- "$src" "$dst"
            fi
        done < "$BACKUP_DIR/backed_up.list"
    fi
    rm -- "$LAST_BACKUP"

    if [ -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/bus" ]; then
        systemctl --user daemon-reload
    fi

    echo "Rolled back kaze-dots user configs using $BACKUP_DIR (hypr/user.lua preserved)."
fi

if [ -f "$BACKUP_DIR/system-changes.env" ]; then
    # shellcheck disable=SC1091
    source "$BACKUP_DIR/system-changes.env"
    if [ "$ROLLBACK_SYSTEM" = true ]; then
        if [ -n "${PREV_SHELL:-}" ] && [ -n "${TARGET_USER:-}" ] && command -v chsh >/dev/null 2>&1; then
            sudo chsh -s "$PREV_SHELL" "$TARGET_USER"
            echo "Restored login shell for $TARGET_USER -> $PREV_SHELL"
        fi
        if [ -n "${ENABLED_DM_UNIT:-}" ] && command -v systemctl >/dev/null 2>&1; then
            sudo systemctl disable "$ENABLED_DM_UNIT" || true
            echo "Disabled display manager unit: $ENABLED_DM_UNIT"
        fi
        if [ "${DISABLED_GETTY:-false}" = true ] && command -v systemctl >/dev/null 2>&1; then
            sudo systemctl enable getty@tty1.service || true
            echo "Re-enabled getty@tty1.service"
        fi
        if [ -n "${GREETD_BACKUP:-}" ] && [ -n "${GREETD_CONFIG:-}" ] && [ -e "$GREETD_BACKUP" ]; then
            sudo cp -a -- "$GREETD_BACKUP" "$GREETD_CONFIG"
            echo "Restored $GREETD_CONFIG from $GREETD_BACKUP"
        fi
        if [ -n "${GREETD_PAM_BACKUP:-}" ] && [ -n "${GREETD_PAM_FILE:-}" ] && [ -e "$GREETD_PAM_BACKUP" ]; then
            sudo cp -a -- "$GREETD_PAM_BACKUP" "$GREETD_PAM_FILE"
            echo "Restored $GREETD_PAM_FILE from $GREETD_PAM_BACKUP"
        fi
        if [ -n "${GREETD_HYPR_CONFIG:-}" ] && [ -f "$GREETD_HYPR_CONFIG" ]; then
            sudo rm -f -- "$GREETD_HYPR_CONFIG"
            echo "Removed greeter compositor config: $GREETD_HYPR_CONFIG"
        fi
        if [ -n "${GREETER_BIN:-}" ] && [ -f "$GREETER_BIN" ]; then
            sudo rm -f -- "$GREETER_BIN"
            echo "Removed greeter shell binary: $GREETER_BIN"
        fi
        if [ -n "${PAM_HELPER_BIN:-}" ] && [ -f "$PAM_HELPER_BIN" ]; then
            sudo rm -f -- "$PAM_HELPER_BIN"
            echo "Removed greeter PAM helper binary: $PAM_HELPER_BIN"
        fi
        if [ -n "${GREETER_CACHE:-}" ] && [ -d "$GREETER_CACHE" ]; then
            sudo rm -rf -- "$GREETER_CACHE"
            echo "Removed greeter asset cache: $GREETER_CACHE"
        fi
        if [ "${TUNE_APPLIED:-false}" = true ]; then
            if [ -n "${TUNE_BIN:-}" ] && [ -x "$TUNE_BIN" ]; then
                if [ -n "${TUNE_TEST_ROOT:-}" ]; then
                    "$TUNE_BIN" --rollback --test-root "$TUNE_TEST_ROOT" || true
                else
                    "$TUNE_BIN" --rollback || true
                fi
                echo "Reverted Kaze dynamic system tuning"
            elif command -v kaze-tune >/dev/null 2>&1; then
                if [ -n "${TUNE_TEST_ROOT:-}" ]; then
                    kaze-tune --rollback --test-root "$TUNE_TEST_ROOT" || true
                else
                    kaze-tune --rollback || true
                fi
                echo "Reverted Kaze dynamic system tuning"
            else
                tune_prefix="${TUNE_TEST_ROOT:-}"
                for tf in /etc/sysctl.d/90-kaze-tune.conf /etc/modules-load.d/90-kaze-tcp.conf /etc/NetworkManager/conf.d/90-kaze-wifi.conf /etc/udev/rules.d/90-kaze-io.rules /var/lib/kaze-tune/state.json; do
                    if [ -f "${tune_prefix}${tf}" ]; then
                        if [ -n "$tune_prefix" ]; then
                            rm -f -- "${tune_prefix}${tf}" || true
                        else
                            sudo rm -f -- "$tf" || true
                        fi
                    fi
                done
                if [ -z "$tune_prefix" ] && command -v sysctl >/dev/null 2>&1; then
                    sudo sysctl --system >/dev/null 2>&1 || true
                fi
                echo "Reverted Kaze dynamic system tuning drop-ins"
            fi
        fi
        if [ "${MIRROR_OPTIMIZED:-false}" = true ]; then
            if [ -n "${MIRROR_BIN:-}" ] && [ -x "$MIRROR_BIN" ]; then
                if [ -n "${MIRROR_TEST_ROOT:-}" ]; then
                    "$MIRROR_BIN" --rollback --test-root "$MIRROR_TEST_ROOT" || true
                else
                    "$MIRROR_BIN" --rollback || true
                fi
                echo "Reverted Kaze Pacman mirror optimization"
            elif command -v kaze-mirror >/dev/null 2>&1; then
                if [ -n "${MIRROR_TEST_ROOT:-}" ]; then
                    kaze-mirror --rollback --test-root "$MIRROR_TEST_ROOT" || true
                else
                    kaze-mirror --rollback || true
                fi
                echo "Reverted Kaze Pacman mirror optimization"
            fi
        fi
        if [ -n "${ENABLED_SYS_UNITS:-}" ] && command -v systemctl >/dev/null 2>&1; then
            for u in $ENABLED_SYS_UNITS; do
                sudo systemctl disable "$u" || true
                echo "Disabled system unit: $u"
            done
        fi
        if [ "${ADDED_VIDEO_GROUP:-false}" = true ] && [ -n "${TARGET_USER:-}" ]; then
            echo "Note: '$TARGET_USER' was added to group 'video' (remove manually if desired: sudo gpasswd -d $TARGET_USER video)."
        fi
        : > "$BACKUP_DIR/system-rolled-back"
    else
        echo "Note: System-level changes (packages/services/DM/shell) are NOT reverted by default."
        echo "  Revert shell/services/DM: $BACKUP_DIR/rollback.sh --system"
    fi
    if [ -n "${SNAPSHOT_PRE:-}" ] && [ -n "${SNAPSHOT_POST:-}" ]; then
        echo "  Full OS rollback (Snapper): sudo snapper -c ${SNAPPER_CONFIG:-root} undochange ${SNAPSHOT_PRE}..${SNAPSHOT_POST}"
    elif [ -n "${SNAPSHOT_PRE:-}" ]; then
        echo "  Pre-install Snapper snapshot: #${SNAPSHOT_PRE} (config=${SNAPPER_CONFIG:-root})"
    fi
    if [ -f "$BACKUP_DIR/packages-added.list" ]; then
        echo "  Newly installed packages recorded in: $BACKUP_DIR/packages-added.list"
    fi
fi
ROLLBACK_EOF
chmod +x "$BACKUP_DIR/rollback.sh"
: > "$BACKUP_DIR/active-install"
pointer=$(mktemp -- "$LAST_BACKUP.XXXXXXXX")
printf '%s\n' "$BACKUP_DIR" > "$pointer"
mv -fT -- "$pointer" "$LAST_BACKUP"

if [ -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/bus" ]; then
    systemctl --user daemon-reload
fi

echo "Backup & rollback script: $BACKUP_DIR/rollback.sh"
echo "Applied kaze-dots. Start a new Hyprland login to load the session services."
