use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

fn configure_allocator() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
    }
}

fn main() -> ExitCode {
    configure_allocator();
    kaze_app::shell_identity::shell_application_identity();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("daemon");
    let result = match command {
        "daemon" | "--daemon" | "--daemonize" | "-d" => match args.get(1..) {
            Some([flag]) if matches!(flag.as_str(), "-h" | "--help") => {
                println!("Usage: kaze-shell [daemon | --daemon | -d]");
                Ok(())
            }
            Some([flag, ..]) => Err(format!("unknown daemon option: {flag}")),
            _ if command == "daemon" => run_daemon(|| Ok(())),
            _ => spawn_daemon().map_err(|e| e.to_string()),
        },
        "--daemon-child" if args.len() == 1 => daemon_child().map_err(|e| e.to_string()),
        "greeter" => kaze_app::greeter_runtime::run_greeter(&args[1..]),
        _ => return kaze_app::cli_dispatch::run_cli_args(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn spawn_daemon() -> io::Result<()> {
    let (parent, child) = UnixStream::pair()?;
    parent.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut process = Command::new(std::env::current_exe()?)
        .arg("--daemon-child")
        .env_remove("NOTIFY_SOCKET")
        .stdin(Stdio::null())
        .stdout(OwnedFd::from(child))
        .stderr(Stdio::null())
        .spawn()?;
    let mut status = String::new();
    if let Err(err) = parent.take(8192).read_to_string(&mut status) {
        let _ = process.kill();
        let _ = process.wait();
        return Err(err);
    }
    if status == "ready" {
        println!("kaze-shell started [pid: {}]", process.id());
        return Ok(());
    }
    let exit = process.wait()?;
    if status == "headless" && exit.success() {
        eprintln!("kaze-shell: WAYLAND_DISPLAY is not set; exiting headless");
        return Ok(());
    }
    Err(io::Error::other(if status.is_empty() {
        format!("daemon startup failed: {exit}")
    } else {
        status
    }))
}

fn daemon_child() -> io::Result<()> {
    let mut channel = Some(UnixStream::from(io::stdout().as_fd().try_clone_to_owned()?));
    if unsafe { libc::dup2(libc::STDERR_FILENO, libc::STDOUT_FILENO) } < 0
        || unsafe { libc::setsid() } < 0
    {
        return Err(io::Error::last_os_error());
    }
    let result = run_daemon(|| {
        if let Some(mut stream) = channel.take() {
            stream.write_all(b"ready").map_err(|err| err.to_string())?;
        }
        Ok(())
    });
    if let Some(mut stream) = channel {
        stream.write_all(
            result
                .as_ref()
                .err()
                .map_or("headless", String::as_str)
                .as_bytes(),
        )?;
    }
    result.map_err(io::Error::other)
}

fn run_daemon(ready: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let mut lock = kaze_app::SingleInstanceLock::new();
    if !lock
        .try_acquire()
        .map_err(|err| format!("could not acquire instance lock: {err}"))?
    {
        return Err("kaze-shell is already running".into());
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        kaze_app::shell_gui::run_live_wayland_shell_with_ready(ready)
    } else {
        eprintln!("kaze-shell: WAYLAND_DISPLAY is not set; exiting headless");
        Ok(())
    }
}
