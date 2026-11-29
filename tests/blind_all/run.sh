#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
# shellcheck source=../vm/common.sh
source "$REPO_DIR/tests/vm/common.sh"

PARENT_VMDIR="$VMDIR"
GROUP="all"
SUITE=""
JOBS="auto"
WORKER_VCPUS="auto"
WORKER_MEM_MIB=2304

usage() {
    cat <<'EOF'
Usage: tests/blind_all/run.sh [--group m1|wave1|wave2|wave3|cross|chaos|all] [--suite <ID[,ID...]>] [--jobs <N|auto>] [--worker-vcpus <N|auto>] [--worker-mem-mib <MiB>]
EOF
}

while (( $# )); do
    case "$1" in
        --group)
            GROUP="${2:?missing value for --group}"
            shift 2
            ;;
        --suite)
            SUITE="${2:?missing value for --suite}"
            shift 2
            ;;
        --jobs|-j)
            JOBS="${2:?missing value for --jobs}"
            shift 2
            ;;
        --worker-vcpus)
            WORKER_VCPUS="${2:?missing value for --worker-vcpus}"
            shift 2
            ;;
        --worker-mem-mib)
            WORKER_MEM_MIB="${2:?missing value for --worker-mem-mib}"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

case "$GROUP" in
    m1|wave1|wave2|wave3|cross|chaos|all) ;;
    *)
        echo "Invalid --group: $GROUP" >&2
        exit 2
        ;;
esac

if [[ "$JOBS" != "auto" && ( ! "$JOBS" =~ ^[0-9]+$ || "$JOBS" -lt 1 ) ]]; then
    echo "Invalid --jobs: $JOBS (expected positive integer or 'auto')" >&2
    exit 2
fi
if [[ "$WORKER_VCPUS" != "auto" && ( ! "$WORKER_VCPUS" =~ ^[0-9]+$ || "$WORKER_VCPUS" -lt 1 ) ]]; then
    echo "Invalid --worker-vcpus: $WORKER_VCPUS" >&2
    exit 2
fi
if [[ ! "$WORKER_MEM_MIB" =~ ^[0-9]+$ || "$WORKER_MEM_MIB" -lt 1024 ]]; then
    echo "Invalid --worker-mem-mib: $WORKER_MEM_MIB (expected >= 1024)" >&2
    exit 2
fi

RELEASE_BIN="$REPO_DIR/kaze-shell/target/release/kaze-shell"
if [[ ! -x "$RELEASE_BIN" ]]; then
    echo "PREFLIGHT FAIL: missing release binary $RELEASE_BIN (build with: cd kaze-shell && cargo build --release)" >&2
    exit 1
fi
if [[ ! -f "$SCRIPT_DIR/harness/fixtures/images/oversized_15mib.png" ]]; then
    python3 "$SCRIPT_DIR/harness/fixtures/build_fixtures.py"
fi

T_RUN_START="$(date +%s)"

# Resolve selected suites & split Z2 (always solo last for clean T0/T2 measurements)
mapfile -t SELECTED_SUITES < <(
    PYTHONPATH="$SCRIPT_DIR" python3 - "$GROUP" "$SUITE" <<'PY'
import sys
from harness.framework import select_suite_ids
grp, su = sys.argv[1], sys.argv[2]
for sid in select_suite_ids(group=None if su else grp, suite=su or None):
    print(sid)
PY
)

RUN_Z2=0
RAW_NON_Z2=()
for sid in "${SELECTED_SUITES[@]}"; do
    if [[ "$sid" == "Z2" ]]; then
        RUN_Z2=1
    else
        RAW_NON_Z2+=("$sid")
    fi
done

# Slowest suites first so dynamic worker queue finishes with minimal tail latency
PRIORITY_ORDER=(B L U N S Z1 Q T P D J K M O R V W X A C E F G H I)
NON_Z2_SUITES=()
for p_sid in "${PRIORITY_ORDER[@]}"; do
    for s in "${RAW_NON_Z2[@]}"; do
        if [[ "$s" == "$p_sid" ]]; then
            NON_Z2_SUITES+=("$s")
        fi
    done
