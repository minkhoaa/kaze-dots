#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
KAZE_SHELL_DIR="$REPO_DIR/kaze-shell"
BASE_VMDIR="${KAZE_VM_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/shell-bench-vm}"
WARM_DIR="${KAZE_SHELL_WARM_VM_DIR:-/tmp/kaze-warm-vm}"
KEY_FILE="$BASE_VMDIR/bench_id_ed25519"

source "$REPO_DIR/tests/vm/common.sh"

gui=0
no_build=0
open_ssh=0
autologin=1
run_gui=0

usage() {
    cat <<'EOF'
Usage:
  kaze-shell/scripts/install-vm.sh [--gui] [--run-gui] [--no-build] [--no-autologin] [--ssh]
  kaze-shell/scripts/install-vm.sh down

Builds kaze-shell release binaries, boots a disposable CoW Arch KVM overlay at
/tmp/kaze-warm-vm (never mutating arch-bench.qcow2), installs kaze-shell,
kaze-dmenu, kaze-pam-helper, and shell completions into ~/.local inside
the guest, and leaves the VM running until you run 'install-vm.sh down'.
With --run-gui, stops kaze-shell inside the overlay and launches the live Rust
Kaze Shell Wayland shell on the guest Hyprland session.
EOF
}

ssh_opts=(
    -i "$KEY_FILE"
    -p 22222
    -o BatchMode=yes
    -o StrictHostKeyChecking=no
    -o UserKnownHostsFile=/dev/null
    -o ConnectTimeout=2
    -o LogLevel=ERROR
)

warm_running() {
    local pid
    if [[ -s "$WARM_DIR/vm.pid" ]]; then
        pid="$(<"$WARM_DIR/vm.pid")"
        if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
            return 0
        fi
    fi
    return 1
}

if [[ "${1:-}" == "down" ]]; then
    if warm_running; then
        VMDIR="$WARM_DIR"
        vm_pid="$(<"$WARM_DIR/vm.pid")"
        stop_vm
    fi
    rm -rf -- "$WARM_DIR"
    exit 0
fi

while (( $# )); do
    case "$1" in
        --gui) gui=1 ;;
        --run-gui) run_gui=1 ;;
        --no-build) no_build=1 ;;
        --no-autologin) autologin=0 ;;
        --ssh) open_ssh=1 ;;
        -h|--help) usage; exit 0 ;;
        *) printf 'Unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

if [[ ! -f "$KEY_FILE" ]]; then
    printf 'Missing VM SSH key: %s\n' "$KEY_FILE" >&2
    exit 1
fi

bins=(
    "$KAZE_SHELL_DIR/target/release/kaze-shell"
    "$KAZE_SHELL_DIR/target/release/kaze-dmenu"
    "$KAZE_SHELL_DIR/target/release/kaze-pam-helper"
)

if (( ! no_build )); then
    (cd "$KAZE_SHELL_DIR" && cargo build --release --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)
fi

for bin in "${bins[@]}"; do
    if [[ ! -x "$bin" ]]; then
        printf 'Missing binary: %s\n' "$bin" >&2
        exit 1
    fi
done

