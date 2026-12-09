#!/usr/bin/env bash
set -euo pipefail
umask 077

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
PROBE="$ROOT/tests/bench/brutal_overload.py"
OUT_DIR=
SEED=42
NO_BUILD=false
QUICK=()
VERDICT=()
T0_SECS=60
T2_SECS=60

usage() {
    cat <<'EOF'
Usage: scripts/bench-brutal.sh [--out DIR] [--seed 42] [--no-build]
       [--quick] [--fail-on-verdict] [-h|--help]

Runs in a disposable Arch KVM overlay with 4 vCPUs and 8 GiB RAM.
The default output is a new directory under /tmp. An explicit DIR must be empty.
KAZE_BENCH_TARGET_DIR defaults to /tmp/kaze-bench-target.
KAZE_BENCH_BIN overrides the binary staged into the guest.
EOF
}

die() {
    printf 'bench-brutal: %s\n' "$*" >&2
    exit 1
}

while (($#)); do
    case "$1" in
        --out|--seed)
            (($# >= 2)) && [[ -n "$2" && "$2" != --* ]] || die "$1 requires a value"
            case "$1" in
                --out) OUT_DIR=$2 ;;
                --seed) SEED=$2 ;;
            esac
            shift 2 ;;
        --no-build) NO_BUILD=true; shift ;;
        --quick) QUICK=(--quick); T0_SECS=15; T2_SECS=15; shift ;;
        --fail-on-verdict) VERDICT=(--fail-on-verdict); shift ;;
        -h|--help) usage; exit 0 ;;
        *) die "unknown option $1" ;;
    esac
done

[[ "$SEED" =~ ^-?[0-9]+$ ]] || die '--seed must be an integer'
source "$ROOT/tests/vm/common.sh"
BASE_VM="$(realpath -m -- "$VMDIR")"
HOST_TARGET="$(realpath -m -- "$ROOT/kaze-shell/target")"
HOST_CONFIG="$(realpath -m -- "$HOME/.config")"
HOST_XDG_CONFIG="$(realpath -m -- "${XDG_CONFIG_HOME:-$HOST_CONFIG}")"
HOST_BIN="$HOST_TARGET/release/kaze-shell"
CARGO_TARGET_DIR="$(realpath -m -- "${KAZE_BENCH_TARGET_DIR:-/tmp/kaze-bench-target}")"
KAZE_SHELL_BIN="$(realpath -m -- "${KAZE_BENCH_BIN:-$CARGO_TARGET_DIR/release/kaze-shell}")"
export CARGO_TARGET_DIR KAZE_SHELL_BIN
export KAZE_VM_CPUS=4
export KAZE_VM_MEM_MB=8192

protect_host_path() {
    case "$1/" in
        "$HOST_TARGET/"*|"$HOST_CONFIG/"*|"$HOST_XDG_CONFIG/"*|"$BASE_VM/"*)
            die "refusing to write to $1" ;;
    esac
}

protect_host_path "$CARGO_TARGET_DIR"
[[ ! "$CARGO_TARGET_DIR" -ef "$HOST_TARGET" ]] || die 'benchmark target aliases the normal Rust target'
[[ "$HOST_TARGET/" != "$CARGO_TARGET_DIR/"* ]] || die 'benchmark target contains the normal Rust target'
for bin in "$CARGO_TARGET_DIR/release/kaze-shell" "$KAZE_SHELL_BIN"; do
    if [[ "$(realpath -m -- "$bin")" == "$(realpath -m -- "$HOST_BIN")" || "$bin" -ef "$HOST_BIN" ]]; then
        die 'benchmark build or staging would use the normal release executable'
    fi
done

require_vm_off
[[ -f "$BASE_VM/arch-bench.qcow2" ]] || die "missing backing image in $BASE_VM"

if [[ -z "$OUT_DIR" ]]; then
    OUT_DIR="$(mktemp -d --tmpdir=/tmp kaze-brutal-run.XXXXXX)"
