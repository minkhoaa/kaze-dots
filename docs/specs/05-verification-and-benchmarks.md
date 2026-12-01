# Spec 05 — Verification, VM Testing & Benchmark Protocol

## 1. Environment Isolation Rules

All runtime testing, layout verification, screenshot capture, and RAM/CPU benchmarking MUST run exclusively inside an isolated Arch Linux KVM guest (`shell-bench-vm`):

- **VM Directory**: `$KAZE_VM_DIR` (default `~/.local/share/shell-bench-vm/`)
- **Disk**: [`common.sh`](../../tests/vm/common.sh) creates a disposable overlay backed by `arch-bench.qcow2` and copies the EFI vars. Never boot the backing image.
- **SSH**: `bench@127.0.0.1:22222` using `$KAZE_VM_DIR/bench_id_ed25519` (passwordless `sudo` inside VM only)
- **Display**: VirGL 3D GPU `-vga none -device virtio-vga-gl,xres=1920,yres=1080` (supports `--dual-monitor` with `max_outputs=2` via `scripts/launch-vm.sh` and low-latency secondary viewer via `scripts/watch-vm-monitor.sh`)
- **Host GPU Pinning**:
  - Headless automated tests: `-display egl-headless,rendernode=/dev/dri/renderD128`
  - Interactive GUI inspection: `__GLX_VENDOR_LIBRARY_NAME=mesa MESA_LOADER_DRIVER_OVERRIDE=iris` with `-display gtk,gl=on,zoom-to-fit=on`
- **Host Main Session**: NEVER touched, reloaded, or modified during development or verification.

## 2. Three-Tier Verification Gates

### Gate 1 — Local Static & Unit Tests
Run the [root static and Rust workspace gates](../../AGENTS.md#local-verification) before VM deployment or a commit.

What Gate 1 covers:
1. **Lua syntax (`luac -p`)**: every `.lua` file and `bin/kaze-*` executable → `0` errors.
2. **Lua unit & integration suite (`lua tests/run.lua`)**:
   - `fs` quoting/atomic writes, `hypr_user` profile + `user.lua` merge/fallback, `json` strict decode/encode, `toml_diff` `kaze-shell` config drift detection.
   - Native config invariants (`config/kaze-shell/config.toml` defaults, `foot.ini` `kaze-shell` theme include, `xdph.conf`, Zsh `conf.d` guards, ANSI-only `starship.toml` & `fastfetch/config.jsonc`, plus live `foot --check-config`, and `zsh -n` when installed).
   - `scripts/apply.sh` reapply & rollback with spaces in XDG paths, `kaze-shell` config edit preservation, and `hypr/user.lua` preservation.
   - `scripts/install.sh`, `scripts/install-packages.sh`, and `scripts/bootstrap.sh` dry-run checks, package manifest parity (`minimal` = 26 official + `ttf-rubik-vf` AUR, `full` = 50 official + `ttf-rubik-vf` AUR), `install-lib.sh` GPU/conflict/system-setup/DM/AUR stubs, no installer log files, root/sh guards, and rollback.
   - `kaze-keys`, `kaze-tui`, `kaze-style`, `kaze-footclient`, `kaze-session`, `kaze-doctor` (including `--diff`), and `kaze-display` (monitor/workspace parsers, hotplug guards, Present Workspace, 1080p Virtual Share).
3. **Python sampler & KDS chrome checks (`tests/vm/test_idle_sampler.py`, `tests/check_kds_chrome.py`)**: validates process classification, thread stability checks, budget attribution, and KDS chrome token compliance without requiring a running VM.
4. **Shell checks (`bash -n` / `shellcheck --severity=error`)**: verifies all scripts in `scripts/` and `tests/vm/`.
5. **Rust CI & workspace gates (`rust-shell` job in `.github/workflows/ci.yml`)**: runs `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --frozen -- -D warnings`, `cargo test --workspace --frozen`, and `cargo test -p kaze-ui --no-default-features --frozen` in parallel with `static-and-unit`.
6. **Fast local visual inspection**: render all component matrices with `cargo run --release -p kaze-cli --example ui_snap --frozen -- --out <dir> --mode both --preset all --scale 1.0` and inspect live compositor layer placement via `scripts/dev-nested.sh --headless --preset <island|zentui|swiss|ghost>`.

### Gate 2 — Clean VM Cold-Boot & Live Session Checks
Rebuild with `(cd kaze-shell && cargo build --release --frozen)` and use
[`tests/vm/verify-kaze-shell.sh`](../../tests/vm/verify-kaze-shell.sh) from the repository root.
It stages a minimal session without Noctalia in the disposable overlay, then requires
1920×1080, empty Hyprland config errors and a live shell bar on cold boot.
Use [the verification guide](../../tests/AGENTS.md#arch-kvm-guest-only) for the wallpaper,
Settings, plugins/greeter and compositor probes.

### Gate 3 — Performance & Resource Budgets (`tests/vm/idle_sampler.py`)
`verify-kaze-shell.sh` defaults to one cold boot (`--samples N` overrides; `--samples 0`
skips T0). At **T0** it waits for the shell bar and Foot socket, settles for 45s, and
samples for 60s **before** running interactive probes. Run once normally and again with
`--wallpaper` for the 1920×1080 image plus a resident test plugin.

`tests/vm/idle_sampler.py` partitions every same-UID process into:
- **Shell stack (`CORE` + `ON_DEMAND`)**: `kaze-shell.service`, `foot-server.service`, and on-demand `kaze-record.service` (`wf-recorder`).
- **Session services**: `dconf.service`, `kaze-fcitx5.service`, `xdg-desktop-portal*`, `at-spi-dbus-bus`, `gvfs-daemon`.
- **Outside budget (known)**: `Hyprland`, `start-hyprland`, `Xwayland`, `pipewire*`, `wireplumber`, `systemd`, `dbus-broker*`, `sshd*`.
- **Unclassified**: flagged explicitly so hidden workers are never silently dropped.

| Metric | Measurement Source | T0 Budget |
|---|---|---|
| **Daemon PSS** | `Pss:` from `/proc/<pid>/smaps_rollup` for `kaze-shell.service` | **≤65 MiB; ≤80 MiB with wallpaper** |
| **Shell + Session PSS** | Shell stack + passive session services | **≤95 MiB** |
| **Idle CPU** | Shell + session deltas of `utime+stime` over elapsed monotonic time | **≤0.20%** |
| **Context switches** | Shell + session per-thread deltas in `/proc/<pid>/task/*/status` | **≤5.0 CS/s** |
| **Early portals** | Live PIDs + current-boot user journal (`SD_MESSAGE_UNIT_STARTING`) without invoking portals | **0** |
| **Shell daemon threads** | Stable task IDs in `/proc/<pid>/task` | **≤7** |

Physical laptop lid-switch sensors and `/sys/class/backlight` hardware behavior remain hardware-only checks outside the VM.

## 3. VM Shutdown Discipline

Every automated VM script MUST power off the guest cleanly and confirm no test QEMU process remains:

```bash
ssh ... bench@127.0.0.1 "sudo poweroff" || true
# Wait until the test VM PID (vm.pid / shell-bench-vm) exits cleanly
```

Never leave a headless QEMU process holding a write lock on `arch-bench.qcow2`, and never signal unrelated host QEMU processes (such as Android Emulator).