fresh_boot=0
overlay_ready=1
fail_cleanup() {
    trap - EXIT
    trap '' INT TERM
    if (( ! overlay_ready )); then
        VMDIR="$WARM_DIR"
        if [[ -s "$WARM_DIR/vm.pid" ]]; then
            vm_pid="$(<"$WARM_DIR/vm.pid")"
            stop_vm || true
        fi
        if ! warm_running; then
            rm -rf -- "$WARM_DIR"
        fi
    fi
}
if ! warm_running; then
    VMDIR="$BASE_VMDIR"
    require_vm_off
    rm -rf -- "$WARM_DIR"
    overlay_ready=0
    trap fail_cleanup EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    make_overlay "$BASE_VMDIR" "$WARM_DIR"
    chmod 700 -- "$WARM_DIR"
    VMDIR="$WARM_DIR"
    fresh_boot=1

    if (( gui )); then
        nohup "$REPO_DIR/scripts/launch-vm.sh" --vm-dir "$WARM_DIR" --qmp >"$WARM_DIR/qemu.log" 2>&1 </dev/null &
        for _ in $(seq 1 50); do
            if [[ -s "$WARM_DIR/vm.pid" ]]; then
                break
            fi
            sleep 0.1
        done
    else
        "$REPO_DIR/scripts/launch-vm.sh" --headless --vm-dir "$WARM_DIR" --qmp
    fi

    if [[ ! -s "$WARM_DIR/vm.pid" ]]; then
        printf 'QEMU did not write %s/vm.pid\n' "$WARM_DIR" >&2
        cat "$WARM_DIR/qemu.log" >&2 || true
        exit 1
    fi
    vm_pid="$(<"$WARM_DIR/vm.pid")"
    ssh_ok=0
    for _ in $(seq 1 45); do
        if ! kill -0 "$vm_pid" 2>/dev/null; then
            printf 'QEMU exited before SSH became ready.\n' >&2
            cat "$WARM_DIR/qemu.log" >&2 || true
            exit 1
        fi
        if ssh "${ssh_opts[@]}" bench@127.0.0.1 true >/dev/null 2>&1; then
            ssh_ok=1
            break
        fi
        sleep 1
    done
    if (( ! ssh_ok )); then
        printf 'Timed out waiting for guest SSH.\n' >&2
        exit 1
    fi
fi

if (( fresh_boot && autologin )); then
    ssh "${ssh_opts[@]}" bench@127.0.0.1 'bash -s' <<'GUEST'
set -euo pipefail
sudo systemctl disable --now greetd.service >/dev/null 2>&1 || true
sudo mkdir -p /etc/systemd/system/getty@tty1.service.d
sudo tee /etc/systemd/system/getty@tty1.service.d/autologin.conf >/dev/null <<'EOF'
[Service]
ExecStart=
ExecStart=-/sbin/agetty -o '-p -f -- \\u' --noclear --autologin bench %I $TERM
EOF
sudo systemctl daemon-reload
sudo systemctl enable getty@tty1.service >/dev/null 2>&1 || true
sudo systemctl restart getty@tty1.service
GUEST
fi

ssh "${ssh_opts[@]}" bench@127.0.0.1 'systemctl --user stop kaze-shell.service >/dev/null 2>&1 || true; mkdir -p "$HOME/.local/bin" "$HOME/.local/share/kaze-shell"; rm -f "$HOME/.local/bin/kaze-shell" "$HOME/.local/bin/kaze-dmenu" "$HOME/.local/bin/kaze-pam-helper"'
scp -i "$KEY_FILE" -P 22222 -o BatchMode=yes -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null -o ConnectTimeout=2 -o LogLevel=ERROR \
    "${bins[@]}" bench@127.0.0.1:.local/bin/

source "$REPO_DIR/scripts/packages.sh"
font_pkgs=("${PKG_OFFICIAL_FONTS[@]}")
if [ -f "$REPO_DIR/config/fontconfig/conf.d/60-kaze-fonts.conf" ]; then
    ssh "${ssh_opts[@]}" bench@127.0.0.1 'mkdir -p "$HOME/.config/fontconfig/conf.d"'
    scp -i "$KEY_FILE" -P 22222 -o BatchMode=yes -o StrictHostKeyChecking=no \
        -o UserKnownHostsFile=/dev/null -o ConnectTimeout=2 -o LogLevel=ERROR \
        "$REPO_DIR/config/fontconfig/conf.d/60-kaze-fonts.conf" bench@127.0.0.1:.config/fontconfig/conf.d/60-kaze-fonts.conf
fi
ssh "${ssh_opts[@]}" bench@127.0.0.1 "bash -s -- ${font_pkgs[*]}" <<'GUEST'
set -euo pipefail
missing=()
for spec in "libqalculate.so.23:libqalculate" "libical.so.3:libical"; do
    lib="${spec%%:*}"
    pkg="${spec#*:}"
    if ! ldconfig -p | grep -q "$lib"; then
        missing+=("$pkg")
    fi
