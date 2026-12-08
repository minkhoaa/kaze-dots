#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_DIR=$(cd -- "$SCRIPT_DIR/../.." && pwd)
KAZE_VM_BIN="${KAZE_VM_BIN:-$REPO_DIR/bin/kaze-vm}"

usage() {
    cat <<'EOF'
Usage: verify-kaze-vm.sh [OPTIONS]

Options:
  --distros LIST                  Comma-separated distros (default: alpine,debian)
                                  Supported: alpine,arch,debian,ubuntu,fedora
  --image-map DISTRO=PATH[,...]   Use local read-only backing images per distro
  --microvm-fixture K,I[,CMDLINE] Optional direct-kernel microvm fixture test
  --iterations N                  Boot timing iterations per target (default: 1)
  --timeout SEC                   SSH boot readiness timeout in seconds (default: 120)
  --json                          Emit structured JSON report to stdout
  --out PATH                      Write structured JSON report to PATH
  -h, --help                      Show this help message
EOF
}

distros_arg=""
distros_explicit=0
microvm_spec=""
iterations=1
boot_timeout=120
emit_json=0
out_path=""

declare -A IMAGE_MAP=()
declare -a IMAGE_MAP_ORDER=()

add_image_map_entries() {
    local raw=$1
    local entry d p abs_p
    local -a parts=()
    IFS=',' read -r -a parts <<< "$raw"
    for entry in "${parts[@]}"; do
        if [[ -z "$entry" || "$entry" != *=* ]]; then
            printf 'Invalid --image-map entry (expected DISTRO=PATH): %s\n' "$entry" >&2
            exit 2
        fi
        d=${entry%%=*}
        p=${entry#*=}
        if [[ ! "$d" =~ ^[A-Za-z0-9._-]+$ || -z "$p" ]]; then
            printf 'Invalid --image-map entry: %s\n' "$entry" >&2
            exit 2
        fi
        if [[ ! -f "$p" || ! -r "$p" ]]; then
            printf 'Image file not readable for %s: %s\n' "$d" "$p" >&2
            exit 2
        fi
        abs_p=$(readlink -f -- "$p")
        if [[ -z "${IMAGE_MAP[$d]+x}" ]]; then
            IMAGE_MAP_ORDER+=("$d")
        fi
        IMAGE_MAP["$d"]=$abs_p
    done
}

while (( $# )); do
    case "$1" in
        --distros)
            if (( $# < 2 )) || [[ -z "${2:-}" ]]; then
                printf '%s\n' '--distros requires a comma-separated list.' >&2
                exit 2
            fi
            distros_arg=$2
            distros_explicit=1
            shift
            ;;
        --image-map)
            if (( $# < 2 )) || [[ -z "${2:-}" ]]; then
                printf '%s\n' '--image-map requires DISTRO=PATH[,...].' >&2
                exit 2
            fi
            add_image_map_entries "$2"
            shift
            ;;
        --microvm-fixture)
            if (( $# < 2 )) || [[ -z "${2:-}" ]]; then
                printf '%s\n' '--microvm-fixture requires KERNEL,INITRD[,CMDLINE].' >&2
                exit 2
            fi
            microvm_spec=$2
            shift
            ;;
        --iterations)
            if (( $# < 2 )) || [[ ! "${2:-}" =~ ^[1-9][0-9]*$ ]]; then
                printf '%s\n' '--iterations requires a positive integer.' >&2
                exit 2
            fi
            iterations=$2
            shift
            ;;
        --timeout)
            if (( $# < 2 )) || [[ ! "${2:-}" =~ ^[1-9][0-9]*$ ]]; then
                printf '%s\n' '--timeout requires a positive integer.' >&2
                exit 2
            fi
            boot_timeout=$2
            shift
            ;;
        --json)
            emit_json=1
            ;;
        --out)
            if (( $# < 2 )) || [[ -z "${2:-}" ]]; then
                printf '%s\n' '--out requires a file path.' >&2
                exit 2
            fi
            out_path=$2
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'Unknown option: %s\n' "$1" >&2
            exit 2
            ;;
    esac
    shift
done

declare -a TARGET_DISTROS=()
if (( distros_explicit )); then
    IFS=',' read -r -a TARGET_DISTROS <<< "$distros_arg"
    if (( ${#TARGET_DISTROS[@]} == 0 )); then
        printf '%s\n' '--distros must specify at least one distro.' >&2
        exit 2
    fi
    for d in "${TARGET_DISTROS[@]}"; do
        case "$d" in
            alpine|arch|debian|ubuntu|fedora) ;;
            *)
                printf 'Unsupported distro in --distros: %s\n' "$d" >&2
                exit 2
                ;;
        esac
    done
elif (( ${#IMAGE_MAP_ORDER[@]} > 0 )); then
    TARGET_DISTROS=("${IMAGE_MAP_ORDER[@]}")
elif [[ -z "$microvm_spec" ]]; then
    TARGET_DISTROS=(alpine debian)
fi

m_kernel=""
m_initrd=""
m_cmdline=""
if [[ -n "$microvm_spec" ]]; then
    if [[ "$microvm_spec" != *,* ]]; then
        printf '%s\n' '--microvm-fixture requires KERNEL,INITRD[,CMDLINE].' >&2
        exit 2
    fi
    m_kernel=${microvm_spec%%,*}
    m_rest=${microvm_spec#*,}
    if [[ "$m_rest" == *,* ]]; then
        m_initrd=${m_rest%%,*}
        m_cmdline=${m_rest#*,}
    else
        m_initrd=$m_rest
        m_cmdline=""
    fi
    if [[ -z "$m_kernel" || ! -f "$m_kernel" || ! -r "$m_kernel" ]]; then
        printf 'MicroVM kernel file not readable: %s\n' "$m_kernel" >&2
        exit 2
    fi
    m_kernel=$(readlink -f -- "$m_kernel")
    if [[ -n "$m_initrd" ]]; then
        if [[ ! -f "$m_initrd" || ! -r "$m_initrd" ]]; then
            printf 'MicroVM initrd file not readable: %s\n' "$m_initrd" >&2
            exit 2
        fi
        m_initrd=$(readlink -f -- "$m_initrd")
    fi
fi

log() {
    if (( emit_json )) && [[ -z "$out_path" ]]; then
        printf '%s\n' "$*" >&2
    else
        printf '%s\n' "$*"
    fi
}

now_ms() {
    local ts
    ts=$(date +%s%3N 2>/dev/null || true)
    if [[ "$ts" =~ ^[0-9]+$ ]]; then
        printf '%s\n' "$ts"
    else
        printf '%s\n' "$(( $(date +%s) * 1000 ))"
    fi
}

file_actual_bytes() {
    local path=$1
    local blocks
    blocks=$(stat -c '%b' -- "$path")
    printf '%s\n' "$(( blocks * 512 ))"
}

json_escape() {
    local s=$1
    s=${s//\\/\\\\}
    s=${s//\"/\\\"}
    s=${s//$'\t'/\\t}
    s=${s//$'\r'/\\r}
    s=${s//$'\n'/\\n}
    printf '"%s"' "$s"
}

measure_vm_procs() {
    local vm_name=$1
    local count=0 pss_sum=0 pdir cmdline comm pss
    for pdir in /proc/[0-9]*; do
        [[ -r "$pdir/cmdline" ]] || continue
        comm=$(cat -- "$pdir/comm" 2>/dev/null || true)
        case "$comm" in
            qemu-system-x86*) ;;
            *) continue ;;
        esac
        cmdline=$(tr '\0' ' ' < "$pdir/cmdline" 2>/dev/null || true)
        case "$cmdline" in
            *"-name kaze-vm-${vm_name} "*)
                count=$(( count + 1 ))
                if [[ -r "$pdir/smaps_rollup" ]]; then
                    pss=$(awk '/^Pss:/ {print $2; exit}' "$pdir/smaps_rollup" 2>/dev/null || true)
                    if [[ "$pss" =~ ^[0-9]+$ ]]; then
                        pss_sum=$(( pss_sum + pss ))
                    fi
                fi
                ;;
        esac
    done
    printf '%s %s\n' "$count" "$pss_sum"
}

if [[ ! -x "$KAZE_VM_BIN" ]]; then
    printf 'kaze-vm executable not found or not executable: %s\n' "$KAZE_VM_BIN" >&2
    exit 1
fi

kvm_path="${KAZE_VM_KVM_PATH:-/dev/kvm}"
if [[ ! -r "$kvm_path" || ! -w "$kvm_path" ]]; then
    printf 'KVM device unavailable or inaccessible (%s); live KVM verification requires KVM.\n' "$kvm_path" >&2
    exit 1
fi

for req_bin in qemu-system-x86_64 qemu-img ssh ssh-keygen flock curl sha256sum sha512sum stat awk; do
    if ! command -v "$req_bin" >/dev/null 2>&1; then
        printf 'Required host binary missing: %s\n' "$req_bin" >&2
        exit 1
    fi
done

SANDBOX_DIR=""
declare -a STARTED_VMS=()

cleanup() {
    local rc=$?
    trap - EXIT
    trap '' INT TERM
    local vm pid pid_file cmdline
    if [[ -n "$SANDBOX_DIR" && -d "$SANDBOX_DIR" ]]; then
        if (( ${#STARTED_VMS[@]} > 0 )); then
            for vm in "${STARTED_VMS[@]}"; do
                if [[ -n "$vm" ]]; then
                    "$KAZE_VM_BIN" stop "$vm" --timeout 10 >/dev/null 2>&1 ||
                        "$KAZE_VM_BIN" stop "$vm" --force --timeout 5 >/dev/null 2>&1 || true
                fi
            done
        fi
        if [[ -d "$SANDBOX_DIR/data/kaze/vm/instances" ]]; then
            for pid_file in "$SANDBOX_DIR/data/kaze/vm/instances"/*/vm.pid; do
                [[ -f "$pid_file" ]] || continue
                pid=$(<"$pid_file")
                if [[ "$pid" =~ ^[0-9]+$ ]] && kill -0 "$pid" 2>/dev/null; then
                    cmdline=$(tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null || true)
                    if [[ "$cmdline" == *"$SANDBOX_DIR"* ]]; then
                        kill -TERM "$pid" 2>/dev/null || true
                        sleep 1
                        kill -KILL "$pid" 2>/dev/null || true
                    fi
                fi
            done
        fi
        rm -rf -- "$SANDBOX_DIR"
    fi
    return "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

SANDBOX_DIR=$(mktemp -d /tmp/kaze-vm-verify.XXXXXX)
chmod 700 -- "$SANDBOX_DIR"
mkdir -m 700 -- \
    "$SANDBOX_DIR/home" \
    "$SANDBOX_DIR/cache" \
    "$SANDBOX_DIR/data" \
    "$SANDBOX_DIR/config" \
    "$SANDBOX_DIR/runtime"

export HOME="$SANDBOX_DIR/home"
export XDG_CACHE_HOME="$SANDBOX_DIR/cache"
export XDG_DATA_HOME="$SANDBOX_DIR/data"
export XDG_CONFIG_HOME="$SANDBOX_DIR/config"
export XDG_RUNTIME_DIR="$SANDBOX_DIR/runtime"

if ! "$KAZE_VM_BIN" doctor --json >/dev/null; then
    printf '%s\n' 'kaze-vm doctor failed inside isolated sandbox.' >&2
    exit 1
fi

declare -a ALL_TARGETS=()
if (( ${#TARGET_DISTROS[@]} > 0 )); then
    for d in "${TARGET_DISTROS[@]}"; do
        ALL_TARGETS+=("$d")
    done
fi
if [[ -n "$microvm_spec" ]]; then
    ALL_TARGETS+=("microvm")
fi

if (( ${#ALL_TARGETS[@]} == 0 )); then
    printf '%s\n' 'No targets selected to verify.' >&2
    exit 2
fi

declare -A SOURCE_IMAGE_SIG=()
for d in "${!IMAGE_MAP[@]}"; do
    SOURCE_IMAGE_SIG["$d"]=$(stat -c '%Y:%s' -- "${IMAGE_MAP[$d]}")
done

has_live=0
has_map=0
has_microvm=0
for t in "${ALL_TARGETS[@]}"; do
    if [[ "$t" == "microvm" ]]; then
        has_microvm=1
    elif [[ -n "${IMAGE_MAP[$t]+x}" ]]; then
        has_map=1
    else
        has_live=1
    fi
done

overall_mode="live"
if (( has_live && (has_map || has_microvm) )) || (( has_map && has_microvm )); then
    overall_mode="mixed"
elif (( has_map )); then
    overall_mode="image-map"
elif (( has_microvm )); then
    overall_mode="microvm"
fi

log "==> Sandbox: $SANDBOX_DIR (mode=$overall_mode, iterations=$iterations)"

overall_passed=1
targets_json=""

run_target() {
    local target=$1
    local t_mode="live"
    local -a create_base_args=()
    if [[ "$target" == "microvm" ]]; then
        t_mode="microvm"
        create_base_args=(--distro custom --machine microvm --kernel "$m_kernel")
        if [[ -n "$m_initrd" ]]; then
            create_base_args+=(--initrd "$m_initrd")
        fi
        if [[ -n "$m_cmdline" ]]; then
            create_base_args+=(--append "$m_cmdline")
        fi
    elif [[ -n "${IMAGE_MAP[$target]+x}" ]]; then
        t_mode="image-map"
        create_base_args=(--distro "$target" --image "${IMAGE_MAP[$target]}")
    else
        t_mode="live"
        create_base_args=(--distro "$target")
    fi

    log "==> Verifying target=$target (source=$t_mode)"

    local iter
    local target_passed=1
    local provision_cold_ms=0
    local provision_cached_ms=0
    local base_disk_bytes=0
    local last_cold_boot_ms=0
    local last_warm_boot_ms=0
    local last_cow_pre=0
    local last_cow_post=0
    local last_rss_kib=0
    local last_pss_kib=0
    local last_stopped_procs=0
    local last_stopped_pss=0
    local os_release_id=""
    local runs_json=""

    for (( iter = 1; iter <= iterations; iter++ )); do
        local vm_primary="v-${target}-i${iter}-a"
        local vm_cached="v-${target}-i${iter}-b"
        local inst_dir="$XDG_DATA_HOME/kaze/vm/instances/$vm_primary"
        local cached_inst_dir="$XDG_DATA_HOME/kaze/vm/instances/$vm_cached"
        local disk_path="$inst_dir/disk.qcow2"
        local pid_path="$inst_dir/vm.pid"
        local t0 t1 prov_ms prov_c_ms cold_ms warm_ms
        local cow_pre=0 cow_post=0 backing_path=""
        local qemu_pid="" rss_kib=0 pss_kib=0
        local stopped_procs=0 stopped_pss=0
        local stopped_procs2=0 stopped_pss2=0
        local os_rel="" detected_id="" cmdline=""

        STARTED_VMS+=("$vm_primary")
        t0=$(now_ms)
        if ! "$KAZE_VM_BIN" create "$vm_primary" "${create_base_args[@]}" >/dev/null; then
            printf 'FAIL [%s iter %d]: kaze-vm create failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        t1=$(now_ms)
        prov_ms=$(( t1 - t0 ))
        if (( iter == 1 )); then
            provision_cold_ms=$prov_ms
        fi

        if [[ -f "$disk_path" ]]; then
            cow_pre=$(file_actual_bytes "$disk_path")
            backing_path=$(qemu-img info -- "$disk_path" | awk -F': ' '/^backing file:/ {print $2; exit}')
            if [[ -n "$backing_path" && -f "$backing_path" ]]; then
                base_disk_bytes=$(file_actual_bytes "$backing_path")
            fi
        fi

        t0=$(now_ms)
        if ! "$KAZE_VM_BIN" start "$vm_primary" --timeout "$boot_timeout" >/dev/null; then
            printf 'FAIL [%s iter %d]: kaze-vm start (cold) failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        if ! "$KAZE_VM_BIN" exec "$vm_primary" -- true; then
            printf 'FAIL [%s iter %d]: kaze-vm exec true (cold) failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        t1=$(now_ms)
        cold_ms=$(( t1 - t0 ))

        if [[ "$target" == "microvm" ]]; then
            if ! os_rel=$("$KAZE_VM_BIN" exec "$vm_primary" -- sh -c 'if [ -r /etc/os-release ]; then cat /etc/os-release; else uname -sr; fi'); then
                printf 'FAIL [%s iter %d]: microvm guest identity check failed\n' "$target" "$iter" >&2
                target_passed=0
                break
            fi
            detected_id=$(printf '%s\n' "$os_rel" | awk -F= '/^ID=/{gsub(/"/, "", $2); print tolower($2); exit}')
            if [[ -z "$detected_id" ]]; then
                detected_id="microvm"
            fi
        else
            if ! os_rel=$("$KAZE_VM_BIN" exec "$vm_primary" -- cat /etc/os-release); then
                printf 'FAIL [%s iter %d]: cat /etc/os-release failed\n' "$target" "$iter" >&2
                target_passed=0
                break
            fi
            detected_id=$(printf '%s\n' "$os_rel" | awk -F= '/^ID=/{gsub(/"/, "", $2); print tolower($2); exit}')
            if [[ "$detected_id" != "$target" ]]; then
                printf 'FAIL [%s iter %d]: expected OS ID %s, got %s\n' "$target" "$iter" "$target" "$detected_id" >&2
                target_passed=0
                break
            fi
        fi
        os_release_id=$detected_id

        if [[ ! -f "$pid_path" ]]; then
            printf 'FAIL [%s iter %d]: missing vm.pid at %s\n' "$target" "$iter" "$pid_path" >&2
            target_passed=0
            break
        fi
        qemu_pid=$(<"$pid_path")
        if [[ ! "$qemu_pid" =~ ^[0-9]+$ || ! -r "/proc/$qemu_pid/smaps_rollup" ]]; then
            printf 'FAIL [%s iter %d]: unreadable /proc/%s/smaps_rollup\n' "$target" "$iter" "$qemu_pid" >&2
            target_passed=0
            break
        fi
        cmdline=$(tr '\0' ' ' < "/proc/$qemu_pid/cmdline" 2>/dev/null || true)
        if [[ "$cmdline" != *"-name kaze-vm-${vm_primary} "* ]]; then
            printf 'FAIL [%s iter %d]: PID %s cmdline mismatch\n' "$target" "$iter" "$qemu_pid" >&2
            target_passed=0
            break
        fi
        read -r rss_kib pss_kib < <(awk '/^Rss:/ {r=$2} /^Pss:/ {p=$2} END {print r+0, p+0}' "/proc/$qemu_pid/smaps_rollup")

        if ! "$KAZE_VM_BIN" stop "$vm_primary" --timeout 30 >/dev/null; then
            printf 'FAIL [%s iter %d]: graceful stop after cold boot failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        if [[ -f "$disk_path" ]]; then
            cow_post=$(file_actual_bytes "$disk_path")
        fi
        read -r stopped_procs stopped_pss < <(measure_vm_procs "$vm_primary")
        if (( stopped_procs != 0 || stopped_pss != 0 )); then
            printf 'FAIL [%s iter %d]: lingering host footprint after stop (procs=%d pss=%d KiB)\n' \
                "$target" "$iter" "$stopped_procs" "$stopped_pss" >&2
            target_passed=0
            break
        fi

        t0=$(now_ms)
        if ! "$KAZE_VM_BIN" start "$vm_primary" --timeout "$boot_timeout" >/dev/null; then
            printf 'FAIL [%s iter %d]: kaze-vm start (warm) failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        if ! "$KAZE_VM_BIN" exec "$vm_primary" -- true; then
            printf 'FAIL [%s iter %d]: kaze-vm exec true (warm) failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        t1=$(now_ms)
        warm_ms=$(( t1 - t0 ))

        if ! "$KAZE_VM_BIN" stop "$vm_primary" --timeout 30 >/dev/null; then
            printf 'FAIL [%s iter %d]: graceful stop after warm boot failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        read -r stopped_procs2 stopped_pss2 < <(measure_vm_procs "$vm_primary")
        stopped_procs=$(( stopped_procs + stopped_procs2 ))
        stopped_pss=$(( stopped_pss + stopped_pss2 ))
        if (( stopped_procs != 0 || stopped_pss != 0 )); then
            printf 'FAIL [%s iter %d]: lingering host footprint after warm stop (procs=%d pss=%d KiB)\n' \
                "$target" "$iter" "$stopped_procs" "$stopped_pss" >&2
            target_passed=0
            break
        fi

        STARTED_VMS+=("$vm_cached")
        t0=$(now_ms)
        if ! "$KAZE_VM_BIN" create "$vm_cached" "${create_base_args[@]}" >/dev/null; then
            printf 'FAIL [%s iter %d]: cached kaze-vm create failed\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        t1=$(now_ms)
        prov_c_ms=$(( t1 - t0 ))
        if (( iter == 1 )); then
            provision_cached_ms=$prov_c_ms
        fi

        if ! "$KAZE_VM_BIN" rm "$vm_cached" >/dev/null; then
            printf 'FAIL [%s iter %d]: kaze-vm rm %s failed\n' "$target" "$iter" "$vm_cached" >&2
            target_passed=0
            break
        fi
        if ! "$KAZE_VM_BIN" rm "$vm_primary" >/dev/null; then
            printf 'FAIL [%s iter %d]: kaze-vm rm %s failed\n' "$target" "$iter" "$vm_primary" >&2
            target_passed=0
            break
        fi
        if [[ -e "$cached_inst_dir" || -e "$inst_dir" ]]; then
            printf 'FAIL [%s iter %d]: instance directory remained after kaze-vm rm\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi
        if [[ -n "$backing_path" && ! -f "$backing_path" ]]; then
            printf 'FAIL [%s iter %d]: backing image removed by kaze-vm rm\n' "$target" "$iter" >&2
            target_passed=0
            break
        fi

        last_cold_boot_ms=$cold_ms
        last_warm_boot_ms=$warm_ms
        last_cow_pre=$cow_pre
        last_cow_post=$cow_post
        last_rss_kib=$rss_kib
        last_pss_kib=$pss_kib
        last_stopped_procs=$stopped_procs
        last_stopped_pss=$stopped_pss

        log "    iter=$iter prov_ms=$prov_ms prov_cached_ms=$prov_c_ms cold_boot_ssh_ms=$cold_ms warm_boot_ssh_ms=$warm_ms base_bytes=$base_disk_bytes cow_pre=$cow_pre cow_post=$cow_post rss_kib=$rss_kib pss_kib=$pss_kib stopped_procs=$stopped_procs stopped_pss_kib=$stopped_pss"

        local run_obj
        run_obj=$(printf '{"iteration":%d,"provision_ms":%d,"provision_cached_ms":%d,"cold_boot_ssh_ms":%d,"warm_boot_ssh_ms":%d,"cow_disk_bytes_pre":%d,"cow_disk_bytes_post":%d,"host_qemu_rss_kib":%d,"host_qemu_pss_kib":%d,"host_stopped_procs":%d,"host_stopped_pss_kib":%d}' \
            "$iter" "$prov_ms" "$prov_c_ms" "$cold_ms" "$warm_ms" "$cow_pre" "$cow_post" "$rss_kib" "$pss_kib" "$stopped_procs" "$stopped_pss")
        if [[ -n "$runs_json" ]]; then
            runs_json="${runs_json},${run_obj}"
        else
            runs_json="$run_obj"
        fi
    done

    if [[ "$t_mode" == "image-map" ]]; then
        local post_sig
        post_sig=$(stat -c '%Y:%s' -- "${IMAGE_MAP[$target]}")
        if [[ "$post_sig" != "${SOURCE_IMAGE_SIG[$target]}" ]]; then
            printf 'FAIL [%s]: source image modified during verification (%s -> %s)\n' \
                "$target" "${SOURCE_IMAGE_SIG[$target]}" "$post_sig" >&2
            target_passed=0
        fi
    fi

    if (( ! target_passed )); then
        overall_passed=0
    fi

    local passed_bool="false"
    if (( target_passed )); then
        passed_bool="true"
    fi

    local target_obj
    target_obj=$(printf '{"target":%s,"mode":%s,"os_release_id":%s,"provision_cold_ms":%d,"provision_cached_ms":%d,"cold_boot_ssh_ms":%d,"warm_boot_ssh_ms":%d,"base_disk_bytes":%d,"cow_disk_bytes_pre":%d,"cow_disk_bytes_post":%d,"host_qemu_rss_kib":%d,"host_qemu_pss_kib":%d,"host_stopped_procs":%d,"host_stopped_pss_kib":%d,"runs":[%s],"passed":%s}' \
        "$(json_escape "$target")" \
        "$(json_escape "$t_mode")" \
        "$(json_escape "$os_release_id")" \
        "$provision_cold_ms" \
        "$provision_cached_ms" \
        "$last_cold_boot_ms" \
        "$last_warm_boot_ms" \
        "$base_disk_bytes" \
        "$last_cow_pre" \
        "$last_cow_post" \
        "$last_rss_kib" \
        "$last_pss_kib" \
        "$last_stopped_procs" \
        "$last_stopped_pss" \
        "$runs_json" \
        "$passed_bool")

    if [[ -n "$targets_json" ]]; then
        targets_json="${targets_json},${target_obj}"
    else
        targets_json="$target_obj"
    fi
}

for target in "${ALL_TARGETS[@]}"; do
    run_target "$target"
done

overall_bool="false"
if (( overall_passed )); then
    overall_bool="true"
fi

report_json=$(printf '{"source_mode":%s,"iterations":%d,"kaze_vm":%s,"sandbox":%s,"targets":[%s],"passed":%s}\n' \
    "$(json_escape "$overall_mode")" \
    "$iterations" \
    "$(json_escape "$KAZE_VM_BIN")" \
    "$(json_escape "$SANDBOX_DIR")" \
    "$targets_json" \
    "$overall_bool")

if [[ -n "$out_path" ]]; then
    mkdir -p -- "$(dirname -- "$out_path")"
    printf '%s\n' "$report_json" > "$out_path"
    log "==> Wrote JSON report to $out_path"
fi

if (( emit_json )); then
    printf '%s\n' "$report_json"
fi

if (( ! overall_passed )); then
    log "==> FAILED: one or more kaze-vm KVM verification targets failed."
    exit 1
fi

log "==> PASS: all kaze-vm KVM verification targets succeeded (source_mode=$overall_mode)."
