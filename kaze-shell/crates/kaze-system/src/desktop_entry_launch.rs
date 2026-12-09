use crate::desktop_entry::{DesktopAction, DesktopEntry, DesktopSources};
use crate::freedesktop_key_file::unescape_value;
use crate::{process, terminal_launch};
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::time::Duration;
use zbus::zvariant::Value;

#[derive(Debug, Default)]
pub struct LaunchOptions<'a> {
    pub activation_token: &'a str,
    pub run_as_systemd_service: bool,
    pub custom_command: &'a str,
    pub dbus_activatable: bool,
    pub dbus_app_id: &'a str,
    pub terminal: terminal_launch::Options,
    pub files: &'a [String],
    pub urls: &'a [String],
}

#[derive(Debug, Default)]
pub struct ExecContext<'a> {
    pub files: &'a [String],
    pub urls: &'a [String],
    pub icon: &'a str,
    pub name: &'a str,
    pub path: &'a str,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PrepareError {
    #[error("unterminated quoted argument")]
    UnterminatedQuote,
    #[error("invalid Exec field code: %{0}")]
    InvalidFieldCode(char),
    #[error("incomplete Exec field code")]
    IncompleteFieldCode,
    #[error("Exec has no program")]
    NoProgram,
    #[error("no terminal command available")]
    NoTerminal,
}

fn tokenize(exec: &str) -> Result<Vec<String>, PrepareError> {
    let mut args = Vec::new();
    let mut arg = String::new();
    let mut token_started = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut iter = exec.chars().peekable();
    while let Some(c) = iter.next() {
        if c == '\\'
            && in_double
            && iter
                .peek()
                .copied()
                .is_some_and(|next| matches!(next, '"' | '`' | '$' | '\\'))
        {
            if let Some(next) = iter.next() {
                arg.push(next);
                token_started = true;
            }
            continue;
        }
        if c == '\'' && !in_double {
            in_single = !in_single;
            token_started = true;
            continue;
        }
        if c == '"' && !in_single {
            in_double = !in_double;
            token_started = true;
            continue;
        }
        if matches!(c, ' ' | '\t') && !in_single && !in_double {
            if token_started {
                args.push(std::mem::take(&mut arg));
                token_started = false;
            }
            continue;
        }
        arg.push(c);
        token_started = true;
    }
    if in_single || in_double {
        return Err(PrepareError::UnterminatedQuote);
    }
    if token_started {
        args.push(arg);
    }
    Ok(args)
}

fn expand_arg(
    arg: &str,
    context: &ExecContext<'_>,
    output: &mut Vec<String>,
) -> Result<(), PrepareError> {
    match arg {
        "%F" => output.extend_from_slice(context.files),
        "%U" => output.extend_from_slice(context.urls),
        "%i" if !context.icon.is_empty() => output.extend(["--icon".into(), context.icon.into()]),
        "%i" => (),
        _ => {
            let mut value = String::new();
            let mut chars = arg.chars();
            while let Some(c) = chars.next() {
                if c != '%' {
                    value.push(c);
                    continue;
                }
                let code = chars.next().ok_or(PrepareError::IncompleteFieldCode)?;
                match code {
                    '%' => value.push('%'),
                    'c' => value.push_str(context.name),
                    'k' => value.push_str(context.path),
                    'f' => {
                        if let Some(file) = context.files.first() {
                            value.push_str(file);
                        }
                    }
                    'u' => {
                        if let Some(url) = context.urls.first() {
                            value.push_str(url);
                        }
                    }
                    'd' | 'D' | 'n' | 'N' | 'v' | 'm' => (),
                    other => return Err(PrepareError::InvalidFieldCode(other)),
                }
            }
            if !value.is_empty() || arg.is_empty() {
                output.push(value);
            }
        }
    }
    Ok(())
}

fn is_assignment(arg: &str) -> bool {
    arg.split_once('=').is_some_and(|(name, _)| {
        name.as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    })
}

fn find_env_program_index(args: &[String], mut index: usize) -> Option<usize> {
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            return (index + 1 < args.len()).then_some(index + 1);
        }
        if matches!(
            arg,
            "-u" | "-C" | "-S" | "--unset" | "--chdir" | "--split-string"
        ) {
            index += 2;
            continue;
        }
        if matches!(arg, "-i" | "-0" | "-" | "--ignore-environment" | "--null")
            || arg.starts_with("--unset=")
            || arg.starts_with("--chdir=")
            || arg.starts_with("--split-string=")
            || (arg.starts_with("-u") && arg.len() > 2)
            || (arg.starts_with("-C") && arg.len() > 2)
        {
            index += 1;
            continue;
        }
        if is_assignment(arg) {
            index += 1;
            continue;
        }
        return Some(index);
    }
    None
}

