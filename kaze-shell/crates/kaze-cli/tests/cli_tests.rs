use kaze_cli::completions::{generate_bash, generate_fish, generate_zsh};
use kaze_cli::help::render_help;
use kaze_cli::parse::parse_args;
use kaze_cli::schema::{validate_command, Command, Flag, Positional};
use kaze_cli::schema_root::root_command;

#[test]
fn root_schema_is_valid_and_contains_top_level_commands() {
    let root = root_command();
    assert!(validate_command(&root));
    for name in [
        "completions",
        "config",
        "dmenu",
        "firefox-theme",
        "msg",
        "plugins",
        "theme",
    ] {
        assert!(root.subcommands.iter().any(|command| command.name == name));
    }
}

#[test]
fn every_message_command_is_reachable() {
    let root = root_command();
    let msg = root
        .subcommands
        .iter()
        .find(|command| command.name == "msg");
    assert!(msg.is_some());
    let names = msg.map(|command| {
        command
            .subcommands
            .iter()
            .map(|child| child.name)
            .collect::<Vec<_>>()
    });
    assert!(
        names.is_some_and(|names| names.contains(&"workspace-switch")
            && names.contains(&"wifi-toggle")
            && names.len() >= 110)
    );
}

#[test]
fn message_schema_preserves_nested_commands_and_choices() {
    let root = root_command();
    let msg = root
        .subcommands
        .iter()
        .find(|command| command.name == "msg");
    let Some(msg) = msg else {
        panic!("missing msg command");
    };
    let plugins = msg
        .subcommands
        .iter()
        .find(|command| command.name == "plugins");
    let Some(plugins) = plugins else {
        panic!("missing msg plugins command");
    };
    let source = plugins
        .subcommands
        .iter()
        .find(|command| command.name == "source");
    assert!(
        source.is_some_and(|command| command.subcommands.iter().any(|child| child.name == "add"))
    );
    let palettes = msg
        .subcommands
        .iter()
        .find(|command| command.name == "color-scheme-set");
    assert!(palettes.is_some_and(|command| command
        .subcommands
        .iter()
        .any(|child| child.name == "builtin")));
    let builtin = palettes.and_then(|command| {
        command
            .subcommands
            .iter()
            .find(|child| child.name == "builtin")
    });
    assert!(builtin.is_some_and(|command| command.positionals[0].choices.contains(&"Ayu")));
}

