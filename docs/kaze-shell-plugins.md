# Kaze Shell plugins (`plugin_api = 60`)

Plugins are opt-in Luau packages installed under `~/.local/share/kaze-shell/plugins/<name>/` containing a `plugin.toml` manifest and one or more `.luau` entry scripts. Ready-to-use reference plugins live in [examples/plugins/](../examples/plugins/) (`quick-notes` and `arch-updates`); `scripts/apply.sh` does not auto-install or enable them so the default idle desktop stays at zero plugin overhead.

## Manifest example (`plugin.toml`)

```toml
id = "kaze-examples/quick-notes"
name = "Quick Notes"
version = "0.1.0"
plugin_api = 60
author = "kaze-examples"
license = "MIT"
icon = "file-text"
description = "Scratchpad notes accessible from the launcher via /note"

[[launcher_provider]]
id = "notes"
entry = "main.luau"
prefix = "/note"
glyph = "file-text"
include_in_global_search = false
```

Supported entry table kinds: `[[widget]]`, `[[panel]]`, `[[shortcut]]`, `[[desktop_widget]]`, `[[launcher_provider]]`, `[[service]]`, and `[[layer]]`.

## Managing plugins via IPC

```sh
kaze-shell msg plugins list
kaze-shell msg plugins enable kaze-examples/quick-notes
kaze-shell msg plugins disable kaze-examples/quick-notes
kaze-shell msg plugins reload
```

## Runtime sandbox

- Luau source is evaluated inside an isolated VM with bounded memory and interrupt/fuel guards, with no direct UI-thread access.
- Plugins can persist per-plugin state (`kaze.state.get`/`set`), copy clipboard text (`kaze.clipboard.copy`), and invoke argv commands without a shell (`kaze.exec({ ... }, cb)`).
- Validate any local plugin directory cleanly with `kaze-scripting`'s `plugin_lint` (covered automatically for `examples/plugins/` by `cargo test -p kaze-scripting`).