fn normalize_program(args: &mut Vec<String>) -> Result<(), PrepareError> {
    let prefix = args.iter().take_while(|arg| is_assignment(arg)).count();
    let first = args
        .get_mut(prefix)
        .filter(|s| !s.is_empty())
        .ok_or(PrepareError::NoProgram)?;
    *first = terminal_launch::expand_executable_path(first);
    if Path::new(first)
        .file_name()
        .is_some_and(|name| name == "env")
    {
        if let Some(exec_index) = find_env_program_index(args, prefix + 1) {
            args[exec_index] = terminal_launch::expand_executable_path(&args[exec_index]);
        }
    }
    if prefix != 0 {
        args.insert(0, "env".into());
    }
    Ok(())
}

fn strip_deprecated_field_codes(exec: &str) -> String {
    let mut result = String::with_capacity(exec.len());
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.peek().copied() {
                Some('%') => {
                    chars.next();
                    result.push_str("%%");
                    continue;
                }
                Some('d' | 'D' | 'n' | 'N' | 'v' | 'm') => {
                    chars.next();
                    if chars.peek() == Some(&' ') {
                        chars.next();
                    }
                    continue;
                }
                _ => (),
            }
        }
        result.push(c);
    }
    result
}

pub fn prepare_command(
    exec: &str,
    terminal: bool,
    context: &ExecContext<'_>,
    options: &terminal_launch::Options,
) -> Result<Vec<String>, PrepareError> {
    let mut args = Vec::new();
    let decoded = unescape_value(exec);
    let tokens = tokenize(&strip_deprecated_field_codes(&decoded))?;
    let invalid_program_token =
        |token: &str| token.is_empty() || (token.starts_with('%') && !token.starts_with("%%"));
    if tokens
        .first()
        .is_none_or(|token| invalid_program_token(token))
    {
        return Err(PrepareError::NoProgram);
    }
    let prefix = tokens.iter().take_while(|arg| is_assignment(arg)).count();
    let effective_program = tokens.get(prefix).and_then(|first| {
        if Path::new(first)
            .file_name()
            .is_some_and(|name| name == "env")
        {
            find_env_program_index(&tokens, prefix + 1).and_then(|idx| tokens.get(idx))
        } else {
            Some(first)
        }
    });
    if effective_program.is_none_or(|token| invalid_program_token(token)) {
        return Err(PrepareError::NoProgram);
    }
    let is_flatpak = effective_program
        .is_some_and(|arg| Path::new(arg).file_name().is_some_and(|n| n == "flatpak"));
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        index += 1;
        if is_flatpak && matches!(token.as_str(), "@@" | "@@u") {
            if let Some(end) = tokens[index..].iter().position(|part| part == "@@") {
                let base = args.len();
                args.push(token.clone());
                for part in &tokens[index..index + end] {
                    expand_arg(part, context, &mut args)?;
                }
                if args.len() == base + 1 {
                    args.pop();
                } else {
                    args.push("@@".into());
                }
                index += end + 1;
                continue;
            }
        }
        expand_arg(token, context, &mut args)?;
    }
    normalize_program(&mut args)?;
    if terminal {
        terminal_launch::wrap_argv(&args, options).ok_or(PrepareError::NoTerminal)
    } else {
        Ok(args)
    }
}

async fn try_dbus_activation(id: &str, action: Option<&str>, token: &str) -> bool {
    let probe = async {
        let connection = zbus::Connection::session().await.ok()?;
        let dbus = zbus::fdo::DBusProxy::new(&connection).await.ok()?;
        let name = zbus::names::BusName::try_from(id).ok()?;
        dbus.name_has_owner(name).await.ok()?.then_some(connection)
    };
    let Ok(Some(connection)) = tokio::time::timeout(Duration::from_millis(200), probe).await else {
        return false;
    };
    let path = format!("/{}", id.replace('.', "/").replace('-', "_"));
    let mut platform = HashMap::new();
    if !token.is_empty() {
        platform.insert("desktop-startup-id", Value::from(token));
        platform.insert("activation-token", Value::from(token));
    }
    let activate = async {
        let flags = zbus::proxy::MethodFlags::NoAutoStart.into();
        let application = zbus::Proxy::new(
            &connection,
            id,
            path.as_str(),
            "org.freedesktop.Application",
        )
        .await?;
        if let Some(action) = action {
            let parameters: Vec<Value<'_>> = Vec::new();
            application
                .call_with_flags::<_, _, ()>(
                    "ActivateAction",
                    flags,
                    &(action, parameters, platform),
                )
                .await
        } else {
            application
                .call_with_flags::<_, _, ()>("Activate", flags, &(platform,))
                .await
        }
    };
    matches!(
        tokio::time::timeout(Duration::from_millis(500), activate).await,
        Ok(Ok(Some(())))
    )
}

