# Example kaze-shell Plugins (Opt-In)

These reference Luau plugins are **not** installed or enabled by `scripts/apply.sh` so the default idle desktop stays at zero plugin overhead.

## Included Examples

- `quick-notes/`: Launcher provider (`/note`) that manages short notes persisted in plugin state.
- `arch-updates/`: Event-driven bar widget (click to check pending Arch updates via `checkupdates`; zero background polling).

## Installing an Example

Copy or symlink a plugin directory into `~/.local/share/kaze-shell/plugins/`:

```sh
mkdir -p ~/.local/share/kaze-shell/plugins
ln -s "$PWD/examples/plugins/quick-notes" ~/.local/share/kaze-shell/plugins/quick-notes
```

Then enable it via IPC:

```sh
kaze-shell msg plugins enable kaze-examples/quick-notes
```