#[test]
fn parser_handles_choices_repeatability_and_join_remaining() {
    let command = Command {
        flags: vec![
            Flag {
                long_name: "--mode",
                value_name: "<mode>",
                choices: &["dark", "light"],
                ..Default::default()
            },
            Flag {
                long_name: "--render",
                value_name: "<path>",
                repeatable: true,
                ..Default::default()
            },
        ],
        positionals: vec![Positional {
            name: "text",
            required: true,
            join_remaining: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let args = [
        "--mode=dark",
        "--render",
        "one",
        "--render",
        "two",
        "hello",
        "there",
    ];
    let parsed = parse_args(&command, &args);
    assert!(parsed.is_ok());
    if let Ok(parsed) = parsed {
        assert_eq!(parsed.value("--mode"), "dark");
        assert_eq!(
            parsed.values("--render").collect::<Vec<_>>(),
            vec!["one", "two"]
        );
        assert_eq!(parsed.joined_remaining, "hello there");
    }
}

fn assert_error(result: Result<kaze_cli::parse::ParsedArgs<'_, '_>, String>, expected: &str) {
    match result {
        Err(error) => assert_eq!(error, expected),
        Ok(_) => panic!("expected parser error"),
    }
}

#[test]
fn parser_reports_exact_errors_and_help_early() {
    let command = Command {
        flags: vec![Flag {
            long_name: "--mode",
            value_name: "<mode>",
            choices: &["dark", "light"],
            ..Default::default()
        }],
        positionals: vec![Positional {
            name: "input",
            required: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_error(
        parse_args(&command, &["--bad"]),
        "error: unknown argument: --bad",
    );
    assert_error(
        parse_args(&command, &["--mode"]),
        "error: --mode requires a value",
    );
    assert_error(
        parse_args(&command, &["--mode=blue"]),
        "error: invalid value 'blue' for <mode> (expected dark, light)",
    );
    assert_error(
        parse_args(&command, &[]),
        "error: missing required argument <input>",
    );
    let help = parse_args(&command, &["--help"]);
    assert!(help.is_ok_and(|result| result.help_requested));
}

#[test]
fn completions_scope_commands_flags_and_values_in_native_shells() -> std::io::Result<()> {
    use std::process::Command as Process;
    let root = root_command();
    for (shell, args, script) in [
        ("bash", &["--noprofile", "--norc", "-c"][..], generate_bash(&root) + r#"
check() { COMP_WORDS=(kaze-shell "$@" ''); COMP_CWORD=$((${#COMP_WORDS[@]}-1)); _kaze_completions; printf '%s\n' "${COMPREPLY[@]}"; }
check config export --credentials
echo BEGIN
check msg color-scheme-set builtin
echo END
check config export --credentials omit
kaze-shell() { echo "provider:$3"; }
check msg plugins enable
check msg plugins disable
check msg plugin
"#),
        ("zsh", &["-f", "-c"][..], String::from("compadd() { shift; print -rl -- \"$@\"; }\nwords=(kaze-shell config export --credentials ''); CURRENT=5\n") + &generate_zsh(&root) + r#"
echo BEGIN
words=(kaze-shell msg color-scheme-set builtin ''); CURRENT=5; _kaze_completions
echo END
words=(kaze-shell config export --credentials omit ''); CURRENT=6; _kaze_completions
kaze-shell() { echo "provider:$3"; }
words=(kaze-shell msg plugins enable ''); CURRENT=5; _kaze_completions
words=(kaze-shell msg plugins disable ''); CURRENT=5; _kaze_completions
words=(kaze-shell msg plugin ''); CURRENT=4; _kaze_completions
"#),
        ("fish", &["--no-config", "--private", "-c"][..], generate_fish(&root) + r#"
complete -C 'kaze-shell config export --credentials '
echo BEGIN
complete -C 'kaze-shell msg color-scheme-set builtin '
echo END
complete -C 'kaze-shell config export --credentials omit '
function kaze-shell
    echo "provider:$argv[3]"
end
complete -C 'kaze-shell msg plugins enable '
complete -C 'kaze-shell msg plugins disable '
complete -C 'kaze-shell msg plugin '
"#),
    ] {
        let result = Process::new(shell).args(args).arg(script).output();
        if result.as_ref().is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound) {
            continue;
        }
        let output = result?;
        assert!(output.status.success(), "{shell}: {}", String::from_utf8_lossy(&output.stderr));
        let text = String::from_utf8_lossy(&output.stdout);
        let (flags, rest) = text.split_once("BEGIN").expect("values");
        let (palette, export) = rest.split_once("END").expect("commands");
        assert!(flags.contains("omit") && !flags.contains("merged"), "{shell}: {text}");
        assert!(palette.contains("Kaze Shell") && !palette.contains("--credentials"), "{shell}: {text}");
        assert!(export.contains("merged") && export.contains("--credentials") && !export.contains("panel-toggle"), "{shell}: {text}");
        for provider in ["plugins_disabled", "plugins_enabled", "plugin_prefix"] {
            assert!(export.contains(&format!("provider:{provider}")), "{shell}: {text}");
        }
    }
    Ok(())
}

#[test]
fn rendering_and_completion_cover_shell_commands() {
    let root = root_command();
    let rendered = render_help(&root, "kaze-shell");
    assert!(rendered.starts_with("Usage: kaze-shell <command>"));
    assert!(rendered.contains("Commands:"));
    assert!(generate_bash(&root).contains("complete -F"));
    assert!(generate_zsh(&root).contains("#compdef kaze-shell"));
    assert!(generate_fish(&root).contains("complete -c kaze-shell"));
    for completion in [
        generate_bash(&root),
        generate_zsh(&root),
        generate_fish(&root),
    ] {
        for command in [
            "status",
            "panel-toggle",
            "config-set",
            "theme-mode-set",
            "screenshot-fullscreen",
        ] {
            assert!(completion.contains(command), "missing {command}");
        }
    }
}

#[test]
fn message_schema_supports_optional_and_multi_positional_arguments() {
    let root = root_command();
    let msg = root
        .subcommands
        .iter()
        .find(|command| command.name == "msg")
        .expect("msg");
    let find = |name: &str| {
        msg.subcommands
            .iter()
            .find(|command| command.name == name)
            .expect("subcommand")
    };
    assert!(parse_args(find("launcher-open"), &[]).is_ok());
    assert!(parse_args(find("launcher-open"), &["/wall"]).is_ok());
    assert!(parse_args(find("annotate"), &[]).is_ok());
    assert!(parse_args(find("annotate"), &["--format=png", "/tmp/shot.png"]).is_ok());
    assert!(parse_args(find("wallpaper-set"), &[]).is_err());
    assert!(parse_args(find("wallpaper-set"), &["/tmp/wall.png"]).is_ok());
    assert!(parse_args(find("wallpaper-set"), &["DP-1", "/tmp/wall.png"]).is_ok());
    assert!(parse_args(find("brightness-set"), &[]).is_err());
    assert!(parse_args(find("brightness-set"), &["50"]).is_ok());
    assert!(parse_args(find("brightness-set"), &["intel_backlight", "50"]).is_ok());
    assert!(parse_args(find("volume-osd"), &[]).is_ok());
    assert!(parse_args(find("volume-osd"), &["42"]).is_ok());
    assert!(parse_args(find("brightness-osd"), &[]).is_ok());
    assert!(parse_args(find("keyboard-backlight-osd"), &[]).is_ok());
    assert!(parse_args(find("keyboard-backlight-set"), &["50"]).is_ok());
    assert!(parse_args(find("media"), &["next-player"]).is_ok());
    assert!(parse_args(find("media"), &["volume-set", "75"]).is_ok());
    for name in [
        "apply-templates",
        "bluetooth-set",
        "caffeine-status",
        "color-scheme-wallpaper-tonal",
        "color-scheme-wallpaper-vibrant",
        "get-color-scheme",
        "mic-get",
        "mic-unmute",
        "network-status",
        "nightlight-set",
        "nightlight-status",
        "notification-dismiss",
        "notification-list",
        "plugins-list",
        "set-color-scheme",
        "volume-get",
        "volume-unmute",
        "wifi-connect",
        "wifi-disconnect",
        "wifi-scan",
    ] {
        assert!(
            msg.subcommands.iter().any(|c| c.name == name),
            "missing {name}"
        );
    }
}

#[test]
fn parser_rejects_boolean_flag_values_and_supports_double_dash() {
    let command = Command {
        flags: vec![Flag {
            long_name: "--json",
            ..Default::default()
        }],
        positionals: vec![
            Positional {
                name: "optional",
                required: false,
                ..Default::default()
            },
            Positional {
                name: "target",
                required: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    assert_error(
        parse_args(&command, &["--json=false", "item"]),
        "error: --json does not take a value",
    );
    let parsed = parse_args(&command, &["--json", "--", "--help"]).expect("double dash target");
    assert!(parsed.has("--json"));
    assert!(!parsed.help_requested);
    assert_eq!(parsed.positionals, vec!["--help"]);

    let two = parse_args(&command, &["prefix", "--", "-dash"]).expect("double dash with optional");
    assert_eq!(two.positionals, vec!["prefix", "-dash"]);
}
