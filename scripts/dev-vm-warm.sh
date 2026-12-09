#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
BASE_VMDIR="${KAZE_VM_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/shell-bench-vm}"
WARM_DIR="${KAZE_WARM_VM_DIR:-/tmp/kaze-warm-vm}"

source "$REPO_DIR/tests/vm/common.sh"

usage() {
    cat <<'EOF'
Usage:
  scripts/dev-vm-warm.sh up [--gui]
  scripts/dev-vm-warm.sh push [--debug] [--no-build]
  scripts/dev-vm-warm.sh shot [out_dir]
  scripts/dev-vm-warm.sh msg <args...>
  scripts/dev-vm-warm.sh down

Manages one disposable CoW KVM overlay at /tmp/kaze-warm-vm (mode 700) backed
read-only by arch-bench.qcow2 for fast ~2s binary pushes over SSH.

NOTE: This warm VM is for interactive dev/debug only. Never use measurements
from a warm VM to report T0 Cold Boot budgets; always measure T0 with
tests/vm/verify-kaze-shell.sh.
EOF
}

scp_opts() {
    printf '%s\n' \
        -i "$VMDIR/bench_id_ed25519" \
        -P 22222 \
        -o BatchMode=yes \
        -o StrictHostKeyChecking=no \
        -o UserKnownHostsFile=/dev/null \
        -o ConnectTimeout=2 \
        -o LogLevel=ERROR
}

