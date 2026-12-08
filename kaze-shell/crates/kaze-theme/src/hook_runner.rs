use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::panic::{self, AssertUnwindSafe};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kaze_core::core::log::Logger;

const LOG: Logger<'static> = Logger::new("hook_runner");
const MAX_HOOK_OUTPUT_BYTES: usize = 8 * 1024;
const MAX_QUEUED_HOOKS: usize = 64;

pub type FailureCallback = Arc<dyn Fn(String) + Send + Sync + 'static>;

pub struct HookRunner {
    state: Arc<State>,
}

struct State {
    work: Mutex<Work>,
    idle: Condvar,
    max_concurrent: usize,
    cancel: Option<Arc<AtomicBool>>,
    timeout: Option<Duration>,
}

#[derive(Default)]
struct Work {
    queue: VecDeque<QueuedHook>,
    running: usize,
    current_generation: u64,
    shutdown: bool,
}

impl Work {
    fn is_idle(&self) -> bool {
        self.queue.is_empty() && self.running == 0
    }
}

struct QueuedHook {
    command: String,
    generation: u64,
    on_failure: Option<FailureCallback>,
}

impl Default for HookRunner {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MAX_CONCURRENT, None)
    }
}

impl HookRunner {
    pub const DEFAULT_MAX_CONCURRENT: usize = 4;
    pub const DEFAULT_HOOK_TIMEOUT: Duration = Duration::from_secs(30);

    pub fn new(max_concurrent: usize, cancel: Option<Arc<AtomicBool>>) -> Self {
        Self::with_timeout(max_concurrent, cancel, Some(Self::DEFAULT_HOOK_TIMEOUT))
    }

    pub fn with_timeout(
        max_concurrent: usize,
        cancel: Option<Arc<AtomicBool>>,
        timeout: Option<Duration>,
    ) -> Self {
        Self {
            state: Arc::new(State {
                work: Mutex::new(Work::default()),
                idle: Condvar::new(),
                max_concurrent: if max_concurrent == 0 {
                    Self::DEFAULT_MAX_CONCURRENT
                } else {
                    max_concurrent
                },
                cancel,
                timeout,
            }),
        }
    }

    pub fn enqueue(
        &self,
        command: impl Into<String>,
        generation: u64,
        on_failure: Option<FailureCallback>,
    ) {
        let command = command.into();
        if command.is_empty() {
            return;
        }
        {
            let mut work = self.state.work.lock().expect("hook work lock poisoned");
            if work.shutdown || generation < work.current_generation {
                return;
            }
            while work.queue.len() >= MAX_QUEUED_HOOKS {
                let _ = work.queue.pop_front();
            }
            work.queue.push_back(QueuedHook {
                command,
                generation,
                on_failure,
            });
        }
        Self::pump(&self.state);
    }

    pub fn invalidate_before(&self, generation: u64) {
        let mut work = self.state.work.lock().expect("hook work lock poisoned");
        if generation <= work.current_generation {
            return;
        }
        work.current_generation = generation;
        work.queue.retain(|hook| hook.generation >= generation);
        if work.is_idle() {
            self.state.idle.notify_all();
        }
    }

    pub fn wait_idle(&self) {
        let work = self.state.work.lock().expect("hook work lock poisoned");
        drop(
            self.state
                .idle
                .wait_while(work, |work| !work.shutdown && !work.is_idle())
                .expect("hook work lock poisoned"),
        );
    }

    pub fn request_shutdown(&self) {
        let mut work = self.state.work.lock().expect("hook work lock poisoned");
        work.shutdown = true;
        let queued = std::mem::take(&mut work.queue);
        self.state.idle.notify_all();
        drop(work);
        drop(queued);
    }

    pub fn pending_count(&self) -> usize {
        let work = self.state.work.lock().expect("hook work lock poisoned");
        work.queue.len() + work.running
    }

