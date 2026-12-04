use crate::{
    luau_host::LuauLimits,
    plugin_api::SLEEP_CALLBACKS_PLUGIN_API_VERSION,
    plugin_ipc::{PluginIpcRouter, RuntimeIpcEndpoint},
    plugin_manifest::{settings_equal, PluginEntryKind},
    plugin_registry::PluginRegistry,
    plugin_runtime_context::PluginRuntimeContext,
    plugin_script_watcher::PluginScriptWatcher,
    plugin_source_paths::PluginPaths,
    script_api_context::ScriptApiContext,
    script_runtime::{ScriptRuntime, ScriptRuntimePool},
    script_runtime_types::{
        ScriptCallOptions, ScriptExitReason, ScriptResult, ScriptSettings, ScriptSnapshot,
    },
};
use kaze_core::core::{
    file_watcher::FileWatcher,
    poll_source::{readable, PollFd, PollSource},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

type Settings = BTreeMap<String, ScriptSettings>;

struct Service {
    runtime: Rc<ScriptRuntime>,
    settings: Rc<RefCell<ScriptSettings>>,
    source_path: PathBuf,
    api: u32,
    watch: Option<PluginScriptWatcher>,
    ipc_id: u64,
    interval: Option<Duration>,
    deadline: Option<Instant>,
}

pub struct PluginServiceHost {
    pool: ScriptRuntimePool,
    api: ScriptApiContext,
    paths: PluginPaths,
    watcher: Option<Rc<RefCell<FileWatcher>>>,
    ipc: Rc<RefCell<PluginIpcRouter>>,
    services: BTreeMap<String, Service>,
    stopping: Vec<(String, Rc<ScriptRuntime>)>,
    wake: Arc<OwnedFd>,
    language: String,
    sleeping: bool,
}

impl PluginServiceHost {
    pub fn new(
        pool: ScriptRuntimePool,
        api: ScriptApiContext,
        paths: PluginPaths,
        watcher: Option<Rc<RefCell<FileWatcher>>>,
        ipc: Rc<RefCell<PluginIpcRouter>>,
        language: String,
    ) -> io::Result<Self> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            pool,
            api,
            paths,
            watcher,
            ipc,
            services: BTreeMap::new(),
            stopping: Vec::new(),
            wake: Arc::new(unsafe { OwnedFd::from_raw_fd(fd) }),
            language,
            sleeping: false,
        })
    }

    pub fn refresh(&mut self, registry: &PluginRegistry, settings: &Settings) -> Vec<String> {
        let entries: BTreeMap<_, _> = registry
            .entries_of_kind(PluginEntryKind::Service)
            .map(|entry| (entry.full_id(), entry))
            .collect();
        let remove: Vec<_> = self
            .services
            .keys()
            .filter(|id| !entries.contains_key(*id))
            .cloned()
            .collect();
        for id in remove {
            self.stop(&id, ScriptExitReason::Disable, 0);
        }
        let mut errors = Vec::new();
        for (id, entry) in entries {
            let seeded = entry.manifest.seed_settings(
                entry.entry,
                settings
                    .get(&entry.manifest.id)
                    .unwrap_or(&ScriptSettings::new()),
                &ScriptSettings::new(),
            );
            if let Some(service) = self.services.get_mut(&id) {
                if service.source_path == entry.source_path
                    && service.api == entry.manifest.plugin_api_version
                {
                    if !settings_equal(&service.settings.borrow(), &seeded) {
                        match service.runtime.change_settings(seeded.clone()) {
                            Ok(()) => *service.settings.borrow_mut() = seeded,
                            Err(error) => errors.push(format!("{id}: {error}")),
                        }
                    }
                    continue;
                }
                self.stop(&id, ScriptExitReason::Reload, 0);
            }
            let (context, translations) = PluginRuntimeContext::from_entry(
                &entry,
                &self.paths,
                self.api.clone(),
                &self.language,
            );
            errors.extend(
                translations
                    .into_iter()
                    .map(|error| format!("{id}: {error}")),
            );
            let wake = Arc::clone(&self.wake);
            let runtime = Rc::new(self.pool.runtime(
                context,
                LuauLimits::default(),
                Some(Arc::new(move || signal_wake(&wake))),
            ));
            if let Err(error) = runtime.load_file(seeded.clone()) {
                errors.push(format!("{id}: {error}"));
                continue;
            }
            let ipc_id = self.ipc.borrow_mut().register(Rc::new(RuntimeIpcEndpoint {
                entry: id.clone(),
                output: String::new(),
                bar: String::new(),
                runtime: Rc::clone(&runtime),
            }));
            let mut service = Service {
                runtime,
                settings: Rc::new(RefCell::new(seeded)),
                source_path: entry.source_path,
                api: entry.manifest.plugin_api_version,
                watch: None,
                ipc_id,
                interval: None,
                deadline: None,
            };
            if let Some(watcher) = &self.watcher {
                if let Err(error) = install_watch(watcher, &mut service) {
                    errors.push(format!("{id}: {error}"));
                }
            }
            self.services.insert(id, service);
        }
        errors
    }

    pub fn stop(&mut self, id: &str, reason: ScriptExitReason, signal: i32) {
        if let Some(service) = self.services.remove(id) {
            self.ipc.borrow_mut().unregister(service.ipc_id);
            let _ = service.runtime.take_results();
            if service.runtime.stop(reason, signal).is_ok() {
                self.stopping.push((id.to_owned(), service.runtime));
            }
        }
    }
    pub fn shutdown(&mut self, signal: i32) {
        let ids: Vec<_> = self.services.keys().cloned().collect();
        for id in ids {
            self.stop(&id, ScriptExitReason::Shutdown, signal);
        }
    }
    pub fn complete(
        &self,
        entry_id: &str,
        host_id: u64,
        callback: u64,
        args: crate::script_arg::ScriptArgs,
        once: bool,
    ) -> Result<(), crate::script_worker_pool::PoolError> {
        self.services
            .get(entry_id)
            .ok_or(crate::script_worker_pool::PoolError::Closed)?
            .runtime
            .complete(host_id, callback, args, once)
    }
    pub fn on_output_change(&self) {
        self.broadcast("onOutputsChanged", 0);
    }
    pub fn on_sleep_changed(&mut self, sleeping: bool, now: Instant) {
        if self.sleeping == sleeping {
            return;
        }
        self.sleeping = sleeping;
        self.broadcast(
            if sleeping { "onSuspend" } else { "onResume" },
            SLEEP_CALLBACKS_PLUGIN_API_VERSION,
        );
        for service in self.services.values_mut() {
            service.deadline = if sleeping {
                None
            } else {
                service.interval.map(|interval| now + interval)
            };
        }
    }
    fn broadcast(&self, method: &str, min_api: u32) {
        for service in self.services.values().filter(|s| s.api >= min_api) {
            let _ = service.runtime.call(
                method,
                Vec::new(),
                ScriptSnapshot::default(),
                ScriptCallOptions::default(),
            );
        }
    }
    pub fn tick(&mut self, now: Instant) {
        if self.sleeping {
            return;
        }
        for service in self
            .services
            .values_mut()
            .filter(|s| s.deadline.is_some_and(|d| d <= now))
        {
            service.deadline = service.interval.map(|interval| now + interval);
            let _ = service.runtime.call(
                "update",
                Vec::new(),
                ScriptSnapshot::default(),
                ScriptCallOptions {
                    coalesce: true,
                    droppable: true,
                    ..ScriptCallOptions::default()
                },
            );
        }
    }
    pub fn next_deadline(&self) -> Option<Instant> {
        self.services.values().filter_map(|s| s.deadline).min()
    }
    pub fn wake_fd(&self) -> std::os::fd::RawFd {
        self.wake.as_raw_fd()
    }
    pub fn dispatch(&mut self, now: Instant) -> (Vec<(String, ScriptResult)>, Vec<String>) {
        drain_wake(&self.wake);
        let mut results = Vec::new();
        let mut errors = Vec::new();
        for (id, service) in &mut self.services {
            for result in service.runtime.take_results() {
                if let Some(interval) = result.patch.update_interval_ms {
                    service.interval = Some(Duration::from_millis(u64::from(interval)));
                    service.deadline =
                        (!self.sleeping).then(|| now + Duration::from_millis(u64::from(interval)));
                }
                match result.has_update {
                    Some(true) if service.interval.is_none() => {
                        let interval = Duration::from_secs(1);
                        service.interval = Some(interval);
                        service.deadline = (!self.sleeping).then(|| now + interval);
                    }
                    Some(false) => {
                        service.interval = None;
                        service.deadline = None;
                    }
                    _ => {}
                }
                if let (Some(watch), Some(paths)) = (&mut service.watch, &result.module_paths) {
                    if let Err(error) = watch.set_module_paths(paths) {
                        errors.push(format!("{id}: {error}"));
                    }
                }
                results.push((id.clone(), result));
            }
        }
        self.stopping.retain(|(id, runtime)| {
            let done = runtime.is_stopped();
            let stopped = runtime.take_results();
            results.extend(stopped.into_iter().map(|result| (id.clone(), result)));
            !done
        });
        (results, errors)
    }
    pub fn active_entries(&self) -> BTreeSet<&str> {
        self.services.keys().map(String::as_str).collect()
    }
}

