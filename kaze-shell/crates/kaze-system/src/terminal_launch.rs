use crate::process::{self, nonempty_env};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Options {
    pub terminal_candidates: Vec<String>,
    pub use_system_terminal_discovery: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            terminal_candidates: Vec::new(),
            use_system_terminal_discovery: true,
        }
    }
}

const TERMINALS: [&str; 11] = [
    "x-terminal-emulator",
    "ghostty",
    "kitty",
    "alacritty",
    "wezterm",
    "foot",
    "konsole",
    "gnome-terminal",
    "kgx",
    "ptyxis",
    "xterm",
];

pub(crate) fn expand_executable_path(binary: &str) -> String {
    if let Some(rest) = binary.strip_prefix("~/") {
        if let Some(home) = nonempty_env("HOME") {
            return PathBuf::from(home)
                .join(rest)
                .to_string_lossy()
                .into_owned();
        }
    }
    binary.into()
}

fn terminal_exists(binary: &str) -> bool {
    if binary.contains('/') {
        process::executable(Path::new(binary))
    } else {
        nonempty_env("PATH").is_some_and(|p| {
            std::env::split_paths(&p)
                .filter(|d| !d.as_os_str().is_empty())
                .any(|d| process::executable(&d.join(binary)))
        })
    }
}

fn candidate(command: &str) -> Option<Vec<String>> {
    let mut args = shlex::split(command)?;
    let binary = args.first_mut()?;
    *binary = expand_executable_path(binary);
    terminal_exists(binary).then_some(args)
}

fn discover(options: &Options) -> Option<Vec<String>> {
    if !options.terminal_candidates.is_empty() {
        return options
            .terminal_candidates
            .iter()
            .find_map(|c| candidate(c));
    }
    if !options.use_system_terminal_discovery {
        return None;
    }
    if terminal_exists("xdg-terminal-exec") {
        return Some(vec!["xdg-terminal-exec".into()]);
    }
    if let Some(terminal) = std::env::var("TERMINAL").ok().and_then(|c| candidate(&c)) {
        return Some(terminal);
    }
    TERMINALS.into_iter().find_map(candidate)
}

pub fn wrap_argv(args: &[String], options: &Options) -> Option<Vec<String>> {
    if args.first().is_none_or(String::is_empty) {
        return None;
    }
    let mut terminal = discover(options)?;
    let binary = Path::new(&terminal[0]).file_name()?.to_str()?;
    let separator = match binary {
        "gnome-terminal" | "kgx" | "ptyxis" | "xdg-terminal-exec" => "--",
        _ => "-e",
    };
    terminal.push(separator.into());
    terminal.extend_from_slice(args);
    Some(terminal)
}

pub fn prepare_command(command: &str, options: &Options) -> Option<Vec<String>> {
    if command.is_empty() {
        return None;
    }
    wrap_argv(&["sh".into(), "-lc".into(), command.into()], options)
}

pub fn launch(command: &str, options: &Options) -> io::Result<libc::pid_t> {
    let args = prepare_command(command, options)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no terminal command"))?;
    process::launch_detached(&args, &Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn configured_candidates_are_quoted_and_use_correct_separator() {
        let tmp = tempfile::tempdir().expect("terminal fixtures");
        for (name, separator) in [
            ("gnome-terminal", "--"),
            ("foot", "-e"),
            ("xdg-terminal-exec", "--"),
        ] {
            let terminal = tmp.path().join(name);
            fs::write(&terminal, "").expect("terminal binary fixture");
            fs::set_permissions(&terminal, fs::Permissions::from_mode(0o700))
                .expect("executable binary");
            let options = Options {
                terminal_candidates: vec![
                    "/not/a/terminal".into(),
                    format!("\"{}\" --flag 'two words'", terminal.display()),
                ],
                use_system_terminal_discovery: false,
            };
            let args = prepare_command("printf '%s' data", &options).expect("prepared terminal");
            assert_eq!(
                &args[1..],
                &[
                    "--flag",
                    "two words",
                    separator,
                    "sh",
                    "-lc",
                    "printf '%s' data"
                ]
            );
        }
        assert!(prepare_command(
            "app",
            &Options {
                use_system_terminal_discovery: false,
                ..Default::default()
            }
        )
        .is_none());
    }
}
