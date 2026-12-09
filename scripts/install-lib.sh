# shellcheck shell=bash
# shellcheck disable=SC2034
# Shared helper library for scripts/install.sh.
# Pure Bash functions designed for standalone unit testing without touching the host.

KAZE_SUDO_KEEPALIVE_PID=""
KAZE_AUR_TMPDIR=""

GPU_MODE="unknown"
GPU_LABEL="Unknown"
GPU_IGPU_CARD=""
GPU_IGPU_VENDOR=""
GPU_NVIDIA_CARD=""
GPU_HAS_NVIDIA=false
GPU_HAS_VM=false
GPU_DETAIL=""

CONFLICT_HARD=()
CONFLICT_SOFT=()
EXISTING_DM=""

SNAPPER_AVAILABLE=false
SNAPPER_CONFIG="root"
KAZE_SNAPSHOT_PRE_NUM=""
KAZE_SNAPSHOT_POST_NUM=""
KAZE_ENABLED_SYS_UNITS=()
KAZE_ENABLED_DM_UNIT=""
KAZE_DISABLED_GETTY=false
KAZE_GREETD_CONFIG_PATH=""
KAZE_GREETD_BACKUP=""
KAZE_GREETD_PAM_PATH=""
KAZE_GREETD_PAM_BACKUP=""
KAZE_GREETD_HYPR_CONFIG_INSTALLED=""
KAZE_GREETER_BIN_INSTALLED=""
KAZE_PAM_HELPER_BIN_INSTALLED=""
KAZE_GREETER_CACHE_INSTALLED=""
KAZE_TUNE_APPLIED=false
KAZE_TUNE_BIN=""
KAZE_TUNE_TEST_ROOT=""
KAZE_MIRROR_OPTIMIZED=false
KAZE_MIRROR_BIN=""
KAZE_MIRROR_TEST_ROOT=""
KAZE_ADDED_VIDEO_GROUP=false
KAZE_PREV_SHELL=""

_kaze_msg_ok() {
    if declare -F log_ok >/dev/null 2>&1; then
        log_ok "$1"
    else
        printf '  [OK] %s\n' "$1"
    fi
}

_kaze_msg_info() {
    if declare -F log_info >/dev/null 2>&1; then
        log_info "$1"
    else
        printf '  %s\n' "$1"
    fi
}

_kaze_msg_warn() {
    if declare -F log_warn >/dev/null 2>&1; then
        log_warn "$1"
    else
        printf '  [WARN] %s\n' "$1" >&2
    fi
}

kaze_start_sudo_keepalive() {
    if [[ -n "$KAZE_SUDO_KEEPALIVE_PID" ]] && kill -0 "$KAZE_SUDO_KEEPALIVE_PID" 2>/dev/null; then
        return 0
    fi
    if ! sudo -v; then
        return 1
    fi
    local parent_pid="$$"
    (
        sleep_pid=""
        trap '[[ -n "$sleep_pid" ]] && kill "$sleep_pid" 2>/dev/null || true; exit 0' TERM INT EXIT
        while kill -0 "$parent_pid" 2>/dev/null; do
            sleep 50 &
            sleep_pid=$!
            wait "$sleep_pid" 2>/dev/null || true
            sleep_pid=""
            sudo -n -v 2>/dev/null || sudo -n true 2>/dev/null || break
        done
    ) </dev/null >/dev/null 2>&1 3>&- 4>&- &
    KAZE_SUDO_KEEPALIVE_PID=$!
}

kaze_stop_sudo_keepalive() {
    if [[ -n "$KAZE_SUDO_KEEPALIVE_PID" ]]; then
        if kill -0 "$KAZE_SUDO_KEEPALIVE_PID" 2>/dev/null; then
            kill "$KAZE_SUDO_KEEPALIVE_PID" 2>/dev/null || true
        fi
        wait "$KAZE_SUDO_KEEPALIVE_PID" 2>/dev/null || true
        KAZE_SUDO_KEEPALIVE_PID=""
    fi
}

kaze_cleanup_aur_tmp() {
    if [[ -n "$KAZE_AUR_TMPDIR" && -d "$KAZE_AUR_TMPDIR" ]]; then
        rm -rf -- "$KAZE_AUR_TMPDIR"
        KAZE_AUR_TMPDIR=""
    fi
}

kaze_detect_gpu() {
    local drm_dir="${KAZE_SYS_DRM_DIR:-/sys/class/drm}"
    GPU_MODE="unknown"
    GPU_LABEL="Unknown"
    GPU_IGPU_CARD=""
    GPU_IGPU_VENDOR=""
    GPU_NVIDIA_CARD=""
    GPU_HAS_NVIDIA=false
    GPU_HAS_VM=false
    GPU_DETAIL=""

    if [[ ! -d "$drm_dir" ]]; then
        return 0
    fi

    local first_igpu_card="" first_igpu_vendor=""
    local hybrid_igpu_card="" hybrid_igpu_vendor=""
    local vm_vendor=""
    local card_path card_name vendor_file vendor_id conn conn_status has_internal

    for card_path in "$drm_dir"/card[0-9]*; do
        [[ -e "$card_path" ]] || continue
        card_name="${card_path##*/}"
        [[ "$card_name" =~ ^card([0-9]+)$ ]] || continue
        vendor_file="$card_path/device/vendor"
        [[ -r "$vendor_file" ]] || continue

        vendor_id="$(<"$vendor_file")"
        vendor_id="${vendor_id,,}"
        vendor_id="${vendor_id//[[:space:]]/}"

        case "$vendor_id" in
            0x10de)
                GPU_HAS_NVIDIA=true
                if [[ -z "$GPU_NVIDIA_CARD" ]]; then
                    GPU_NVIDIA_CARD="/dev/dri/$card_name"
                fi
                ;;
            0x8086|0x1002)
                local vname="Intel"
                [[ "$vendor_id" == "0x1002" ]] && vname="AMD"
                if [[ -z "$first_igpu_card" ]]; then
                    first_igpu_card="/dev/dri/$card_name"
                    first_igpu_vendor="$vname"
                fi
                has_internal=false
                for conn in "$drm_dir/${card_name}-eDP-"* "$drm_dir/${card_name}-LVDS-"* "$drm_dir/${card_name}-DSI-"*; do
                    [[ -e "$conn" ]] || continue
                    if [[ -r "$conn/status" ]]; then
                        conn_status="$(<"$conn/status")"
                        conn_status="${conn_status//[[:space:]]/}"
                        [[ "$conn_status" == "disconnected" ]] && continue
                    fi
                    has_internal=true
                    break
                done
                if [[ "$has_internal" == true && -z "$hybrid_igpu_card" ]]; then
                    hybrid_igpu_card="/dev/dri/$card_name"
                    hybrid_igpu_vendor="$vname"
                fi
                ;;
            0x1af4|0x1b36|0x15ad|0x1234)
                GPU_HAS_VM=true
                if [[ -z "$vm_vendor" ]]; then
                    case "$vendor_id" in
                        0x1af4) vm_vendor="VirtIO" ;;
                        0x1b36) vm_vendor="QXL" ;;
                        0x15ad) vm_vendor="VMware" ;;
                        0x1234) vm_vendor="Bochs" ;;
                    esac
                fi
                ;;
        esac
    done

    if [[ "$GPU_HAS_NVIDIA" == true ]]; then
        if [[ -n "$hybrid_igpu_card" ]]; then
            GPU_MODE="hybrid-laptop"
            GPU_IGPU_CARD="$hybrid_igpu_card"
            GPU_IGPU_VENDOR="$hybrid_igpu_vendor"
            GPU_LABEL="Hybrid ${hybrid_igpu_vendor}+NVIDIA"
        elif [[ -n "$first_igpu_card" ]]; then
            GPU_MODE="multi-gpu-desktop"
            GPU_IGPU_CARD="$first_igpu_card"
            GPU_IGPU_VENDOR="$first_igpu_vendor"
            GPU_LABEL="Desktop ${first_igpu_vendor}+NVIDIA"
        else
            GPU_MODE="single-nvidia"
            GPU_LABEL="NVIDIA"
        fi
    elif [[ -n "$first_igpu_card" ]]; then
        GPU_MODE="single-igpu"
        GPU_IGPU_CARD="$first_igpu_card"
        GPU_IGPU_VENDOR="$first_igpu_vendor"
        GPU_LABEL="$first_igpu_vendor"
    elif [[ "$GPU_HAS_VM" == true ]]; then
        GPU_MODE="vm"
        GPU_LABEL="VM (${vm_vendor})"
    fi

    if command -v lspci >/dev/null 2>&1; then
        GPU_DETAIL="$(lspci 2>/dev/null | grep -iE 'vga|3d|display' | head -n 3 | paste -sd '; ' - || true)"
    fi
}

