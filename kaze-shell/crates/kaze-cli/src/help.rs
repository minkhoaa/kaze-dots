use crate::schema::{canonical_name, Command, Positional};

fn command_takes_args(command: &Command) -> bool {
    !command.positionals.is_empty()
        || !command.flags.is_empty()
        || command
            .subcommands
            .iter()
            .any(|child| !child.hidden && command_takes_args(child))
}

fn positional_spec(positional: &Positional) -> String {
    if positional.join_remaining {
        return if positional.required {
            format!("<{}...>", positional.name)
        } else {
            format!("[{}...]", positional.name)
        };
    }
    if positional.variadic {
        return format!("[{} ...]", positional.name);
    }
    if positional.required {
        format!("<{}>", positional.name)
    } else {
        format!("[{}]", positional.name)
    }
}

fn append_section(output: &mut String, heading: &str, entries: &[(String, String)]) {
    if entries.is_empty() {
        return;
    }
    output.push('\n');
    output.push_str(heading);
    output.push_str(":\n");
    let width = entries.iter().map(|entry| entry.0.len()).max().unwrap_or(0);
    for (left, right) in entries {
        output.push_str("  ");
        output.push_str(left);
        if !right.is_empty() {
            output.push_str(&" ".repeat(width - left.len() + 2));
            output.push_str(right);
        }
        output.push('\n');
    }
}

pub fn render_args_spec(command: &Command) -> String {
    if !command.subcommands.is_empty() {
        let names = command
            .subcommands
            .iter()
            .filter(|child| !child.hidden)
            .map(|child| child.name)
            .collect::<Vec<_>>()
            .join("|");
        let has_args = command
            .subcommands
            .iter()
            .any(|child| !child.hidden && command_takes_args(child));
        return format!("<{{{}}}>{}", names, if has_args { " ..." } else { "" });
    }
    let mut parts = command
        .positionals
        .iter()
        .map(positional_spec)
        .collect::<Vec<_>>();
    for flag in command.flags.iter().filter(|flag| flag.required) {
        parts.push(canonical_name(flag).to_string());
        parts.push(flag.value_name.to_string());
    }
    if command.flags.iter().any(|flag| !flag.required) {
        parts.push("[options]".into());
    }
    parts.join(" ")
}

pub fn render_help(command: &Command, path: &str) -> String {
    let mut output = format!("Usage: {}", path);
    if !command.subcommands.is_empty() {
        output.push_str(" <command>");
    } else {
        for positional in &command.positionals {
            output.push(' ');
            output.push_str(&positional_spec(positional));
        }
    }
    if !command.flags.is_empty() {
        output.push_str(" [options]");
    }
    output.push('\n');
    if !command.details.is_empty() {
        output.push('\n');
        output.push_str(command.details);
        if !output.ends_with('\n') {
            output.push('\n');
        }
    }
    if !command.subcommands.is_empty() {
        let mut children = command
            .subcommands
            .iter()
            .filter(|child| !child.hidden)
            .collect::<Vec<_>>();
        children.sort_by_key(|child| child.name);
        let entries = children
            .into_iter()
            .map(|child| {
                let spec = if command.name == "kaze-shell" && !child.subcommands.is_empty() {
                    "<command>".to_string()
                } else {
                    render_args_spec(child)
                };
                let mut left = child.name.to_string();
                if !spec.is_empty() {
                    left.push(' ');
                    left.push_str(&spec);
                }
                (left, child.summary.to_string())
            })
            .collect::<Vec<_>>();
        append_section(&mut output, "Commands", &entries);
    } else {
        let entries = command
            .positionals
            .iter()
            .filter(|p| !p.description.is_empty() || !p.choices.is_empty())
            .map(|p| {
                (
                    positional_spec(p),
                    if p.description.is_empty() {
                        format!("one of: {}", p.choices.join(", "))
                    } else {
                        p.description.to_string()
                    },
                )
            })
            .collect::<Vec<_>>();
        append_section(&mut output, "Arguments", &entries);
    }
    let mut options = command
        .flags
        .iter()
        .map(|flag| {
            let mut spelling = if !flag.short_name.is_empty() && !flag.long_name.is_empty() {
                format!("{}, {}", flag.short_name, flag.long_name)
            } else if !flag.short_name.is_empty() {
                flag.short_name.to_string()
            } else {
                format!("    {}", flag.long_name)
            };
            if !flag.value_name.is_empty() {
                spelling.push(' ');
                spelling.push_str(flag.value_name);
            }
            let mut desc = flag.description.to_string();
            if !flag.default_value.is_empty() {
                if !desc.is_empty() {
                    desc.push(' ');
                }
                desc.push_str(&format!("(default: {})", flag.default_value));
            }
            (spelling, desc)
        })
        .collect::<Vec<_>>();
    options.push(("-h, --help".into(), "Show this help message".into()));
    append_section(&mut output, "Options", &options);
    if !command.epilog.is_empty() {
        output.push('\n');
        output.push_str(command.epilog);
        if !output.ends_with('\n') {
            output.push('\n');
        }
    }
    output
}
