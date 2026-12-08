#!/usr/bin/env bash
# Shared host-side plumbing; callers use strict mode and own all launched VMs.
REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DEFAULT_KAZE_SHELL_BIN="$REPO_DIR/kaze-shell/target/release/kaze-shell"
VMDIR="${KAZE_VM_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/shell-bench-vm}"

ssh_guest() {
    ssh -i "$VMDIR/bench_id_ed25519" -p 22222 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
        -o ConnectTimeout=2 -o ServerAliveInterval=2 -o ServerAliveCountMax=3 -o LogLevel=ERROR bench@127.0.0.1 "$@"
}

require_vm_off() {
    local pid cmdline
    if [ -f "$VMDIR/vm.pid" ]; then
        pid=$(<"$VMDIR/vm.pid")
        if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
            echo 'A kaze test VM instance is already running; leaving it untouched.' >&2
            return 1
        fi
    fi
    while read -r pid; do
        [ -n "$pid" ] || continue
        cmdline=$(tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null || true)
        case "$cmdline" in
            *"-name shell-bench-vm"*|*"arch-bench.qcow2"*|*"127.0.0.1:22222"*)
                echo 'A kaze test VM instance is already running; leaving it untouched.' >&2
                return 1
                ;;
        esac
    done < <(pgrep -x qemu-system-x86 2>/dev/null || true)
}

vm_pid=
boot_status=0
stop_vm() {
    [ -n "$vm_pid" ] || return 0
    if kill -0 "$vm_pid" 2>/dev/null; then
        ssh_guest 'sudo systemctl poweroff' >/dev/null 2>&1 || true
        for _ in {1..45}; do
            kill -0 "$vm_pid" 2>/dev/null || break
            sleep 1
        done
    fi
    if kill -0 "$vm_pid" 2>/dev/null; then
        echo "Guest PID $vm_pid still running after requesting poweroff" >&2
        return 1
    fi
    vm_pid=
    echo '==> Guest powered off cleanly'
}