else
    OUT_DIR="$(realpath -m -- "$OUT_DIR")"
    protect_host_path "$OUT_DIR"
    mkdir -p -- "$OUT_DIR"
    first_artifact="$(find "$OUT_DIR" -mindepth 1 -maxdepth 1 -print -quit)"
    [[ -z "$first_artifact" ]] || die '--out must be empty'
fi

OVERLAY_PARENT=
relay_pid=

stage_binary() {
    if [[ "$NO_BUILD" == false ]]; then
        local linked_path
        linked_path="$(find "$CARGO_TARGET_DIR" -type l -print -quit)"
        [[ -z "$linked_path" ]] || die 'benchmark target contains a symlink'
        (
            cd -- "$ROOT/kaze-shell"
            CARGO_BUILD_BUILD_DIR="$CARGO_TARGET_DIR" cargo build --target-dir "$CARGO_TARGET_DIR" \
                --release --frozen -p kaze-app --bin kaze-shell
        )
    fi
    [[ -f "$KAZE_SHELL_BIN" && -x "$KAZE_SHELL_BIN" ]] || die "missing executable $KAZE_SHELL_BIN"
    [[ ! "$KAZE_SHELL_BIN" -ef "$HOST_BIN" ]] || die 'benchmark binary aliases the normal release executable'
    cp --reflink=auto --preserve=mode -- "$KAZE_SHELL_BIN" "$OVERLAY_PARENT/kaze-shell"
}

prepare_binary() {
    if [[ "$NO_BUILD" == false ]]; then
        mkdir -p -- "$CARGO_TARGET_DIR"
        [[ -O "$CARGO_TARGET_DIR" ]] || die 'benchmark target is not owned by the current user'
    fi
    if [[ -d "$CARGO_TARGET_DIR" ]]; then
        (
            flock -x 9
            stage_binary
        ) 9< "$CARGO_TARGET_DIR"
    else
        stage_binary
    fi
    KAZE_SHELL_BIN="$OVERLAY_PARENT/kaze-shell"
}

overlay_vm_owned() {
    local pid=$1
    [[ "$pid" =~ ^[1-9][0-9]*$ ]] &&
        grep -zFqx -- shell-bench-vm "/proc/$pid/cmdline" 2>/dev/null &&
        grep -zFqx -- "file=$OVERLAY_PARENT/guest/arch-bench.qcow2,if=none,id=hd0,format=qcow2,discard=unmap" \
            "/proc/$pid/cmdline" 2>/dev/null
}

stop_bench_vm() {
    if [[ -n "$vm_pid" ]] && kill -0 "$vm_pid" 2>/dev/null && ! overlay_vm_owned "$vm_pid"; then
        kill -0 "$vm_pid" 2>/dev/null || { vm_pid=; return 0; }
        printf 'Refusing to stop a process outside the benchmark overlay: %s\n' "$vm_pid" >&2
        return 1
    fi
    stop_vm
}

ssh_guest() {
    overlay_vm_owned "$vm_pid" || return 255
    timeout 240 ssh "${SSH_OPTIONS[@]}" -T -p 22222 bench@127.0.0.1 "$@"
}

run_relay() {
    overlay_vm_owned "$vm_pid" || return 255
    exec python3 -u "$PROBE" --qmp-sock "$VMDIR/qmp.sock" --seed "$SEED" --out "$OUT_DIR" \
        "${QUICK[@]}" --ssh ssh "${SSH_OPTIONS[@]}" -T -p 22222 bench@127.0.0.1 "$1"
}

stop_unresponsive_vm() {
    [[ "${vm_pid:-}" =~ ^[1-9][0-9]*$ ]] || return 1
    python3 - "$vm_pid" "$OVERLAY_PARENT/guest/arch-bench.qcow2" <<'PY'
import os
from pathlib import Path
import select
import signal
import sys

pid = int(sys.argv[1])
try:
    fd = os.pidfd_open(pid)
except ProcessLookupError:
    sys.exit(0)
try:
    poll = select.poll()
    poll.register(fd, select.POLLIN)
    if poll.poll(0):
        sys.exit(0)
    arguments = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
    drive = os.fsencode(f"file={sys.argv[2]},")
    if b"shell-bench-vm" not in arguments or not any(arg.startswith(drive) for arg in arguments):
        sys.exit("VM PID does not belong to the benchmark overlay")
    for sig in (signal.SIGTERM, signal.SIGKILL):
        signal.pidfd_send_signal(fd, sig)
        if poll.poll(4000):
            sys.exit(0)
    sys.exit("benchmark QEMU did not exit")
except ProcessLookupError:
    sys.exit(0)
finally:
    os.close(fd)
PY
}

