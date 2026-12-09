#!/usr/bin/env bash
set -euo pipefail

case "${1:-}" in
    -h|--help)
        printf 'Usage: %s [--headless]\nCreates and boots a fresh 25 GiB Arch VM for manual installer testing.\n' "$0"
        exit 0
        ;;
    ''|--headless) ;;
    *) printf 'Unknown option: %s\n' "$1" >&2; exit 2 ;;
esac
if (( $# > 1 )); then
    printf 'Usage: %s [--headless]\n' "$0" >&2
    exit 2
fi

scripts_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
base_dir="${KAZE_VM_DIR:-$data_dir/shell-bench-vm}"
efi_template=/usr/share/edk2/x64/OVMF_VARS.4m.fd
if ! command -v xorriso >/dev/null 2>&1; then
    printf 'new-test-vm.sh requires xorriso to prepare the guest seed.\n' >&2
    exit 1
fi
for file in "$base_dir/arch-base.qcow2" "$base_dir/seed.iso" "$base_dir/bench_id_ed25519" "$efi_template"; do
    if [[ ! -f "$file" ]]; then
        printf 'Missing VM asset: %s\n' "$file" >&2
        exit 1
    fi
done

mkdir -p -- "$data_dir"
vm_dir=$(mktemp -d -- "$data_dir/kaze-fresh-vm.XXXXXX")
cleanup() {
    local file
    for file in arch-bench.qcow2 OVMF_VARS.fd bench_id_ed25519 vendor-data seed.iso; do
        if [[ -e "$vm_dir/$file" || -L "$vm_dir/$file" ]]; then
            rm -- "$vm_dir/$file"
        fi
    done
    rmdir -- "$vm_dir"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
qemu-img create -q -f qcow2 -F qcow2 -b "$(realpath -- "$base_dir/arch-base.qcow2")" "$vm_dir/arch-bench.qcow2" 25G
cp -- "$efi_template" "$vm_dir/OVMF_VARS.fd"
ln -s -- "$(realpath -- "$base_dir/bench_id_ed25519")" "$vm_dir/bench_id_ed25519"
cat > "$vm_dir/vendor-data" <<'CLOUD_CONFIG'
#cloud-config
write_files:
  - path: /etc/profile.d/kaze-test-install.sh
    permissions: '0644'
    content: |
      if [ -n "${BASH_VERSION:-}" ] && [ "$(id -un)" = bench ]; then
          alias install='bash <(curl -fsSL https://raw.githubusercontent.com/minkhoaa/kaze-dots/main/scripts/bootstrap.sh)'
      fi
CLOUD_CONFIG
xorriso -report_about WARNING -indev "$base_dir/seed.iso" -outdev "$vm_dir/seed.iso" \
    -map "$vm_dir/vendor-data" /vendor-data -commit
rm -- "$vm_dir/vendor-data"
trap - EXIT INT TERM

printf 'VM directory: %s\nGuest login: bench / bench\nRun in the guest: install\nReopen after first boot: %q --vm-dir %q\n' \
    "$vm_dir" "$scripts_dir/launch-vm.sh" "$vm_dir"
exec "$scripts_dir/launch-vm.sh" --vm-dir "$vm_dir" --seed-iso "$vm_dir/seed.iso" "$@"