validate_warm_dir() {
    if [ -z "$WARM_DIR" ]; then
        echo "dev-vm-warm.sh: unsafe KAZE_WARM_VM_DIR '$WARM_DIR'" >&2
        exit 2
    fi
    local clean_warm="$WARM_DIR"
    while [[ "$clean_warm" == */ && "$clean_warm" != "/" ]]; do
        clean_warm="${clean_warm%/}"
    done
    if [ -z "$clean_warm" ] || [ -L "$clean_warm" ]; then
        echo "dev-vm-warm.sh: unsafe KAZE_WARM_VM_DIR '$WARM_DIR'" >&2
        exit 2
    fi
    WARM_DIR="$clean_warm"
    if [ -e "$WARM_DIR" ] && [ ! -d "$WARM_DIR" ]; then
        echo "dev-vm-warm.sh: KAZE_WARM_VM_DIR '$WARM_DIR' exists and is not a directory" >&2
        exit 2
    fi
    local resolved base_resolved repo_resolved home_resolved xdg_cfg xdg_data xdg_state xdg_cache
    resolved="$(realpath -m -- "$WARM_DIR")"
    base_resolved="$(realpath -m -- "$BASE_VMDIR")"
    repo_resolved="$(realpath -m -- "$REPO_DIR")"
    home_resolved="$(realpath -m -- "$HOME")"
    xdg_cfg="$(realpath -m -- "${XDG_CONFIG_HOME:-$HOME/.config}")"
    xdg_data="$(realpath -m -- "${XDG_DATA_HOME:-$HOME/.local/share}")"
    xdg_state="$(realpath -m -- "${XDG_STATE_HOME:-$HOME/.local/state}")"
    xdg_cache="$(realpath -m -- "${XDG_CACHE_HOME:-$HOME/.cache}")"
    case "$resolved" in
        "/"|"/tmp"|"/var"|"/var/tmp"|"/home"|"/root"|"/etc"|"/usr"|"/opt"|"$home_resolved"|"$repo_resolved"|"$base_resolved"|"$xdg_cfg"|"$xdg_data"|"$xdg_state"|"$xdg_cache")
            echo "dev-vm-warm.sh: refusing unsafe KAZE_WARM_VM_DIR '$WARM_DIR' (resolves to '$resolved')" >&2
            exit 2
            ;;
    esac
    local protected
    for protected in "$home_resolved" "$repo_resolved" "$base_resolved" "$xdg_cfg" "$xdg_data" "$xdg_state" "$xdg_cache"; do
        if [[ "$protected" == "$resolved"/* ]]; then
            echo "dev-vm-warm.sh: refusing KAZE_WARM_VM_DIR '$WARM_DIR' because it contains protected path '$protected'" >&2
            exit 2
        fi
    done
}

warm_running() {
    local pid=""
    [ -f "$WARM_DIR/vm.pid" ] || return 1
    pid="$(<"$WARM_DIR/vm.pid")"
    [[ "$pid" =~ ^[1-9][0-9]*$ ]] && kill -0 "$pid" 2>/dev/null \
        && [ -r "/proc/$pid/comm" ] && [[ "$(<"/proc/$pid/comm")" == "qemu-system-x86" ]]
}

require_warm_running() {
    if ! warm_running; then
        echo "dev-vm-warm.sh: warm VM is not running (start it with 'scripts/dev-vm-warm.sh up')" >&2
        exit 1
    fi
    VMDIR="$WARM_DIR"
}

guest_in_session() {
    local quoted=""
    printf -v quoted '%q ' "$@"
    ssh_guest "bash -lc $(printf '%q' "
set -euo pipefail
export XDG_RUNTIME_DIR=\"/run/user/\$(id -u)\" PATH=\"\$HOME/.local/bin:\$PATH\" LC_ALL=C.UTF-8
read_env() { systemctl --user show-environment | awk -F= -v k=\"\$1\" '\$1 == k {print \$2}'; }
export HYPRLAND_INSTANCE_SIGNATURE=\"\$(read_env HYPRLAND_INSTANCE_SIGNATURE)\"
export WAYLAND_DISPLAY=\"\$(read_env WAYLAND_DISPLAY)\"
export XDG_CURRENT_DESKTOP=\"\$(read_env XDG_CURRENT_DESKTOP)\"
exec $quoted
")"
}

cmd_up() {
    local gui=false
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --gui)
                gui=true
                shift
                ;;
            -h|--help)
                usage
                exit 0
                ;;
            *)
                echo "dev-vm-warm.sh up: unknown option '$1'" >&2
                exit 2
                ;;
        esac
    done

    validate_warm_dir
    if warm_running; then
        echo "dev-vm-warm.sh: warm VM is already running at $WARM_DIR (PID $(<"$WARM_DIR/vm.pid"))" >&2
        exit 1
    fi

    VMDIR="$BASE_VMDIR"
    require_vm_off

    if [ -e "$WARM_DIR" ]; then
        rm -rf -- "$WARM_DIR"
    fi

    local started=false
    fail_cleanup() {
        trap - EXIT
        trap '' INT TERM
        if [ "$started" = false ]; then
            VMDIR="$WARM_DIR"
            if warm_running; then
                vm_pid="$(<"$WARM_DIR/vm.pid")"
                stop_vm || true
            fi
            if ! warm_running; then
                rm -rf -- "$WARM_DIR"
            fi
        fi
    }
    trap fail_cleanup EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    make_overlay "$BASE_VMDIR" "$WARM_DIR"
    chmod 700 -- "$WARM_DIR"
    VMDIR="$WARM_DIR"

    local start now
    start="$(date +%s)"
    if [ "$gui" = true ]; then
        nohup "$REPO_DIR/scripts/launch-vm.sh" --qmp --vm-dir "$WARM_DIR" >"$WARM_DIR/qemu.log" 2>&1 </dev/null &
        for _ in $(seq 1 50); do
            if [ -s "$WARM_DIR/vm.pid" ]; then
                break
            fi
            sleep 0.1
        done
    else
        "$REPO_DIR/scripts/launch-vm.sh" --headless --qmp --vm-dir "$WARM_DIR"
    fi

    if [ ! -s "$WARM_DIR/vm.pid" ]; then
        echo "dev-vm-warm.sh: QEMU did not write $WARM_DIR/vm.pid" >&2
        exit 1
    fi
    vm_pid="$(<"$WARM_DIR/vm.pid")"
    if [[ ! "$vm_pid" =~ ^[1-9][0-9]*$ ]]; then
        echo "dev-vm-warm.sh: invalid PID '$vm_pid' in $WARM_DIR/vm.pid" >&2
        exit 1
    fi

    local ssh_ok=false
    for _ in $(seq 1 45); do
        if ! kill -0 "$vm_pid" 2>/dev/null; then
            echo "dev-vm-warm.sh: QEMU exited before SSH came up" >&2
            exit 1
        fi
        if ssh_guest true >/dev/null 2>&1; then
            ssh_ok=true
            break
        fi
        sleep 1
    done
    if [ "$ssh_ok" != true ]; then
        echo "dev-vm-warm.sh: timed out waiting for guest SSH" >&2
        exit 1
    fi

    now="$(date +%s)"
    printf '==> Warm VM SSH ready in %ds; waiting for graphical session...\n' "$((now - start))"
    wait_session
    started=true
    trap - EXIT INT TERM
    printf '==> Warm VM ready at %s (PID %s)\n' "$WARM_DIR" "$vm_pid"
    echo "    Use 'scripts/dev-vm-warm.sh push', 'msg', 'shot', and 'down' when done."
}

cmd_push() {
    local debug=false
    local no_build=false
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --debug)
                debug=true
                shift
                ;;
            --no-build)
                no_build=true
                shift
                ;;
            -h|--help)
                usage
                exit 0
                ;;
            *)
                echo "dev-vm-warm.sh push: unknown option '$1'" >&2
                exit 2
                ;;
        esac
    done

    require_warm_running

    local bin=""
    if [ "$debug" = true ]; then
        bin="$REPO_DIR/kaze-shell/target/debug/kaze-shell"
        if [ "$no_build" = false ]; then
            (cd "$REPO_DIR/kaze-shell" && cargo build -p kaze-app --bin kaze-shell --frozen)
        fi
    else
        bin="$REPO_DIR/kaze-shell/target/release/kaze-shell"
        if [ "$no_build" = false ]; then
            (cd "$REPO_DIR/kaze-shell" && cargo build --release -p kaze-app --bin kaze-shell --frozen)
        fi
    fi

    if [ ! -x "$bin" ]; then
        echo "dev-vm-warm.sh push: binary not found at $bin" >&2
        exit 1
    fi

    local t0 t1
    t0="$(date +%s%3N)"
    local opts=()
    mapfile -t opts < <(scp_opts)
    ssh_guest 'mkdir -p ~/.local/bin'
    scp "${opts[@]}" -- "$bin" 'bench@127.0.0.1:.local/bin/kaze-shell.new'
    ssh_guest 'chmod 755 ~/.local/bin/kaze-shell.new && mv -fT ~/.local/bin/kaze-shell.new ~/.local/bin/kaze-shell && XDG_RUNTIME_DIR="/run/user/$(id -u)" systemctl --user restart kaze-shell.service'

    local pong=false
    for _ in $(seq 1 100); do
        if guest_in_session kaze-shell msg ping >/dev/null 2>&1; then
            pong=true
            break
        fi
        sleep 0.1
    done
    if [ "$pong" != true ]; then
        echo "dev-vm-warm.sh push: kaze-shell did not answer ping after restart" >&2
        ssh_guest 'XDG_RUNTIME_DIR="/run/user/$(id -u)" journalctl --user -u kaze-shell.service -n 40 --no-pager >&2' || true
        exit 1
    fi
    t1="$(date +%s%3N)"
    printf '==> Deployed %s and verified ping in %d ms\n' "$(basename -- "$bin")" "$((t1 - t0))"
}

cmd_shot() {
    local out_dir="/tmp/kaze-warm-shots"
    if [ "$#" -gt 1 ]; then
        echo "dev-vm-warm.sh shot: expected at most one output directory" >&2
        exit 2
    fi
    if [ "$#" -eq 1 ]; then
        case "$1" in
            -h|--help)
                usage
                exit 0
                ;;
            -*)
                echo "dev-vm-warm.sh shot: unknown option '$1'" >&2
                exit 2
                ;;
            *)
                out_dir="$1"
                ;;
        esac
    fi

    require_warm_running
    mkdir -p -- "$out_dir"

    local stamp remote local_path tmp_path
    stamp="$(date +%Y%m%d-%H%M%S)"
    remote="/tmp/kaze-warm-shot-${stamp}-$$.png"
    local_path="$out_dir/warm-${stamp}.png"
    tmp_path="$out_dir/.warm-${stamp}.png.tmp.$$"

    cleanup_shot() {
        [ -n "${tmp_path:-}" ] && rm -f -- "$tmp_path"
        if [ -n "${remote:-}" ]; then
            ssh_guest "rm -f -- $(printf '%q' "$remote")" >/dev/null 2>&1 || true
        fi
    }
    trap cleanup_shot EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    guest_in_session bash -euo pipefail -c '
if command -v grim >/dev/null 2>&1; then
    grim "$1"
else
    kaze-shell msg capture full --save-only "$1" >/dev/null
fi
test -s "$1"
' _ "$remote"

    local opts=()
    mapfile -t opts < <(scp_opts)
    scp "${opts[@]}" "bench@127.0.0.1:${remote}" "$tmp_path"
    mv -f -- "$tmp_path" "$local_path"
    trap - EXIT INT TERM
    ssh_guest "rm -f -- $(printf '%q' "$remote")" >/dev/null 2>&1 || true
    printf '%s\n' "$local_path"
}

cmd_msg() {
    if [ "$#" -lt 1 ]; then
        echo "dev-vm-warm.sh msg: requires at least one kaze-shell msg argument" >&2
        exit 2
    fi
    if [ "$1" = "-h" ] || [ "$1" = "--help" ]; then
        usage
        exit 0
    fi
    require_warm_running
    guest_in_session kaze-shell msg "$@"
}

cmd_down() {
    if [ "$#" -gt 0 ]; then
        case "$1" in
            -h|--help)
                usage
                exit 0
                ;;
            *)
                echo "dev-vm-warm.sh down: unknown option '$1'" >&2
                exit 2
                ;;
        esac
    fi

    validate_warm_dir
    VMDIR="$WARM_DIR"
    if warm_running; then
        vm_pid="$(<"$WARM_DIR/vm.pid")"
        if ! stop_vm; then
            echo "dev-vm-warm.sh down: leaving overlay at $WARM_DIR while guest PID $vm_pid is still running" >&2
            exit 1
        fi
    fi
    if [ -e "$WARM_DIR" ]; then
        rm -rf -- "$WARM_DIR"
        echo "==> Removed warm overlay $WARM_DIR"
    else
        echo "==> No warm overlay present at $WARM_DIR"
    fi
}

if [ "$#" -lt 1 ]; then
    usage >&2
    exit 2
fi

subcmd="$1"
shift
case "$subcmd" in
    up) cmd_up "$@" ;;
    push) cmd_push "$@" ;;
    shot) cmd_shot "$@" ;;
    msg) cmd_msg "$@" ;;
    down) cmd_down "$@" ;;
    -h|--help) usage ;;
    *)
        echo "dev-vm-warm.sh: unknown subcommand '$subcmd'" >&2
        usage >&2
        exit 2
        ;;
esac
