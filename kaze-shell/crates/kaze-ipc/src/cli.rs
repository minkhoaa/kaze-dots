use std::fmt::Write as _;

use kaze_core::util::string_utils::shell_quote;
use serde_json::json;

use crate::ipc_client::IpcClient;

mod schema;
pub use schema::MSG_CMD;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlagSpec {
    pub long_name: &'static str,
    pub short_name: &'static str,
    pub value_name: &'static str,
    pub description: &'static str,
    pub choices: &'static [&'static str],
    pub default_value: &'static str,
    pub repeatable: bool,
    pub required: bool,
}

impl FlagSpec {
    fn canonical_name(&self) -> &str {
        if self.long_name.is_empty() {
            self.short_name
        } else {
            self.long_name
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PositionalSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub choices: &'static [&'static str],
    pub required: bool,
    pub variadic: bool,
    pub join_remaining: bool,
    pub runtime_provider: &'static str,
}

impl PositionalSpec {
    fn usage(&self) -> String {
        let name = self.name;
        match (self.required, self.join_remaining, self.variadic) {
            (true, true, _) => format!("<{name}...>"),
            (false, true, _) => format!("[{name}...]"),
            (_, false, true) => format!("[{name} ...]"),
            (true, false, false) => format!("<{name}>"),
            (false, false, false) => format!("[{name}]"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandSpec {
    pub name: &'static str,
    pub summary: &'static str,
    pub details: &'static str,
    pub epilog: &'static str,
    pub flags: &'static [FlagSpec],
    pub positionals: &'static [PositionalSpec],
    pub subcommands: &'static [CommandSpec],
    pub hidden: bool,
}

pub fn find_msg_command(name: &str) -> Option<&'static CommandSpec> {
    MSG_CMD
        .subcommands
        .iter()
        .find(|command| command.name == name)
}

pub fn validate_command(command: &CommandSpec) -> bool {
    let flags = command.flags.iter().enumerate().all(|(i, flag)| {
        let names = [flag.long_name, flag.short_name];
        names.iter().any(|name| !name.is_empty())
            && (!flag.value_name.is_empty()
                || (flag.choices.is_empty() && flag.default_value.is_empty() && !flag.required))
            && flag.long_name != flag.short_name
            && command.flags[i + 1..].iter().all(|other| {
                names
                    .iter()
                    .filter(|name| !name.is_empty())
                    .all(|&name| name != other.long_name && name != other.short_name)
            })
    });
    let positionals = command
        .positionals
        .iter()
        .enumerate()
        .all(|(i, positional)| {
            !(positional.variadic && positional.join_remaining)
                && (!(positional.variadic || positional.join_remaining)
                    || i + 1 == command.positionals.len())
        });
    flags
        && positionals
        && command.subcommands.iter().enumerate().all(|(i, child)| {
            validate_command(child)
                && command.subcommands[i + 1..]
                    .iter()
                    .all(|other| other.name != child.name)
        })
}

fn visible_children(command: &CommandSpec) -> impl Iterator<Item = &CommandSpec> {
    command.subcommands.iter().filter(|child| !child.hidden)
}

fn takes_args(command: &CommandSpec) -> bool {
    !command.positionals.is_empty()
        || !command.flags.is_empty()
        || visible_children(command).any(takes_args)
}

pub fn render_args_spec(command: &CommandSpec) -> String {
    if !command.subcommands.is_empty() {
        let names: Vec<_> = visible_children(command).map(|child| child.name).collect();
        let suffix = if visible_children(command).any(takes_args) {
            " ..."
        } else {
            ""
        };
        return format!("<{{{}}}>{suffix}", names.join("|"));
    }
    let mut tokens: Vec<_> = command
        .positionals
        .iter()
        .map(PositionalSpec::usage)
        .collect();
    for flag in command.flags.iter().filter(|flag| flag.required) {
        tokens.push(flag.canonical_name().to_owned());
        if !flag.value_name.is_empty() {
            tokens.push(flag.value_name.to_owned());
        }
    }
    if command.flags.iter().any(|flag| !flag.required) {
        tokens.push("[options]".into());
    }
    tokens.join(" ")
}

fn append_section(output: &mut String, heading: &str, entries: &[(String, String)]) {
    let Some(width) = entries.iter().map(|(name, _)| name.len()).max() else {
        return;
    };
    let _ = writeln!(output, "\n{heading}:");
    for (name, description) in entries {
        output.push_str("  ");
        output.push_str(name);
        if !description.is_empty() {
            output.extend(std::iter::repeat_n(' ', width - name.len() + 2));
            output.push_str(description);
        }
        output.push('\n');
    }
}

fn append_paragraph(output: &mut String, text: &str) {
    if !text.is_empty() {
        output.push('\n');
        output.push_str(text);
        if !text.ends_with('\n') {
            output.push('\n');
        }
    }
}

pub fn render_help(command: &CommandSpec, path: &str) -> String {
    let mut output = format!("Usage: {path}");
    if command.subcommands.is_empty() {
        for positional in command.positionals {
            output.push(' ');
            output.push_str(&positional.usage());
        }
    } else {
        output.push_str(" <command>");
    }
    if !command.flags.is_empty() {
        output.push_str(" [options]");
    }
    output.push('\n');
    append_paragraph(&mut output, command.details);

    if command.subcommands.is_empty() {
        let arguments: Vec<_> = command
            .positionals
            .iter()
            .filter_map(|positional| {
                let description = if !positional.description.is_empty() {
                    positional.description.to_owned()
                } else if !positional.choices.is_empty() {
                    format!("one of: {}", positional.choices.join(", "))
                } else {
                    return None;
                };
                Some((positional.usage(), description))
            })
            .collect();
        append_section(&mut output, "Arguments", &arguments);
    } else {
        let mut children: Vec<_> = visible_children(command).collect();
        children.sort_unstable_by_key(|child| child.name);
        let entries: Vec<_> = children
            .into_iter()
            .map(|child| {
                let args = if command.name == "kaze-shell" && !child.subcommands.is_empty() {
                    "<command>".into()
                } else {
                    render_args_spec(child)
                };
                let name = if args.is_empty() {
                    child.name.to_owned()
                } else {
                    format!("{} {args}", child.name)
                };
                (name, child.summary.to_owned())
            })
            .collect();
        append_section(&mut output, "Commands", &entries);
    }

    let mut options: Vec<_> = command
        .flags
        .iter()
        .map(|flag| {
            let mut spelling = match (flag.short_name, flag.long_name) {
                ("", long) => format!("    {long}"),
                (short, "") => short.to_owned(),
                (short, long) => format!("{short}, {long}"),
            };
            if !flag.value_name.is_empty() {
                spelling.push(' ');
                spelling.push_str(flag.value_name);
            }
            let mut description = flag.description.to_owned();
            if !flag.default_value.is_empty() {
                if !description.is_empty() {
                    description.push(' ');
                }
                let _ = write!(description, "(default: {})", flag.default_value);
            }
            (spelling, description)
        })
        .collect();
    options.push(("-h, --help".into(), "Show this help message".into()));
    append_section(&mut output, "Options", &options);
    append_paragraph(&mut output, command.epilog);
    output
}

#[derive(Debug, PartialEq, Eq)]
pub enum CliAction {
    Help(String),
    Send(String),
    Error(&'static str),
}

pub fn build_cli_action<S: AsRef<str>>(argv: &[S]) -> CliAction {
    let Some((command, args)) = argv.get(2..).and_then(<[S]>::split_first) else {
        return CliAction::Error("error: msg requires a command (try: kaze-shell msg --help)");
    };
    let command = command.as_ref();
    let is_help = |arg: &str| matches!(arg, "--help" | "-h");
    if is_help(command) {
        return CliAction::Help(render_help(&MSG_CMD, "kaze-shell msg"));
    }
    let spec = find_msg_command(command);
    if args.last().is_some_and(|arg| is_help(arg.as_ref())) {
        return match spec {
            Some(spec) => CliAction::Help(render_help(spec, &format!("kaze-shell msg {command}"))),
            None => CliAction::Error("error: unknown msg command (try: kaze-shell msg --help)"),
        };
    }
    if let ("notification-show", [summary, _, ..]) = (command, args) {
        let body: Vec<_> = args[1..].iter().map(AsRef::as_ref).collect();
        let payload = json!({ "summary": summary.as_ref(), "body": body.join(" ") });
        return CliAction::Send(format!("{command} {payload}"));
    }
    let quote = spec.is_some_and(|spec| {
        !spec.flags.is_empty() || spec.subcommands.iter().any(|sub| !sub.flags.is_empty())
    }) || command == "wallpaper-set";
    let mut line = command.to_owned();
    for arg in args {
        let arg = arg.as_ref();
        line.push(' ');
        if quote && (arg.is_empty() || arg.contains([' ', '\t', '\n', '\r', '\'', '"', '\\'])) {
            line.push_str(&shell_quote(arg));
        } else {
            line.push_str(arg);
        }
    }
    CliAction::Send(line)
}

pub fn run_cli<S: AsRef<str>>(argv: &[S]) -> i32 {
    match build_cli_action(argv) {
        CliAction::Help(text) => {
            print!("{text}");
            0
        }
        CliAction::Send(command) => {
            if command.contains("--geom-only") {
                IpcClient::send_with_timeout(&command, std::time::Duration::from_secs(120))
            } else {
                IpcClient::send(&command)
            }
        }
        CliAction::Error(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::util::string_utils::split_shell_words;

    #[test]
    fn msg_schema_and_help_match_upstream() {
        assert!(validate_command(&MSG_CMD));
        assert!(MSG_CMD.subcommands.len() >= 120);
        assert_eq!(
            render_args_spec(find_msg_command("panel-toggle").expect("panel")),
            "<id> [context]"
        );
        assert_eq!(
            render_args_spec(find_msg_command("plugins").expect("plugins")),
            "<{list|enable|disable|reload|update|source}> ..."
        );
        assert_eq!(build_cli_action(&["kaze-shell", "msg", "theme-mode-set", "anything", "-h"]), CliAction::Help(
            "Usage: kaze-shell msg theme-mode-set <mode>\n\nArguments:\n  <mode>  one of: dark, light, auto\n\nOptions:\n  -h, --help  Show this help message\n".into()
        ));
        assert!(
            matches!(build_cli_action(&["kaze-shell", "msg", "--help", "extra"]), CliAction::Help(text) if text.starts_with("Usage: kaze-shell msg <command>\n") && text.contains("screenshot-fullscreen [target...] [options]"))
        );
        assert!(matches!(
            build_cli_action(&["kaze-shell", "msg"]),
            CliAction::Error(_)
        ));
        assert_eq!(
            render_args_spec(find_msg_command("brightness-osd").expect("brightness-osd")),
            "[value]"
        );
        assert_eq!(
            render_args_spec(
                find_msg_command("keyboard-backlight-osd").expect("keyboard-backlight-osd")
            ),
            "[value]"
        );
        assert!(!find_msg_command("panel-open")
            .expect("panel-open")
            .summary
            .contains("/emo"));
        assert!(!find_msg_command("panel-toggle")
            .expect("panel-toggle")
            .summary
            .contains("/emo"));
        for name in [
            "apply-templates",
            "bluetooth-set",
            "caffeine-status",
            "color-scheme-wallpaper-tonal",
            "color-scheme-wallpaper-vibrant",
            "get-color-scheme",
            "nightlight-set",
            "notification-dismiss",
            "plugins-list",
            "set-color-scheme",
        ] {
            assert!(find_msg_command(name).is_some(), "missing {name}");
        }
    }

    #[test]
    fn rejects_invalid_schema() {
        const DUPLICATE: CommandSpec = CommandSpec {
            flags: &[
                FlagSpec {
                    long_name: "--test",
                    short_name: "-t",
                    value_name: "",
                    description: "",
                    choices: &[],
                    default_value: "",
                    repeatable: false,
                    required: false,
                },
                FlagSpec {
                    long_name: "--other",
                    short_name: "-t",
                    value_name: "",
                    description: "",
                    choices: &[],
                    default_value: "",
                    repeatable: false,
                    required: false,
                },
            ],
            ..MSG_CMD
        };
        assert!(!validate_command(&DUPLICATE));
    }

    #[test]
    fn serializes_notification_with_joined_body() {
        let action = build_cli_action(&[
            "kaze-shell",
            "msg",
            "notification-show",
            "summary \"text\"",
            "",
            "body\n",
            "more",
        ]);
        let CliAction::Send(line) = action else {
            panic!("expected IPC command");
        };
        let (command, payload) = line.split_once(' ').expect("command and payload");
        assert_eq!(command, "notification-show");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(payload).expect("JSON"),
            json!({ "summary": "summary \"text\"", "body": " body\n more" })
        );
        assert_eq!(
            build_cli_action(&["kaze-shell", "msg", "notification-show", "raw"]),
            CliAction::Send("notification-show raw".into())
        );
    }

    #[test]
    fn quotes_only_commands_with_flags() {
        let args = [
            "screenshot-fullscreen",
            "DP 1",
            "--directory",
            "",
            "--pipe-command",
            "a'\"\\\t\r\nb",
        ];
        let mut argv = vec!["kaze-shell", "msg"];
        argv.extend(args);
        let CliAction::Send(line) = build_cli_action(&argv) else {
            panic!("expected IPC command");
        };
        assert_eq!(split_shell_words(&line).expect("shell words"), args);
        assert_eq!(
            build_cli_action(&["kaze-shell", "msg", "clipboard-copy", "a b", "it's raw"]),
            CliAction::Send("clipboard-copy a b it's raw".into())
        );
        assert!(matches!(
            build_cli_action(&["kaze-shell", "msg", "unknown", "--help"]),
            CliAction::Error(_)
        ));
    }

    #[test]
    fn quotes_wallpaper_set_arguments_with_spaces() {
        assert_eq!(
            build_cli_action(&["kaze-shell", "msg", "wallpaper-set", "/tmp/test.png"]),
            CliAction::Send("wallpaper-set /tmp/test.png".into())
        );
        assert_eq!(
            build_cli_action(&[
                "kaze-shell",
                "msg",
                "wallpaper-set",
                "/tmp/my walls/cool pic.png",
            ]),
            CliAction::Send("wallpaper-set '/tmp/my walls/cool pic.png'".into())
        );
        let CliAction::Send(line) = build_cli_action(&[
            "kaze-shell",
            "msg",
            "wallpaper-set",
            "DP-1",
            "/tmp/my's walls/cool pic.png",
        ]) else {
            panic!("expected IPC command");
        };
        assert_eq!(
            split_shell_words(&line).expect("shell words"),
            ["wallpaper-set", "DP-1", "/tmp/my's walls/cool pic.png"]
        );
    }
}