boot_vm() {
    local phase=${1:-cold} start now
    if (( $# )); then shift; fi
    require_vm_off
    start=$(date +%s)
    "$REPO_DIR/scripts/launch-vm.sh" --headless --vm-dir "$VMDIR" "$@"
    vm_pid=$(<"$VMDIR/vm.pid")
    for _ in {1..40}; do
        if ssh_guest true >/dev/null 2>&1; then
            now=$(date +%s)
            printf '    SSH available in %ds (%s boot)\n' "$(( now - start ))" "$phase"
            if [[ "$phase" == cold ]] && (( now - start >= 20 )); then
                echo 'Guest SSH startup missed the <20s boot gate (continuing other checks)' >&2
                # Consumed by callers such as verify-kaze-shell.sh after sourcing common.sh.
                # shellcheck disable=SC2034
                boot_status=1
            fi
            if grep -qi 'failed to load' "$VMDIR/serial.log"; then
                grep -i 'failed to load' "$VMDIR/serial.log" >&2
                return 1
            fi
            return 0
        fi
        sleep 1
    done
    echo 'Guest SSH did not become available' >&2
    return 1
}

wait_session() {
    for _ in {1..30}; do
        # Keep each SSH probe short-lived so an early SSH login never pins
        # logind's User.Display ahead of the graphical tty1 session.
        if ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
env_out=$(systemctl --user show-environment)
sig=$(awk -F= '$1=="HYPRLAND_INSTANCE_SIGNATURE" {print $2}' <<< "$env_out")
wl=$(awk -F= '$1=="WAYLAND_DISPLAY" {print $2}' <<< "$env_out")
systemctl --user is-active --quiet kaze-shell.service &&
    { [ -S "$XDG_RUNTIME_DIR/kaze-${wl:-wayland-0}.sock" ] || [ -S "$XDG_RUNTIME_DIR/kaze/shell.sock" ]; } &&
    [ -S "$XDG_RUNTIME_DIR/foot.sock" ] || exit 1
[[ -n "$sig" ]] && layers=$(hyprctl -i "$sig" layers 2>/dev/null) &&
    grep -q 'namespace: kaze-bar' <<< "$layers" || exit 1
errors=$(hyprctl -i "$sig" configerrors)
if [[ -n "$errors" ]]; then printf '%s\n' "$errors" >&2; exit 2; fi
monitors=$(hyprctl -i "$sig" monitors)
grep -q 1920x1080 <<< "$monitors"
GUEST
        then
            return 0
        fi
        sleep .5
    done
    ssh_guest 'journalctl --user -b -n 80 --no-pager >&2' || true
    return 1
}

in_session() {
    local quoted=""
    if (( $# )); then
        printf -v quoted '%q ' "$@"
    fi
    ssh_guest "\$HOME/kaze-dots/tests/vm/in_session.sh ${quoted% }"
}
qmp() { python3 "$REPO_DIR/tests/vm/input.py" "$VMDIR/qmp.sock" "$@"; }

stage_guest() {
    local shell_bin=${KAZE_SHELL_BIN-$DEFAULT_KAZE_SHELL_BIN}
    # Avoid drawing with files being replaced and never mutate the backing image.
    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
if systemctl --user is-active --quiet kaze-session.target; then
    export HYPRLAND_INSTANCE_SIGNATURE=$(systemctl --user show-environment | awk -F= '$1=="HYPRLAND_INSTANCE_SIGNATURE" {print $2}')
    "$HOME/.local/bin/kaze-session" stop
fi
sudo systemctl stop getty@tty1.service
sudo systemctl mask systemd-time-wait-sync.service
mkdir -p ~/kaze-dots
GUEST
    # Stage source files and the executable. Directory metadata and ignored build
    # artifacts can change independently while a verifier is packing the checkout.
    {
        git -C "$REPO_DIR" ls-files --cached --others --exclude-standard --deduplicate -z "$@" |
            while IFS= read -r -d '' file; do
                if [[ "$shell_bin" != "$DEFAULT_KAZE_SHELL_BIN" && "$REPO_DIR/$file" == "$DEFAULT_KAZE_SHELL_BIN" ]]; then
                    continue
                fi
                if [[ -e "$REPO_DIR/$file" || -L "$REPO_DIR/$file" ]]; then
                    printf '%s\0' "$file"
                fi
            done || return
        if [[ "$shell_bin" == "$DEFAULT_KAZE_SHELL_BIN" && -x "$shell_bin" ]]; then
            printf '%s\0' kaze-shell/target/release/kaze-shell
            for helper_bin in kaze-dmenu kaze-pam-helper; do
                if [[ -x "$REPO_DIR/kaze-shell/target/release/$helper_bin" ]]; then
                    printf '%s\0' "kaze-shell/target/release/$helper_bin"
                fi
            done
        fi
    } | tar -C "$REPO_DIR" --null --no-recursion -czf - -T - |
        ssh_guest 'tar xzf - -C ~/kaze-dots' || return
    if [[ "$shell_bin" != "$DEFAULT_KAZE_SHELL_BIN" ]]; then
        ssh_guest 'set -e
            dest=~/kaze-dots/kaze-shell/target/release/kaze-shell
            mkdir -p "${dest%/*}"
            rm -f "$dest"
            cat > "$dest"
            chmod +x "$dest"' < "$shell_bin"
        local helper_src
        for helper_bin in kaze-dmenu kaze-pam-helper; do
            helper_src="$(dirname -- "$shell_bin")/$helper_bin"
            if [[ ! -x "$helper_src" ]]; then
                helper_src="$REPO_DIR/kaze-shell/target/release/$helper_bin"
            fi
            if [[ -x "$helper_src" ]]; then
                ssh_guest "set -e
                    dest=~/kaze-dots/kaze-shell/target/release/$helper_bin
                    mkdir -p \"\${dest%/*}\"
                    rm -f \"\$dest\"
                    cat > \"\$dest\"
                    chmod +x \"\$dest\"" < "$helper_src"
            fi
        done
    fi
}

make_overlay() {
    local parent=$1 child=$2
    mkdir -m 700 -- "$child"
    qemu-img create -q -f qcow2 -F qcow2 -b "$(realpath -- "$parent/arch-bench.qcow2")" "$child/arch-bench.qcow2"
    cp -- "$parent/OVMF_VARS.fd" "$child/OVMF_VARS.fd"
    ln -s -- "$(realpath -- "$parent/bench_id_ed25519")" "$child/bench_id_ed25519"
}
