# Lua helpers and CLI entry points

## Planning and side effects

- Use stock Lua and the standard library. Keep [CLI entry points](../bin/) usable both from the checkout
  and from an installed link or copy: resolve sibling modules, then fall back to the XDG data directory.
- Keep the [display planner](kaze/display.lua) and [system/network tuner](kaze/tune.lua) free of I/O. Pass snapshots and prior state;
  return a plan (including clamshell `--lid-closed`/`--lid-opened` evacuation + sole-display lock guard and per-EDID topology signatures).
  Run compositor queries, locks, notifications, scale/DPI (`xrdb -merge`) sync and named profile lifecycle (`profile list|save|apply|rm`) in [kaze-display](../bin/kaze-display),
  and hardware/network probing plus transactional sysctl/udev/NM commits in [kaze-tune](../bin/kaze-tune).
- Keep [projects.lua](kaze/projects.lua) pure and idempotent: focus existing `name:<repo>` workspaces unless `--new` is passed,
  support `shell|nvim|split|tabbed` modes, `--list [--json]`, `--workspace [DIR]`, and deduplicated `--snapshot-save`/`--snapshot-restore` in [kaze-project](../bin/kaze-project);
  keep [kaze-keys](../bin/kaze-keys) supporting `--list`, `--json`, `--group`, `--search`, and live Hyprland `--exec`/`--print`/`--copy`;
  keep [kaze-style](../bin/kaze-style) supporting `--json` (`--current`/`--list`/`--themes`) and `--next`/`--prev` preset cycling;
  and keep [kaze-record](../bin/kaze-record) supporting `--countdown <N>` with Dynamic Island ticks.
- Keep [mirror ranking](kaze/mirror.lua) and [kaze-mirror](../bin/kaze-mirror) free of hardcoded probe caps,
  fixed egress IPs or static `ParallelDownloads` grids: scale stream counts, byte caps, canonical workloads and
  benchmark candidates from measured link throughput, CPU cores and available storage space.
- Keep the [VM planner](kaze/vm.lua) free of I/O (`no io.*`, `os.execute`, `os.getenv` or `os.time`), and keep it Lua 5.4/5.5 compatible:
  pass environment snapshots, host capabilities, timestamps and used ports explicitly; return deterministic paths,
  NoCloud `cidata` seeds, validated localhost TCP port forwards (`vm.parse_port_forward`, `1024..65535` with conflict checks),
  snapshot name checks (`vm.validate_snapshot_name`), and fast-boot QEMU/KVM plans (`q35` `bios-fast`/`uefi`, `microvm`, `romfile=` PXE bypass,
  `discard=unmap`/`detect-zeroes=unmap`, `9p` shares). Run image fetch/checksum/conversion, `xorriso`/`mkfs.vfat` seed creation,
  `flock --close` lock hierarchy (per-VM -> image cache -> port allocation), PID-verified QMP/SSH shutdown, repeatable `--forward <host>:<guest>`,
  offline qcow2 `snapshot` (`save`/`restore`/`list`/`rm`), ephemeral `sandbox [distro]` auto-cleanup, `popups.run_dmenu`
  selection, Foot window helpers (`ssh-window`, `up-window`, `doctor-window`), `--notify`, and event-driven `kaze-shell msg vm-status` sync in [kaze-vm](../bin/kaze-vm).
- Keep [kaze-doctor](../bin/kaze-doctor) `--resources [--json]` strictly passive (reading `/proc/<pid>/smaps_rollup` PSS, threads, and `/proc/<pid>/status` portal names against the `65 MiB` shell / `95 MiB` session / `7` threads budgets without issuing D-Bus portal queries).
- Release the menu lock before taking the display mutation lock. Waiting for input must not block disconnect recovery.
- Tie external-only auto-revert to the staged generation so an old timeout cannot undo a newer layout.
- Use [kaze.fs](kaze/fs.lua): `fs.private_runtime_dir` for session state, `fs.write_atomic` for replacement,
  `fs.shell_quote` for shell arguments. Quote values embedded in generated Lua as Lua strings instead.

## Shell and session integration

- Send picker entries through [`kaze.popups.run_dmenu`](kaze/popups.lua) to `kaze-shell dmenu` on stdin;
  never interpolate a label into a shell command. Resolve the selected label against the offered entries.
- Distinguish an empty selection from `nil, err`; for timed prompts check the timeout return as well.
  Cancellation must not apply the default action of a destructive menu.
- [`kaze-capture`](../bin/kaze-capture) forwards to `kaze-shell capture` on `PATH`, falling back to
  a sibling binary. It needs no installed Lua modules and inherits the IPC environment. No arguments
  opens region capture; `--annotate FILE` opens the editor in the same daemon.
- Publish display and recorder changes when they occur (e.g. `kaze-shell msg display-status idle`), not from a watcher.
  Restore presentation bars on the recorded outputs; do not change the `kaze-share` bar's visibility.
  Acquire DND before presenting; keep its original state across workspace changes and only release DND the display operation owns.
  `stop-present` waits for the display mutation lock so it can read the saved DND baseline.
  Bare `present` uses the active workspace without waiting for a picker; `switch-present` and the
  display menu offer a picker. Presentation can use a sole output in place or target a headless
  output other than `kaze-share`; don't open an automatic hotplug menu for headless outputs.
- Keep session ownership checks in [kaze.session](kaze/session.lua): a stale compositor must not stop
  another session's target or clear its activation environment. Lock via `kaze-shell msg lock` before the logind fallback.

## Verify

- Run the [per-file `luac -p` check](../AGENTS.md#local-verification) from the root; extensionless CLIs count too.
- Run `lua tests/run.lua` from the root. Test planner changes with supplied monitor/workspace data;
  stub the shell and compositor commands for CLI side effects.
  This includes [the VM planner tests](../tests/unit/vm.lua) and [stubbed VM CLI tests](../tests/integration/vm.lua)
  using `KAZE_VM_KVM_PATH` / `KAZE_VM_CAPS_FILE` and stubbed host binaries.
- Assert stdout and exit status separately: several callers consume the selection or path, not a human-readable message.
