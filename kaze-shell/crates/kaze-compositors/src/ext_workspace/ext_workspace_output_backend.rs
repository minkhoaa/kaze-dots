use std::process::Command;

pub fn power_command(on: bool) -> Command {
    let mut command = Command::new("wlr-randr");
    command.arg(if on { "--on" } else { "--off" });
    command
}
