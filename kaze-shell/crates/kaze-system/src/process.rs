use std::collections::BTreeMap;
use std::ffi::{CString, OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const DEFAULT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const TOKEN_NAMES: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

unsafe extern "C" {
    fn _Fork() -> libc::pid_t;
}

pub type EnvOverride = (OsString, Option<OsString>);

#[derive(Debug, Default)]
pub struct LaunchOptions<'a> {
    pub activation_token: &'a str,
    pub working_dir: Option<&'a Path>,
    pub env: &'a [EnvOverride],
}

pub(crate) fn executable(path: &Path) -> bool {
    path.is_file()
        && CString::new(path.as_os_str().as_bytes())
            .is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::X_OK) == 0 })
}

pub fn command_exists(name: impl AsRef<OsStr>) -> bool {
    let name = name.as_ref();
    if name.is_empty() {
        return false;
    }
    if name.as_bytes().contains(&b'/') {
        return executable(Path::new(name));
    }
    let path = std::env::var_os("PATH")
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| DEFAULT_PATH.into());
    std::env::split_paths(&path).any(|p| executable(&p.join(name)))
}

pub fn resolve_privilege_escalator() -> Option<&'static str> {
    ["run0", "pkexec"]
        .into_iter()
        .find(|name| command_exists(name))
}

fn invalid_input() -> io::Error {
    io::Error::from_raw_os_error(libc::EINVAL)
}

fn c_string(s: impl AsRef<OsStr>) -> io::Result<CString> {
    CString::new(s.as_ref().as_bytes()).map_err(|_| invalid_input())
}

fn pipe(flags: libc::c_int) -> io::Result<[OwnedFd; 2]> {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | flags) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut fds = fds.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
    for fd in &mut fds {
        if fd.as_raw_fd() <= libc::STDERR_FILENO {
            let moved = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) };
            if moved < 0 {
                return Err(io::Error::last_os_error());
            }
            *fd = unsafe { OwnedFd::from_raw_fd(moved) };
        }
    }
    Ok(fds)
}

fn reset_mask_and_fds() -> io::Result<()> {
    let mut signals = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
    unsafe {
        if libc::sigemptyset(signals.as_mut_ptr()) < 0
            || libc::sigprocmask(libc::SIG_SETMASK, signals.as_ptr(), std::ptr::null_mut()) < 0
            || libc::signal(libc::SIGPIPE, libc::SIG_DFL) == libc::SIG_ERR
            || libc::syscall(
                libc::SYS_close_range,
                3u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            ) < 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn valid_env_name(name: &OsStr) -> bool {
    !name.is_empty() && !name.as_bytes().contains(&b'=')
}

fn env_snapshot(overrides: &[EnvOverride], token: &str) -> BTreeMap<OsString, OsString> {
    let mut env = std::env::vars_os().collect::<BTreeMap<_, _>>();
    if !token.is_empty() {
        for name in TOKEN_NAMES {
            env.insert(name.into(), token.into());
        }
    }
    for (name, value) in overrides.iter().filter(|(name, _)| valid_env_name(name)) {
        if let Some(value) = value {
            env.insert(name.clone(), value.clone());
        } else {
            env.remove(name);
        }
    }
    env
}

fn write_int(fd: RawFd, value: libc::c_int) {
    let bytes = value.to_ne_bytes();
    while unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) } < 0 {
        if errno() != libc::EINTR {
            break;
        }
    }
}

fn errno() -> libc::c_int {
    unsafe { *libc::__errno_location() }
}

fn report_error(fd: RawFd, error: libc::c_int) -> ! {
    write_int(fd, error);
    unsafe { libc::_exit(127) }
}

fn wait_pid(pid: libc::pid_t) -> io::Result<libc::c_int> {
    let mut status = 0;
    while unsafe { libc::waitpid(pid, &mut status, 0) } < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(status)
}

