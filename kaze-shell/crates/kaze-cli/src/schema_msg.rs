use crate::schema::{Command, Positional};

pub fn msg_command() -> Command {
    let entries = [
        ("annotate", "Annotate a screenshot", "path"),
        ("bar-auto-hide-set", "Set bar auto-hide behavior", "state"),
        (
            "bar-hide",
            "Hide one or all bars and release their layout gaps",
            "bar-name",
        ),
        ("bar-layer-set", "Set bar layer", "layer"),
        (
            "bar-reserve-toggle",
            "Toggle bar space reservation",
            "bar-name",
        ),
        ("bar-show", "Show one or all bars", "bar-name"),
        ("bar-toggle", "Toggle bar visibility", "bar-name"),
        ("bluetooth-disable", "Disable Bluetooth", ""),
        ("bluetooth-enable", "Enable Bluetooth", ""),
        ("bluetooth-status", "Print Bluetooth state", ""),
        ("bluetooth-toggle", "Toggle Bluetooth", ""),
        ("brightness-down", "Decrease brightness", "target"),
        (
            "brightness-list-backlight-devices",
            "List backlight devices",
            "",
        ),
        ("brightness-osd", "Show brightness OSD", "value"),
        ("brightness-set", "Set brightness", "target"),
        ("brightness-up", "Increase brightness", "target"),
        ("caffeine-disable", "Disable caffeine mode", ""),
        ("caffeine-enable", "Enable caffeine mode", ""),
        ("caffeine-toggle", "Toggle caffeine mode", ""),
        ("clipboard-clear", "Clear clipboard history", ""),
        ("clipboard-copy", "Copy text to clipboard", "text"),
        ("clipboard-text", "Get clipboard text", ""),
        ("color-pick", "Pick a color from the screen", ""),
        ("color-scheme-get", "Print active color scheme: <source> <name> (source is builtin, wallpaper, community, or custom)", ""),
        ("color-scheme-set", "Set palette source and selection in settings.toml", ""),
        ("config-get", "Get a config value", "path"),
        ("config-set", "Set a config value", "path"),
        ("config-reload", "Reload the config file", ""),
        ("desktop-widgets-edit", "Edit desktop widgets", ""),
        ("desktop-widgets-exit", "Exit desktop widget editing", ""),
        ("desktop-widgets-hide", "Hide desktop widgets", ""),
        ("desktop-widgets-show", "Show desktop widgets", ""),
        ("desktop-widgets-toggle", "Toggle desktop widgets", ""),
        (
            "desktop-widgets-toggle-edit",
            "Toggle desktop widget editing",
            "",
        ),
        ("dock-hide", "Hide the dock (persists override)", ""),
        ("dock-reload", "Reload dock configuration", ""),
        ("dock-show", "Show the dock (persists override)", ""),
        (
            "dock-toggle",
            "Toggle dock visibility (persists override)",
            "",
        ),
        ("dpms-off", "Turn monitors off", ""),
        ("dpms-on", "Turn monitors on", ""),
        ("effects-profile-set", "Set effects profile", "kind"),
        ("greeter-sync", "Synchronize greeter theme", ""),
        ("keyboard-backlight-down", "Decrease keyboard backlight", ""),
        (
            "keyboard-backlight-osd",
            "Show keyboard backlight OSD",
            "value",
        ),
        ("keyboard-backlight-set", "Set keyboard backlight", "value"),
        ("keyboard-backlight-toggle", "Toggle keyboard backlight", ""),
        ("keyboard-backlight-up", "Increase keyboard backlight", ""),
        ("keyboard-layout-cycle", "Cycle keyboard layout", ""),
        ("lockscreen-widgets-edit", "Edit lockscreen widgets", ""),
        (
            "lockscreen-widgets-exit",
            "Exit lockscreen widget editing",
            "",
        ),
        (
            "lockscreen-widgets-toggle-edit",
            "Toggle lockscreen widget editing",
            "",
        ),
        ("log-level-set", "Set log level", "level"),
        ("log-level-status", "Print log level", ""),
        ("media", "Control active media playback", "action"),
        ("mic-mute", "Toggle microphone mute", ""),
        ("mic-volume-down", "Decrease microphone volume", "step"),
        ("mic-volume-osd", "Show microphone volume OSD", "value"),
        ("mic-volume-set", "Set microphone volume", "value"),
        ("mic-volume-up", "Increase microphone volume", "step"),
        ("network-toggle", "Toggle network", ""),
        ("nightlight-disable", "Disable nightlight", ""),
        ("nightlight-enable", "Enable nightlight", ""),
        ("nightlight-force-toggle", "Toggle forced nightlight", ""),
        (
            "nightlight-temperature-clear",
            "Clear nightlight temperature override",
            "",
        ),
        (
            "nightlight-temperature-set",
            "Set nightlight temperature",
            "kelvin",
        ),
        ("nightlight-toggle", "Toggle nightlight", ""),
        (
            "notification-clear-active",
            "Clear active notifications",
            "",
        ),
        (
            "notification-clear-history",
            "Clear notification history",
            "",
        ),
        ("notification-dnd-set", "Set do-not-disturb state", "state"),
        ("notification-dnd-status", "Print do-not-disturb state", ""),
        ("notification-dnd-toggle", "Toggle do-not-disturb", ""),
        (
            "notification-invoke-latest",
            "Invoke latest notification",
            "",
        ),
        ("notification-show", "Show a notification", "summary"),
        ("osd-disable", "Disable OSD popups", ""),
        ("osd-enable", "Enable OSD popups", ""),
        ("osd-show", "Show a custom OSD popup", "icon"),
        ("osd-toggle", "Toggle OSD popups", ""),
        ("panel-close", "Close a panel", "id"),
        ("panel-open", "Open a panel", "id"),
        ("panel-toggle", "Toggle a panel", "id"),
        ("plugin", "Send an event to a plugin", "author/plugin:entry"),
        ("plugins", "Manage installed plugins", ""),
        ("power-cycle", "Cycle power profile", "direction"),
        ("power-set", "Set power profile", "profile"),
        ("screenshot-annotate", "Take and annotate a screenshot", ""),
        (
            "screenshot-fullscreen",
            "Take a fullscreen screenshot",
            "target",
        ),
        ("screenshot-region", "Take a region screenshot", ""),
        ("screenshot-window", "Take a window screenshot", ""),
        ("session", "Run a built-in session action", "action"),
        ("settings-close", "Close the settings window", ""),
        ("settings-open", "Open settings", "context"),
        ("settings-open-plugin", "Open plugin settings", "plugin-id"),
        ("settings-open-widget", "Open widget settings", "bar-name"),
        ("settings-toggle", "Toggle settings", "context"),
        ("status", "Print current state as JSON", ""),
        ("taskbar-cycle", "Cycle taskbar", "direction"),
        ("templates-apply", "Apply templates", ""),
        ("theme-mode-get", "Get theme mode", ""),
        ("theme-mode-set", "Set theme mode", "mode"),
        ("theme-mode-toggle", "Toggle theme mode", ""),
        ("volume-down", "Decrease speaker volume", "step"),
        ("volume-mute", "Toggle speaker mute", ""),
        ("volume-osd", "Show speaker volume OSD", "value"),
        ("volume-set", "Set speaker volume", "value"),
        ("volume-up", "Increase speaker volume", "step"),
        ("wallpaper-get", "Get wallpaper", "connector"),
        ("wallpaper-next", "Show next wallpaper", "connector"),
        ("wallpaper-previous", "Show previous wallpaper", "connector"),
        ("wallpaper-random", "Set random wallpaper", "connector"),
        ("wallpaper-set", "Set wallpaper", "connector"),
        ("wifi-disable", "Disable Wi-Fi", ""),
        ("wifi-enable", "Enable Wi-Fi", ""),
        ("wifi-status", "Print Wi-Fi state", ""),
        ("wifi-toggle", "Toggle Wi-Fi", ""),
        ("window-switcher", "Control the window switcher", "action"),
        ("workspace-alert-add", "Add workspace alert", "workspace"),
        (
            "workspace-alert-add-window",
            "Add window to workspace alert",
            "window-id",
        ),
        (
            "workspace-alert-clear",
            "Clear workspace alert",
            "workspace",
        ),
        (
            "workspace-alert-clear-all",
            "Clear all workspace alerts",
            "",
        ),
        ("workspace-alert-status", "Print workspace alerts", ""),
        ("workspace-switch", "Switch workspace", "direction"),
    ];
    let screenshot_flags = [
        "save-to-file",
        "no-save-to-file",
        "copy-to-clipboard",
        "no-copy-to-clipboard",
        "pipe-to-command",
        "no-pipe-to-command",
        "freeze-screen",
        "no-freeze-screen",
        "confirm-region",
        "no-confirm-region",
        "remember-last-region",
        "no-remember-last-region",
        "show-cursor",
        "no-show-cursor",
        "annotate",
        "no-annotate",
        "skip-annotate-on-copy-save",
        "no-skip-annotate-on-copy-save",
        "close-on-copy",
        "no-close-on-copy",
        "close-on-save",
        "no-close-on-save",
        "copy-on-close",
        "no-copy-on-close",
        "append-mode-suffix",
        "no-append-mode-suffix",
    ];
    let subcommands = entries
        .into_iter()
        .map(|(name, summary, positional)| {
            let flags = if name.starts_with("screenshot-") || name == "annotate" {
                screenshot_flags
                    .iter()
                    .map(|name| crate::schema::Flag {
                        long_name: match *name {
                            "save-to-file" => "--save-to-file",
                            "no-save-to-file" => "--no-save-to-file",
                            "copy-to-clipboard" => "--copy-to-clipboard",
                            "no-copy-to-clipboard" => "--no-copy-to-clipboard",
                            "pipe-to-command" => "--pipe-to-command",
                            "no-pipe-to-command" => "--no-pipe-to-command",
                            "freeze-screen" => "--freeze-screen",
                            "no-freeze-screen" => "--no-freeze-screen",
                            "confirm-region" => "--confirm-region",
                            "no-confirm-region" => "--no-confirm-region",
                            "remember-last-region" => "--remember-last-region",
                            "no-remember-last-region" => "--no-remember-last-region",
                            "show-cursor" => "--show-cursor",
                            "no-show-cursor" => "--no-show-cursor",
                            "annotate" => "--annotate",
                            "no-annotate" => "--no-annotate",
                            "skip-annotate-on-copy-save" => "--skip-annotate-on-copy-save",
                            "no-skip-annotate-on-copy-save" => "--no-skip-annotate-on-copy-save",
                            "close-on-copy" => "--close-on-copy",
                            "no-close-on-copy" => "--no-close-on-copy",
                            "close-on-save" => "--close-on-save",
                            "no-close-on-save" => "--no-close-on-save",
                            "copy-on-close" => "--copy-on-close",
                            "no-copy-on-close" => "--no-copy-on-close",
                            "append-mode-suffix" => "--append-mode-suffix",
                            _ => "--no-append-mode-suffix",
                        },
                        ..Default::default()
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let subcommands = match name {
                "color-scheme-set" => vec![
                    Command {
                        name: "builtin",
                        summary: "Use a built-in palette",
                        positionals: vec![Positional {
                            name: "name",
                            choices: &[
                                "Ayu",
                                "Catppuccin",
                                "Dracula",
                                "Eldritch",
                                "Gruvbox",
                                "Kanagawa",
                                "Kaze Shell",
                                "Nord",
                                "Ros\u{e9} Pine",
                                "Tokyo-Night",
                            ],
                            required: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Command {
                        name: "wallpaper",
                        summary: "Use a wallpaper generator scheme",
                        positionals: vec![Positional {
                            name: "name",
                            choices: &[
                                "m3-tonal-spot",
                                "m3-content",
                                "m3-fruit-salad",
                                "m3-rainbow",
                                "m3-monochrome",
                                "vibrant",
                                "faithful",
                                "soft",
                                "dysfunctional",
                                "muted",
                            ],
                            required: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Command {
                        name: "custom",
                        summary: "Use a custom palette",
                        positionals: vec![Positional {
                            name: "name",
                            required: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ],
                "plugins" => vec![
                    Command {
                        name: "list",
                        summary: "List installed plugins",
                        ..Default::default()
                    },
                    Command {
                        name: "enable",
                        summary: "Enable a plugin",
                        positionals: vec![Positional {
                            name: "author/plugin",
                            required: true,
                            runtime_provider: "plugins_disabled",
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Command {
                        name: "disable",
                        summary: "Disable a plugin",
                        positionals: vec![Positional {
                            name: "author/plugin",
                            required: true,
                            runtime_provider: "plugins_enabled",
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Command {
                        name: "update",
                        summary: "Update a plugin source",
                        positionals: vec![Positional {
                            name: "source-name",
                            required: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    Command {
                        name: "source",
                        summary: "Manage plugin sources",
                        subcommands: vec![
                            Command {
                                name: "list",
                                summary: "List plugin sources",
                                ..Default::default()
                            },
                            Command {
                                name: "add",
                                summary: "Add a plugin source",
                                positionals: vec![
                                    Positional {
                                        name: "name",
                                        required: true,
                                        ..Default::default()
                                    },
                                    Positional {
                                        name: "kind",
                                        choices: &["git", "path"],
                                        required: true,
                                        ..Default::default()
                                    },
                                    Positional {
                                        name: "location",
                                        required: true,
                                        ..Default::default()
                                    },
                                ],
                                ..Default::default()
                            },
                            Command {
                                name: "remove",
                                summary: "Remove a plugin source",
                                positionals: vec![Positional {
                                    name: "name",
                                    required: true,
                                    ..Default::default()
                                }],
                                ..Default::default()
                            },
                        ],
                        ..Default::default()
                    },
                ],
                _ => Vec::new(),
            };
            Command {
                name,
                summary,
                flags,
                positionals: if positional.is_empty() {
                    Vec::new()
                } else {
                    vec![Positional {
                        name: positional,
                        required: true,
                        ..Default::default()
                    }]
                },
                subcommands,
                ..Default::default()
            }
        })
        .collect();
    Command {
        name: "msg",
        summary: "Send a command to the running instance",
        subcommands,
        ..Default::default()
    }
}
