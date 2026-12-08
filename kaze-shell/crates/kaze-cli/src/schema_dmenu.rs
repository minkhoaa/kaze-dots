use crate::schema::{Command, Flag};

pub fn dmenu_command() -> Command {
    Command { name: "dmenu", summary: "Read launcher choices from stdin", details: "Reads newline-separated items from stdin, presents them in the launcher,\nand prints the selection to stdout.", flags: vec![Flag { long_name: "--prompt", short_name: "-p", value_name: "<text>", description: "Set the launcher prompt", ..Default::default() }], ..Default::default() }
}
