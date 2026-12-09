use crate::dmenu_ipc::{peer_matches_euid, MAX_FRAME};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::Path,
    time::Duration,
};

pub fn run_cli(
    args: impl IntoIterator<Item = String>,
    input: impl Read,
    mut output: impl Write,
) -> io::Result<bool> {
    let parsed = parse_cli_args(args)?;
    if parsed.help {
        writeln!(
            output,
            "Usage: kaze-shell dmenu [--prompt TEXT] [--timeout SECS]\nRead launcher choices from stdin and print the selection."
        )?;
        return Ok(true);
    }
    run_with_timeout(
        &crate::dmenu_socket_path::resolve_dmenu_socket_path()?,
        parsed.prompt.as_deref().unwrap_or_default(),
        parsed.timeout,
        input,
        output,
    )
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedDmenuArgs {
    help: bool,
    prompt: Option<String>,
    timeout: Option<Duration>,
}

fn parse_timeout_secs(raw: &str) -> io::Result<Duration> {
    let secs = raw.trim().parse::<u64>().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid timeout seconds (expected 1..=3600)",
        )
    })?;
    if !(1..=3600).contains(&secs) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "timeout out of range (expected 1..=3600)",
        ));
    }
    Ok(Duration::from_secs(secs))
}

fn parse_cli_args(args: impl IntoIterator<Item = String>) -> io::Result<ParsedDmenuArgs> {
    let mut parsed = ParsedDmenuArgs::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            parsed.help = true;
            return Ok(parsed);
        }
        if arg == "--prompt" || arg == "-p" {
            if parsed.prompt.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "duplicate prompt option",
                ));
            }
            parsed.prompt = Some(args.next().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "missing prompt text")
            })?);
            continue;
        }
        if let Some(val) = arg
            .strip_prefix("--prompt=")
            .or_else(|| arg.strip_prefix("-p="))
        {
            if parsed.prompt.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "duplicate prompt option",
                ));
            }
            parsed.prompt = Some(val.to_owned());
            continue;
        }
        if arg == "--timeout" {
            if parsed.timeout.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "duplicate timeout option",
                ));
            }
            let raw = args.next().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "missing timeout seconds")
            })?;
            parsed.timeout = Some(parse_timeout_secs(&raw)?);
            continue;
        }
        if let Some(raw) = arg.strip_prefix("--timeout=") {
            if parsed.timeout.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "duplicate timeout option",
                ));
            }
            parsed.timeout = Some(parse_timeout_secs(raw)?);
            continue;
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unknown or duplicate dmenu option",
        ));
    }
    Ok(parsed)
}

pub fn run(path: &Path, prompt: &str, input: impl Read, output: impl Write) -> io::Result<bool> {
    run_with_timeout(path, prompt, None, input, output)
}

pub fn run_with_timeout(
    path: &Path,
    prompt: &str,
    timeout: Option<Duration>,
    input: impl Read,
    mut output: impl Write,
) -> io::Result<bool> {
    if prompt.contains(['\r', '\n']) || prompt.len() >= MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid prompt",
        ));
    }
    let mut frame = Vec::from(prompt.as_bytes());
    frame.push(b'\n');
    input
        .take((MAX_FRAME + 1 - frame.len()) as u64)
        .read_to_end(&mut frame)?;
    if frame.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "too many candidates",
        ));
    }
    let mut stream = UnixStream::connect(path)?;
    if !peer_matches_euid(stream.as_raw_fd()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "dmenu peer UID mismatch",
        ));
    }
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.set_read_timeout(timeout)?;
    stream.write_all(&frame)?;
    stream.shutdown(Shutdown::Write)?;
    let mut response = Vec::new();
    match stream
        .take((MAX_FRAME + 1) as u64)
        .read_to_end(&mut response)
    {
        Ok(_) => {}
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            return Ok(false);
        }
        Err(err) => return Err(err),
    }
    if response.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "selection too long",
        ));
    }
    output.write_all(&response)?;
    Ok(!response.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{parse_cli_args, run_cli, run_with_timeout};
    use std::{
        io::{self, Read, Write},
        os::unix::net::UnixListener,
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    fn unique_socket_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaze-dmenu-cli-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp socket dir");
        dir
    }

    #[test]
    fn parses_prompt_equals_timeout_and_rejects_invalid_args() {
        let parsed = parse_cli_args(["--prompt=Pick > ".to_owned(), "--timeout=15".to_owned()])
            .expect("parse valid args");
        assert_eq!(parsed.prompt.as_deref(), Some("Pick > "));
        assert_eq!(parsed.timeout, Some(Duration::from_secs(15)));

        let short = parse_cli_args(["-p=Run".to_owned(), "--timeout".to_owned(), "5".to_owned()])
            .expect("parse short prompt and timeout");
        assert_eq!(short.prompt.as_deref(), Some("Run"));
        assert_eq!(short.timeout, Some(Duration::from_secs(5)));

        for bad in [
            vec!["--timeout", "0"],
            vec!["--timeout", "3601"],
            vec!["--timeout", "abc"],
            vec!["--timeout=5", "--timeout=6"],
            vec!["--prompt=a", "-p", "b"],
            vec!["--bogus"],
        ] {
            let err = parse_cli_args(bad.into_iter().map(str::to_owned))
                .expect_err("expected InvalidInput");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }

        let mut out = Vec::new();
        assert!(run_cli(["--help".to_owned()], io::empty(), &mut out).expect("help succeeds"));
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("--timeout SECS"));
    }

    #[test]
    fn roundtrip_selection_and_silent_server_timeout() {
        let dir = unique_socket_dir();
        let sock = dir.join("dmenu.sock");
        let listener = UnixListener::bind(&sock).expect("bind unix socket");
        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().expect("accept first");
            let mut req = String::new();
            conn.read_to_string(&mut req).expect("read req");
            assert_eq!(req, "Pick > \nalpha\nbeta\n");
            conn.write_all(b"beta\n").expect("write selection");
            drop(conn);

            let (mut conn2, _) = listener.accept().expect("accept second");
            let mut req2 = String::new();
            conn2.read_to_string(&mut req2).expect("read req2");
            thread::sleep(Duration::from_millis(250));
            drop(conn2);
        });

        let mut out = Vec::new();
        let selected = run_with_timeout(
            &sock,
            "Pick > ",
            Some(Duration::from_secs(2)),
            &b"alpha\nbeta\n"[..],
            &mut out,
        )
        .expect("selection roundtrip");
        assert!(selected);
        assert_eq!(out, b"beta\n");

        let mut out2 = Vec::new();
        let timed_out = run_with_timeout(
            &sock,
            "Wait > ",
            Some(Duration::from_millis(60)),
            &b"one\n"[..],
            &mut out2,
        )
        .expect("timeout should return Ok(false)");
        assert!(!timed_out);
        assert!(out2.is_empty());

        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