pub fn launch_detached<S: AsRef<OsStr>>(
    args: &[S],
    options: &LaunchOptions<'_>,
) -> io::Result<libc::pid_t> {
    let args = args.iter().map(c_string).collect::<io::Result<Vec<_>>>()?;
    let program = args
        .first()
        .filter(|s| !s.as_bytes().is_empty())
        .ok_or_else(invalid_input)?;
    let env = env_snapshot(options.env, options.activation_token);
    let candidates = if program.as_bytes().contains(&b'/') {
        vec![program.clone()]
    } else {
        let path = env
            .get(OsStr::new("PATH"))
            .map_or(OsStr::new("/bin:/usr/bin"), OsString::as_os_str);
        std::env::split_paths(path)
            .map(|p| c_string(p.join(OsStr::from_bytes(program.as_bytes()))))
            .collect::<io::Result<_>>()?
    };
    let env = env
        .into_iter()
        .map(|(mut name, value)| {
            name.push("=");
            name.push(value);
            c_string(name)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let argv = args
        .iter()
        .map(|s| s.as_ptr())
        .chain([std::ptr::null()])
        .collect::<Vec<_>>();
    let envp = env
        .iter()
        .map(|s| s.as_ptr())
        .chain([std::ptr::null()])
        .collect::<Vec<_>>();
    let shell = c"/bin/sh";
    let mut shell_argv = vec![shell.as_ptr(), std::ptr::null()];
    shell_argv.extend_from_slice(&argv[1..]);
    let cwd = options
        .working_dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(c_string)
        .transpose()?;
    let [report_read, report_write] = pipe(0)?;
    let [status_read, status_write] = pipe(0)?;
    let report_fd = report_write.as_raw_fd();
    let status_fd = status_write.as_raw_fd();
    let intermediate = unsafe { libc::fork() };
    if intermediate < 0 {
        return Err(io::Error::last_os_error());
    }
    if intermediate == 0 {
        unsafe {
            libc::close(report_read.as_raw_fd());
            libc::close(status_read.as_raw_fd());
            if libc::setsid() < 0 {
                report_error(status_fd, errno());
            }
            let worker = _Fork();
            if worker < 0 {
                report_error(status_fd, errno());
            }
            if worker > 0 {
                write_int(report_fd, worker);
                libc::_exit(0);
            }
            libc::close(report_fd);
            if let Some(cwd) = &cwd {
                if libc::chdir(cwd.as_ptr()) < 0 {
                    report_error(status_fd, errno());
                }
            }
            let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
            if null < 0 {
                report_error(status_fd, errno());
            }
            for fd in 0..=2 {
                if libc::dup2(null, fd) < 0 {
                    report_error(status_fd, errno());
                }
            }
            if reset_mask_and_fds().is_err() {
                report_error(status_fd, errno());
            }
            let mut denied = false;
            let mut last = libc::ENOENT;
            for candidate in &candidates {
                libc::execve(candidate.as_ptr(), argv.as_ptr(), envp.as_ptr());
                last = errno();
                match last {
                    libc::ENOEXEC => {
                        shell_argv[1] = candidate.as_ptr();
                        libc::execve(shell.as_ptr(), shell_argv.as_ptr(), envp.as_ptr());
                        report_error(status_fd, errno());
                    }
                    libc::EACCES => denied = true,
                    libc::ENOENT
                    | libc::ENOTDIR
                    | libc::ESTALE
                    | libc::ENODEV
                    | libc::ETIMEDOUT => (),
                    _ => report_error(status_fd, last),
                }
            }
            report_error(status_fd, if denied { libc::EACCES } else { last });
        }
    }
    drop(report_write);
    drop(status_write);
    let status = wait_pid(intermediate)?;
    let mut exec_error = [0; size_of::<libc::c_int>()];
    let mut status_file = File::from(status_read);
    let n = loop {
        match status_file.read(&mut exec_error[..1]) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => break result?,
        }
    };
    if n != 0 {
        status_file.read_exact(&mut exec_error[1..])?;
        return Err(io::Error::from_raw_os_error(libc::c_int::from_ne_bytes(
            exec_error,
        )));
    }
    if !libc::WIFEXITED(status) || libc::WEXITSTATUS(status) != 0 {
        return Err(io::Error::other("detached process setup failed"));
    }
    let mut pid = [0; size_of::<libc::pid_t>()];
    File::from(report_read).read_exact(&mut pid)?;
    Ok(libc::pid_t::from_ne_bytes(pid))
}

#[derive(Debug)]
pub struct Cancellation(OwnedFd);

impl Cancellation {
    pub fn new() -> io::Result<Self> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub fn cancel(&self) {
        let value = 1u64.to_ne_bytes();
        while unsafe { libc::write(self.0.as_raw_fd(), value.as_ptr().cast(), value.len()) } < 0 {
            if errno() != libc::EINTR {
                break;
            }
        }
    }

    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let mut pfd = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        unsafe { libc::poll(&mut pfd, 1, ms) > 0 && (pfd.revents & libc::POLLIN) != 0 }
    }
}