done
for pkg in "$@"; do
    if ! pacman -Qq "$pkg" >/dev/null 2>&1; then
        missing+=("$pkg")
    fi
done
if (( ${#missing[@]} > 0 )); then
    sudo pacman -Sy --noconfirm --needed "${missing[@]}" >/dev/null
    if command -v fc-cache >/dev/null 2>&1; then
        fc-cache -f >/dev/null 2>&1 || true
    fi
fi
for b in kaze-shell kaze-dmenu kaze-pam-helper; do
    chmod +x "$HOME/.local/bin/$b"
    if ldd "$HOME/.local/bin/$b" | grep -q 'not found'; then
        ldd "$HOME/.local/bin/$b" | grep 'not found' >&2
        exit 1
    fi
done
mkdir -p \
    "$HOME/.local/share/bash-completion/completions" \
    "$HOME/.local/share/zsh/site-functions" \
    "$HOME/.config/fish/completions"
"$HOME/.local/bin/kaze-shell" completions bash > "$HOME/.local/share/bash-completion/completions/kaze-shell"
"$HOME/.local/bin/kaze-shell" completions zsh > "$HOME/.local/share/zsh/site-functions/_kaze-shell"
"$HOME/.local/bin/kaze-shell" completions fish > "$HOME/.config/fish/completions/kaze-shell.fish"
"$HOME/.local/bin/kaze-shell" --version
GUEST

if (( run_gui )); then
    ssh "${ssh_opts[@]}" bench@127.0.0.1 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
sig=""
wl=""
for _ in $(seq 1 40); do
    env_out="$(systemctl --user show-environment 2>/dev/null || true)"
    sig="$(awk -F= '$1=="HYPRLAND_INSTANCE_SIGNATURE" {print $2}' <<< "$env_out")"
    wl="$(awk -F= '$1=="WAYLAND_DISPLAY" {print $2}' <<< "$env_out")"
    if [[ -n "$sig" && -n "$wl" ]]; then
        break
    fi
    sleep 0.5
done
if [[ -z "$sig" || -z "$wl" ]]; then
    printf 'Timed out waiting for guest Hyprland session.\n' >&2
    exit 1
fi
systemctl --user stop kaze-shell.service >/dev/null 2>&1 || true
systemctl --user stop kaze-shell.service >/dev/null 2>&1 || true
systemctl --user reset-failed kaze-shell.service >/dev/null 2>&1 || true
systemd-run --user --unit=kaze-shell.service --property=Restart=no -- "$HOME/.local/bin/kaze-shell" >/dev/null
mapped=0
for _ in $(seq 1 20); do
    if hyprctl -i "$sig" layers 2>/dev/null | grep -q 'namespace: kaze-bar'; then
        mapped=1
        break
    fi
    sleep 0.5
done
if (( ! mapped )); then
    printf 'Kaze Shell GUI did not map kaze-bar layer.\n' >&2
    journalctl --user -u kaze-shell.service -n 40 --no-pager >&2 || true
    exit 1
fi
printf 'Kaze Shell Rust GUI active on %s (Hyprland %s):\n' "$wl" "$sig"
hyprctl -i "$sig" layers | grep -E 'namespace: kaze-' || true
GUEST
fi

overlay_ready=1
trap - EXIT INT TERM

printf 'Installed kaze-shell into disposable VM at %s (PID %s).\n' "$WARM_DIR" "$(<"$WARM_DIR/vm.pid")"
printf 'GUI tip: Click inside QEMU window; press Ctrl+Alt+G to capture/release keyboard & mouse.\n'
printf 'Try IPC: kaze-shell msg status | kaze-shell msg panel-toggle launcher | kaze-shell msg panel-toggle control-center\n'
printf 'SSH:     ssh -i %q -p 22222 bench@127.0.0.1\n' "$KEY_FILE"
printf 'Stop:    %s down\n' "$0"

if (( open_ssh )); then
    exec ssh -i "$KEY_FILE" -p 22222 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null bench@127.0.0.1
fi
