# Deployment, rollback and session units

## Preserve the uninstall baseline

- In [apply.sh](apply.sh), record managed destinations and move aside originals, including dangling symlinks,
  before installing files or seeding configs. Respect XDG overrides and paths containing spaces.
  Install managed configs, `lua/kaze`, `zsh/conf.d`, `bin/kaze-*`, and compiled binaries directly as regular
  files/directories via atomic copy rather than symlinking into the repository (keep only the internal
  `~/.config/foot/themes/kaze-shell` symlink when `XDG_CONFIG_HOME != ~/.config`).
- On reapply, carry forward the original backups and manifests; do not replace the uninstall baseline with managed files
  (including when transitioning from legacy symlinked installs).
  Generate `rollback.sh` in the new backup **before** publishing the `last-backup` pointer by atomic rename.
- Roll back dotfiles only from the current backup with the session stopped. Remove managed files and directories,
  and restore the original link or file, not its resolved contents. Keep system rollback opt-in and never auto-remove packages.
- Seed the [shell config](../config/kaze-shell/config.toml) and [MIME associations](../config/mimeapps.list) as editable copies;
  preserve managed copies on reapply. Also install the template copy under `$XDG_DATA_HOME/kaze-dots/config/kaze-shell/config.toml`
  for `kaze-doctor --diff` and `kaze-style`.
  Seed the Hyprland `user.lua` only if neither a file nor a link exists. Never include it in the removal manifest.
- Keep [Foot's theme include](../config/foot/foot.ini) valid before the first shell template pass,
  including with a non-default XDG config directory. Do not write theme output through a link into the repo.

## Packages and activation

- Source [packages.sh](packages.sh) from both installers. Install official Arch packages before AUR builds,
  and keep AUR helper/package failures non-fatal so core dotfile deployment is not blocked.
  The minimal font set includes the Noto CJK collection for on-demand native text rendering.
- [bootstrap.sh](bootstrap.sh) defaults to branch `main`, derives its HTTPS connectivity probe from the target repo origin (or `KAZE_NET_CHECK_URL`), and hands off to [install.sh](install.sh).
  [install.sh](install.sh) defaults to `--profile full` and `--dm kaze` (native `kaze-shell greeter` via `greetd`
  + `kaze-pam-helper` + minimal Hyprland config + public `greeter-sync` cache + idempotent `pam_gnome_keyring.so`
  lines in `/etc/pam.d/greetd` when installed), builds `kaze-shell`, `kaze-dmenu`
  and `kaze-pam-helper` automatically when missing or outdated (only requesting `rust` when `cargo`/`rustup`
  is absent), runs `kaze-tune --apply` dynamically when `--tune` is active (default when packages and system setup
  run; opt-out via `--no-tune`, plus opt-in `--optimize-mirrors`), and records system-level greeter, PAM, tuning and
  mirror artifacts in `system-changes.env` for `rollback.sh --system`.
  Pass `--fast` (alias `--quick`) to skip packages/`sudo`/system setup, preserve existing saved profile/style when omitted, incrementally rebuild `kaze-shell` when changed, apply dotfiles and refresh user `fc-cache`. By default (unless `--reboot` or `--no-reload` is passed), `install.sh` hot-reloads an active user `kaze-shell.service` and Hyprland session when a live user bus / `HYPRLAND_INSTANCE_SIGNATURE` is present.
  Keep install status and actionable errors on the terminal; do not create install log files.
- [apply.sh](apply.sh) installs already-built release binaries (`kaze-shell`, `kaze-dmenu`, `kaze-pam-helper`) directly into `~/.local/bin` via atomic copy if present; it is not a Rust build step. When `gnome-keyring-daemon` is installed, it also deploys [org.freedesktop.secrets.service](../config/dbus-1/services/org.freedesktop.secrets.service) into `$XDG_DATA_HOME/dbus-1/services/` so D-Bus activates `gnome-keyring-daemon.service` cleanly without duplicate daemon races.
- Put session dependencies in [kaze-session.target](../config/systemd/user/kaze-session.target).
  Preserve `DefaultDependencies=no`: wanted services start **after** the target, not before it.
- Follow [kaze-shell.service](../config/systemd/user/kaze-shell.service) for session-bound services:
  `PartOf=` propagates stops; `Requisite=` rejects starts without the target; `After=` orders startup.
  Use `EnvironmentFile=` to read the environment prepared by the [session helper](../lua/kaze/session.lua).
- Installing a unit does not enable it. Keep [the recorder](../config/systemd/user/kaze-record.service) on demand, outside the target's startup wants.

## Verify from the repository root

Run the [Bash and ShellCheck gates](../AGENTS.md#local-verification) and compare both installers' plans without applying:

```sh
for p in minimal full; do
  scripts/install-packages.sh --profile "$p" --dry-run
  scripts/install.sh --profile "$p" --dry-run
done
```

Exercise apply → reapply → generated rollback in a disposable home with private XDG directories and no live user bus.
Check that stale rollback is refused, original symlinks are restored and the user override survives.

## Fast dev scripts (disposable `/tmp` state only)

| Script | Command | Notes |
| --- | --- | --- |
| [dev-nested.sh](dev-nested.sh) | `scripts/dev-nested.sh [--headless] [--watch] [--preset P] [--mode M]` | Isolated nested Hyprland + `dbus-run-session`; never touches host session |
| [dev-vm-warm.sh](dev-vm-warm.sh) | `scripts/dev-vm-warm.sh up\|push\|shot\|msg\|down` | Single CoW overlay `/tmp/kaze-warm-vm`; dev only, never for T0 reports |