cleanup() {
    local status=$? orphan=
    trap - EXIT
    trap '' INT TERM
    if [[ -n "$relay_pid" ]]; then
        kill -TERM "$relay_pid" 2>/dev/null || true
        wait "$relay_pid" 2>/dev/null || true
    fi
    if [[ -n "$OVERLAY_PARENT" ]]; then
        if [[ -z "$vm_pid" && -r "$OVERLAY_PARENT/guest/vm.pid" ]]; then
            read -r orphan < "$OVERLAY_PARENT/guest/vm.pid" || true
            if overlay_vm_owned "$orphan"; then
                vm_pid=$orphan
            fi
        fi
        if ! stop_bench_vm; then
            if ! stop_unresponsive_vm; then
                printf 'Guest overlay retained at %s\n' "$OVERLAY_PARENT" >&2
                exit 1
            fi
            status=1
        fi
        rm -rf -- "$OVERLAY_PARENT" || status=1
    fi
    if ((status != 0)) && [[ ! -f "$OUT_DIR/report.md" ]]; then
        python3 "$PROBE" --finalize "$OUT_DIR" || true
    fi
    exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
OVERLAY_PARENT="$(mktemp -d --tmpdir=/tmp kaze-brutal-vm.XXXXXX)"
VMDIR="$OVERLAY_PARENT/guest"
SSH_OPTIONS=(-F /dev/null -i "$VMDIR/bench_id_ed25519" -o IdentitiesOnly=yes -o BatchMode=yes
    -o StrictHostKeyChecking=accept-new -o "UserKnownHostsFile=$OVERLAY_PARENT/known_hosts"
    -o GlobalKnownHostsFile=/dev/null -o ConnectTimeout=2 -o ServerAliveInterval=2
    -o ServerAliveCountMax=3 -o LogLevel=ERROR)
prepare_binary
make_overlay "$BASE_VM" "$VMDIR"

printf 'Artifacts will be saved to %s\n' "$OUT_DIR"
boot_vm staging
stage_guest -- . ':(exclude)tests/blind_all/**'
ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)" LC_ALL=C.UTF-8
missing=()
for package in python-dbus python-gobject inter-font pipewire-pulse wireplumber libpulse; do
    if ! pacman -Qq "$package" >/dev/null; then
        missing+=("$package")
    fi
done
if ! command -v wl-copy >/dev/null || ! command -v wl-paste >/dev/null; then
    missing+=(wl-clipboard)
