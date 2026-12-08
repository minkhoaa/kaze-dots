#![deny(clippy::unwrap_used)]

use std::{env, io, process::ExitCode};

fn main() -> ExitCode {
    let args: Option<Vec<_>> = env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().ok())
        .collect();
    let Some(args) = args else {
        eprintln!("dmenu: arguments must be UTF-8");
        return ExitCode::FAILURE;
    };
    match kaze_launcher::dmenu_cli::run_cli(args, io::stdin().lock(), io::stdout().lock()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("dmenu: {err}");
            ExitCode::FAILURE
        }
    }
}