#[derive(Debug)]
pub struct RunOptions<'a> {
    pub timeout: Option<Duration>,
    pub max_output_bytes: usize,
    pub cancel: Option<&'a Cancellation>,
    pub env: &'a [EnvOverride],
    pub stdin_data: Option<&'a [u8]>,
}

impl Default for RunOptions<'_> {
    fn default() -> Self {
        Self {
            timeout: None,
            max_output_bytes: usize::MAX,
            cancel: None,
            env: &[],
            stdin_data: None,
        }
    }
}

#[derive(Debug)]
pub struct RunResult {
    pub exit_code: i32,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    pub timed_out: bool,
    pub out_truncated: bool,
    pub err_truncated: bool,
}

impl RunResult {
    pub fn success(&self) -> bool {
        self.exit_code == 0 && !self.timed_out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

fn nonblocking(fd: RawFd, enabled: bool) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    let updated = if enabled {
        flags | libc::O_NONBLOCK
    } else {
        flags & !libc::O_NONBLOCK
    };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, updated) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum DrainBudget {
    Reads(usize),
    FinalBytes(usize),
}

#[derive(Default)]
struct Capture {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Capture {
    fn drain(
        &mut self,
        fd: &mut Option<impl Read>,
        limit: usize,
        budget: DrainBudget,
        mut on_output: impl FnMut(&[u8]),
    ) -> io::Result<()> {
        let Some(input) = fd else { return Ok(()) };
        let mut buffer = [0; 8192];
        let mut reads = 0usize;
        let mut drained_bytes = 0usize;
        loop {
            match budget {
                DrainBudget::Reads(max_reads) if reads >= max_reads => break,
                DrainBudget::FinalBytes(max_bytes) if drained_bytes >= max_bytes => {
                    self.truncated = true;
                    break;
                }
                _ => {}
            }
            match input.read(&mut buffer) {
                Ok(0) => {
                    *fd = None;
                    break;
                }
                Ok(n) => {
                    reads += 1;
                    drained_bytes = drained_bytes.saturating_add(n);
                    on_output(&buffer[..n]);
                    let keep = n.min(limit.saturating_sub(self.bytes.len()));
                    self.bytes.extend_from_slice(&buffer[..keep]);
                    self.truncated |= keep < n;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn trim(&mut self) {
        while self
            .bytes
            .last()
            .is_some_and(|c| matches!(c, b'\n' | b'\r'))
        {
            self.bytes.pop();
        }
    }
}

fn pollfd(fd: RawFd) -> libc::pollfd {
    pollfd_events(fd, libc::POLLIN)
}

fn pollfd_events(fd: RawFd, events: libc::c_short) -> libc::pollfd {
    libc::pollfd {
        fd,
        events,
        revents: 0,
    }
}

fn fd(value: &Option<impl AsRawFd>) -> RawFd {
    value.as_ref().map_or(-1, AsRawFd::as_raw_fd)
}

pub fn run<S: AsRef<OsStr>>(args: &[S], options: &RunOptions<'_>) -> io::Result<RunResult> {
    run_streaming(args, options, |_, _| {})
}

pub fn run_streaming<S: AsRef<OsStr>>(
    args: &[S],
    options: &RunOptions<'_>,
    mut on_output: impl FnMut(OutputStream, &[u8]),
) -> io::Result<RunResult> {
    let (program, args) = args
        .split_first()
        .filter(|(program, _)| !program.as_ref().is_empty())
        .ok_or_else(invalid_input)?;
    let [out_read, out_write] = pipe(0)?;
    let [err_read, err_write] = pipe(0)?;
    nonblocking(out_read.as_raw_fd(), true)?;
    nonblocking(err_read.as_raw_fd(), true)?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .process_group(0)
        .stdout(Stdio::from(out_write))
        .stderr(Stdio::from(err_write));
    let (mut stdin_write, stdin_bytes) = if let Some(input) = options.stdin_data {
        let [read, write] = pipe(0)?;
        cmd.stdin(Stdio::from(read));
        if input.is_empty() {
            (None, input)
        } else {
            nonblocking(write.as_raw_fd(), true)?;
            (Some(File::from(write)), input)
        }
    } else {
        cmd.stdin(Stdio::null());
        (None, &[][..])
    };
    let mut stdin_offset = 0;
    for (name, value) in options.env.iter().filter(|(name, _)| valid_env_name(name)) {
        if let Some(value) = value {
            cmd.env(name, value);
        } else {
            cmd.env_remove(name);
        }
    }
    unsafe {
        cmd.pre_exec(reset_mask_and_fds);
    }
    let child = cmd.spawn()?;
    drop(cmd);
    let mut child = RunChild(child, false);
    let pid = child.0.id() as libc::pid_t;
    let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if pidfd < 0 {
        return Err(io::Error::last_os_error());
    }
    let pidfd = unsafe { OwnedFd::from_raw_fd(pidfd as RawFd) };
    let mut out_read = Some(File::from(out_read));
    let mut err_read = Some(File::from(err_read));
    let (mut out, mut err) = (Capture::default(), Capture::default());
    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        let mut fds = [
            pollfd(pidfd.as_raw_fd()),
            pollfd(fd(&out_read)),
            pollfd(fd(&err_read)),
            pollfd(options.cancel.map_or(-1, |c| c.0.as_raw_fd())),
            pollfd_events(fd(&stdin_write), libc::POLLOUT),
        ];
        let remaining = options.timeout.map(|t| t.saturating_sub(start.elapsed()));
        let wait_ms = remaining.map_or(-1, |t| {
            t.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32
        });
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait_ms) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if fds[0].revents != 0 {
            let status = child.0.wait()?;
            child.1 = true;
            break status;
        }
        if fds[3].revents != 0 || options.timeout.is_some_and(|t| start.elapsed() >= t) {
            timed_out = true;
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
            let mut wait_fd = [pollfd(pidfd.as_raw_fd())];
            let _ = unsafe { libc::poll(wait_fd.as_mut_ptr(), 1, 100) };
            break child.kill_and_wait()?;
        }
        if fds[4].revents != 0 {
            let mut close_stdin =
                fds[4].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0;
            if !close_stdin {
                if let Some(writer) = stdin_write.as_mut() {
                    for _ in 0..32 {
                        if stdin_offset >= stdin_bytes.len() {
                            close_stdin = true;
                            break;
                        }
                        match writer.write(&stdin_bytes[stdin_offset..]) {
                            Ok(0) => {
                                close_stdin = true;
                                break;
                            }
                            Ok(n) => {
                                stdin_offset += n;
                                if stdin_offset >= stdin_bytes.len() {
                                    close_stdin = true;
                                    break;
                                }
                            }
                            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                                close_stdin = true;
                                break;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
            if close_stdin {
                stdin_write = None;
            }
        }
        out.drain(
            &mut out_read,
            options.max_output_bytes,
            DrainBudget::Reads(32),
            |bytes| on_output(OutputStream::Stdout, bytes),
        )?;
        err.drain(
            &mut err_read,
            options.max_output_bytes,
            DrainBudget::Reads(32),
            |bytes| on_output(OutputStream::Stderr, bytes),
        )?;
    };
    drop(stdin_write);
    let final_bytes = options
        .max_output_bytes
        .saturating_add(1024 * 1024)
        .max(32 * 1024 * 1024);
    out.drain(
        &mut out_read,
        options.max_output_bytes,
        DrainBudget::FinalBytes(final_bytes),
        |bytes| on_output(OutputStream::Stdout, bytes),
    )?;
    err.drain(
        &mut err_read,
        options.max_output_bytes,
        DrainBudget::FinalBytes(final_bytes),
        |bytes| on_output(OutputStream::Stderr, bytes),
    )?;
    out.trim();
    err.trim();
    Ok(RunResult {
        exit_code: status
            .code()
            .or_else(|| status.signal().map(|s| 128 + s))
            .unwrap_or(-1),
        out: out.bytes,
        err: err.bytes,
        out_truncated: out.truncated,
        err_truncated: err.truncated,
        timed_out,
    })
}

struct RunChild(std::process::Child, bool);

impl RunChild {
    fn kill_and_wait(&mut self) -> io::Result<std::process::ExitStatus> {
        let pid = self.0.id() as libc::pid_t;
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
        let _ = self.0.kill();
        let result = self.0.wait();
        self.1 = true;
        result
    }
}

impl Drop for RunChild {
    fn drop(&mut self) {
        if !self.1 {
            let _ = self.kill_and_wait();
        }
    }
}

pub fn run_shell(command: &str, options: &RunOptions<'_>) -> io::Result<RunResult> {
    if command.is_empty() {
        return Err(invalid_input());
    }
    run(&["/bin/sh", "-lc", command], options)
}

pub fn launch_shell(command: &str, options: &LaunchOptions<'_>) -> io::Result<libc::pid_t> {
    if command.is_empty() {
        return Err(invalid_input());
    }
    launch_detached(&["/bin/sh", "-lc", command], options)
}

pub fn escape_systemd_unit_name(name: &str) -> String {
    let mut result = String::new();
    for c in name.bytes() {
        if c.is_ascii_alphanumeric() || b":_.".contains(&c) {
            result.push(char::from(c));
        } else {
            let _ = write!(result, "\\x{c:02x}");
        }
    }
    result
}

pub fn cgroup_indicates_systemd_user_manager(contents: &str, uid: u32) -> bool {
    contents.contains(&format!("/user@{uid}.service/"))
}

pub fn running_under_systemd_user_manager() -> bool {
    static MANAGED: OnceLock<bool> = OnceLock::new();
    *MANAGED.get_or_init(|| {
        fs::read_to_string("/proc/self/cgroup")
            .is_ok_and(|s| cgroup_indicates_systemd_user_manager(&s, unsafe { libc::getuid() }))
    })
}

pub async fn start_systemd_service<S: AsRef<OsStr>>(
    args: &[S],
    app_name: &str,
    options: &LaunchOptions<'_>,
) -> io::Result<()> {
    if args.first().is_none_or(|arg| arg.as_ref().is_empty()) {
        return Err(invalid_input());
    }
    let mut command = Command::new("systemd-run");
    command.args([
        "--user",
        "--slice=app.slice",
        "--property=ExitType=cgroup",
        "--property=OOMPolicy=continue",
        "--expand-environment=no",
    ]);
    if !app_name.is_empty() {
        command.arg(format!(
            "--unit=app-{}@{}.service",
            escape_systemd_unit_name(app_name),
            uuid::Uuid::new_v4().simple()
        ));
    }
    if let Some(cwd) = options.working_dir.filter(|p| !p.as_os_str().is_empty()) {
        let mut arg = OsString::from("--working-directory=");
        arg.push(cwd);
        command.arg(arg);
    }
    let env = env_snapshot(options.env, options.activation_token);
    for name in env.keys().filter(|name| {
        name.as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    }) {
        command.arg("-E").arg(name);
    }
    command
        .env_clear()
        .envs(env)
        .arg("--")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    unsafe {
        command.pre_exec(reset_mask_and_fds);
    }
    let result = tokio::process::Command::from(command)
        .kill_on_drop(true)
        .output()
        .await?;
    if result.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            String::from_utf8_lossy(&result.stderr).into_owned(),
        ))
    }
}

pub fn notify_service_ready(path: &OsStr) -> io::Result<()> {
    use std::os::linux::net::SocketAddrExt;
    let address = match path.as_bytes() {
        [] => return Ok(()),
        [b'@', rest @ ..] => SocketAddr::from_abstract_name(rest)?,
        [b'/', ..] => SocketAddr::from_pathname(path)?,
        _ => return Err(invalid_input()),
    };
    UnixDatagram::unbound()?.send_to_addr(b"READY=1", &address)?;
    Ok(())
}

pub fn is_direct_systemd_service(pid: libc::pid_t, systemd_pid: &str) -> bool {
    pid > 0 && !systemd_pid.starts_with('+') && systemd_pid.parse() == Ok(pid)
}

fn proc_command_lines() -> impl Iterator<Item = String> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            if !entry.file_name().as_bytes().iter().all(u8::is_ascii_digit) {
                return None;
            }
            let bytes = fs::read(entry.path().join("cmdline")).ok()?;
            let text = String::from_utf8_lossy(&bytes).replace('\0', " ");
            let text = text.trim_end_matches(' ');
            (!text.is_empty()).then(|| format!(" {text} "))
        })
}

pub fn command_line_matches_all(needles: &[&str]) -> bool {
    !needles.is_empty()
        && needles.iter().all(|s| !s.is_empty())
        && proc_command_lines().any(|line| needles.iter().all(|s| line.contains(s)))
}

pub fn desktop_portal_available() -> bool {
    let mut portal = false;
    let mut backend = false;
    for line in proc_command_lines() {
        portal |= line.contains("xdg-desktop-portal ");
        backend |= [
            "xdg-desktop-portal-wlr ",
            "xdg-desktop-portal-hyprland ",
            "xdg-desktop-portal-gnome ",
            "xdg-desktop-portal-kde ",
            "niri-screenshare ",
        ]
        .iter()
        .any(|s| line.contains(s));
        if portal && backend {
            return true;
        }
    }
    false
}

pub(crate) fn nonempty_env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|s| !s.is_empty())
}

