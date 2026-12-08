# Verification boundaries

## Gate 1: headless

- Run the [root static and unit commands](../AGENTS.md#local-verification) before deployment.
  Register new Lua suites in [run.lua](run.lua); placing a file under `integration/` does not execute it.
- Use a disposable home, XDG dirs and stubbed commands for compositor, package and service operations.
  Keep Lua tests independent of the operator's display, user bus and installed dotfiles.
  `lua tests/run.lua` also runs [VM planner unit tests](unit/vm.lua) and [stubbed VM CLI integration tests](integration/vm.lua)
  (using `KAZE_VM_KVM_PATH` / `KAZE_VM_CAPS_FILE` seams plus plain-ASCII, zero-comment and lightweight-stack audits).
- Test sampler classification and thresholds with [synthetic process data](vm/test_idle_sampler.py).
  A passing sampler unit test is not an idle measurement.
- Run `python3 -B tests/check_kds_chrome.py` for the [KDS chrome guard](check_kds_chrome.py).
  It enforces zero forbidden Noctalia/Tabler paths or references, `SURFACE_SHADOW_BLUR = 0.0`, plain ASCII, and zero comments in `kaze-shell/crates/**/*.rs`.

## Arch KVM: guest only

- Launch [the shell verifier](vm/verify-kaze-shell.sh) from the repository root, not from inside the guest.
  After Rust edits, rebuild with `(cd kaze-shell && cargo build --release --frozen)`; the verifier reuses an existing executable.
- Use [common.sh](vm/common.sh): `require_vm_off` before creating a disposable qcow2 CoW overlay with `make_overlay`.
  Boot **only** the overlay with its own EFI variables. Never boot, stage into, or commit changes to the backing image.
- Keep the [launcher's Intel iGPU pinning](../scripts/launch-vm.sh) for comparable 1920×1080 samples.
  Staging masks `systemd-time-wait-sync.service` only in the overlay so the <20s SSH gate does not depend on an external NTP reply.
  On success, failure or interrupt, power off the guest and wait for its PID to exit before discarding the overlay.
- Let `wait_session` establish readiness. Run the [T0 sampler](vm/idle_sampler.py) on cold idle **before** interactive probes.
  Check PSS, CPU, context switches and early portals (processes **and** boot journal); never activate a portal to test for it.
- `--samples 0` skips the cold resource sample, not the functional checks. Don't report T0 budgets from that run.
- The default verifier runs Gates 1–7: cold T0, diagnostics/GPU active check, 20x CC + 10x Launcher animation zero-idle check, wallpaper/toast/OSD/DND/dock/`kaze-share`, panel/settings/restart smoke, GPU/SHM hot-reload + malformed config + 10x hotplug/5x reload stress, and in-process `ext_session_lock_v1` QMP unlock (using a throwaway PAM password on the overlay's `bench` account with `kaze-pam-helper` staged by `common.sh`) plus 10x overlay reclamation.
  `--screenshot PATH` exports desktop, Control Center, Launcher and Dock shots after Gate 7.
  Gate 4 checks the standalone notification and OSD bounds on the 1920x1080 guest output.
  Hotplug PSS compares retained memory after warmup, wallpaper decoding and animations drain. Missed CPU or PSS
  limits still fail the run; the verifier reports the values and continues independent probes.
  Run the stage-specific probes separately so they start in a clean guest session.
- Run `tests/vm/verify-kaze-shell.sh --stage 5L --screenshot PATH` for the cold
  sample and [wallpaper and theming probes](vm/stage_5l.py). The probe uses
  guest-only `grim` after the cold sample, samples below the Island bar, and exports its screenshots beside `PATH`.
- `--stage 5M --screenshot PATH` uses [QMP input](vm/stage_5m.sh) to exercise the real
  Settings window, atomic writes and PSS/memfd cleanup after closing it.
- `--stage 5N --screenshot PATH` runs [plugin fault isolation and mock greetd](vm/stage_5n.py)
  inside the overlay, drives the real greeter via QMP, and inspects the exported public assets.
- `--stage 5O --screenshot PATH` runs [compositor probes](vm/stage_5o.py) on Hyprland and
  nested Niri/Sway/Labwc/Mango plus the shared Scroll path (verifying compositor detection
  and Control Center panel opens without Setup Wizard hijack). The preview probe keeps the
  colored window off-center to rule out bleed-through, checks for exported preview pixels
  inside the Switcher card, and verifies bounded PSS and `memfd` cleanup.
- Repeat the cold gate with `--wallpaper` for the 80 MiB shell limit. It stages a 1920×1080
  wallpaper fixture into `[wallpaper.default]` before boot and checks `kaze-wallpaper` surface
  residency only after the cold sample (default `config.toml` also enables wallpaper and uses the 80 MiB limit).

## Fast UI dev loop (not for T0 budgets)

| Tier | Command | Purpose |
| --- | --- | --- |
| Nested | `scripts/dev-nested.sh [--headless]` | Isolated nested Hyprland for live blur, springs & `grim` |
| Warm VM | `scripts/dev-vm-warm.sh up\|push\|msg\|shot\|down` | Keep 1 disposable CoW overlay warm for ~2s binary pushes |

## Live KVM multi-OS VM verification (verify-kaze-vm.sh)

- Run [the multi-OS VM verifier](vm/verify-kaze-vm.sh) from the repository root on a KVM-capable host (never runs in CI).
  Report Gate 1 headless results separately from live KVM results, stating whether targets ran via live download or `--image-map` / `--microvm-fixture`.
- Supported flags: `--distros LIST` (default `alpine,debian`; subset of `alpine,arch,debian,ubuntu,fedora`),
  `--image-map DISTRO=PATH[,...]` (read-only CoW backing without mutating source images),
  `--microvm-fixture KERNEL,INITRD[,CMDLINE]`, `--iterations N`, `--timeout SEC`, `--json` and `--out PATH`.
- Isolation: stages all XDG cache/data/config/runtime dirs inside `/tmp/kaze-vm-verify.XXXXXX` (`chmod 700`) and cleans up started VMs on `EXIT`/`INT`/`TERM`;
  never touches host `~/.cache/kaze`, `~/.local/share/kaze` or `shell-bench-vm` (port `22222`).
- Recorded metrics per target: `provision_cold_ms`, `provision_cached_ms`, `cold_boot_ssh_ms`, `warm_boot_ssh_ms`,
  guest `/etc/os-release` identity check, `base_disk_bytes`, `cow_disk_bytes_pre`, `cow_disk_bytes_post`,
  `host_qemu_rss_kib`, `host_qemu_pss_kib` (from `/proc/<pid>/smaps_rollup`), `host_stopped_procs = 0`,
  `host_stopped_pss_kib = 0` and clean `kaze-vm rm`. Uses strictly Bash + POSIX/coreutils + `bin/kaze-vm` + `/proc` + `stat`/`du`/`date`.

## Manual installer testing

Run [new-test-vm.sh](../scripts/new-test-vm.sh) from the host to open a fresh Arch guest using `arch-base.qcow2`, `seed.iso` and `bench_id_ed25519` from `${KAZE_VM_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/shell-bench-vm}` (private 25 GiB CoW disk, own EFI vars, `xorriso` cloud-init seed). Sign in as `bench`/`bench`, run `install` in Bash for bootstrap from `main`, and shut down before reopening or deleting its directory.

## Blind verification

- Exclude `tests/blind_all` from public guest staging.
- Drive the guest through public inputs; observe pixels, process state and protocol results rather than adding test hooks to the product.
- Keep QMP input on the private overlay socket, never the host desktop. Keep interactive probes separate from the cold boot sample.
- For product fixes, use the reported case ID, redacted symptom and screenshots, not the private cases or oracles.
  Keep random tokens and harness paths out of reports. A missing selected case or required screenshot is a failure, not a skip.
