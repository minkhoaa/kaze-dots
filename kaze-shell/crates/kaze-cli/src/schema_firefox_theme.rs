use crate::schema::{Command, Positional};

pub fn firefox_theme_command() -> Command {
    Command { name: "firefox-theme", summary: "Manage Firefox theme integration", details: "Firefox theme host helpers (Pywalfox-compatible).\n\nTemplates use post_action = \"firefox-theme\" after writing colors.json.\nFirefox still requires the Pywalfox browser extension.\nMultiple Firefox profiles are supported: each profile runs a host process,\nand theme pushes fan out to all of them.", positionals: vec![Positional { name: "action", description: "Action to perform", choices: &["install", "uninstall", "update", "dark", "light", "auto", "host", "start", "help"], required: true, ..Default::default() }], ..Default::default() }
}