pub async fn launch_default_for_mime_type(
    mime: &str,
    language: &str,
    options: &LaunchOptions<'_>,
) -> io::Result<()> {
    let valid = |part: &str| {
        part.as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&c))
    };
    if !mime
        .split_once('/')
        .is_some_and(|(kind, subtype)| valid(kind) && valid(subtype))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid MIME type",
        ));
    }
    let mime = mime.to_owned();
    let language = language.to_owned();
    let entry = tokio::task::spawn_blocking(move || {
        let query = process::run(
            &["xdg-mime", "query", "default", &mime],
            &process::RunOptions {
                timeout: Some(Duration::from_secs(2)),
                max_output_bytes: 4096,
                ..Default::default()
            },
        )?;
        if !query.success() || query.out_truncated {
            return Err(io::Error::other("xdg-mime default query failed"));
        }
        let id = std::str::from_utf8(&query.out)
            .ok()
            .and_then(|out| out.trim_end().strip_suffix(".desktop"))
            .filter(|id| !id.is_empty() && !id.contains(['/', '\n', '\r', '\0']))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no default MIME handler"))?;
        DesktopSources::from_environment()
            .find_handler(id, &language)
            .map_err(io::Error::other)?
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "default MIME handler is unavailable",
                )
            })
    })
    .await
    .map_err(io::Error::other)??;
    launch_entry(&entry, options).await
}

pub async fn launch_entry(entry: &DesktopEntry, options: &LaunchOptions<'_>) -> io::Result<()> {
    launch(entry, None, options).await
}

pub async fn launch_action(
    entry: &DesktopEntry,
    action: &DesktopAction,
    options: &LaunchOptions<'_>,
) -> io::Result<()> {
    launch(entry, Some(action), options).await
}

