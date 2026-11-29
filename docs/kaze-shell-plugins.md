# Kaze Shell plugins (API v1)

Install a directory with `plugin.toml` and its single `.luau` entry. `kaze-shell plugin install PATH` copies the files; edit the deployed files under `$XDG_STATE_HOME/kaze/plugins/ID/` for hot reload. For Git, use `kaze-shell plugin install URL --rev TAG_OR_COMMIT`. Installation does not execute the plugin. `kaze-shell plugin reload ID` waits for the daemon to apply the new snapshot. `kaze-shell plugin list --json` and `kaze-shell inspect` report each plugin's manifest `extension_points` and `source_revision` (a content hash, not the manifest version).

```toml
id = "samples"
version = "1.0.0"
api_version = 1
entry = "main.luau"
extension_points = ["bar_widget", "launcher_provider", "background_service"]
prefix = "/samples"
permissions = []
```

```lua
local label = "Sample"
return {
    bar_widget = function() return { text=label, icon="calendar", color="#7aa2f7", action="reset" } end,
    launcher_provider = function(query)
        return {{ text=query, tooltip="Set the bar label", action="label" }}
    end,
    on_action = function(action, args)
        if action == "label" then label = args[1] end
        if action == "reset" then label = "Sample" end
    end,
    background_service = function(event)
        if event == "start" then kaze.after("next", 30000) end
    end,
}
```

`bar_widget`, `desktop_widget`, `panel` and `cc_shortcut` accept a card or a function returning a card. The bar auto-places cards; use `plugin:ID` in a slot list to position one explicitly. A card can include `text`, `icon`, `color`, `tooltip` and `action`. Launcher results also accept `title` or `label` if `text` is absent or empty. `background_service` receives `start` and timer names; `on_action` receives `timer:NAME` and `bar_scroll` events. Capabilities and mutable state are private to each plugin. `plugin disable ID` removes the views, cancels timers and revokes grants.

By default, `plugin enable ID` gives no privileges. `--grant ipc,http,exec,fs_state` grants only the listed, manifest-declared permissions. Treat `exec` as permission to run trusted code under your UID. With `ipc`, plugins can ask for `cc-toggle`, `volume-mute`, `mic-mute`, `wallpaper-next` or `theme-mode-toggle`. `http(URL)` performs a bounded GET; `exec(PROGRAM, ARGS)` launches an argv without a shell. Responses arrive via `on_action("http"|"exec", {response})`. `state_get(KEY)` and `state_set(KEY, VALUE)` store small strings for that plugin. Offline mode denies both HTTP and exec.

The runtime accepts Luau source, not precompiled bytecode. Its 16 MiB allocator and interrupt/fuel guard are enforced independently for each VM; there is no filesystem import, coroutine, slow native string library, or direct access to the UI thread.
