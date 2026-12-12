use crate::schema::{Command, Flag, Positional};

pub fn root_command() -> Command {
    Command { name: "kaze-shell", summary: "A sleek, customizable desktop shell crafted for Wayland", epilog: "Run 'kaze-shell <command> --help' for details.", flags: vec![Flag { long_name: "--version", short_name: "-v", description: "Show version information", ..Default::default() }, Flag { long_name: "--daemon", short_name: "-d", description: "Run in background", ..Default::default() }], subcommands: vec![
        Command { name: "daemon", summary: "Run the shell in the foreground", ..Default::default() },
        Command { name: "completions", summary: "Generate shell completion scripts", details: "Generate a completion script from the live CLI schema.\n\nExamples:\n  source <(kaze-shell completions bash)\n  kaze-shell completions fish > ~/.config/fish/completions/kaze-shell.fish", positionals: vec![Positional { name: "shell", description: "Shell completion format", choices: &["bash", "fish", "zsh"], required: true, ..Default::default() }], ..Default::default() },
        crate::schema_config::config_command(), crate::schema_dmenu::dmenu_command(), crate::schema_firefox_theme::firefox_theme_command(), crate::schema_msg::msg_command(), crate::schema_plugins::plugins_command(), crate::schema_theme::theme_command()
    ], ..Default::default() }
}