kaze_seed_hybrid_gpu_user_lua() {
    local user_lua="$1"
    if [[ "$GPU_MODE" != "hybrid-laptop" || -z "$GPU_IGPU_CARD" ]]; then
        return 0
    fi
    if [[ ! -f "$user_lua" || -L "$user_lua" ]]; then
        return 0
    fi
    if grep -Eq '^[[:space:]]*drm_devices[[:space:]]*=' "$user_lua"; then
        _kaze_msg_info "user.lua already configures drm_devices; leaving untouched"
        return 0
    fi

    local extra_hint=""
    if [[ -n "$GPU_NVIDIA_CARD" ]]; then
        extra_hint=" (append :${GPU_NVIDIA_CARD} if an external port is wired to NVIDIA)"
    fi
    local drm_line="    drm_devices = \"${GPU_IGPU_CARD}\", -- detected ${GPU_IGPU_VENDOR} iGPU${extra_hint}"
    local egl_line="    prefer_mesa_egl = true, -- prevents Chrome WebRTC EglDmaBuf from probing NVIDIA EGL"

    local tmp_lua
    tmp_lua="$(mktemp -- "${user_lua}.XXXXXXXX")"

    local replaced_drm=false replaced_egl=false line
    while IFS= read -r line || [[ -n "$line" ]]; do
        if [[ "$replaced_drm" == false && "$line" =~ ^[[:space:]]*--[[:space:]]*drm_devices[[:space:]]*= ]]; then
            printf '%s\n' "$drm_line" >> "$tmp_lua"
            replaced_drm=true
        elif [[ "$replaced_egl" == false && "$line" =~ ^[[:space:]]*--[[:space:]]*prefer_mesa_egl[[:space:]]*= ]]; then
            printf '%s\n' "$egl_line" >> "$tmp_lua"
            replaced_egl=true
        else
            printf '%s\n' "$line" >> "$tmp_lua"
        fi
    done < "$user_lua"

    if [[ "$replaced_drm" == false || "$replaced_egl" == false ]]; then
        local tmp_ins
        tmp_ins="$(mktemp -- "${user_lua}.ins.XXXXXXXX")"
        local inserted=false
        local lines=()
        while IFS= read -r line || [[ -n "$line" ]]; do
            lines+=("$line")
        done < "$tmp_lua"
        local i last_brace=-1
        for (( i=${#lines[@]}-1; i>=0; i-- )); do
            if [[ "${lines[$i]}" =~ ^[[:space:]]*\}[[:space:]]*$ ]]; then
                last_brace=$i
                break
            fi
        done
        for (( i=0; i<${#lines[@]}; i++ )); do
            if (( i == last_brace )) && [[ "$inserted" == false ]]; then
                [[ "$replaced_drm" == false ]] && printf '%s\n' "$drm_line" >> "$tmp_ins"
                [[ "$replaced_egl" == false ]] && printf '%s\n' "$egl_line" >> "$tmp_ins"
                inserted=true
            fi
            printf '%s\n' "${lines[$i]}" >> "$tmp_ins"
        done
        if [[ "$inserted" == false ]]; then
            [[ "$replaced_drm" == false ]] && printf '%s\n' "$drm_line" >> "$tmp_ins"
            [[ "$replaced_egl" == false ]] && printf '%s\n' "$egl_line" >> "$tmp_ins"
        fi
        mv -fT -- "$tmp_ins" "$tmp_lua"
    fi

    if command -v luac >/dev/null 2>&1; then
        if ! luac -p -- "$tmp_lua" >/dev/null 2>&1; then
            rm -f -- "$tmp_lua"
            _kaze_msg_warn "Generated hybrid GPU user.lua failed luac -p validation; keeping template untouched"
            return 1
        fi
    fi

    mv -fT -- "$tmp_lua" "$user_lua"
    _kaze_msg_ok "Seeded hybrid GPU settings in user.lua (${GPU_IGPU_CARD}, prefer_mesa_egl = true)"
}

kaze_detect_conflicts() {
    CONFLICT_HARD=()
    CONFLICT_SOFT=()
    if ! command -v pacman >/dev/null 2>&1; then
        return 0
    fi

    local installed
    installed="$(pacman -Qq 2>/dev/null || true)"
    if [[ -z "$installed" ]]; then
        return 0
    fi

    local pkg
    for pkg in pulseaudio pipewire-media-session; do
        if grep -Fxq "$pkg" <<< "$installed"; then
            CONFLICT_HARD+=("$pkg")
        fi
    done

    for pkg in xdg-desktop-portal-wlr dunst mako fnott swaync; do
        if grep -Fxq "$pkg" <<< "$installed"; then
            CONFLICT_SOFT+=("$pkg")
        fi
    done
}

_kaze_unit_exists() {
    local unit="$1"
    systemctl cat "$unit" >/dev/null 2>&1
}

_kaze_unit_enabled_or_active() {
    local unit="$1"
    systemctl is-enabled --quiet "$unit" 2>/dev/null || systemctl is-active --quiet "$unit" 2>/dev/null
}

kaze_run_system_setup() {
    local target_user="${1:-${USER:-$(id -un)}}"

    # 1. NetworkManager (only if no other network manager/daemon is enabled or active)
    if command -v systemctl >/dev/null 2>&1; then
        local other_net="" unit netctl_match
        for unit in systemd-networkd.service iwd.service connman.service dhcpcd.service; do
            if _kaze_unit_enabled_or_active "$unit"; then
                other_net="$unit"
                break
            fi
        done
        if [[ -z "$other_net" ]]; then
            local pat
            for pat in 'netctl*.service' 'dhcpcd@*.service'; do
                netctl_match="$(systemctl list-unit-files --state=enabled --no-legend "$pat" 2>/dev/null | head -n 1 || true)"
                if [[ -z "$netctl_match" ]]; then
                    netctl_match="$(systemctl list-units --state=active --no-legend "$pat" 2>/dev/null | head -n 1 || true)"
                fi
                if [[ -n "$netctl_match" ]]; then
                    other_net="${netctl_match%%[[:space:]]*}"
                    break
                fi
            done
        fi

        if [[ -n "$other_net" ]]; then
            _kaze_msg_info "Keeping existing network stack (${other_net}); skipping NetworkManager.service"
        elif _kaze_unit_exists NetworkManager.service; then
            if systemctl is-enabled --quiet NetworkManager.service 2>/dev/null; then
                _kaze_msg_ok "NetworkManager.service already enabled"
            else
                sudo systemctl enable NetworkManager.service
                KAZE_ENABLED_SYS_UNITS+=("NetworkManager.service")
                _kaze_msg_ok "Enabled NetworkManager.service (without --now to preserve active link)"
            fi
        else
            _kaze_msg_warn "NetworkManager.service unit not found; skipping"
        fi

        # 2. Bluetooth (safe on hardware without BT due to ConditionPathIsDirectory=/sys/class/bluetooth)
        if _kaze_unit_exists bluetooth.service; then
            if systemctl is-enabled --quiet bluetooth.service 2>/dev/null; then
                _kaze_msg_ok "bluetooth.service already enabled"
            else
                sudo systemctl enable bluetooth.service
                KAZE_ENABLED_SYS_UNITS+=("bluetooth.service")
                _kaze_msg_ok "Enabled bluetooth.service"
            fi
        else
            _kaze_msg_info "bluetooth.service unit not present; skipping"
        fi

        # 3. PipeWire user sockets/service
        local runtime_dir="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
        if [[ -S "$runtime_dir/bus" ]]; then
            if systemctl --user enable pipewire.socket pipewire-pulse.socket wireplumber.service >/dev/null 2>&1; then
                _kaze_msg_ok "Enabled user audio units (pipewire.socket, pipewire-pulse.socket, wireplumber.service)"
            else
                _kaze_msg_warn "Could not enable all PipeWire user units via systemctl --user"
            fi
        else
            _kaze_msg_warn "User D-Bus ($runtime_dir/bus) unavailable; skip user PipeWire enable (run 'systemctl --user enable pipewire.socket pipewire-pulse.socket wireplumber.service' on login)"
        fi
    else
        _kaze_msg_warn "systemctl not found; skipping service setup"
    fi

    # 4. video group (backlight fallback for brightnessctl; never add input group)
    if getent group video >/dev/null 2>&1; then
        if id -nG "$target_user" 2>/dev/null | tr ' ' '\n' | grep -Fxq "video"; then
            _kaze_msg_ok "User '$target_user' already in group 'video'"
        else
            sudo usermod -aG video "$target_user"
            KAZE_ADDED_VIDEO_GROUP=true
            _kaze_msg_ok "Added '$target_user' to group 'video'"
        fi
    fi

    # 5. Font cache refresh
    if command -v fc-cache >/dev/null 2>&1; then
        if fc-cache -f >/dev/null 2>&1; then
            _kaze_msg_ok "Font cache refreshed (fc-cache -f)"
        else
            _kaze_msg_warn "fc-cache -f returned non-zero; continuing"
        fi
    fi

    # 6. XDG user directories (~/Downloads, ~/Pictures, ~/Documents, ...)
    if command -v xdg-user-dirs-update >/dev/null 2>&1; then
        if xdg-user-dirs-update >/dev/null 2>&1; then
            _kaze_msg_ok "XDG user directories initialized (xdg-user-dirs-update)"
        else
            _kaze_msg_warn "xdg-user-dirs-update returned non-zero; continuing"
        fi
    fi
}

kaze_detect_existing_dm() {
    EXISTING_DM=""
    if ! command -v systemctl >/dev/null 2>&1; then
        return 0
    fi

    local unit ly_match link_path
    for unit in gdm.service sddm.service lightdm.service lxdm.service greetd.service ly.service ly@tty1.service ly@tty2.service; do
        if _kaze_unit_enabled_or_active "$unit"; then
            EXISTING_DM="$unit"
            return 0
        fi
    done

    ly_match="$(systemctl list-units --type=service --state=active --no-legend 'ly@*.service' 2>/dev/null | head -n 1 || true)"
    if [[ -n "$ly_match" ]]; then
        EXISTING_DM="${ly_match%%[[:space:]]*}"
        return 0
    fi

    local sys_etc="${KAZE_SYSTEMD_ETC_DIR:-/etc/systemd/system}"
    if [[ -d "$sys_etc" ]]; then
        for link_path in "$sys_etc"/*.wants/ly@*.service; do
            [[ -L "$link_path" || -e "$link_path" ]] || continue
            EXISTING_DM="${link_path##*/}"
            return 0
        done
    fi

    if _kaze_unit_enabled_or_active display-manager.service; then
        EXISTING_DM="display-manager.service"
    fi
}

kaze_shell_needs_build() {
    local repo_dir="$1"
    local force_rebuild="${2:-false}"
    if [[ "${KAZE_SHELL_SKIP_BUILD:-0}" == "1" ]]; then
        return 1
    fi
    if [[ ! -f "$repo_dir/kaze-shell/Cargo.toml" ]]; then
        return 1
    fi
    if [[ "$force_rebuild" == true || "${KAZE_SHELL_FORCE_BUILD:-0}" == "1" ]]; then
        return 0
    fi
    local bin="$repo_dir/kaze-shell/target/release/kaze-shell"
    local dmenu_bin="$repo_dir/kaze-shell/target/release/kaze-dmenu"
    local pam_bin="$repo_dir/kaze-shell/target/release/kaze-pam-helper"
    if [[ ! -x "$bin" || ! -x "$dmenu_bin" || ! -x "$pam_bin" ]]; then
        return 0
    fi
    local newer=""
    newer="$(find "$repo_dir/kaze-shell" -path "$repo_dir/kaze-shell/target" -prune -o \
        -type f \( -name '*.rs' -o -name 'Cargo.toml' -o -name 'Cargo.lock' \) \
        \( -newer "$bin" -o -newer "$dmenu_bin" -o -newer "$pam_bin" \) -print -quit 2>/dev/null || true)"
    [[ -n "$newer" ]]
}

kaze_build_shell() {
    local repo_dir="$1"
    if [[ ! -f "$repo_dir/kaze-shell/Cargo.toml" ]]; then
        _kaze_msg_warn "kaze-shell workspace missing at $repo_dir/kaze-shell"
        return 1
    fi
    if ! command -v cargo >/dev/null 2>&1; then
        _kaze_msg_warn "cargo not found in PATH; install rust or rustup to build kaze-shell"
        return 1
    fi
    local bins=(--bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)
    _kaze_msg_info "Building kaze-shell release binaries (incremental)..."
    if (cd -- "$repo_dir/kaze-shell" && cargo build --release --offline --locked "${bins[@]}" >/dev/null 2>&1); then
        _kaze_msg_ok "Built kaze-shell, kaze-dmenu, and kaze-pam-helper release binaries (offline --locked)"
    else
        _kaze_msg_info "Building kaze-shell release binaries from source (cargo build --release --locked)..."
        (cd -- "$repo_dir/kaze-shell" && cargo build --release --locked "${bins[@]}")
        _kaze_msg_ok "Built kaze-shell, kaze-dmenu, and kaze-pam-helper release binaries"
    fi
    [[ -x "$repo_dir/kaze-shell/target/release/kaze-shell" && -x "$repo_dir/kaze-shell/target/release/kaze-dmenu" && -x "$repo_dir/kaze-shell/target/release/kaze-pam-helper" ]]
}

kaze_configure_greetd_pam_keyring() {
    local pam_so="${KAZE_PAM_GNOME_KEYRING_SO:-/usr/lib/security/pam_gnome_keyring.so}"
    if [[ ! -f "$pam_so" ]]; then
        return 0
    fi
    local pam_file="${KAZE_GREETD_PAM_FILE:-}"
    if [[ -z "$pam_file" ]]; then
        if [[ -n "${KAZE_GREETD_CONFIG:-}" ]]; then
            return 0
        fi
        pam_file="/etc/pam.d/greetd"
    fi
    if [[ ! -f "$pam_file" ]]; then
        return 0
    fi

    local has_auth=false
    local has_session=false
    if grep -Eq '^[[:space:]]*-?auth[[:space:]].*pam_gnome_keyring\.so([[:space:]]|$)' "$pam_file"; then
        has_auth=true
    fi
    if grep -Eq '^[[:space:]]*-?session[[:space:]].*pam_gnome_keyring\.so([[:space:]]|$)' "$pam_file"; then
        has_session=true
    fi
    if [[ "$has_auth" == true && "$has_session" == true ]]; then
        return 0
    fi

    local bak_path
    bak_path="${pam_file}.kaze-bak-$(date +%Y%m%d-%H%M%S)"
    sudo cp -a -- "$pam_file" "$bak_path"
    KAZE_GREETD_PAM_PATH="$pam_file"
    KAZE_GREETD_PAM_BACKUP="$bak_path"
    _kaze_msg_info "Backed up existing $pam_file -> $bak_path"

    local tmp_pam
    tmp_pam="$(mktemp "${TMPDIR:-/tmp}/kaze-greetd-pam.XXXXXX")"
    cat -- "$pam_file" > "$tmp_pam"
    if [[ -s "$tmp_pam" ]] && [[ "$(tail -c 1 "$tmp_pam" | wc -l)" -eq 0 ]]; then
        printf '\n' >> "$tmp_pam"
    fi
    if [[ "$has_auth" == false ]]; then
        printf '%s\n' '-auth      optional     pam_gnome_keyring.so' >> "$tmp_pam"
    fi
    if [[ "$has_session" == false ]]; then
        printf '%s\n' '-session   optional     pam_gnome_keyring.so auto_start' >> "$tmp_pam"
    fi
    if ! sudo install -m 0644 -- "$tmp_pam" "$pam_file"; then
        rm -f -- "$tmp_pam"
        return 1
    fi
    rm -f -- "$tmp_pam"
    _kaze_msg_ok "Configured $pam_file for gnome-keyring auto-unlock"
}

kaze_setup_display_manager() {
    local dm_choice="${1:-none}"
    local target_user="${2:-${USER:-}}"
    local shell_bin="${3:-}"
    local config_home="${4:-${XDG_CONFIG_HOME:-$HOME/.config}}"
    if [[ "$dm_choice" == "none" ]]; then
        return 0
    fi
    if ! command -v systemctl >/dev/null 2>&1; then
        _kaze_msg_warn "systemctl unavailable; skipping Display Manager setup ($dm_choice)"
        return 0
    fi

    kaze_detect_existing_dm
    if [[ -n "$EXISTING_DM" ]]; then
        if [[ "$dm_choice" == "ly" && "$EXISTING_DM" == ly* ]]; then
            _kaze_msg_ok "Display Manager '$EXISTING_DM' is already enabled"
            return 0
        fi
        if [[ ("$dm_choice" == "greetd" || "$dm_choice" == "kaze") && "$EXISTING_DM" == "greetd.service" ]]; then
            _kaze_msg_ok "Display Manager 'greetd.service' is already enabled; preserving existing config"
            kaze_configure_greetd_pam_keyring
            return 0
        fi
        if [[ "$dm_choice" == "kaze" ]]; then
            _kaze_msg_warn "Existing Display Manager detected ($EXISTING_DM); refusing to overwrite with kaze-greeter (greetd)."
            _kaze_msg_info "To switch manually later: sudo systemctl disable $EXISTING_DM && sudo systemctl enable greetd.service"
            return 0
        fi
        if [[ "$dm_choice" == "greetd" ]]; then
            _kaze_msg_warn "Existing Display Manager detected ($EXISTING_DM); refusing to overwrite with greetd."
            _kaze_msg_info "To switch manually later: sudo systemctl disable $EXISTING_DM && sudo systemctl enable greetd.service"
            return 0
        fi
        if [[ "$dm_choice" == "ly" ]]; then
            _kaze_msg_warn "Existing Display Manager detected ($EXISTING_DM); refusing to overwrite with ly."
            _kaze_msg_info "To switch manually later: sudo systemctl disable $EXISTING_DM && sudo systemctl enable ly@tty1.service"
            return 0
        fi
    fi

    case "$dm_choice" in
        kaze)
            if ! _kaze_unit_exists "greetd.service"; then
                _kaze_msg_warn "greetd.service unit not found; skipping kaze-greeter configuration and enable"
                return 0
            fi
            if [[ -z "$shell_bin" || ! -x "$shell_bin" ]]; then
                if [[ -n "${REPO_DIR:-}" && -x "${REPO_DIR}/kaze-shell/target/release/kaze-shell" ]]; then
                    shell_bin="${REPO_DIR}/kaze-shell/target/release/kaze-shell"
                elif [[ -x "$HOME/.local/bin/kaze-shell" ]]; then
                    shell_bin="$HOME/.local/bin/kaze-shell"
                else
                    shell_bin="$(command -v kaze-shell 2>/dev/null || true)"
                fi
            fi

            local greeter_bin="${KAZE_GREETER_BIN:-/usr/local/bin/kaze-shell}"
            if [[ -n "$shell_bin" && -x "$shell_bin" ]]; then
                sudo install -Dm 0755 -- "$shell_bin" "$greeter_bin"
                KAZE_GREETER_BIN_INSTALLED="$greeter_bin"
            else
                _kaze_msg_warn "kaze-shell binary not found; greeter will expect $greeter_bin"
            fi

            local pam_helper_src=""
            if [[ -n "$shell_bin" && -x "$(dirname -- "$shell_bin")/kaze-pam-helper" ]]; then
                pam_helper_src="$(dirname -- "$shell_bin")/kaze-pam-helper"
            elif [[ -n "${REPO_DIR:-}" && -x "${REPO_DIR}/kaze-shell/target/release/kaze-pam-helper" ]]; then
                pam_helper_src="${REPO_DIR}/kaze-shell/target/release/kaze-pam-helper"
            elif [[ -x "$HOME/.local/bin/kaze-pam-helper" ]]; then
                pam_helper_src="$HOME/.local/bin/kaze-pam-helper"
            fi
            if [[ -n "$pam_helper_src" && -x "$pam_helper_src" ]]; then
                local pam_helper_bin="${KAZE_PAM_HELPER_BIN:-$(dirname -- "$greeter_bin")/kaze-pam-helper}"
                sudo install -Dm 0755 -- "$pam_helper_src" "$pam_helper_bin"
                KAZE_PAM_HELPER_BIN_INSTALLED="$pam_helper_bin"
            fi

            local cache_dir="${KAZE_GREETER_CACHE_DIR:-/var/cache/kaze-greeter}"
            local shell_cfg="$config_home/kaze-shell/config.toml"
            # Owned by the installing user (0755) so both initial export and later Settings -> Sync Greeter work without sudo.
            sudo install -d -m 0755 -- "$cache_dir"
            if [[ ! -O "$cache_dir" ]]; then
                sudo chown -- "$(id -u):$(id -g)" "$cache_dir"
            fi
            KAZE_GREETER_CACHE_INSTALLED="$cache_dir"
            if [[ -n "$shell_bin" && -x "$shell_bin" && -f "$shell_cfg" ]]; then
                # Clear XDG_RUNTIME_DIR so greeter-sync reads deployed config + layout-state.toml offline without touching any live daemon socket.
                if ! XDG_RUNTIME_DIR="" XDG_CONFIG_HOME="$config_home" "$shell_bin" greeter-sync --target "$cache_dir" >/dev/null 2>&1; then
                    _kaze_msg_warn "kaze-shell greeter-sync returned non-zero; greeter will use built-in Kanagawa defaults"
                fi
            fi

            local greetd_cfg="${KAZE_GREETD_CONFIG:-/etc/greetd/config.toml}"
            local greetd_hypr_cfg="${KAZE_GREETD_HYPR_CONFIG:-$(dirname -- "$greetd_cfg")/kaze-greeter-hypr.lua}"
            KAZE_GREETD_CONFIG_PATH="$greetd_cfg"
            if [[ -e "$greetd_cfg" || -L "$greetd_cfg" ]]; then
                local bak_path
                bak_path="${greetd_cfg}.kaze-bak-$(date +%Y%m%d-%H%M%S)"
                sudo cp -a -- "$greetd_cfg" "$bak_path"
                KAZE_GREETD_BACKUP="$bak_path"
                _kaze_msg_info "Backed up existing $greetd_cfg -> $bak_path"
            fi

            local tmp_hypr cursor_lua="" greeter_cmd=""
            tmp_hypr="$(mktemp "${TMPDIR:-/tmp}/kaze-greetd-hypr.XXXXXX")"
            if [[ "${GPU_MODE:-unknown}" == "vm" ]]; then
                cursor_lua=$'    cursor = {\n        no_hardware_cursors = 1,\n    },\n'
            fi
            printf -v greeter_cmd '%q greeter --cache %q; hyprctl dispatch exit' "$greeter_bin" "$cache_dir"
            cat > "$tmp_hypr" <<EOF
-- Kaze native greeter Hyprland session (managed by kaze-dots install.sh)
hl.monitor({
    output = "",
    mode = "preferred",
    position = "auto",
    scale = 1,
})

hl.config({
    misc = {
        disable_hyprland_logo = true,
        force_default_wallpaper = 0,
    },
    animations = {
        enabled = false,
    },
    input = {
        kb_layout = "us",
    },
    ecosystem = {
        no_update_news = true,
        no_donation_nag = true,
    },
${cursor_lua}})

hl.on("hyprland.start", function()
    hl.exec_cmd([==[${greeter_cmd}]==])
end)
EOF
            sudo mkdir -p -- "$(dirname -- "$greetd_hypr_cfg")"
            sudo install -m 0644 -- "$tmp_hypr" "$greetd_hypr_cfg"
            rm -f -- "$tmp_hypr"
            KAZE_GREETD_HYPR_CONFIG_INSTALLED="$greetd_hypr_cfg"

            local tmp_cfg
            tmp_cfg="$(mktemp "${TMPDIR:-/tmp}/kaze-greetd.XXXXXX")"
            cat > "$tmp_cfg" <<EOF
[terminal]
vt = 1

[default_session]
command = "start-hyprland -- -c ${greetd_hypr_cfg}"
user = "greeter"
EOF
            sudo mkdir -p -- "$(dirname -- "$greetd_cfg")"
            sudo install -m 0644 -- "$tmp_cfg" "$greetd_cfg"
            rm -f -- "$tmp_cfg"
            if ! systemctl is-enabled --quiet greetd.service 2>/dev/null; then
                sudo systemctl enable greetd.service
                KAZE_ENABLED_DM_UNIT="greetd.service"
            fi
            kaze_configure_greetd_pam_keyring
            _kaze_msg_ok "Configured $greetd_cfg and enabled greetd.service (kaze-greeter, Kanagawa)"
            ;;
        ly)
            if _kaze_unit_exists "ly@.service"; then
                if systemctl is-enabled --quiet getty@tty1.service 2>/dev/null; then
                    sudo systemctl disable getty@tty1.service
                    KAZE_DISABLED_GETTY=true
                fi
                sudo systemctl enable ly@tty1.service
                KAZE_ENABLED_DM_UNIT="ly@tty1.service"
                _kaze_msg_ok "Enabled ly@tty1.service (TTY2-TTY6 kept as rescue shells)"
            elif _kaze_unit_exists "ly.service"; then
                sudo systemctl enable ly.service
                KAZE_ENABLED_DM_UNIT="ly.service"
                _kaze_msg_ok "Enabled ly.service"
            else
                _kaze_msg_warn "Neither ly@.service nor ly.service unit found; skipping ly enable"
            fi
            ;;
        greetd)
            if ! _kaze_unit_exists "greetd.service"; then
                _kaze_msg_warn "greetd.service unit not found; skipping greetd configuration and enable"
                return 0
            fi
            local greetd_cfg="${KAZE_GREETD_CONFIG:-/etc/greetd/config.toml}"
            KAZE_GREETD_CONFIG_PATH="$greetd_cfg"
            if [[ -e "$greetd_cfg" || -L "$greetd_cfg" ]]; then
                local bak_path
                bak_path="${greetd_cfg}.kaze-bak-$(date +%Y%m%d-%H%M%S)"
                sudo cp -a -- "$greetd_cfg" "$bak_path"
                KAZE_GREETD_BACKUP="$bak_path"
                _kaze_msg_info "Backed up existing $greetd_cfg -> $bak_path"
            fi
            local tmp_cfg
            tmp_cfg="$(mktemp "${TMPDIR:-/tmp}/kaze-greetd.XXXXXX")"
            cat > "$tmp_cfg" <<'EOF'
[terminal]
vt = 1

[default_session]
command = "tuigreet --time --remember --remember-session --asterisks --sessions /usr/share/wayland-sessions --cmd start-hyprland"
user = "greeter"
EOF
            sudo mkdir -p -- "$(dirname -- "$greetd_cfg")"
            sudo install -m 0644 -- "$tmp_cfg" "$greetd_cfg"
            rm -f -- "$tmp_cfg"
            if ! systemctl is-enabled --quiet greetd.service 2>/dev/null; then
                sudo systemctl enable greetd.service
                KAZE_ENABLED_DM_UNIT="greetd.service"
            fi
            kaze_configure_greetd_pam_keyring
            _kaze_msg_ok "Configured $greetd_cfg and enabled greetd.service (tuigreet)"
            ;;
        *)
            _kaze_msg_warn "Unknown display manager '$dm_choice'"
            return 1
            ;;
    esac
}