done

HOST_CPUS="$(nproc)"
AVAIL_MIB="$(awk '/MemAvailable:/ {printf "%d", $2/1024}' /proc/meminfo)"
if [[ "$JOBS" == "auto" ]]; then
    if (( ${#NON_Z2_SUITES[@]} <= 1 )); then
        JOBS=1
    else
        max_cpu=$(( HOST_CPUS >= 2 ? HOST_CPUS / 2 : 1 ))
        max_ram=$(( AVAIL_MIB > 1536 ? (AVAIL_MIB - 1536) / WORKER_MEM_MIB : 1 ))
        JOBS="$max_cpu"
        (( max_ram < JOBS )) && JOBS="$max_ram"
        (( ${#NON_Z2_SUITES[@]} < JOBS )) && JOBS="${#NON_Z2_SUITES[@]}"
        (( JOBS > 6 )) && JOBS=6
        (( JOBS < 1 )) && JOBS=1
    fi
else
    (( ${#NON_Z2_SUITES[@]} > 0 && ${#NON_Z2_SUITES[@]} < JOBS )) && JOBS="${#NON_Z2_SUITES[@]}"
fi

if [[ "$WORKER_VCPUS" == "auto" ]]; then
    WORKER_VCPUS=$(( HOST_CPUS / JOBS ))
    (( WORKER_VCPUS < 2 )) && WORKER_VCPUS=2
fi

OVERLAY_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/kaze-blind-vms.XXXXXX")"
PRIV_DIR="$(mktemp -d "${TMPDIR:-/tmp}/kaze-blind-priv.XXXXXX")"
chmod 700 "$OVERLAY_ROOT" "$PRIV_DIR"
export KAZE_PRIV_DIR="$PRIV_DIR"

STAGED_DIR="$OVERLAY_ROOT/staged"
Z2_DIR="$OVERLAY_ROOT/z2"
QEMU_TEMPLATE="$PRIV_DIR/qemu_template.json"
CLI_SNAPSHOT="$PRIV_DIR/cli_snapshot.json"
QUEUE_FILE="$PRIV_DIR/queue.txt"
REBOOT_HELPER="$PRIV_DIR/reboot_overlay.sh"

ssh_on_port() {
    local vmdir=$1 port=$2
    shift 2
    ssh -i "$vmdir/bench_id_ed25519" -p "$port" \
        -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
        -o ConnectTimeout=2 -o ServerAliveInterval=2 -o ServerAliveCountMax=3 -o LogLevel=ERROR \
        bench@127.0.0.1 "$@"
}

stop_vm_at() {
    local vmdir=$1 port=$2 pid=""
    [[ -f "$vmdir/vm.pid" ]] || return 0
    pid="$(<"$vmdir/vm.pid")"
    [[ -n "$pid" ]] || return 0
    if kill -0 "$pid" 2>/dev/null; then
        ssh_on_port "$vmdir" "$port" 'sudo systemctl poweroff' >/dev/null 2>&1 || true
        for _ in {1..25}; do
            kill -0 "$pid" 2>/dev/null || break
            sleep 1
        done
    fi
    if kill -0 "$pid" 2>/dev/null; then
        kill -TERM "$pid" 2>/dev/null || true
        for _ in {1..5}; do
            kill -0 "$pid" 2>/dev/null || break
            sleep 1
        done
    fi
    if kill -0 "$pid" 2>/dev/null; then
        kill -KILL "$pid" 2>/dev/null || true
        sleep 0.3
    fi
    rm -f "$vmdir/vm.pid"
}

cleanup() {
    set +e
    local stop_pids=() d port_f port
    if [[ -d "$OVERLAY_ROOT" ]]; then
        for d in "$OVERLAY_ROOT"/w* "$Z2_DIR" "$STAGED_DIR"; do
            [[ -f "$d/vm.pid" ]] || continue
            port=22222
            port_f="$d/ssh.port"
            [[ -f "$port_f" ]] && port="$(<"$port_f")"
            stop_vm_at "$d" "$port" &
            stop_pids+=("$!")
        done
        for sp in "${stop_pids[@]}"; do
            wait "$sp" 2>/dev/null || true
        done
    fi
    rm -rf "$OVERLAY_ROOT" "$PRIV_DIR"
}
trap cleanup EXIT INT TERM

wait_worker_ready() {
    local vmdir=$1 port=$2 label=$3 start now
    start="$(date +%s)"
    local ssh_ok=0
    for _ in {1..60}; do
        if [[ -f "$vmdir/vm.pid" ]] && ! kill -0 "$(<"$vmdir/vm.pid")" 2>/dev/null; then
            echo "[$label] QEMU exited unexpectedly during boot:" >&2
            tail -n 30 "$vmdir/qemu.log" "$vmdir/serial.log" 2>/dev/null >&2 || true
            return 1
        fi
        if ssh_on_port "$vmdir" "$port" true >/dev/null 2>&1; then
            ssh_ok=1
            break
        fi
        sleep 1
    done
    if (( ! ssh_ok )); then
        echo "[$label] SSH on port $port did not become ready in 60s" >&2
        tail -n 30 "$vmdir/qemu.log" "$vmdir/serial.log" 2>/dev/null >&2 || true
        return 1
    fi
    now="$(date +%s)"
    echo "    [$label] SSH ready in $((now - start))s (port $port)"

    for _ in {1..90}; do
        if ssh_on_port "$vmdir" "$port" 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
systemctl --user is-active --quiet kaze-shell.service &&
    [ -S "$XDG_RUNTIME_DIR/kaze/shell.sock" ] &&
    [ -S "$XDG_RUNTIME_DIR/foot.sock" ] || exit 1
sig=$(systemctl --user show-environment | awk -F= '$1=="HYPRLAND_INSTANCE_SIGNATURE" {print $2}')
[[ -n "$sig" ]] && layers=$(hyprctl -i "$sig" layers 2>/dev/null) &&
    grep -q 'namespace: kaze-bar-' <<< "$layers" || exit 1
errors=$(hyprctl -i "$sig" configerrors)
if [[ -n "$errors" ]]; then printf '%s\n' "$errors" >&2; exit 2; fi
monitors=$(hyprctl -i "$sig" monitors)
grep -q 1920x1080 <<< "$monitors"
GUEST
        then
            now="$(date +%s)"
            echo "    [$label] Hyprland + kaze-shell session ready in $((now - start))s"
            return 0
        fi
        sleep 0.5
    done
    echo "[$label] Session did not become ready in 45s" >&2
    ssh_on_port "$vmdir" "$port" 'journalctl --user -b -n 60 --no-pager >&2' || true
    return 1
}

verify_session_preflight_and_cli() {
    local vmdir=$1 port=$2
    ssh_on_port "$vmdir" "$port" '~/kaze-dots/tests/vm/in_session.sh bash -s' <<'SESSION_CHECK'
set -euo pipefail
case ":$PATH:" in
    *:/opt/blind-oracle/bin:*)
        echo "PREFLIGHT FAIL: /opt/blind-oracle/bin leaked into session PATH" >&2
        exit 1
        ;;
esac
for b in noctalia cliphist hypridle hyprlock hyprpolkitagent grim slurp hyprpicker hyprsunset; do
    if command -v "$b" >/dev/null 2>&1; then
        echo "PREFLIGHT FAIL: legacy binary $b still present in PATH" >&2
        exit 1
    fi
done
test -x /opt/blind-oracle/bin/grim
SESSION_CHECK

    ssh_on_port "$vmdir" "$port" '~/kaze-dots/tests/vm/in_session.sh python3 -' <<'PY' > "$CLI_SNAPSHOT"
import json, subprocess
cmds = {
    "help": ["kaze-shell", "--help"],
    "msg_help": ["kaze-shell", "msg", "--help"],
    "config_help": ["kaze-shell", "config", "--help"],
    "plugin_help": ["kaze-shell", "plugin", "--help"],
    "doctor_help": ["kaze-shell", "doctor", "--help"],
    "inspect": ["kaze-shell", "inspect"],
}
snap = {}
for k, argv in cmds.items():
    r = subprocess.run(argv, capture_output=True, text=True, timeout=10)
    snap[k] = {"rc": r.returncode, "stdout": r.stdout, "stderr": r.stderr}
print(json.dumps(snap))
PY
}

provision_golden_staged_overlay() {
    echo "==> [Phase 0] Staging golden CoW base overlay once (host: ${HOST_CPUS} vCPU, ${AVAIL_MIB} MiB free RAM; plan: ${JOBS} parallel VMs x ${WORKER_VCPUS} vCPU / ${WORKER_MEM_MIB} MiB)"
    require_vm_off
    make_overlay "$PARENT_VMDIR" "$STAGED_DIR"
    export VMDIR="$STAGED_DIR"
    export KAZE_VM_DIR="$STAGED_DIR"
    printf '22222\n' > "$STAGED_DIR/ssh.port"

    boot_vm staging --qmp
    python3 "$SCRIPT_DIR/harness/vm_pool.py" capture-template \
        --vm-pid "$vm_pid" --staged-dir "$STAGED_DIR" --out "$QEMU_TEMPLATE" >/dev/null

    stage_guest

    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)" LC_ALL=C.UTF-8
mkdir -p "$HOME/.config/kaze" "$HOME/.config/hypr"
printf 'minimal\n' > "$HOME/.config/kaze/profile"
printf 'return { display_hotplug_menu = false }\n' > "$HOME/.config/hypr/user.lua"
rm -f "$HOME/.config/kaze-shell/config.toml" \
      "$HOME/.config/systemd/user/kaze-noctalia.service" \
      "$HOME/.local/state/kaze/settings.toml" \
      "$HOME/.local/state/kaze/layout-state.toml"
"$HOME/kaze-dots/scripts/apply.sh" --yes
test -x "$HOME/.local/bin/kaze-shell"
GUEST

    local host_grim
    host_grim="$(command -v grim || true)"
    if ssh_guest 'command -v grim >/dev/null 2>&1'; then
        ssh_guest 'sudo mkdir -p /opt/blind-oracle/bin && sudo cp -f "$(command -v grim)" /opt/blind-oracle/bin/grim && sudo chmod 0755 /opt/blind-oracle/bin/grim'
    elif [[ -n "$host_grim" && -x "$host_grim" ]]; then
        scp -i "$VMDIR/bench_id_ed25519" -P 22222 -o BatchMode=yes -o StrictHostKeyChecking=no \
            -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR \
            "$host_grim" bench@127.0.0.1:/tmp/kaze-blind-grim
        ssh_guest 'sudo mkdir -p /opt/blind-oracle/bin && sudo mv -f /tmp/kaze-blind-grim /opt/blind-oracle/bin/grim && sudo chown root:root /opt/blind-oracle/bin/grim && sudo chmod 0755 /opt/blind-oracle/bin/grim'
    else
        echo "PREFLIGHT FAIL: grim missing in both guest backing image and host" >&2
        return 1
    fi

    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
legacy_bins=(noctalia cliphist hypridle hyprlock hyprpolkitagent grim slurp hyprpicker hyprsunset)
for b in "${legacy_bins[@]}"; do
    for d in /usr/bin /usr/local/bin /bin "$HOME/.local/bin" "$HOME/.cargo/bin"; do
        if [[ -e "$d/$b" || -L "$d/$b" ]]; then
            sudo rm -f "$d/$b"
        fi
    done
    while found="$(command -v "$b" 2>/dev/null || true)" && [[ -n "$found" ]]; do
        sudo rm -f "$found"
    done
done

oracle_tools=(python3 busctl pw-dump hyprctl wpctl ss getcap readelf ldd openssl git dbus-daemon)
for t in "${oracle_tools[@]}"; do
    if ! command -v "$t" >/dev/null 2>&1; then
        echo "PREFLIGHT FAIL: missing oracle tool $t" >&2
        exit 1
    fi
done
test -x /opt/blind-oracle/bin/grim

sudo systemctl disable --now greetd.service >/dev/null 2>&1 || true
sudo systemctl mask greetd.service >/dev/null 2>&1 || true
sudo mkdir -p /etc/systemd/system/getty@tty1.service.d
sudo tee /etc/systemd/system/getty@tty1.service.d/autologin.conf >/dev/null <<'DROPIN'
[Service]
ExecStart=
ExecStart=-/sbin/agetty -o '-p -f -- \\u' --noclear --autologin bench %I $TERM
DROPIN
sudo systemctl enable getty@tty1.service >/dev/null 2>&1 || true
sudo systemctl daemon-reload
GUEST

    stop_vm
    rm -f "$STAGED_DIR/vm.pid" "$STAGED_DIR/ssh.port"
}

mkdir -p "$SCRIPT_DIR/artifacts/screenshots"
if [[ "$GROUP" == "all" && -z "$SUITE" ]]; then
    rm -f "$SCRIPT_DIR/artifacts/screenshots/"*.png
fi

provision_golden_staged_overlay

RESULT_FILES=()
SECRET_FILES=()

# Phase 1: Parallel workers for all non-Z2 suites
if (( ${#NON_Z2_SUITES[@]} > 0 )); then
    printf '%s\n' "${NON_Z2_SUITES[@]}" > "$QUEUE_FILE"
    echo "==> [Phase 1] Launching ${JOBS} parallel worker VMs for ${#NON_Z2_SUITES[@]} suites: ${NON_Z2_SUITES[*]}"

    WORKER_DIRS=()
    WORKER_PORTS=()
    for (( idx = 1; idx <= JOBS; idx++ )); do
        wdir="$OVERLAY_ROOT/w$idx"
        wport=$(( 22222 + idx ))
        make_overlay "$STAGED_DIR" "$wdir"
        printf '%s\n' "$wport" > "$wdir/ssh.port"
        python3 "$SCRIPT_DIR/harness/vm_pool.py" spawn-worker \
            --template "$QEMU_TEMPLATE" \
            --worker-dir "$wdir" \
            --worker-name "kaze-blind-w$idx" \
            --ssh-port "$wport" \
            --vcpus "$WORKER_VCPUS" \
            --mem-mib "$WORKER_MEM_MIB" >/dev/null
        WORKER_DIRS+=("$wdir")
        WORKER_PORTS+=("$wport")
        (( idx < JOBS )) && sleep 0.7
    done

    ready_pids=()
    for (( i = 0; i < JOBS; i++ )); do
        wait_worker_ready "${WORKER_DIRS[$i]}" "${WORKER_PORTS[$i]}" "w$((i + 1))" &
        ready_pids+=("$!")
    done
    ready_fail=0
    for rp in "${ready_pids[@]}"; do
        wait "$rp" || ready_fail=1
    done
    if (( ready_fail )); then
        echo "ERROR: One or more worker VMs failed to boot" >&2
        exit 1
    fi

    verify_session_preflight_and_cli "${WORKER_DIRS[0]}" "${WORKER_PORTS[0]}"

    run_pids=()
    for (( i = 0; i < JOBS; i++ )); do
        wid="w$((i + 1))"
        r_file="$PRIV_DIR/results_${wid}.jsonl"
        s_file="$PRIV_DIR/secrets_${wid}.json"
        RESULT_FILES+=("$r_file")
        SECRET_FILES+=("$s_file")
        PYTHONPATH="$SCRIPT_DIR" python3 -m harness.framework \
            --queue-file "$QUEUE_FILE" \
            --worker-label "$wid" \
            --vmdir "${WORKER_DIRS[$i]}" \
            --ssh-port "${WORKER_PORTS[$i]}" \
            --results "$r_file" \
            --secrets-file "$s_file" \
            --cli-snapshot "$CLI_SNAPSHOT" \
            --no-report &
        run_pids+=("$!")
    done

    worker_fail=0
    for wp in "${run_pids[@]}"; do
        wait "$wp" || worker_fail=1
    done

    echo "==> [Phase 1] Shutting down ${JOBS} worker VMs in parallel..."
    stop_pids=()
    for (( i = 0; i < JOBS; i++ )); do
        stop_vm_at "${WORKER_DIRS[$i]}" "${WORKER_PORTS[$i]}" &
        stop_pids+=("$!")
    done
    for sp in "${stop_pids[@]}"; do
        wait "$sp" || true
    done
    if (( worker_fail )); then
        echo "WARNING: A worker runner exited non-zero (partial/failed cases still collected in report)" >&2
    fi
fi

# Phase 2: Solo Z2 (T0 cold boot + T2 mega-chaos) with 0 host VM contention
if (( RUN_Z2 )); then
    echo "==> [Phase 2] Running solo Z2 (Zero-Legacy, Cold T0 idle, Forensic, T2 Chaos) with 0 contention"
    {
        printf '#!/usr/bin/env bash\nset -euo pipefail\n'
        printf 'REPO_DIR=%q\nSTAGED_DIR=%q\nZ2_DIR=%q\n' "$REPO_DIR" "$STAGED_DIR" "$Z2_DIR"
        cat <<'REBOOT_BODY'
# shellcheck disable=SC1091
source "$REPO_DIR/tests/vm/common.sh"
export VMDIR="$Z2_DIR"
export KAZE_VM_DIR="$Z2_DIR"
if [[ -f "$VMDIR/vm.pid" ]]; then
    vm_pid="$(<"$VMDIR/vm.pid")"
fi
stop_vm || true
rm -rf "$VMDIR"
make_overlay "$STAGED_DIR" "$VMDIR"
printf '22222\n' > "$VMDIR/ssh.port"
boot_vm cold --qmp
wait_session
REBOOT_BODY
    } > "$REBOOT_HELPER"
    chmod +x "$REBOOT_HELPER"
    export KAZE_REBOOT_HELPER="$REBOOT_HELPER"

    require_vm_off
    rm -rf "$Z2_DIR"
    make_overlay "$STAGED_DIR" "$Z2_DIR"
    export VMDIR="$Z2_DIR"
    export KAZE_VM_DIR="$Z2_DIR"
    printf '22222\n' > "$Z2_DIR/ssh.port"

    boot_vm cold --qmp
    wait_session
    if [[ ! -s "$CLI_SNAPSHOT" ]]; then
        verify_session_preflight_and_cli "$Z2_DIR" 22222
    fi

    z2_res="$PRIV_DIR/results_z2.jsonl"
    z2_sec="$PRIV_DIR/secrets_z2.json"
    RESULT_FILES+=("$z2_res")
    SECRET_FILES+=("$z2_sec")
    PYTHONPATH="$SCRIPT_DIR" python3 -m harness.framework \
        --suite Z2 \
        --worker-label "z2" \
        --vmdir "$Z2_DIR" \
        --ssh-port 22222 \
        --results "$z2_res" \
        --secrets-file "$z2_sec" \
        --cli-snapshot "$CLI_SNAPSHOT" \
        --no-report || true

    stop_vm_at "$Z2_DIR" 22222
fi

# Phase 3: Canonical firewall-redacted report merge
report_cmd=(
    python3 "$SCRIPT_DIR/report.py"
    --out "$SCRIPT_DIR/artifacts/blind-report.md"
    --screenshots-dir "$SCRIPT_DIR/artifacts/screenshots"
    --results "${RESULT_FILES[@]}"
)
existing_secrets=()
for sf in "${SECRET_FILES[@]}"; do
    [[ -f "$sf" ]] && existing_secrets+=("$sf")
done
if (( ${#existing_secrets[@]} > 0 )); then
    report_cmd+=(--secrets-file "${existing_secrets[@]}")
fi

T_ELAPSED="$(( $(date +%s) - T_RUN_START ))"
echo "==> [Phase 3] Merging report (total wall time: ${T_ELAPSED}s)"
set +e
PYTHONPATH="$SCRIPT_DIR" "${report_cmd[@]}"
report_rc=$?
set -e
exit "$report_rc"
