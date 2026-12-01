# Verification boundaries

## Gate 1: headless

- Run the [root static and unit commands](../AGENTS.md#local-verification) before deployment.
  Register new Lua suites in [run.lua](run.lua); placing a file under `integration/` does not execute it.
- Use a disposable home, XDG dirs and stubbed commands for compositor, package and service operations.
  Keep Lua tests independent of the operator's display, user bus and installed dotfiles.
- Test sampler classification and thresholds with [synthetic process data](vm/test_idle_sampler.py).
  A passing sampler unit test is not an idle measurement.
- Run `python3 -B tests/check_kds_chrome.py` for the [KDS chrome guard](check_kds_chrome.py).
  Keep exceptions scoped by function and count for source imagery, asset decoding and data colors.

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
- The default verifier runs the Hyprland stress/lock regression. It uses QMP and a throwaway
  PAM password on the overlay's `bench` account to unlock the surviving lock worker.
  `--screenshot PATH` exports preset, Island and Dock shots and the overlay gallery from Gates 5–8.
  After `cargo build -p kaze-ui --release --example kds_gallery --frozen`, add `--kds-gallery`
  to capture the standalone control gallery in four presets, two theme modes and four output scales.
  Gate 4 checks the standalone notification and OSD bounds on the 1920x1080 guest output.
  Gallery fixtures use English. The dmenu probe exercises app-supplied Unicode, and the Launcher probe
  checks that the removed emoji provider returns no results.
  Hotplug PSS compares retained memory after wallpaper decoding and animations drain. Missed CPU or PSS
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
  nested Niri/Sway/Labwc/Mango; it also exercises the shared Scroll path, mock Umbriel IPC
  and [mock dwl tag activation](vm/dwl_fixture.py). The preview probe keeps the colored window off-center
  to rule out bleed-through and checks for the source color with and without the Switcher's hover tint.
- Repeat the cold gate with `--wallpaper` for the 80 MiB shell limit. It stages a 1920×1080
  image plus one enabled test plugin before boot; check residency only after the cold sample.

## Fast UI dev loop (not for T0 budgets)

| Tier | Command | Purpose |
| --- | --- | --- |
| CPU PNGs | `(cd kaze-shell && cargo run --release -p kaze-cli --example ui_snap --frozen)` | Render all `SurfaceSpec` fixtures to `/tmp/kaze-snap` (0 VM) |
| Nested | `scripts/dev-nested.sh [--headless]` | Isolated nested Hyprland for live blur, springs & `grim` |
| Warm VM | `scripts/dev-vm-warm.sh up\|push\|msg\|shot\|down` | Keep 1 disposable CoW overlay warm for ~2s binary pushes |

## Manual installer testing

Run [new-test-vm.sh](../scripts/new-test-vm.sh) from the host to open a fresh Arch guest using `arch-base.qcow2`, `seed.iso` and `bench_id_ed25519` from `${KAZE_VM_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/shell-bench-vm}` (private 25 GiB CoW disk, own EFI vars, `xorriso` cloud-init seed). Sign in as `bench`/`bench`, run `install` in Bash for bootstrap from `main`, and shut down before reopening or deleting its directory.

## Blind verification

- Exclude `tests/blind_all` from public guest staging.
- Drive the guest through public inputs; observe pixels, process state and protocol results rather than adding test hooks to the product.
- Keep QMP input on the private overlay socket, never the host desktop. Keep interactive probes separate from the cold boot sample.
- For product fixes, use the reported case ID, redacted symptom and screenshots, not the private cases or oracles.
  Keep random tokens and harness paths out of reports. A missing selected case or required screenshot is a failure, not a skip.