kaze_build_aur_pkg() {
    local aur_pkg="$1"
    local noconfirm="${2:-false}"

    if ! command -v git >/dev/null 2>&1 || ! command -v makepkg >/dev/null 2>&1; then
        _kaze_msg_warn "git and base-devel (makepkg) are required to build $aur_pkg"
        return 1
    fi

    local aur_base="${KAZE_AUR_BASE_URL:-https://aur.archlinux.org}"
    KAZE_AUR_TMPDIR="$(mktemp -d "${TMPDIR:-/tmp}/kaze-aur.XXXXXX")" || return 1
    if ! git clone --depth 1 "${aur_base}/${aur_pkg}.git" "$KAZE_AUR_TMPDIR/$aur_pkg"; then
        kaze_cleanup_aur_tmp
        return 1
    fi

    local makepkg_flags=(-si --needed)
    if [[ "$noconfirm" == true ]]; then
        makepkg_flags+=(--noconfirm)
    fi

    if ! (
        cd -- "$KAZE_AUR_TMPDIR/$aur_pkg" || exit 1
        makepkg "${makepkg_flags[@]}"
    ); then
        kaze_cleanup_aur_tmp
        return 1
    fi
    kaze_cleanup_aur_tmp
}

kaze_install_aur_helper() {
    local aur_pkg="${1:-none}"
    local noconfirm="${2:-false}"
    if [[ "$aur_pkg" == "none" ]]; then
        return 0
    fi

    local bin_name=""
    case "$aur_pkg" in
        yay-bin)  bin_name="yay" ;;
        paru-bin) bin_name="paru" ;;
        *)
            _kaze_msg_warn "Unsupported AUR helper '$aur_pkg' (expected yay-bin or paru-bin)"
            return 1
            ;;
    esac

    if command -v "$bin_name" >/dev/null 2>&1; then
        _kaze_msg_ok "AUR helper '$bin_name' already in PATH; skipping $aur_pkg"
        return 0
    fi

    kaze_build_aur_pkg "$aur_pkg" "$noconfirm" || return 1
    _kaze_msg_ok "Installed AUR helper $aur_pkg ($bin_name)"
}

