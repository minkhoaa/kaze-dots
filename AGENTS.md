# kaze-dots

kaze-dots deploys Arch Linux / CachyOS dotfiles for Hyprland. Its desktop shell is `kaze-shell`, a native Rust Wayland client.
The [session target](config/systemd/user/kaze-session.target) starts [kaze-shell.service](config/systemd/user/kaze-shell.service) to run `kaze-shell daemon`; do not start a second shell from compositor config.

## Global invariants

- Keep the idle desktop event-driven: no polling, new resident helpers or telemetry. Extend the shell instead of starting another daemon.
- Do not add Qt/QML, GTK, Electron, wgpu, Node or Python dependencies to implement shell features.
- Require zero early portals. Check passively; a client request can start the very service being measured.
- Enforce shell and shell+session PSS, idle CPU and context-switch limits from the [T0 sampler](tests/vm/idle_sampler.py).
  Use a cold 1920×1080 guest; neither RSS nor a post-interaction sample proves the idle budget.
- Never modify, reload, restart or kill the live host compositor or shell. Never use `pkill -f`.
- No host `sudo`, package changes or writes to `/etc` or `/usr`. Never apply to host dotfiles without an explicit request.
- Preserve user overrides on apply, reapply and rollback. Keep generated theme and display state separate from repository files.
- Install compiled binaries (`kaze-shell`, `kaze-dmenu`, `kaze-pam-helper`), CLI tools (`bin/kaze-*`), and managed configs directly as regular files/directories in `$HOME` and XDG directories; avoid unnecessary symlinks pointing back into git checkouts so runtime writes (such as `mimeapps.list`), shell edits (`~/.zshrc`), rebuilds, or branch switches never dirty a checkout or break `bootstrap.sh`.
- Do not write comments in code (inline, block or doc comments); only keep required interpreter shebangs.
- Do not use icons, emojis or decorative/non-ASCII symbols (Nerd Font glyphs, arrows, bullets or box-drawing characters) when writing code; use plain ASCII.

## Read by scope

Read the matching guide before editing; follow a second route only if the change crosses that boundary.

| Directory | Guide | When |
| --- | --- | --- |
| `kaze-shell/`, `config/kaze-shell/` | [Rust shell](kaze-shell/AGENTS.md) | Daemon, IPC, rendering or shell config contracts |
| `hypr/`, `templates/` | [Hyprland](hypr/AGENTS.md) | Compositor hooks, reload order, overrides or layer rules |
| `lua/`, `bin/` | [Lua and CLIs](lua/AGENTS.md) | Display planning, pickers or session lifecycle |
| `scripts/`, `config/` | [Deployment](scripts/AGENTS.md) | Installed files, packages, backups or user units |
| `tests/`, `scripts/launch-vm.sh` | [Verification](tests/AGENTS.md) | Fixtures, guest isolation or resource measurements |

## Local verification

Run Gate 1 from the repository root before a commit or VM deployment. Parse one file per invocation:

```sh
find lua hypr bin tests -type f \( -name '*.lua' -o -path 'bin/kaze-*' \) -print0 | xargs -0 -r -n1 luac -p
lua tests/run.lua
python3 -B -m unittest tests/vm/test_idle_sampler.py
find scripts tests/vm kaze-shell/scripts -type f -name '*.sh' -print0 | xargs -0 -r -n1 bash -n
shellcheck --severity=error scripts/*.sh tests/vm/*.sh kaze-shell/scripts/*.sh
```

On pull requests and pushes to `main` or `kaze-shell`, [CI](.github/workflows/ci.yml) runs `static-and-unit`
(Lua syntax/tests, sampler tests, KDS chrome guard, Bash checks, ShellCheck and installer dry-runs) in parallel with
`rust-shell` (`cargo fmt`, `cargo clippy`, workspace tests and display-free `kaze-ui` tests). ShellCheck warnings are advisory; errors are not.

For Rust changes, run the workspace gates locally; VM tests do not run in CI:

```sh
(cd kaze-shell && cargo fmt --all -- --check)
(cd kaze-shell && cargo clippy --workspace --all-targets --frozen -- -D warnings)
(cd kaze-shell && cargo test --workspace --frozen)
(cd kaze-shell && cargo test -p kaze-ui --frozen)
```

For runtime, UI or resource changes, run `tests/vm/verify-kaze-shell.sh` from the repository root.
Use only the disposable Arch KVM overlay described in the [verification guide](tests/AGENTS.md).
Report the checks run, any failures and any unmeasured budgets separately.

### Fast config switching for testing

Support fast switching between `reskin`, `legacy-noctalia`, and local checkouts via the Zsh helpers in [zshrc](config/zsh/zshrc):

- `kaze-switch-reskin`: switches to branch `reskin` in mirror dir `$HOME/kaze-dots-reskin` (`--profile full --style omarchy-rail --fast --no-reload`), stops `kaze-noctalia.service`, restarts `kaze-shell.service`, and reloads Hyprland.
- `kaze-switch-legacy`: switches to branch `legacy-noctalia` in mirror dir `$HOME/kaze-dots-legacy` (`--profile full --style omarchy-rail --yes`), stops `kaze-shell.service`, restarts `kaze-noctalia.service`, and reloads Hyprland.
- `kaze-fast-install [repo]`: runs `scripts/install.sh --fast` from the given checkout (defaulting to `$PWD`, `$HOME/Projects/kaze-dots`, or `$HOME/kaze-dots-reskin`).

Rules when testing or editing deployment/shell switch flows:
- Install the binary suite (`kaze-shell`, `kaze-dmenu`, `kaze-pam-helper`, `bin/kaze-*`) and managed dotfiles directly as regular files via atomic copy in [apply.sh](scripts/apply.sh), not symlinks back into git checkouts (only keep the internal `~/.config/foot/themes/kaze-shell` symlink when `XDG_CONFIG_HOME != ~/.config`).
- Prevent `bootstrap.sh: target '...' has uncommitted local changes; commit/stash or pick another --dir.` by avoiding repo-pointing symlinks, auto-cleaning only the dedicated default mirror dirs (`$HOME/kaze-dots-reskin`, `$HOME/kaze-dots-legacy`; never `$HOME/Projects/kaze-dots` or an explicit `--dir`), materializing write-through symlinks after legacy switches, and keeping the switch helpers available in `~/.zshrc`.
- Verify `zsh -n config/zsh/zshrc` and sandboxed apply/reapply/rollback/switch tests whenever changing installer, apply, or Zsh switch logic; never execute host switch/reload helpers unless the user explicitly asks to apply or switch on the live host.

## Maintaining the guides

When a contract or check changes, update the relevant scoped guide and verify its pointers against the implementation.
Keep this hub limited to shared rules, verification entry points and routing; link to manifests and tests instead of copying their contents.