    fn pump(state: &Arc<State>) {
        loop {
            let hook = {
                let mut work = state.work.lock().expect("hook work lock poisoned");
                if work.is_idle() {
                    state.idle.notify_all();
                }
                if work.shutdown || work.running >= state.max_concurrent {
                    return;
                }
                let Some(hook) = work.queue.pop_front() else {
                    return;
                };
                work.running += 1;
                hook
            };

            let worker_state = Arc::clone(state);
            let launch_failure = hook.on_failure.clone();
            if let Err(error) = thread::Builder::new().spawn(move || {
                let _guard = RunningGuard {
                    state: Arc::clone(&worker_state),
                };
                run_hook(&worker_state, hook);
            }) {
                LOG.warn(format_args!("failed to start hook: {error}"));
                report_failure(state, launch_failure, || "Failed to start hook".into());
                let mut work = state.work.lock().expect("hook work lock poisoned");
                work.running = work.running.saturating_sub(1);
                if work.is_idle() || work.running == 0 {
                    state.idle.notify_all();
                }
                return;
            }
        }
    }
}

struct RunningGuard {
    state: Arc<State>,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        let mut work = match self.state.work.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        work.running = work.running.saturating_sub(1);
        if work.is_idle() || work.running == 0 {
            self.state.idle.notify_all();
        }
        drop(work);
        let _ = panic::catch_unwind(AssertUnwindSafe(|| {
            HookRunner::pump(&self.state);
        }));
    }
}

impl Drop for HookRunner {
    fn drop(&mut self) {
        self.request_shutdown();
        let work = self.state.work.lock().expect("hook work lock poisoned");
        drop(
            self.state
                .idle
                .wait_while(work, |work| work.running != 0)
                .expect("hook work lock poisoned"),
        );
    }
}

impl State {
    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
}

fn report_failure(
    state: &State,
    callback: Option<FailureCallback>,
    message: impl FnOnce() -> String,
) {
    if let Some(callback) = callback {
        if !state.cancelled()
            && panic::catch_unwind(AssertUnwindSafe(|| callback(message()))).is_err()
        {
            LOG.warn(format_args!("hook failure callback panicked"));
        }
    }
}

enum CaptureOutcome {
    Exited(ExitStatus),
    Cancelled,
    TimedOut,
}

fn run_hook(state: &State, hook: QueuedHook) {
    let mut stderr = Vec::new();
    let exit_code = match capture(state, &hook.command, &mut stderr) {
        Ok(CaptureOutcome::Exited(status)) if status.success() => return,
        Ok(CaptureOutcome::Cancelled) => return,
        Ok(CaptureOutcome::TimedOut) => {
            LOG.warn(format_args!("hook timed out (command: {})", hook.command));
            report_failure(state, hook.on_failure, || "Hook timed out".to_owned());
            return;
        }
        Ok(CaptureOutcome::Exited(status)) => status
            .code()
            .or_else(|| status.signal().map(|sig| 128 + sig))
            .unwrap_or(-1),
        Err(error) => {
            LOG.warn(format_args!(
                "hook process error: {error} (command: {})",
                hook.command
            ));
            -1
        }
    };
    let stderr = String::from_utf8_lossy(&stderr);
    let stderr = stderr.trim_end_matches(['\r', '\n']);
    LOG.warn(format_args!(
        "hook failed with exit code {exit_code}: {stderr} (command: {})",
        hook.command
    ));
    report_failure(state, hook.on_failure, || {
        if stderr.is_empty() {
            format!("Hook failed with exit code {exit_code}")
        } else {
            stderr.to_owned()
        }
    });
}