kaze_install_aur_packages() {
    local noconfirm="${1:-false}"
    shift || true
    local pkg
    for pkg in "$@"; do
        if command -v pacman >/dev/null 2>&1 && pacman -Qq "$pkg" >/dev/null 2>&1; then
            _kaze_msg_ok "AUR package '$pkg' already installed; skipping"
            continue
        fi
        kaze_build_aur_pkg "$pkg" "$noconfirm" || return 1
        _kaze_msg_ok "Installed AUR package $pkg"
    done
}

kaze_detect_snapper() {
    SNAPPER_AVAILABLE=false
    SNAPPER_CONFIG="${KAZE_SNAPPER_CONFIG_NAME:-root}"
    local cfg_file="${KAZE_SNAPPER_CONFIG:-/etc/snapper/configs/${SNAPPER_CONFIG}}"
    if command -v snapper >/dev/null 2>&1 && [[ -f "$cfg_file" ]]; then
        SNAPPER_AVAILABLE=true
    fi
}

kaze_snapshot_pre() {
    local desc="${1:-kaze-dots install}"
    if [[ "$SNAPPER_AVAILABLE" != true ]]; then
        return 1
    fi
    local num=""
    if num="$(sudo snapper -c "$SNAPPER_CONFIG" create --type pre --cleanup-algorithm number --print-number --description "$desc" 2>/dev/null)" && [[ "$num" =~ ^[0-9]+$ ]]; then
        KAZE_SNAPSHOT_PRE_NUM="$num"
        _kaze_msg_ok "Created Snapper pre-snapshot #${num} (config=${SNAPPER_CONFIG})"
        return 0
    fi
    _kaze_msg_warn "Snapper pre-snapshot failed (config=${SNAPPER_CONFIG}); continuing without OS snapshot"
    return 1
}