fi
if (( ${#missing[@]} )); then
    sudo pacman -S --noconfirm --needed "${missing[@]}"
fi
command -v wl-copy
command -v wl-paste
command -v pw-play
command -v pactl
sudo systemctl disable --now greetd.service >/dev/null 2>&1 || true
sudo systemctl unmask getty@tty1.service
sudo install -d /etc/systemd/system/getty@tty1.service.d
sudo tee /etc/systemd/system/getty@tty1.service.d/autologin.conf >/dev/null <<'UNIT'
[Service]
ExecStart=
ExecStart=-/sbin/agetty -o '-p -f -- \\u' --noclear --autologin bench %I $TERM
UNIT
sudo systemctl enable getty@tty1.service
install -d -m 700 "$HOME/.config/kaze" "$HOME/.config/hypr" /tmp/kaze-brutal
touch "$HOME/kaze-dots/.brutal-overlay"
printf 'minimal\n' > "$HOME/.config/kaze/profile"
printf 'return { display_hotplug_menu = false }\n' > "$HOME/.config/hypr/user.lua"
"$HOME/kaze-dots/scripts/apply.sh" --yes
test -x "$HOME/.local/bin/kaze-shell"
GUEST
default_wallpaper_enabled=0
if ssh_guest 'grep -Eq "^\[wallpaper\]" "$HOME/.config/kaze-shell/config.toml" && awk "/^\[wallpaper\]/{f=1;next}/^\[/{f=0}f && /^enabled *= *true/{ok=1}END{exit !ok}" "$HOME/.config/kaze-shell/config.toml"'; then
    default_wallpaper_enabled=1
fi
stop_bench_vm
rm -f -- "$VMDIR/vm.pid"

boot_vm cold --qmp
wait_session
printf '%s\n' "$boot_status" > "$OUT_DIR/boot.status"

sample() {
    local phase=$1 seconds=$2 status=0 wp_flag=""
    if (( default_wallpaper_enabled )); then
        wp_flag=" --wallpaper"
    fi
    printf '==> %s idle sampler (%ss)\n' "$phase" "$seconds"
    ssh_guest "python3 -u ~/kaze-dots/tests/vm/idle_sampler.py --phase $phase --seconds $seconds --guest-sudo-pss${wp_flag}" \
        > "$OUT_DIR/${phase,,}_sampler.txt" 2>&1 || status=$?
    cat -- "$OUT_DIR/${phase,,}_sampler.txt"
    printf '%s\n' "$status" > "$OUT_DIR/${phase,,}_sampler.status"
    if ((status > 1)); then
        infra_status=$status
    fi
}

infra_status=0
sample T0 "$T0_SECS"
GUEST_PROBE='$HOME/kaze-dots/tests/vm/in_session.sh python3 -u /home/bench/kaze-dots/tests/bench/brutal_overload.py'
if ((infra_status == 0)) && in_session python3 -u /home/bench/kaze-dots/tests/bench/brutal_overload.py --snapshot T0; then
    printf -v guest_options '%s ' --guest --seed "$SEED" "${QUICK[@]}"
    run_relay "$GUEST_PROBE $guest_options" &
    relay_pid=$!
    wait "$relay_pid" || infra_status=$?
    relay_pid=
else
    ((infra_status != 0)) || infra_status=1
fi

if ((infra_status == 0)); then
    sample T2 "$T2_SECS"
    in_session python3 -u /home/bench/kaze-dots/tests/bench/brutal_overload.py --snapshot T2 ||
        infra_status=1
else
    printf 'T2 not measured: workload did not confirm a clean stop\n' > "$OUT_DIR/t2_sampler.txt"
    printf 'skipped\n' > "$OUT_DIR/t2_sampler.status"
fi
ssh_guest 'journalctl --user -b -u kaze-shell.service --no-pager' > "$OUT_DIR/daemon.log" 2>&1 ||
    infra_status=1
ssh_guest 'log=$(find "/run/user/$(id -u)/hypr" -maxdepth 2 -name hyprland.log -type f -print -quit)
    if [ -n "$log" ] && [ -s "$log" ]; then
        cat -- "$log"
    else
        journalctl -b _COMM=Hyprland --no-pager
    fi' > "$OUT_DIR/hyprland.log" 2>&1 || infra_status=1
ssh_guest 'boot_id=$(tr -d - < /proc/sys/kernel/random/boot_id)
    sudo -n coredumpctl --no-pager list "_BOOT_ID=$boot_id" 2>&1 || true' \
    > "$OUT_DIR/coredump.txt" 2>&1 || infra_status=1
if overlay_vm_owned "$vm_pid"; then
    timeout 60 scp "${SSH_OPTIONS[@]}" -P 22222 \
        'bench@127.0.0.1:/tmp/kaze-brutal/*' "$OUT_DIR/" || infra_status=1
else
    infra_status=1
fi

printf '%s\n' "$infra_status" > "$OUT_DIR/infra.status"
stop_bench_vm
python3 "$PROBE" --finalize "$OUT_DIR" "${VERDICT[@]}"
((infra_status == 0))