async fn launch(
    entry: &DesktopEntry,
    action: Option<&DesktopAction>,
    options: &LaunchOptions<'_>,
) -> io::Result<()> {
    let id = if options.dbus_app_id.is_empty() {
        &entry.id
    } else {
        options.dbus_app_id
    };
    if !id.is_empty()
        && options.custom_command.is_empty()
        && options.urls.is_empty()
        && options.files.is_empty()
        && (options.dbus_activatable || entry.dbus_activatable)
        && try_dbus_activation(id, action.map(|a| a.id.as_str()), options.activation_token).await
    {
        return Ok(());
    }
    let as_service =
        options.run_as_systemd_service && process::running_under_systemd_user_manager();
    let exec = action.map_or(entry.exec.as_str(), |a| a.exec.as_str());
    let exec = if as_service || options.custom_command.is_empty() {
        exec.to_owned()
    } else {
        options.custom_command.replace("$CMD", exec)
    };
    let icon = action
        .filter(|a| !a.icon.is_empty())
        .map_or(entry.icon.as_str(), |a| a.icon.as_str());
    let path = entry.path.to_string_lossy();
    let context = ExecContext {
        files: options.files,
        urls: options.urls,
        icon,
        name: &entry.name,
        path: &path,
    };
    let args = prepare_command(&exec, entry.terminal, &context, &options.terminal)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let process_options = process::LaunchOptions {
        activation_token: options.activation_token,
        working_dir: Some(&entry.working_dir),
        env: &[],
    };
    if as_service {
        let name = [&entry.id, &entry.name]
            .into_iter()
            .find(|s| !s.is_empty())
            .map_or("desktop-entry", |s| s.as_str());
        if process::start_systemd_service(&args, name, &process_options)
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    process::launch_detached(&args, &process_options).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn expands_field_codes_without_word_splitting_or_shell_substitution() {
        let files = ["first file".into(), "second;file".into()];
        let urls = ["https:\x2f\x2fexample.org/two%20words".into()];
        let context = ExecContext {
            files: &files,
            urls: &urls,
            icon: "the-icon",
            name: "Some App",
            path: "/tmp/path to/app.desktop",
        };
        let args = prepare_command(
            "app %i %f %F %u %U %c %k %% \"\" 'x $HOME'",
            false,
            &context,
            &Default::default(),
        )
        .expect("valid Exec");
        assert_eq!(
            args,
            [
                "app",
                "--icon",
                "the-icon",
                "first file",
                "first file",
                "second;file",
                "https:\x2f\x2fexample.org/two%20words",
                "https:\x2f\x2fexample.org/two%20words",
                "Some App",
                "/tmp/path to/app.desktop",
                "%",
                "",
                "x $HOME"
            ]
        );
        assert_eq!(
            prepare_command("app %q", false, &context, &Default::default()),
            Err(PrepareError::InvalidFieldCode('q'))
        );
    }

    #[test]
    fn removes_empty_flatpak_markers_and_preserves_env_arguments() {
        for (exec, expected) in [
            (
                "FOO='two words' flatpak run --file-forwarding org.App @@u %U @@ @@ %F @@",
                vec![
                    "env",
                    "FOO=two words",
                    "flatpak",
                    "run",
                    "--file-forwarding",
                    "org.App",
                ],
            ),
            (
                "env FOO='two words' flatpak run org.App @@u %U @@",
                vec!["env", "FOO=two words", "flatpak", "run", "org.App"],
            ),
        ] {
            assert_eq!(
                prepare_command(exec, false, &Default::default(), &Default::default())
                    .expect("Flatpak Exec"),
                expected
            );
        }
    }

    #[test]
    fn terminal_receives_expanded_args_without_reinterpreting_them() {
        let temp = tempfile::tempdir().expect("temp directory");
        let path = temp.path().join("foot");
        fs::write(&path, "").expect("terminal fixture");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("executable terminal");
        let options = terminal_launch::Options {
            terminal_candidates: vec![path.to_string_lossy().into_owned()],
            use_system_terminal_discovery: false,
        };
        let context = ExecContext {
            name: "name; $HOME",
            ..Default::default()
        };
        let args =
            prepare_command("FOO=bar app %c", true, &context, &options).expect("terminal Exec");
        assert_eq!(&args[1..], &["-e", "env", "FOO=bar", "app", "name; $HOME"]);
    }

    #[test]
    fn rejects_unterminated_quotes_and_preserves_double_quoted_escapes() {
        assert_eq!(
            prepare_command(
                "app \"unterminated",
                false,
                &Default::default(),
                &Default::default(),
            ),
            Err(PrepareError::UnterminatedQuote)
        );
        assert_eq!(
            prepare_command(
                "app 'unterminated",
                false,
                &Default::default(),
                &Default::default(),
            ),
            Err(PrepareError::UnterminatedQuote)
        );
        assert_eq!(
            prepare_command(
                r#"app "a \"b c\"" "d \\"e f\\"" "g\\\\h \\$i""#,
                false,
                &Default::default(),
                &Default::default(),
            )
            .expect("escaped quotes"),
            vec!["app", "a \"b c\"", "d \"e f\"", "g\\h $i"]
        );
    }

    #[test]
    fn tokenizes_tabs_and_expands_program_after_env_options() {
        let tabbed = prepare_command(
            "app\t--flag\t'keep\ttab'\targ",
            false,
            &Default::default(),
            &Default::default(),
        )
        .expect("tabbed Exec");
        assert_eq!(tabbed, vec!["app", "--flag", "keep\ttab", "arg"]);

        let home = std::env::var("HOME").unwrap_or_default();
        if !home.is_empty() {
            let expanded = prepare_command(
                "env -i -u WAYLAND_DISPLAY --chdir=/tmp FOO=1 ~/bin/app --ok",
                false,
                &Default::default(),
                &Default::default(),
            )
            .expect("env options Exec");
            assert_eq!(
                expanded,
                vec![
                    "env",
                    "-i",
                    "-u",
                    "WAYLAND_DISPLAY",
                    "--chdir=/tmp",
                    "FOO=1",
                    &format!("{home}/bin/app"),
                    "--ok",
                ]
            );
        }
    }

    #[test]
    fn rejects_field_code_executable_injection_after_env_or_assignments() {
        let files = ["/tmp/attacker.sh".into()];
        let urls = ["file:\x2f\x2f/tmp/attacker.sh".into()];
        let context = ExecContext {
            files: &files,
            urls: &urls,
            name: "/bin/sh",
            ..Default::default()
        };
        for exec in [
            "%f",
            "FOO=1 %f",
            "FOO=1 BAR=2 %u",
            "env %f",
            "/usr/bin/env -i %u",
            "FOO=1 /usr/bin/env -u PATH -- %c",
            "env -i",
            "FOO=1",
        ] {
            assert_eq!(
                prepare_command(exec, false, &context, &Default::default()),
                Err(PrepareError::NoProgram),
                "exec should be rejected: {exec}"
            );
        }
    }
}