fn capture(state: &State, command: &str, stderr: &mut Vec<u8>) -> io::Result<CaptureOutcome> {
    let mut child = Command::new("/bin/sh")
        .args(["-lc", command])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child.stdout.take().map(OwnedFd::from).map(File::from);
    let mut err = child.stderr.take().map(OwnedFd::from).map(File::from);
    let pidfd = open_pidfd(child.id());
    let deadline = state.timeout.map(|limit| Instant::now() + limit);
    let result = (|| {
        for pipe in stdout.iter().chain(&err) {
            set_nonblocking(pipe)?;
        }
        let base_timeout = match (&pidfd, &state.cancel) {
            (None, _) => 100,
            (Some(_), Some(_)) => 1_000,
            (Some(_), None) => -1,
        };
        loop {
            drain(&mut stdout, None);
            drain(&mut err, Some(stderr));
            if let Some(status) = child.try_wait()? {
                drain(&mut stdout, None);
                drain(&mut err, Some(stderr));
                return Ok(CaptureOutcome::Exited(status));
            }
            if state.cancelled() {
                let _ = terminate(&mut child, pidfd.as_ref())?;
                drain(&mut stdout, None);
                drain(&mut err, Some(stderr));
                return Ok(CaptureOutcome::Cancelled);
            }
            let timeout = if let Some(deadline) = deadline {
                let now = Instant::now();
                if now >= deadline {
                    let _ = terminate(&mut child, pidfd.as_ref())?;
                    drain(&mut stdout, None);
                    drain(&mut err, Some(stderr));
                    return Ok(CaptureOutcome::TimedOut);
                }
                let rem_ms = deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(1, i32::MAX as u128) as i32;
                if base_timeout < 0 {
                    rem_ms
                } else {
                    base_timeout.min(rem_ms)
                }
            } else {
                base_timeout
            };
            poll(
                &mut [
                    pollfd(stdout.as_ref()),
                    pollfd(err.as_ref()),
                    pollfd(pidfd.as_ref()),
                ],
                timeout,
            )?;
        }
    })();
    if result.is_err() {
        let _ = terminate(&mut child, pidfd.as_ref());
    }
    result
}

fn drain(pipe: &mut Option<File>, mut output: Option<&mut Vec<u8>>) {
    let Some(file) = pipe else {
        return;
    };
    let mut buffer = [0; 4096];
    for _ in 0..16 {
        match file.read(&mut buffer) {
            Ok(0) => {
                *pipe = None;
                return;
            }
            Ok(len) => {
                if let Some(output) = output.as_deref_mut() {
                    let wanted = len.min(MAX_HOOK_OUTPUT_BYTES.saturating_sub(output.len()));
                    output.extend_from_slice(&buffer[..wanted]);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
            Err(_) => {
                *pipe = None;
                return;
            }
        }
    }
}

fn open_pidfd(pid: u32) -> Option<OwnedFd> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) })
}

fn set_nonblocking(file: &File) -> io::Result<()> {
    let fd = file.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn pollfd(fd: Option<&impl AsRawFd>) -> libc::pollfd {
    libc::pollfd {
        fd: fd.map_or(-1, AsRawFd::as_raw_fd),
        events: libc::POLLIN,
        revents: 0,
    }
}

fn poll(fds: &mut [libc::pollfd], timeout: libc::c_int) -> io::Result<()> {
    if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) } < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

