use crate::schema::Command;

fn words(command: &Command) -> Vec<String> {
    let mut result = Vec::new();
    for child in command.subcommands.iter().filter(|child| !child.hidden) {
        result.push(child.name.to_string());
        result.extend(words(child));
    }
    for flag in &command.flags {
        if !flag.short_name.is_empty() {
            result.push(flag.short_name.to_string());
        }
        if !flag.long_name.is_empty() {
            result.push(flag.long_name.to_string());
        }
    }
    result.extend(["-h".into(), "--help".into()]);
    result
}

fn command_words(root: &Command, name: &str, fallback: &[&str]) -> Vec<String> {
    let mut result = root
        .subcommands
        .iter()
        .find(|command| command.name == name)
        .map(|command| {
            let mut result = command
                .subcommands
                .iter()
                .filter(|child| !child.hidden)
                .map(|child| child.name.to_string())
                .collect::<Vec<_>>();
            for flag in &command.flags {
                if !flag.short_name.is_empty() {
                    result.push(flag.short_name.to_string());
                }
                if !flag.long_name.is_empty() {
                    result.push(flag.long_name.to_string());
                }
            }
            result.extend(["-h".into(), "--help".into()]);
            result
        })
        .unwrap_or_default();
    if result.is_empty() {
        result.extend(fallback.iter().map(|word| (*word).to_string()));
    }
    result
}

pub fn generate_bash(root: &Command) -> String {
    let msg = command_words(root, "msg", &["plugins", "status"])
        .join(" ")
        .replace('\'', "'\\''");
    let theme = command_words(root, "theme", &["list", "apply"])
        .join(" ")
        .replace('\'', "'\\''");
    format!("# bash completion for kaze-shell\n_kaze_completions() {{\n  local cur=\"${{COMP_WORDS[COMP_CWORD]}}\"\n  local words='{}'\n  COMPREPLY=( $(compgen -W \"$words\" -- \"$cur\") )\n  case \"${{COMP_WORDS[1]}}\" in\n    msg) _kaze_msg ;;\n    theme) _kaze_theme ;;\n    kaze_msg) _kaze_msg ;;\n  esac\n}}\n_kaze_msg() {{\n  COMPREPLY=( $(compgen -W '{}' -- \"$cur\") )\n}}\n_kaze_theme() {{\n  COMPREPLY=( $(compgen -W '{}' -- \"$cur\") )\n}}\ncomplete -F _kaze_completions kaze-shell\n", words(root).join(" ").replace('\'', "'\\''"), msg, theme)
}

pub fn generate_zsh(root: &Command) -> String {
    let values = words(root).join(" ");
    let msg = command_words(root, "msg", &["plugins", "status"]).join(" ");
    let theme = command_words(root, "theme", &["list", "apply"]).join(" ");
    format!("#compdef kaze-shell\n_kaze_msg() {{ _arguments '1:command:({msg})' '*:argument:_files' }}\n_kaze_theme() {{ _arguments '1:command:({theme})' '*:argument:_files' }}\n_arguments '*:command:(({values}))' '*:argument:_files'\n")
}

pub fn generate_fish(root: &Command) -> String {
    let msg = command_words(root, "msg", &["plugins", "status"]);
    let theme = command_words(root, "theme", &["list", "apply"]);
    let mut output =
        String::from("# fish completion for kaze-shell\nfunction _kaze_msg\n    printf '%s\\n' ");
    output.push_str(
        &msg.iter()
            .map(|word| format!("'{}'", word.replace('\'', "\\'")))
            .collect::<Vec<_>>()
            .join(" "),
    );
    output.push_str("\nend\nfunction _kaze_theme\n    printf '%s\\n' ");
    output.push_str(
        &theme
            .iter()
            .map(|word| format!("'{}'", word.replace('\'', "\\'")))
            .collect::<Vec<_>>()
            .join(" "),
    );
    output.push_str("\nend\ncomplete -c kaze-shell -f\n");
    for word in words(root) {
        output.push_str(&format!(
            "complete -c kaze-shell -a '{}'\n",
            word.replace('\'', "\\'")
        ));
    }
    output
}
