use crate::schema::{Command, Positional};

fn pos(name: &'static str, required: bool) -> Positional {
    Positional {
        name,
        required,
        ..Default::default()
    }
}

fn join_pos(name: &'static str, required: bool) -> Positional {
    Positional {
        name,
        required,
        join_remaining: true,
        ..Default::default()
    }
}

fn choices_pos(name: &'static str, choices: &'static [&'static str], required: bool) -> Positional {
    Positional {
        name,
        choices,
        required,
        ..Default::default()
    }
}

pub fn msg_command() -> Command {
    let entries: &[(&str, &str, Vec<Positional>)] = &[
        ("annotate", "Annotate a screenshot", vec![join_pos("path", false)]),
        (
            "apply-templates",
            "Apply configured theme templates for the current palette",
            vec![],
        ),
        (
            "bar-auto-hide-set",
            "Set bar auto-hide behavior",
            vec![
                choices_pos(
                    "state",
                    &["on", "off", "smart", "true", "false", "1", "0"],
                    true,
                ),
                pos("bar-name", false),
                pos("monitor-selector", false),
            ],
        ),
        (
            "bar-hide",
            "Hide one or all bars and release their layout gaps",
            vec![pos("bar-name", false), pos("monitor-selector", false)],
        ),
        (
            "bar-layer-set",
            "Set bar layer",
            vec![
                choices_pos("layer", &["top", "overlay", "auto"], true),
                pos("bar-name", false),
                pos("monitor-selector", false),
            ],
        ),
        (
            "bar-peek",
            "Temporarily reveal or hide an auto-hidden or ghost bar",
            vec![choices_pos(
                "state",
                &["on", "off", "toggle", "true", "false", "1", "0"],
                false,
            )],
        ),
        (
            "bar-reserve-toggle",
            "Toggle bar space reservation",
            vec![pos("bar-name", false), pos("monitor-selector", false)],
        ),
        (
            "bar-show",
            "Show one or all bars",
            vec![pos("bar-name", false), pos("monitor-selector", false)],
        ),
        (
            "bar-toggle",
            "Toggle bar visibility",
            vec![pos("bar-name", false), pos("monitor-selector", false)],
        ),
        ("bluetooth-disable", "Disable Bluetooth", vec![]),
        ("bluetooth-enable", "Enable Bluetooth", vec![]),
        (
            "bluetooth-set",
            "Set Bluetooth state",
            vec![choices_pos(
                "state",
                &["on", "off", "true", "false", "1", "0"],
                true,
            )],
        ),
        ("bluetooth-status", "Print Bluetooth state", vec![]),
        ("bluetooth-toggle", "Toggle Bluetooth", vec![]),
        (
            "brightness-down",
            "Decrease brightness",
            vec![pos("target", false), pos("step", false)],
        ),
        (
            "brightness-list-backlight-devices",
            "List backlight devices",
            vec![],
        ),
        ("brightness-osd", "Show brightness OSD", vec![pos("value", false)]),
        (
            "brightness-set",
            "Set brightness",
            vec![pos("target", false), pos("value", true)],
        ),
        (
            "brightness-up",
            "Increase brightness",
            vec![pos("target", false), pos("step", false)],
        ),
        ("caffeine-disable", "Disable caffeine mode", vec![]),
        ("caffeine-enable", "Enable caffeine mode", vec![]),
        (
            "caffeine-status",
            "Print caffeine (idle inhibitor) state",
            vec![],
        ),
        ("caffeine-toggle", "Toggle caffeine mode", vec![]),
        ("clipboard-clear", "Clear clipboard history", vec![]),
        (
            "clipboard-copy",
            "Copy text to clipboard",
            vec![join_pos("text", true)],
        ),
        (
            "clipboard-pause",
            "Pause, resume, toggle, or inspect clipboard history recording",
            vec![choices_pos(
                "state",
                &["on", "off", "toggle", "status", "true", "false", "1", "0"],
                false,
            )],
        ),
        (
            "clipboard-search",
            "Search live clipboard history and optional text archive",
            vec![join_pos("query", false)],
        ),
        ("clipboard-text", "Get clipboard text", vec![]),
        ("color-pick", "Pick a color from the screen", vec![]),
        ("color-scheme-get", "Print active color scheme: <source> <name> (source is builtin, wallpaper, community, or custom)", vec![]),
        ("color-scheme-set", "Set palette source and selection in settings.toml", vec![]),
        (
            "color-scheme-wallpaper-tonal",
            "Switch to tonal wallpaper color scheme",
            vec![],
        ),
        (
            "color-scheme-wallpaper-vibrant",
            "Switch to vibrant wallpaper color scheme",
            vec![],
        ),
        ("config-get", "Get a config value", vec![pos("path", true)]),
        (
            "config-set",
            "Set a config value",
            vec![pos("path", true), join_pos("value", true)],
        ),
        ("config-reload", "Reload the config file", vec![]),
        ("desktop-widgets-edit", "Edit desktop widgets", vec![]),
        ("desktop-widgets-exit", "Exit desktop widget editing", vec![]),
        ("desktop-widgets-hide", "Hide desktop widgets", vec![]),
        ("desktop-widgets-show", "Show desktop widgets", vec![]),
        ("desktop-widgets-toggle", "Toggle desktop widgets", vec![]),
        (
            "desktop-widgets-toggle-edit",
            "Toggle desktop widget editing",
            vec![],
        ),
        ("dock-hide", "Hide the dock (persists override)", vec![]),
        ("dock-reload", "Reload dock configuration", vec![]),
        ("dock-show", "Show the dock (persists override)", vec![]),
        (
            "dock-toggle",
            "Toggle dock visibility (persists override)",
            vec![],
        ),
        ("dpms-off", "Turn monitors off", vec![]),
        ("dpms-on", "Turn monitors on", vec![]),
        (
            "effects-profile-set",
            "Set effects profile",
            vec![
                choices_pos("kind", &["output", "input"], true),
                pos("profile", true),
            ],
        ),
        (
            "get-color-scheme",
            "Print active color scheme: <source> <name> (source is builtin, wallpaper, community, or custom)",
            vec![],
        ),
        ("greeter-sync", "Synchronize greeter theme", vec![]),
        ("keyboard-backlight-down", "Decrease keyboard backlight", vec![]),
        (
            "keyboard-backlight-osd",
            "Show keyboard backlight OSD",
            vec![pos("value", false)],
        ),
        (
            "keyboard-backlight-set",
            "Set keyboard backlight",
            vec![pos("value", true)],
        ),
        ("keyboard-backlight-toggle", "Toggle keyboard backlight", vec![]),
        ("keyboard-backlight-up", "Increase keyboard backlight", vec![]),
        ("keyboard-layout-cycle", "Cycle keyboard layout", vec![]),
        ("layout-next", "Cycle the active bar layout preset", vec![]),
        (
            "layout-set",
            "Set and persist the active bar layout preset",
            vec![pos("preset", true)],
        ),
        (
            "layout-status",
            "Print the active bar layout preset",
            vec![],
        ),
        (
            "launcher-open",
            "Open the launcher with optional context",
            vec![pos("context", false)],
        ),
        ("lockscreen-widgets-edit", "Edit lockscreen widgets", vec![]),
        (
            "lockscreen-widgets-exit",
            "Exit lockscreen widget editing",
            vec![],
        ),
        (
            "lockscreen-widgets-toggle-edit",
            "Toggle lockscreen widget editing",
            vec![],
        ),
        (
            "log-level-set",
            "Set log level",
            vec![choices_pos("level", &["debug", "info", "warn", "error"], true)],
        ),
        ("log-level-status", "Print log level", vec![]),
        (
            "media",
            "Control active media playback",
            vec![
                choices_pos(
                    "action",
                    &[
                        "next",
                        "previous",
                        "toggle",
                        "play",
                        "pause",
                        "stop",
                        "next-player",
                        "previous-player",
                        "volume-up",
                        "volume-down",
                        "volume-set",
                    ],
                    true,
                ),
                pos("step", false),
            ],
        ),
        ("mic-get", "Print microphone volume and mute state", vec![]),
        ("mic-mute", "Toggle microphone mute", vec![]),
        ("mic-unmute", "Unmute the microphone", vec![]),
        (
            "mic-volume-down",
            "Decrease microphone volume",
            vec![pos("step", false)],
        ),
        (
            "mic-volume-osd",
            "Show microphone volume OSD",
            vec![pos("value", false)],
        ),
        (
            "mic-volume-set",
            "Set microphone volume",
            vec![pos("value", true)],
        ),
        (
            "mic-volume-up",
            "Increase microphone volume",
            vec![pos("step", false)],
        ),
        ("network-status", "Print active network state", vec![]),
        ("network-toggle", "Toggle network", vec![]),
        ("nightlight-disable", "Disable nightlight", vec![]),
        ("nightlight-enable", "Enable nightlight", vec![]),
        ("nightlight-force-toggle", "Toggle forced nightlight", vec![]),
        (
            "nightlight-set",
            "Set night light schedule state",
            vec![choices_pos(
                "state",
                &["on", "off", "true", "false", "1", "0"],
                true,
            )],
        ),
        (
            "nightlight-status",
            "Print night light schedule and state",
            vec![],
        ),
        (
            "nightlight-temperature-clear",
            "Clear nightlight temperature override",
            vec![],
        ),
        (
            "nightlight-temperature-set",
            "Set nightlight temperature",
            vec![pos("kelvin", true)],
        ),
        ("nightlight-toggle", "Toggle nightlight", vec![]),
        (
            "notification-clear-active",
            "Clear active notifications",
            vec![],
        ),
        (
            "notification-clear-history",
            "Clear notification history",
            vec![],
        ),
        (
            "notification-dismiss",
            "Dismiss an active notification by id",
            vec![pos("id", true)],
        ),
        (
            "notification-dnd-set",
            "Set do-not-disturb state",
            vec![choices_pos(
                "state",
                &["on", "off", "true", "false", "1", "0"],
                true,
            )],
        ),
        ("notification-dnd-status", "Print do-not-disturb state", vec![]),
        ("notification-dnd-toggle", "Toggle do-not-disturb", vec![]),
        (
            "notification-invoke-latest",
            "Invoke latest notification",
            vec![],
        ),
        ("notification-list", "List active notifications", vec![]),
        (
            "notification-show",
            "Show a notification",
            vec![pos("summary", true), join_pos("body", true)],
        ),
        ("osd-disable", "Disable OSD popups", vec![]),
        ("osd-enable", "Enable OSD popups", vec![]),
        (
            "osd-show",
            "Show a custom OSD popup",
            vec![pos("icon", true), join_pos("value", false)],
        ),
        ("osd-toggle", "Toggle OSD popups", vec![]),
        ("panel-close", "Close a panel", vec![pos("id", false)]),
        (
            "panel-open",
            "Open a panel",
            vec![pos("id", true), pos("context", false)],
        ),
        (
            "panel-toggle",
            "Toggle a panel",
            vec![pos("id", true), pos("context", false)],
        ),
        (
            "plugin",
            "Send an event to a plugin",
            vec![
                Positional {
                    name: "author/plugin:entry",
                    required: true,
                    runtime_provider: "plugin_prefix",
                    ..Default::default()
                },
                pos("target[:bar-name]", true),
                pos("event", true),
                pos("payload", false),
            ],
        ),
        ("plugins", "Manage installed plugins", vec![]),
        ("plugins-list", "List installed plugins", vec![]),
        (
            "power-cycle",
            "Cycle power profile",
            vec![choices_pos("direction", &["next", "prev"], false)],
        ),
        ("power-set", "Set power profile", vec![pos("profile", true)]),
        ("screenshot-annotate", "Take and annotate a screenshot", vec![]),
        (
            "screenshot-fullscreen",
            "Take a fullscreen screenshot",
            vec![join_pos("target", false)],
        ),
        ("screenshot-region", "Take a region screenshot", vec![]),
        ("screenshot-window", "Take a window screenshot", vec![]),
        (
            "session",
            "Run a built-in session action",
            vec![choices_pos(
                "action",
                &[
                    "lock",
                    "suspend",
                    "lock-and-suspend",
                    "logout",
                    "reboot",
                    "reboot-uefi",
                    "shutdown",
                ],
                true,
            )],
        ),
        (
            "set-color-scheme",
            "Set palette source and selection in settings.toml",
            vec![
                choices_pos(
                    "source",
                    &["builtin", "wallpaper", "community", "custom"],
                    true,
                ),
                join_pos("name", true),
            ],
        ),
        ("settings-close", "Close the settings window", vec![]),
        ("settings-open", "Open settings", vec![pos("context", false)]),
        (
            "settings-open-plugin",
            "Open plugin settings",
            vec![pos("plugin-id", true)],
        ),
        (
            "settings-open-widget",
            "Open widget settings",
            vec![pos("bar-name", false), pos("widget-name", false)],
        ),
        (
            "settings-toggle",
            "Toggle settings",
            vec![pos("context", false)],
        ),
        ("status", "Print current state as JSON", vec![]),
        (
            "taskbar-cycle",
            "Cycle taskbar",
            vec![choices_pos("direction", &["next", "prev"], true)],
        ),
        ("templates-apply", "Apply templates", vec![]),
        ("theme-mode-get", "Get theme mode", vec![]),
        (
            "theme-mode-set",
            "Set theme mode",
            vec![choices_pos("mode", &["dark", "light", "auto"], true)],
        ),
        ("theme-mode-toggle", "Toggle theme mode", vec![]),
        ("volume-down", "Decrease speaker volume", vec![pos("step", false)]),
        ("volume-get", "Print speaker volume and mute state", vec![]),
        ("volume-mute", "Toggle speaker mute", vec![]),
        ("volume-osd", "Show speaker volume OSD", vec![pos("value", false)]),
        ("volume-set", "Set speaker volume", vec![pos("value", true)]),
        ("volume-unmute", "Unmute the speakers", vec![]),
        ("volume-up", "Increase speaker volume", vec![pos("step", false)]),
        (
            "wallpaper-get",
            "Get wallpaper",
            vec![pos("connector", false)],
        ),
        (
            "wallpaper-next",
            "Show next wallpaper",
            vec![pos("connector", false)],
        ),
        (
            "wallpaper-previous",
            "Show previous wallpaper",
            vec![pos("connector", false)],
        ),
        (
            "timer",
            "Control the built-in focus/Pomodoro countdown timer",
            vec![
                choices_pos(
                    "action",
                    &["start", "pause", "resume", "stop", "status"],
                    true,
                ),
                join_pos("args", false),
            ],
        ),
        (
            "wallpaper-random",
            "Set random wallpaper",
            vec![pos("connector", false)],
        ),
        (
            "wallpaper-set",
            "Set wallpaper",
            vec![pos("connector", false), pos("path", true)],
        ),
        (
            "wifi-connect",
            "Connect to a Wi-Fi network",
            vec![pos("ssid", true), pos("password", false)],
        ),
        ("wifi-disable", "Disable Wi-Fi", vec![]),
        (
            "wifi-disconnect",
            "Disconnect from the active Wi-Fi network",
            vec![],
        ),
        ("wifi-enable", "Enable Wi-Fi", vec![]),
        ("wifi-scan", "Scan for available Wi-Fi networks", vec![]),
        ("wifi-status", "Print Wi-Fi state", vec![]),
        ("wifi-toggle", "Toggle Wi-Fi", vec![]),
        (
            "window-switcher",
            "Control the window switcher",
            vec![
                choices_pos("action", &["close", "hide", "hold"], false),
                choices_pos("scope", &["all", "output", "workspace", "current"], false),
                choices_pos("direction", &["reverse"], false),
            ],
        ),
        (
            "workspace-alert-add",
            "Add workspace alert",
            vec![pos("workspace", true)],
        ),
        (
            "workspace-alert-add-window",
            "Add window to workspace alert",
            vec![pos("window-id", true)],
        ),
        (
            "workspace-alert-clear",
            "Clear workspace alert",
            vec![pos("workspace", true)],
        ),
        (
            "workspace-alert-clear-all",
            "Clear all workspace alerts",
            vec![],
        ),
        ("workspace-alert-status", "Print workspace alerts", vec![]),
        (
            "workspace-switch",
            "Switch workspace",
            vec![choices_pos("direction", &["next", "prev"], true)],
        ),
    ];
    let screenshot_flags: &[(&str, &str, &str, &[&str])] = &[
        (
            "--save-to-file",
            "Set save_to_file = true for this call",
            "",
            &[],
        ),
        (
            "--no-save-to-file",
            "Set save_to_file = false for this call",
            "",
            &[],
        ),
        (
            "--copy-to-clipboard",
            "Set copy_to_clipboard = true for this call",
            "",
            &[],
        ),
        (
            "--no-copy-to-clipboard",
            "Set copy_to_clipboard = false for this call",
            "",
            &[],
        ),
        (
            "--pipe-to-command",
            "Set pipe_to_command = true for this call",
            "",
            &[],
        ),
        (
            "--no-pipe-to-command",
            "Set pipe_to_command = false for this call",
            "",
            &[],
        ),
        (
            "--freeze-screen",
            "Set freeze_screen = true for this call",
            "",
            &[],
        ),
        (
            "--no-freeze-screen",
            "Set freeze_screen = false for this call",
            "",
            &[],
        ),
        (
            "--confirm-region",
            "Set confirm_region = true for this call",
            "",
            &[],
        ),
        (
            "--no-confirm-region",
            "Set confirm_region = false for this call",
            "",
            &[],
        ),
        (
            "--remember-last-region",
            "Set remember_last_region = true for this call",
            "",
            &[],
        ),
        (
            "--no-remember-last-region",
            "Set remember_last_region = false for this call",
            "",
            &[],
        ),
        (
            "--show-cursor",
            "Set show_cursor = true for this call",
            "",
            &[],
        ),
        (
            "--no-show-cursor",
            "Set show_cursor = false for this call",
            "",
            &[],
        ),
        ("--annotate", "Set annotate = true for this call", "", &[]),
        (
            "--no-annotate",
            "Set annotate = false for this call",
            "",
            &[],
        ),
        (
            "--skip-annotate-on-copy-save",
            "Set skip_annotate_on_copy_save = true for this call",
            "",
            &[],
        ),
        (
            "--no-skip-annotate-on-copy-save",
            "Set skip_annotate_on_copy_save = false for this call",
            "",
            &[],
        ),
        (
            "--close-on-copy",
            "Set close_on_copy = true for this call",
            "",
            &[],
        ),
        (
            "--no-close-on-copy",
            "Set close_on_copy = false for this call",
            "",
            &[],
        ),
        (
            "--close-on-save",
            "Set close_on_save = true for this call",
            "",
            &[],
        ),
        (
            "--no-close-on-save",
            "Set close_on_save = false for this call",
            "",
            &[],
        ),
        (
            "--copy-on-close",
            "Set copy_on_close = true for this call",
            "",
            &[],
        ),
        (
            "--no-copy-on-close",
            "Set copy_on_close = false for this call",
            "",
            &[],
        ),
        (
            "--pipe-command",
            "Set pipe_command for this call",
            "<command>",
            &[],
        ),
        (
            "--directory",
            "Set directory for this call; relative paths resolve against the caller's directory",
            "<dir>",
            &[],
        ),
        (
            "--filename-pattern",
            "Set filename_pattern for this call",
            "<pattern>",
            &[],
        ),
        (
            "--append-mode-suffix",
            "Set append_mode_suffix = true for this call",
            "",
            &[],
        ),
        (
            "--no-append-mode-suffix",
            "Set append_mode_suffix = false for this call",
            "",
            &[],
        ),
        (
            "--format",
            "Set format for this call",
            "<format>",
            &["png", "jpeg", "webp", "jxl"],
        ),
        ("--quality", "Set quality for this call", "<1-100>", &[]),
    ];
    let subcommands = entries
        .iter()
        .map(|(name, summary, positionals)| {
            let flags = if name.starts_with("screenshot-") || *name == "annotate" {
                screenshot_flags
                    .iter()
                    .map(
                        |(long_name, description, value_name, choices)| crate::schema::Flag {
                            long_name,
                            description,
                            value_name,
                            choices,
                            ..Default::default()
                        },
                    )
                    .collect()
            } else {
                Vec::new()
            };
            let subcommands = match *name {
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
                        name: "community",
                        summary: "Use a community palette",
                        positionals: vec![Positional {
                            name: "name",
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
                positionals: positionals.clone(),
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