impl Drop for PluginServiceHost {
    fn drop(&mut self) {
        self.shutdown(0);
    }
}

fn install_watch(watcher: &Rc<RefCell<FileWatcher>>, service: &mut Service) -> io::Result<()> {
    let runtime = Rc::downgrade(&service.runtime);
    let settings = Rc::clone(&service.settings);
    service.watch = Some(PluginScriptWatcher::start(
        Rc::clone(watcher),
        service.source_path.clone(),
        move || {
            if let Some(runtime) = runtime.upgrade() {
                let _ = runtime.load_file(settings.borrow().clone());
            }
        },
    )?);
    Ok(())
}

fn signal_wake(fd: &OwnedFd) {
    let one = 1u64.to_ne_bytes();
    loop {
        let written = unsafe { libc::write(fd.as_raw_fd(), one.as_ptr().cast(), one.len()) };
        if written >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
}

fn drain_wake(fd: &OwnedFd) {
    let mut bytes = [0u8; 8];
    loop {
        let read = unsafe { libc::read(fd.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
        if read >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
}

pub struct PluginServicePollSource<'a, F> {
    pub host: &'a mut PluginServiceHost,
    pub on_result: F,
}

impl<F: FnMut(String, ScriptResult)> PollSource for PluginServicePollSource<'_, F> {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(readable(self.host.wake_fd()));
    }
    fn poll_timeout_ms(&self) -> i32 {
        self.host.next_deadline().map_or(-1, |d| {
            let ms = d
                .saturating_duration_since(Instant::now())
                .as_micros()
                .div_ceil(1000);
            ms.min(i32::MAX as u128) as i32
        })
    }
    fn dispatch(&mut self, _: &[PollFd], _: usize) {
        let now = Instant::now();
        self.host.tick(now);
        let (results, errors) = self.host.dispatch(now);
        for (id, result) in results {
            (self.on_result)(id, result);
        }
        for error in errors {
            kaze_core::core::log::Logger::new("plugin-service").warn(format_args!("{error}"));
        }
    }
}
