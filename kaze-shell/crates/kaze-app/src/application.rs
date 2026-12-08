use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use kaze_core::core::poll_source::{PollFd, PollSource};
use kaze_core::core::timer_manager::TimerManager;
use kaze_ipc::IpcPollSource;

use crate::application_events::trigger_shell_action;
use crate::application_ipc::ApplicationIpc;
use crate::application_poll_sources::collect_poll_sources;
use crate::application_ui::UiSurfaceHost;
use crate::main_loop::MainLoop;
use crate::shell_library::configure_shared_library;

pub trait ApplicationUi: UiSurfaceHost {}

impl<T: UiSurfaceHost + ?Sized> ApplicationUi for T {}

pub struct Application {
    event_loop: MainLoop,
    ui: Option<Box<dyn UiSurfaceHost>>,
    backends: Option<Rc<RefCell<crate::application_services::BackendServices>>>,
    ipc: Option<ApplicationIpc>,
}

impl Application {
    pub fn new() -> Self {
        configure_shared_library();
        let _ = TimerManager::instance();
        let event_loop = MainLoop::new(collect_poll_sources());
        Self {
            event_loop,
            ui: None,
            backends: None,
            ipc: None,
        }
    }

    pub fn with_ui(mut self, ui: Box<dyn UiSurfaceHost>) -> Self {
        self.ui = Some(ui);
        self
    }

    pub fn trigger_shell_action(&self, action: &str) -> Result<(), String> {
        trigger_shell_action(self.ui.as_deref(), action)
    }

    pub fn start_ipc_at(&mut self, path: &Path) -> Result<(), String> {
        let backends = Rc::new(RefCell::new(
            crate::application_services::BackendServices::new_live()?,
        ));
        self.start_ipc_with_backends(path, backends)
    }

    pub fn start_ipc_headless_at(&mut self, path: &Path, config_root: &Path) -> Result<(), String> {
        let backends = Rc::new(RefCell::new(
            crate::application_services::BackendServices::new_headless(config_root)?,
        ));
        self.start_ipc_with_backends(path, backends)
    }

    fn start_ipc_with_backends(
        &mut self,
        path: &Path,
        backends: Rc<RefCell<crate::application_services::BackendServices>>,
    ) -> Result<(), String> {
        if self.ipc.is_some() {
            return Err("application IPC is already started".to_owned());
        }
        let ipc = ApplicationIpc::new(
            path,
            Rc::clone(&backends),
            None,
            self.event_loop.shutdown_handle(),
        )?;
        self.backends = Some(backends);
        self.ipc = Some(ipc);
        Ok(())
    }

    pub fn run(&mut self) -> io::Result<()> {
        if let Some(ipc) = self.ipc.as_ref() {
            let mut source = HeadlessIpcPollSource {
                inner: IpcPollSource::new(ipc.service()),
                backends: self.backends.as_ref().map(Rc::clone),
            };
            self.event_loop.run_with_poll_source(&mut source)
        } else {
            self.event_loop.run()
        }
    }

    pub fn request_shutdown(&self) {
        self.event_loop
            .shutdown_handle()
            .store(true, Ordering::Release);
    }
}

struct HeadlessIpcPollSource<'a> {
    inner: IpcPollSource<'a>,
    backends: Option<Rc<RefCell<crate::application_services::BackendServices>>>,
}

impl PollSource for HeadlessIpcPollSource<'_> {
    fn poll_timeout_ms(&self) -> i32 {
        let ipc_timeout = self.inner.poll_timeout_ms();
        let notif_timeout = self
            .backends
            .as_ref()
            .and_then(|backends| backends.try_borrow().ok())
            .and_then(|services| services.notifications.next_expiry())
            .map(|deadline| {
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .max(1)
                    .min(i32::MAX as u128) as i32
            });
        match (ipc_timeout, notif_timeout) {
            (timeout, None) => timeout,
            (timeout, Some(expiry)) if timeout < 0 => expiry,
            (timeout, Some(expiry)) => timeout.min(expiry),
        }
    }

    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        self.inner.append_poll_fds(fds);
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        if let Some(backends) = self.backends.as_ref() {
            if let Ok(mut services) = backends.try_borrow_mut() {
                services.notifications.expire(Instant::now());
            }
        }
        self.inner.dispatch(fds, start);
    }
}

impl Default for Application {
    fn default() -> Self {
        Self::new()
    }
}