pub(crate) fn data_home() -> Option<PathBuf> {
    nonempty_env("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| nonempty_env("HOME").map(|p| PathBuf::from(p).join(".local/share")))
}

pub fn flatpak_app_installed(id: &str) -> bool {
    if id.is_empty() || id.contains(['/', '\\', '\0']) || id.contains("..") {
        return false;
    }
    let dirs =
        nonempty_env("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    data_home()
        .into_iter()
        .chain(std::env::split_paths(&dirs).filter(|p| !p.as_os_str().is_empty()))
        .chain([PathBuf::from("/var/lib")])
        .any(|p| p.join("flatpak/app").join(id).exists())
}

pub fn launch_first_available<S: AsRef<OsStr>>(variants: &[&[S]]) -> io::Result<libc::pid_t> {
    let mut error = io::Error::from_raw_os_error(libc::ENOENT);
    for args in variants {
        if args.first().is_some_and(command_exists) {
            match launch_detached(args, &LaunchOptions::default()) {
                Ok(pid) => return Ok(pid),
                Err(e) => error = e,
            }
        }
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn detached_reports_exec_and_chdir_errno() {
        let options = LaunchOptions::default();
        assert_eq!(
            launch_detached(&["/this-path-does-not-exist/anywhere"], &options)
                .expect_err("missing program")
                .raw_os_error(),
            Some(libc::ENOENT)
        );
        let directory = tempfile::tempdir().expect("temp directory");
        let bad_dir = directory.path().join("missing");
        let options = LaunchOptions {
            working_dir: Some(&bad_dir),
            ..options
        };
        assert_eq!(
            launch_detached(&["/bin/true"], &options)
                .expect_err("missing directory")
                .raw_os_error(),
            Some(libc::ENOENT)
        );
    }

    #[test]
    fn detached_sets_session_cwd_and_tokens_and_executes_plain_script() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join("script");
        fs::write(
            &path,
            concat!(
                "read -r pid comm state ppid pgid sid rest < /proc/$$/stat && ",
                "printf '%s %s\\n%s:%s:%s' \"$pid\" \"$sid\" \"$PWD\" ",
                "\"$XDG_ACTIVATION_TOKEN\" \"$DESKTOP_STARTUP_ID\" > tmp && exec mv tmp result"
            ),
        )
        .expect("write script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("make executable");
        let options = LaunchOptions {
            activation_token: "token with spaces",
            working_dir: Some(directory.path()),
            ..Default::default()
        };
        let pid = launch_detached(&["./script"], &options).expect("detached script");
        assert!(pid > 0);
        let start = Instant::now();
        let output = loop {
            match fs::read_to_string(directory.path().join("result")) {
                Ok(output) => break output,
                Err(e)
                    if e.kind() == io::ErrorKind::NotFound
                        && start.elapsed() < Duration::from_secs(2) =>
                {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("script output: {e}"),
            }
        };
        let (ids, output) = output.split_once('\n').expect("script process IDs");
        let (child_pid, session) = ids.split_once(' ').expect("script PID and session ID");
        assert_eq!(child_pid.parse::<libc::pid_t>(), Ok(pid));
        let session = session.parse::<libc::pid_t>().expect("valid session ID");
        assert!(session > 0 && session != pid);
        assert_ne!(session, unsafe { libc::getsid(0) });
        assert_eq!(
            output,
            format!(
                "{}:token with spaces:token with spaces",
                directory.path().display()
            )
        );
    }

    #[test]
    fn async_signal_safe_fork_child_exits_cleanly() {
        let pid = unsafe { _Fork() };
        if pid == 0 {
            unsafe { libc::_exit(0) }
        }
        assert!(pid > 0, "_Fork: {}", io::Error::last_os_error());
        let status = wait_pid(pid).expect("reap _Fork child");
        assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0);
    }

    #[test]
    fn captures_both_streams_and_input_with_limit() {
        let options = RunOptions {
            max_output_bytes: 4,
            stdin_data: Some(b"input"),
            ..Default::default()
        };
        let mut streamed = Vec::new();
        let result = run_streaming(
            &["/bin/sh", "-c", "cat; printf 'err\\n' >&2; exit 9"],
            &options,
            |stream, chunk| {
                if stream == OutputStream::Stdout {
                    streamed.extend_from_slice(chunk);
                }
            },
        )
        .expect("capture child output");
        assert_eq!(streamed, b"input");
        assert_eq!(result.out, b"inpu");
        assert_eq!(result.err, b"err");
        assert_eq!(result.exit_code, 9);
        assert!(result.out_truncated && !result.err_truncated);
    }

    #[test]
    fn timeout_and_cancellation_end_child_group() {
        let args = ["/bin/sh", "-c", "sleep 10 & wait"];
        let result = run(
            &args,
            &RunOptions {
                timeout: Some(Duration::from_millis(20)),
                ..Default::default()
            },
        )
        .expect("time out test child");
        assert!(result.timed_out && !result.success());
        let cancel = Cancellation::new().expect("create cancellation event");
        cancel.cancel();
        let result = run(
            &args,
            &RunOptions {
                cancel: Some(&cancel),
                ..Default::default()
            },
        )
        .expect("cancel test child");
        assert!(result.timed_out && !result.success());
    }

    #[test]
    fn child_does_not_inherit_extra_fds_or_a_blocked_sigterm() {
        let test = std::thread::spawn(|| {
            let file = File::open("/dev/null").expect("open test file");
            let leaked = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 100) };
            assert!(leaked >= 100);
            let leaked = unsafe { OwnedFd::from_raw_fd(leaked) };
            let mut signals = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
            unsafe {
                assert_eq!(libc::sigemptyset(signals.as_mut_ptr()), 0);
                assert_eq!(libc::sigaddset(signals.as_mut_ptr(), libc::SIGTERM), 0);
                assert_eq!(
                    libc::pthread_sigmask(libc::SIG_BLOCK, signals.as_ptr(), std::ptr::null_mut()),
                    0
                );
            }
            let script = format!(
                "[ ! -e /proc/self/fd/{} ] || exit 98; kill -TERM $$; exit 99",
                leaked.as_raw_fd()
            );
            let result = run(&["/bin/sh", "-c", &script], &RunOptions::default())
                .expect("capture shell exit");
            assert_eq!(result.exit_code, 128 + libc::SIGTERM);
        });
        test.join().expect("signal test thread");
    }

    #[tokio::test]
    async fn constructs_service_command_without_contacting_systemd() {
        let dir = tempfile::tempdir().expect("fixture directory");
        let binary = dir.path().join("systemd-run");
        let report = dir.path().join("report");
        fs::write(&binary, "#!/bin/sh\nprintf '%s\\n' \"$XDG_ACTIVATION_TOKEN\" \"$DESKTOP_STARTUP_ID\" \"$@\" > \"$REPORT\"\n").expect("write fixture command");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))
            .expect("make fixture executable");
        let env = [
            ("PATH".into(), Some(dir.path().as_os_str().into())),
            ("REPORT".into(), Some(report.as_os_str().into())),
        ];
        let options = LaunchOptions {
            activation_token: "test token",
            working_dir: Some(dir.path()),
            env: &env,
        };
        start_systemd_service(&["app", "$VARIABLE", "two words"], "an-app", &options)
            .await
            .expect("fixture service command");
        let report = fs::read_to_string(report).expect("report written");
        assert!(report.starts_with("test token\ntest token\n--user\n--slice=app.slice\n--property=ExitType=cgroup\n--property=OOMPolicy=continue\n--expand-environment=no\n"));
        assert!(report
            .lines()
            .any(|line| line.starts_with(r"--unit=app-an\x2dapp@") && line.ends_with(".service")));
        assert!(report.ends_with("--\napp\n$VARIABLE\ntwo words\n"));
    }

    #[test]
    fn recognizes_user_manager_and_escapes_unit_name() {
        assert!(cgroup_indicates_systemd_user_manager(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/a.service\n",
            1000
        ));
        assert!(!cgroup_indicates_systemd_user_manager(
            "1:name=systemd:/user.slice/user-1000.slice/session-1.scope\n",
            1000
        ));
        assert_eq!(
            escape_systemd_unit_name("org.Example_a:1-hi/\u{e9}"),
            r"org.Example_a:1\x2dhi\x2f\xc3\xa9"
        );
        assert!(is_direct_systemd_service(42, "42"));
        assert!(!is_direct_systemd_service(42, "+42"));
    }

    #[test]
    fn pumps_large_stdin_above_pipe_capacity() {
        let payload = vec![b'a'; 200 * 1024];
        let result = run(
            &["/bin/sh", "-c", "cat"],
            &RunOptions {
                timeout: Some(Duration::from_secs(5)),
                stdin_data: Some(&payload),
                ..Default::default()
            },
        )
        .expect("run cat with large stdin");
        assert!(result.success());
        assert_eq!(result.out, payload);

        let early = run(
            &["/bin/sh", "-c", "exit 0"],
            &RunOptions {
                timeout: Some(Duration::from_secs(5)),
                stdin_data: Some(&payload),
                ..Default::default()
            },
        )
        .expect("run child that ignores large stdin");
        assert!(early.success());
    }

    #[test]
    fn final_drain_captures_more_than_256k_without_silent_loss() {
        struct ChunkedReader {
            data: Vec<u8>,
            offset: usize,
            chunk: usize,
        }
        impl Read for ChunkedReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.offset >= self.data.len() {
                    return Ok(0);
                }
                let n = (self.data.len() - self.offset)
                    .min(self.chunk)
                    .min(buf.len());
                buf[..n].copy_from_slice(&self.data[self.offset..self.offset + n]);
                self.offset += n;
                Ok(n)
            }
        }

        let payload = vec![b'x'; 320 * 1024];
        let mut reader = Some(ChunkedReader {
            data: payload.clone(),
            offset: 0,
            chunk: 64,
        });
        let mut capture = Capture::default();
        let mut streamed = 0usize;
        capture
            .drain(
                &mut reader,
                512 * 1024,
                DrainBudget::FinalBytes(32 * 1024 * 1024),
                |chunk| streamed += chunk.len(),
            )
            .expect("drain full small-chunk stream");
        assert!(reader.is_none());
        assert!(!capture.truncated);
        assert_eq!(streamed, payload.len());
        assert_eq!(capture.bytes.len(), payload.len());

        struct InfiniteReader;
        impl Read for InfiniteReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                buf.fill(b'a');
                Ok(buf.len())
            }
        }
        let mut infinite = Some(InfiniteReader);
        let mut bounded = Capture::default();
        bounded
            .drain(
                &mut infinite,
                64 * 1024,
                DrainBudget::FinalBytes(128 * 1024),
                |_| {},
            )
            .expect("bounded drain");
        assert!(bounded.truncated);
        assert_eq!(bounded.bytes.len(), 64 * 1024);
    }

    #[test]
    fn run_streaming_attaches_null_stdin_when_none() {
        let result = run_streaming(
            &["/bin/sh", "-c", "cat"],
            &RunOptions {
                timeout: Some(Duration::from_secs(2)),
                ..RunOptions::default()
            },
            |_, _| {},
        )
        .expect("cat with null stdin");
        assert_eq!(result.exit_code, 0);
        assert!(!result.timed_out);
    }
}