kaze_snapshot_post() {
    local desc="${1:-kaze-dots install}"
    if [[ -z "$KAZE_SNAPSHOT_PRE_NUM" || -n "$KAZE_SNAPSHOT_POST_NUM" ]]; then
        return 0
    fi
    local num=""
    if num="$(sudo snapper -c "$SNAPPER_CONFIG" create --type post --pre-number "$KAZE_SNAPSHOT_PRE_NUM" --cleanup-algorithm number --print-number --description "$desc" 2>/dev/null)" && [[ "$num" =~ ^[0-9]+$ ]]; then
        KAZE_SNAPSHOT_POST_NUM="$num"
        _kaze_msg_ok "Created Snapper post-snapshot #${num} (undo: sudo snapper -c ${SNAPPER_CONFIG} undochange ${KAZE_SNAPSHOT_PRE_NUM}..${num})"
        return 0
    fi
    _kaze_msg_warn "Snapper post-snapshot failed for pre #${KAZE_SNAPSHOT_PRE_NUM}"
    return 1
}

_kaze_derive_sandbox_root() {
    if [[ -n "${KAZE_ARCH_RELEASE_FILE:-}" && "$KAZE_ARCH_RELEASE_FILE" != "/etc/arch-release" ]]; then
        local derived="${KAZE_ARCH_RELEASE_FILE%/etc/arch-release}"
        if [[ "$derived" != "$KAZE_ARCH_RELEASE_FILE" && -n "$derived" && "$derived" == /* ]]; then
            printf '%s\n' "$derived"
            return 0
        fi
    fi
    return 0
}

kaze_run_tune() {
    local repo_dir="$1"
    local tune_bin="$repo_dir/bin/kaze-tune"
    if [[ ! -x "$tune_bin" ]]; then
        _kaze_msg_warn "kaze-tune not found at $tune_bin; skipping dynamic tuning"
        return 0
    fi
    if ! command -v lua >/dev/null 2>&1; then
        _kaze_msg_warn "lua not found in PATH; skipping kaze-tune"
        return 0
    fi

    local tune_root="${KAZE_TUNE_ROOT:-}"
    if [[ -z "$tune_root" ]]; then
        tune_root="$(_kaze_derive_sandbox_root)"
    fi

    local cmd=("$tune_bin" --apply)
    if [[ -n "$tune_root" ]]; then
        cmd+=(--test-root "$tune_root")
    fi

    if "${cmd[@]}"; then
        KAZE_TUNE_APPLIED=true
        KAZE_TUNE_BIN="$tune_bin"
        KAZE_TUNE_TEST_ROOT="$tune_root"
        _kaze_msg_ok "Applied Kaze dynamic system and high-speed network tuning"
    else
        _kaze_msg_warn "kaze-tune returned non-zero (kernel or permissions restricted); continuing without tuning"
    fi
    return 0
}

kaze_run_fast_mirrors() {
    local repo_dir="$1"
    local mirror_bin="$repo_dir/bin/kaze-mirror"
    if [[ ! -x "$mirror_bin" ]]; then
        _kaze_msg_warn "kaze-mirror not found at $mirror_bin; skipping mirror optimization"
        return 0
    fi
    if ! command -v lua >/dev/null 2>&1 || ! command -v curl >/dev/null 2>&1; then
        _kaze_msg_warn "lua or curl unavailable; skipping mirror optimization"
        return 0
    fi

    local mirror_root="${KAZE_MIRROR_ROOT:-}"
    if [[ -z "$mirror_root" ]]; then
        mirror_root="$(_kaze_derive_sandbox_root)"
    fi

    local cmd=("$mirror_bin" --fast --apply)
    if [[ -n "$mirror_root" ]]; then
        cmd+=(--test-root "$mirror_root")
        if [[ -f "$mirror_root/etc/pacman.conf" ]]; then
            cmd+=(--pacman-conf "$mirror_root/etc/pacman.conf")
        fi
    fi

    if "${cmd[@]}"; then
        KAZE_MIRROR_OPTIMIZED=true
        KAZE_MIRROR_BIN="$mirror_bin"
        KAZE_MIRROR_TEST_ROOT="$mirror_root"
        _kaze_msg_ok "Optimized Pacman mirrors via kaze-mirror --fast --apply"
    else
        _kaze_msg_warn "kaze-mirror --fast --apply returned non-zero; continuing with existing mirrorlist"
    fi
    return 0
}

kaze_write_system_changes_manifest() {
    local backup_dir="$1"
    local target_user="${2:-${USER:-$(id -un)}}"
    local added_pkgs_file="${3:-}"
    if [[ -z "$backup_dir" || ! -d "$backup_dir" ]]; then
        return 0
    fi

    local has_added_pkgs=false
    local pkg_list_file="$backup_dir/packages-added.list"
    if [[ -n "$added_pkgs_file" && -s "$added_pkgs_file" ]]; then
        has_added_pkgs=true
        if [[ -s "$pkg_list_file" ]]; then
            local merged_pkgs
            merged_pkgs="$(mktemp -- "$pkg_list_file.XXXXXXXX")"
            LC_ALL=C sort -u -- "$pkg_list_file" "$added_pkgs_file" > "$merged_pkgs"
            mv -fT -- "$merged_pkgs" "$pkg_list_file"
        else
            cp -- "$added_pkgs_file" "$pkg_list_file"
        fi
    elif [[ -s "$pkg_list_file" ]]; then
        has_added_pkgs=true
    fi

    local cur_snapper_config="$SNAPPER_CONFIG"
    local cur_snapshot_pre="$KAZE_SNAPSHOT_PRE_NUM"
    local cur_snapshot_post="$KAZE_SNAPSHOT_POST_NUM"
    local cur_prev_shell="$KAZE_PREV_SHELL"
    local cur_sys_units="${KAZE_ENABLED_SYS_UNITS[*]:-}"
    local cur_dm_unit="$KAZE_ENABLED_DM_UNIT"
    local cur_disabled_getty="$KAZE_DISABLED_GETTY"
    local cur_greetd_config="$KAZE_GREETD_CONFIG_PATH"
    local cur_greetd_backup="$KAZE_GREETD_BACKUP"
    local cur_greetd_pam_file="$KAZE_GREETD_PAM_PATH"
    local cur_greetd_pam_backup="$KAZE_GREETD_PAM_BACKUP"
    local cur_greetd_hypr="$KAZE_GREETD_HYPR_CONFIG_INSTALLED"
    local cur_greeter_bin="$KAZE_GREETER_BIN_INSTALLED"
    local cur_pam_helper="$KAZE_PAM_HELPER_BIN_INSTALLED"
    local cur_greeter_cache="$KAZE_GREETER_CACHE_INSTALLED"
    local cur_tune_applied="$KAZE_TUNE_APPLIED"
    local cur_tune_bin="$KAZE_TUNE_BIN"
    local cur_tune_root="$KAZE_TUNE_TEST_ROOT"
    local cur_mirror_opt="$KAZE_MIRROR_OPTIMIZED"
    local cur_mirror_bin="$KAZE_MIRROR_BIN"
    local cur_mirror_root="$KAZE_MIRROR_TEST_ROOT"
    local cur_video_group="$KAZE_ADDED_VIDEO_GROUP"

    local TARGET_USER="" SNAPPER_CONFIG="" SNAPSHOT_PRE="" SNAPSHOT_POST=""
    local PREV_SHELL="" ENABLED_SYS_UNITS="" ENABLED_DM_UNIT="" DISABLED_GETTY=false
    local GREETD_CONFIG="" GREETD_BACKUP="" GREETD_PAM_FILE="" GREETD_PAM_BACKUP="" GREETD_HYPR_CONFIG=""
    local GREETER_BIN="" PAM_HELPER_BIN="" GREETER_CACHE=""
    local TUNE_APPLIED=false TUNE_BIN="" TUNE_TEST_ROOT=""
    local MIRROR_OPTIMIZED=false MIRROR_BIN="" MIRROR_TEST_ROOT=""
    local ADDED_VIDEO_GROUP=false

    local env_file="$backup_dir/system-changes.env"
    local has_prior_env=false
    if [[ -f "$env_file" ]]; then
        has_prior_env=true
        source "$env_file"
    fi

    local has_changes=false
    if [[ "$has_prior_env" == true || "$has_added_pkgs" == true || -n "$cur_snapshot_pre" || -n "$cur_prev_shell" ||
          -n "$cur_dm_unit" || "$cur_disabled_getty" == true || -n "$cur_greetd_backup" ||
          -n "$cur_greetd_pam_backup" || -n "$cur_greetd_hypr" || -n "$cur_greeter_bin" ||
          -n "$cur_pam_helper" || -n "$cur_greeter_cache" ||
          "$cur_tune_applied" == true || "$cur_mirror_opt" == true ||
          "$cur_video_group" == true || -n "$cur_sys_units" ]]; then
        has_changes=true
    fi
    if [[ "$has_changes" != true ]]; then
        return 0
    fi

    TARGET_USER="${target_user:-$TARGET_USER}"
    SNAPPER_CONFIG="${cur_snapper_config:-$SNAPPER_CONFIG}"
    if [[ -n "$cur_snapshot_pre" ]]; then
        SNAPSHOT_PRE="$cur_snapshot_pre"
        SNAPSHOT_POST="$cur_snapshot_post"
    fi
    [[ -n "$cur_prev_shell" ]] && PREV_SHELL="$cur_prev_shell"
    [[ -n "$cur_dm_unit" ]] && ENABLED_DM_UNIT="$cur_dm_unit"
    [[ "$cur_disabled_getty" == true ]] && DISABLED_GETTY=true
    [[ -n "$cur_greetd_config" ]] && GREETD_CONFIG="$cur_greetd_config"
    [[ -n "$cur_greetd_backup" ]] && GREETD_BACKUP="$cur_greetd_backup"
    [[ -n "$cur_greetd_pam_file" ]] && GREETD_PAM_FILE="$cur_greetd_pam_file"
    [[ -z "$GREETD_PAM_BACKUP" && -n "$cur_greetd_pam_backup" ]] && GREETD_PAM_BACKUP="$cur_greetd_pam_backup"
    [[ -n "$cur_greetd_hypr" ]] && GREETD_HYPR_CONFIG="$cur_greetd_hypr"
    [[ -n "$cur_greeter_bin" ]] && GREETER_BIN="$cur_greeter_bin"
    [[ -n "$cur_pam_helper" ]] && PAM_HELPER_BIN="$cur_pam_helper"
    [[ -n "$cur_greeter_cache" ]] && GREETER_CACHE="$cur_greeter_cache"
    if [[ "$cur_tune_applied" == true ]]; then
        TUNE_APPLIED=true
        TUNE_BIN="$cur_tune_bin"
        TUNE_TEST_ROOT="$cur_tune_root"
    fi
    if [[ "$cur_mirror_opt" == true ]]; then
        MIRROR_OPTIMIZED=true
        MIRROR_BIN="$cur_mirror_bin"
        MIRROR_TEST_ROOT="$cur_mirror_root"
    fi
    [[ "$cur_video_group" == true ]] && ADDED_VIDEO_GROUP=true

    local merged_units=()
    local u seen_u existing_u
    for u in $ENABLED_SYS_UNITS $cur_sys_units; do
        seen_u=false
        for existing_u in "${merged_units[@]}"; do
            if [[ "$existing_u" == "$u" ]]; then
                seen_u=true
                break
            fi
        done
        if [[ "$seen_u" == false ]]; then
            merged_units+=("$u")
        fi
    done
    ENABLED_SYS_UNITS="${merged_units[*]:-}"

    local env_tmp
    env_tmp="$(mktemp -- "$env_file.XXXXXXXX")"
    {
        printf 'TARGET_USER=%q\n' "$TARGET_USER"
        printf 'SNAPPER_CONFIG=%q\n' "$SNAPPER_CONFIG"
        printf 'SNAPSHOT_PRE=%q\n' "$SNAPSHOT_PRE"
        printf 'SNAPSHOT_POST=%q\n' "$SNAPSHOT_POST"
        printf 'PREV_SHELL=%q\n' "$PREV_SHELL"
        printf 'ENABLED_SYS_UNITS=%q\n' "$ENABLED_SYS_UNITS"
        printf 'ENABLED_DM_UNIT=%q\n' "$ENABLED_DM_UNIT"
        printf 'DISABLED_GETTY=%q\n' "$DISABLED_GETTY"
        printf 'GREETD_CONFIG=%q\n' "$GREETD_CONFIG"
        printf 'GREETD_BACKUP=%q\n' "$GREETD_BACKUP"
        printf 'GREETD_PAM_FILE=%q\n' "$GREETD_PAM_FILE"
        printf 'GREETD_PAM_BACKUP=%q\n' "$GREETD_PAM_BACKUP"
        printf 'GREETD_HYPR_CONFIG=%q\n' "$GREETD_HYPR_CONFIG"
        printf 'GREETER_BIN=%q\n' "$GREETER_BIN"
        printf 'PAM_HELPER_BIN=%q\n' "$PAM_HELPER_BIN"
        printf 'GREETER_CACHE=%q\n' "$GREETER_CACHE"
        printf 'TUNE_APPLIED=%q\n' "$TUNE_APPLIED"
        printf 'TUNE_BIN=%q\n' "$TUNE_BIN"
        printf 'TUNE_TEST_ROOT=%q\n' "$TUNE_TEST_ROOT"
        printf 'MIRROR_OPTIMIZED=%q\n' "$MIRROR_OPTIMIZED"
        printf 'MIRROR_BIN=%q\n' "$MIRROR_BIN"
        printf 'MIRROR_TEST_ROOT=%q\n' "$MIRROR_TEST_ROOT"
        printf 'ADDED_VIDEO_GROUP=%q\n' "$ADDED_VIDEO_GROUP"
    } > "$env_tmp"
    mv -fT -- "$env_tmp" "$env_file"
}