fn terminate(child: &mut Child, pidfd: Option<&OwnedFd>) -> io::Result<ExitStatus> {
    let group = -(child.id() as libc::pid_t);
    unsafe { libc::kill(group, libc::SIGTERM) };
    if let Some(pidfd) = pidfd {
        let _ = poll(&mut [pollfd(Some(pidfd))], 100);
    } else {
        thread::sleep(Duration::from_millis(100));
    }
    unsafe { libc::kill(group, libc::SIGKILL) };
    child.wait()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const TIMEOUT: Duration = Duration::from_secs(3);

    #[test]
    fn bounds_concurrency_and_discards_only_stale_queued_hooks(
    ) -> Result<(), mpsc::RecvTimeoutError> {
        let runner = HookRunner::new(1, None);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let resume_rx = Mutex::new(resume_rx);
        runner.enqueue(
            "printf 'running\\r\\n' >&2; exit 1",
            1,
            Some(Arc::new(move |message| {
                let _ = entered_tx.send(message);
                let _ = resume_rx
                    .lock()
                    .expect("test lock poisoned")
                    .recv_timeout(TIMEOUT);
            })),
        );
        assert_eq!(entered_rx.recv_timeout(TIMEOUT)?, "running");

        let (tx, rx) = mpsc::channel();
        let report: FailureCallback = Arc::new(move |message| {
            let _ = tx.send(message);
        });
        runner.enqueue("printf stale >&2; exit 1", 1, Some(Arc::clone(&report)));
        runner.enqueue("exit 7", 2, Some(Arc::clone(&report)));
        assert_eq!(runner.pending_count(), 3);
        runner.invalidate_before(2);
        runner.invalidate_before(1);
        runner.enqueue("printf rejected >&2; exit 1", 1, Some(Arc::clone(&report)));
        runner.enqueue("", 2, Some(report));
        assert_eq!(runner.pending_count(), 2);
        let _ = resume_tx.send(());
        runner.wait_idle();
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            ["Hook failed with exit code 7"]
        );
        assert_eq!(runner.pending_count(), 0);
        Ok(())
    }

    #[test]
    fn caps_diagnostics_without_blocking_on_large_output_or_a_panicking_callback(
    ) -> Result<(), mpsc::RecvTimeoutError> {
        let runner = HookRunner::new(1, None);
        let (tx, rx) = mpsc::channel();
        runner.enqueue(
            "printf '%131072s' x; printf '%16384s' y >&2; exit 1",
            0,
            Some(Arc::new(move |message| {
                let _ = tx.send(message);
                panic!("callback panic");
            })),
        );
        assert_eq!(rx.recv_timeout(TIMEOUT)?, " ".repeat(MAX_HOOK_OUTPUT_BYTES));
        let (tx, rx) = mpsc::channel();
        runner.enqueue(
            "kill -TERM $$",
            0,
            Some(Arc::new(move |message| {
                let _ = tx.send(message);
            })),
        );
        runner.wait_idle();
        assert_eq!(rx.recv_timeout(TIMEOUT)?, "Hook failed with exit code 143");
        Ok(())
    }

    #[test]
    fn shutdown_releases_waiters_but_drop_awaits_running_callback(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let runner = HookRunner::new(1, None);
        let (started_tx, started_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let resume_rx = Mutex::new(resume_rx);
        let (finished_tx, finished_rx) = mpsc::channel();
        runner.enqueue(
            "exit 1",
            0,
            Some(Arc::new(move |_| {
                let _ = started_tx.send(());
                let _ = resume_rx
                    .lock()
                    .expect("test lock poisoned")
                    .recv_timeout(TIMEOUT);
                let _ = finished_tx.send(());
            })),
        );
        started_rx.recv_timeout(TIMEOUT)?;
        let (queued_tx, queued_rx) = mpsc::channel();
        let queued: FailureCallback = Arc::new(move |message| {
            let _ = queued_tx.send(message);
        });
        runner.enqueue("exit 1", 0, Some(Arc::clone(&queued)));
        runner.request_shutdown();
        runner.wait_idle();
        runner.enqueue("exit 1", 0, Some(queued));
        assert_eq!(runner.pending_count(), 1);
        let _ = resume_tx.send(());
        drop(runner);
        finished_rx.try_recv()?;
        assert_eq!(queued_rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        Ok(())
    }

    #[test]
    fn cancellation_terminates_running_shell_and_descendant_without_reporting_failure(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pids");
        let quoted = path.to_string_lossy().replace('\'', "'\\''");
        let cancel = Arc::new(AtomicBool::new(false));
        let runner = HookRunner::new(1, Some(Arc::clone(&cancel)));
        let (tx, rx) = mpsc::channel();
        runner.enqueue(
            format!("sleep 10 & printf '%s %s\\n' \"$$\" \"$!\" > '{quoted}'; wait"),
            0,
            Some(Arc::new(move |message| {
                let _ = tx.send(message);
            })),
        );
        let deadline = std::time::Instant::now() + TIMEOUT;
        let pids = loop {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if text.ends_with('\n') {
                    break Some(text);
                }
            }
            if std::time::Instant::now() >= deadline {
                break None;
            }
            thread::sleep(Duration::from_millis(10));
        };
        cancel.store(true, Ordering::Relaxed);
        runner.wait_idle();
        let pids = pids.ok_or("hook did not start")?;
        let (shell, child) = pids.trim_end().split_once(' ').ok_or("missing child PID")?;
        assert!(!is_running(shell));
        let deadline = std::time::Instant::now() + TIMEOUT;
        while is_running(child) && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!is_running(child));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        Ok(())
    }

    #[test]
    fn timeout_terminates_hung_hook_and_reports_timeout() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pids");
        let quoted = path.to_string_lossy().replace('\'', "'\\''");
        let runner = HookRunner::with_timeout(1, None, Some(Duration::from_millis(150)));
        let (tx, rx) = mpsc::channel();
        runner.enqueue(
            format!("sleep 30 & printf '%s %s\\n' \"$$\" \"$!\" > '{quoted}'; wait"),
            0,
            Some(Arc::new(move |message| {
                let _ = tx.send(message);
            })),
        );
        assert_eq!(rx.recv_timeout(TIMEOUT)?, "Hook timed out");
        runner.wait_idle();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some((shell, child)) = text.trim_end().split_once(' ') {
                assert!(!is_running(shell));
                let deadline = Instant::now() + TIMEOUT;
                while is_running(child) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(10));
                }
                assert!(!is_running(child));
            }
        }
        Ok(())
    }

    #[test]
    fn hook_with_null_stdin_exits_without_hanging() -> Result<(), Box<dyn std::error::Error>> {
        let runner = HookRunner::with_timeout(1, None, Some(Duration::from_secs(2)));
        let (tx, rx) = mpsc::channel();
        runner.enqueue(
            "cat >/dev/null",
            0,
            Some(Arc::new(move |message| {
                let _ = tx.send(message);
            })),
        );
        runner.wait_idle();
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        Ok(())
    }

    #[test]
    fn queue_cap_drops_oldest_entries_when_full() -> Result<(), Box<dyn std::error::Error>> {
        let runner = HookRunner::new(1, None);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let resume_rx = Mutex::new(resume_rx);
        runner.enqueue(
            "exit 1",
            0,
            Some(Arc::new(move |_| {
                let _ = entered_tx.send(());
                let _ = resume_rx
                    .lock()
                    .expect("test lock poisoned")
                    .recv_timeout(TIMEOUT);
            })),
        );
        entered_rx.recv_timeout(TIMEOUT)?;

        let (tx, rx) = mpsc::channel();
        let report: FailureCallback = Arc::new(move |message| {
            let _ = tx.send(message);
        });
        let total = MAX_QUEUED_HOOKS + 5;
        for idx in 0..total {
            runner.enqueue(
                format!("printf 'h-{idx}' >&2; exit 1"),
                0,
                Some(Arc::clone(&report)),
            );
        }
        assert_eq!(runner.pending_count(), MAX_QUEUED_HOOKS + 1);
        let _ = resume_tx.send(());
        runner.wait_idle();
        let messages: Vec<String> = rx.try_iter().collect();
        assert_eq!(messages.len(), MAX_QUEUED_HOOKS);
        assert_eq!(messages.first().map(String::as_str), Some("h-5"));
        assert_eq!(
            messages.last().map(String::as_str),
            Some(format!("h-{}", total - 1)).as_deref()
        );
        Ok(())
    }

    fn is_running(pid: &str) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|text| {
                text.rsplit_once(") ")
                    .and_then(|(_, fields)| fields.as_bytes().first().copied())
            })
            .is_some_and(|state| !matches!(state, b'Z' | b'X'))
    }
}
