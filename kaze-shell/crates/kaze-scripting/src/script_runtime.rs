use crate::{
    luau_host::{LuauHost, LuauLimits, MAX_SOURCE_BYTES},
    plugin_runtime_context::PluginRuntimeContext,
    plugin_source_paths::read_bounded_text,
    script_api_context::ScriptCompletion,
    script_arg::{ScriptArgs, ScriptCallbackArgs},
    script_runtime_types::{
        ScriptCallOptions, ScriptEvent, ScriptEventKind, ScriptExitReason, ScriptPatch,
        ScriptResult, ScriptSettings, ScriptSnapshot,
    },
    script_worker_pool::{PoolError, ScriptWorkerPool, WorkerLane},
};
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

const MAX_EVENTS: usize = 64;
const MAX_RESULTS: usize = 128;
const LOAD_BUDGET: Duration = Duration::from_millis(100);
const CALL_BUDGET: Duration = Duration::from_millis(25);
static NEXT_RUNTIME: AtomicU64 = AtomicU64::new(1);

type WorkerState = HashMap<u64, RuntimeState>;
type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct ScriptRuntimePool(ScriptWorkerPool<WorkerState>);

impl ScriptRuntimePool {
    pub fn new(workers: usize, capacity: usize) -> io::Result<Self> {
        Ok(Self(ScriptWorkerPool::new(
            workers,
            capacity,
            HashMap::new,
        )?))
    }
    pub fn runtime(
        &self,
        context: PluginRuntimeContext,
        limits: LuauLimits,
        wake: Option<Wake>,
    ) -> ScriptRuntime {
        ScriptRuntime {
            shared: Arc::new(Shared {
                id: NEXT_RUNTIME.fetch_add(1, Ordering::Relaxed),
                context,
                limits,
                wake,
                lane: self.0.lane(),
                mailbox: Mutex::default(),
            }),
        }
    }
}

#[derive(Default)]
struct Mailbox {
    events: VecDeque<ScriptEvent>,
    results: VecDeque<ScriptResult>,
    replay: ScriptPatch,
    generation: u64,
    host_id: u64,
    scheduled: bool,
    stopped: bool,
    has_on_ipc: Option<bool>,
}

struct Shared {
    id: u64,
    context: PluginRuntimeContext,
    limits: LuauLimits,
    wake: Option<Wake>,
    lane: WorkerLane<WorkerState>,
    mailbox: Mutex<Mailbox>,
}

struct ProcessGuard<'a> {
    shared: &'a Arc<Shared>,
    worker: &'a mut WorkerState,
    stop: bool,
    armed: bool,
}

impl Drop for ProcessGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.worker.remove(&self.shared.id);
        let mut mailbox = self.shared.lock();
        mailbox.scheduled = false;
        if !mailbox.events.is_empty() {
            let _ = self.shared.schedule(&mut mailbox, true);
        }
        drop(mailbox);
        if self.stop {
            self.shared.notify();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Mailbox> {
        self.mailbox
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn notify(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }
    fn schedule(self: &Arc<Self>, mailbox: &mut Mailbox, control: bool) -> Result<(), PoolError> {
        if mailbox.scheduled {
            return Ok(());
        }
        let shared = Arc::clone(self);
        let job = move |worker: &mut WorkerState| shared.process(worker);
        if control {
            self.lane.control(job)?;
        } else {
            self.lane.submit(job)?;
        }
        mailbox.scheduled = true;
        Ok(())
    }
    fn enqueue(
        self: &Arc<Self>,
        kind: ScriptEventKind,
        snapshot: ScriptSnapshot,
        options: ScriptCallOptions,
    ) -> Result<(), PoolError> {
        let mut mailbox = self.lock();
        if mailbox.stopped {
            return Err(PoolError::Closed);
        }
        if matches!(kind, ScriptEventKind::Callback { host_id, .. } if mailbox.host_id != host_id) {
            return Err(PoolError::Closed);
        }
        let mut budget = CALL_BUDGET;
        match &kind {
            ScriptEventKind::Load { .. } => {
                self.schedule(&mut mailbox, false)?;
                mailbox.generation += 1;
                mailbox.host_id = 0;
                mailbox.has_on_ipc = None;
                mailbox.events.clear();
                mailbox.results.clear();
                mailbox.replay = ScriptPatch::default();
                budget = LOAD_BUDGET;
            }
            ScriptEventKind::Stop { .. } => {
                self.schedule(&mut mailbox, true)?;
                mailbox.stopped = true;
                mailbox.events.clear();
            }
            _ => {
                self.schedule(&mut mailbox, false)?;
                if let Some(index) = mailbox.events.iter().position(|e| {
                    options.coalesce
                        && e.options.coalesce
                        && e.options.coalesce_key == options.coalesce_key
                }) {
                    mailbox.events.remove(index);
                }
                if mailbox.events.len() >= MAX_EVENTS {
                    let Some(index) = mailbox
                        .events
                        .iter()
                        .position(|e| !options.droppable && e.options.droppable)
                    else {
                        return Err(PoolError::Full);
                    };
                    mailbox.events.remove(index);
                }
            }
        }
        let generation = mailbox.generation;
        mailbox.events.push_back(ScriptEvent {
            generation,
            kind,
            snapshot,
            budget,
            options,
        });
        Ok(())
    }
    fn process(self: Arc<Self>, worker: &mut WorkerState) {
        let event = {
            let mut mailbox = self.lock();
            let Some(event) = mailbox.events.pop_front() else {
                mailbox.scheduled = false;
                return;
            };
            event
        };
        let stop = matches!(event.kind, ScriptEventKind::Stop { .. });
        let generation = event.generation;
        let mut guard = ProcessGuard {
            shared: &self,
            worker,
            stop,
            armed: true,
        };
        let state = guard.worker.entry(self.id).or_default();
        let result = state.dispatch(&self, event);
        if stop {
            guard.worker.remove(&self.id);
        }
        guard.armed = false;
        drop(guard);
        let mut mailbox = self.lock();
        let mut notify = stop;
        if let Some(mut result) =
            result.filter(|_| generation == mailbox.generation && (!mailbox.stopped || stop))
        {
            result.generation = generation;
            if result.has_on_ipc.is_some() {
                mailbox.has_on_ipc = result.has_on_ipc;
            }
            mailbox.replay.merge(result.patch.clone());
            mailbox.replay.request_close = None;
            notify |= mailbox.results.is_empty();
            if mailbox.results.len() == MAX_RESULTS {
                mailbox.results.pop_front();
            }
            mailbox.results.push_back(result);
        }
        mailbox.scheduled = false;
        if !mailbox.events.is_empty() {
            let _ = self.schedule(&mut mailbox, true);
        }
        drop(mailbox);
        if notify {
            self.notify();
        }
    }
    fn completion(self: &Arc<Self>) -> ScriptCompletion {
        let weak = Arc::downgrade(self);
        Arc::new(move |host_id, key, args, once| {
            if let Some(shared) = weak.upgrade() {
                let _ = shared.enqueue(
                    ScriptEventKind::Callback {
                        host_id,
                        key,
                        args,
                        once,
                    },
                    ScriptSnapshot::default(),
                    ScriptCallOptions::default(),
                );
            }
        })
    }
}

#[derive(Default)]
struct RuntimeState {
    host: Option<LuauHost>,
    timeouts: VecDeque<Instant>,
    errors: VecDeque<Instant>,
    consecutive_timeouts: usize,
    unhealthy: bool,
}

impl RuntimeState {
    fn dispatch(&mut self, shared: &Arc<Shared>, event: ScriptEvent) -> Option<ScriptResult> {
        let ScriptEvent {
            generation,
            kind,
            snapshot,
            budget,
            ..
        } = event;
        let mut result = match kind {
            ScriptEventKind::Load {
                source,
                chunk_name,
                settings,
            } => {
                let mut exit = self.exit(
                    ScriptExitReason::Reload,
                    0,
                    ScriptSnapshot::default(),
                    CALL_BUDGET,
                );
                *self = Self::default();
                let result = (|| {
                    let source = if chunk_name.is_empty() {
                        read_bounded_text(&shared.context.source_path, MAX_SOURCE_BYTES)
                            .map_err(|e| e.to_string())?
                    } else {
                        source
                    };
                    let name = if chunk_name.is_empty() {
                        format!("@{}", shared.context.source_path.display())
                    } else {
                        chunk_name
                    };
                    let host = LuauHost::new(
                        shared.context.clone(),
                        settings,
                        shared.limits,
                        Some(shared.completion()),
                    )
                    .map_err(|e| e.to_string())?;
                    {
                        let mut mailbox = shared.lock();
                        if generation != mailbox.generation || mailbox.stopped {
                            return Ok(ScriptResult::default());
                        }
                        mailbox.host_id = host.host_id();
                    }
                    let mut result = host.load(&source, &name, snapshot.clone(), budget);
                    if result.is_ok() {
                        let mut update = host.call("update", &Vec::new(), snapshot, CALL_BUDGET);
                        result.patch.merge(update.patch);
                        result.side_effects.append(&mut update.side_effects);
                        result.context_menu = update.context_menu.or(result.context_menu);
                        result.error = update.error;
                        result.timed_out = update.timed_out;
                        result.module_paths = update.module_paths;
                        result.has_on_ipc = update.has_on_ipc;
                        result.has_update = update.has_update;
                        self.host = Some(host);
                    }
                    Ok::<_, String>(result)
                })();
                let mut result = result.unwrap_or_else(|error| ScriptResult {
                    error: Some(error),
                    has_on_ipc: Some(false),
                    ..ScriptResult::default()
                });
                if self.host.is_none() {
                    result.has_on_ipc = Some(false);
                    result.has_update = Some(false);
                }
                if let Some(ref mut exit) = exit {
                    exit.side_effects.append(&mut result.side_effects);
                    result.side_effects = std::mem::take(&mut exit.side_effects);
                }
                result
            }
            ScriptEventKind::Stop { reason, signal } => {
                return self.exit(reason, signal, snapshot, budget)
            }
            _ if self.unhealthy => return None,
            ScriptEventKind::Call { function, args } => {
                self.host.as_ref()?.call(&function, &args, snapshot, budget)
            }
            ScriptEventKind::Callback {
                host_id,
                key,
                args,
                once,
            } => {
                let host = self
                    .host
                    .as_ref()
                    .filter(|host| host.host_id() == host_id)?;
                host.callback(key, args, once, snapshot, budget)
            }
            ScriptEventKind::SettingsChanged(settings) => {
                let host = self.host.as_ref()?;
                host.set_settings(settings);
                host.call("onConfigChanged", &Vec::new(), snapshot, budget)
            }
        };
        self.health(&mut result);
        Some(result)
    }
    fn exit(
        &mut self,
        reason: ScriptExitReason,
        signal: i32,
        snapshot: ScriptSnapshot,
        budget: Duration,
    ) -> Option<ScriptResult> {
        let host = self.host.take()?;
        Some(host.call(
            "onExit",
            &vec![json!(signal), json!(reason.as_str())],
            snapshot,
            budget,
        ))
    }
    fn health(&mut self, result: &mut ScriptResult) {
        let now = Instant::now();
        for queue in [&mut self.timeouts, &mut self.errors] {
            while queue
                .front()
                .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
            {
                queue.pop_front();
            }
        }
        if result.timed_out {
            self.consecutive_timeouts += 1;
            self.timeouts.push_back(now);
        } else {
            self.consecutive_timeouts = 0;
            if !result.is_ok() {
                self.errors.push_back(now);
            }
        }
        self.unhealthy =
            self.consecutive_timeouts >= 3 || self.timeouts.len() >= 8 || self.errors.len() >= 10;
        result.unhealthy = self.unhealthy;
        if self.unhealthy {
            result.has_on_ipc = Some(false);
            result.has_update = Some(false);
        }
    }
}

pub struct ScriptRuntime {
    shared: Arc<Shared>,
}

impl ScriptRuntime {
    pub fn load_source(
        &self,
        source: String,
        name: String,
        settings: ScriptSettings,
    ) -> Result<(), PoolError> {
        let chunk_name = if name.is_empty() {
            "=plugin".into()
        } else {
            name
        };
        self.shared.enqueue(
            ScriptEventKind::Load {
                source,
                chunk_name,
                settings,
            },
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
    }
    pub fn load_file(&self, settings: ScriptSettings) -> Result<(), PoolError> {
        self.shared.enqueue(
            ScriptEventKind::Load {
                source: String::new(),
                chunk_name: String::new(),
                settings,
            },
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
    }
    pub fn call(
        &self,
        function: &str,
        args: ScriptArgs,
        snapshot: ScriptSnapshot,
        mut options: ScriptCallOptions,
    ) -> Result<(), PoolError> {
        if options.coalesce_key.is_empty() {
            options.coalesce_key = function.into();
        }
        self.shared.enqueue(
            ScriptEventKind::Call {
                function: function.into(),
                args,
            },
            snapshot,
            options,
        )
    }
    pub fn change_settings(&self, settings: ScriptSettings) -> Result<(), PoolError> {
        self.shared.enqueue(
            ScriptEventKind::SettingsChanged(settings),
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
    }
    pub fn complete(
        &self,
        host_id: u64,
        key: u64,
        args: ScriptArgs,
        once: bool,
    ) -> Result<(), PoolError> {
        self.shared.enqueue(
            ScriptEventKind::Callback {
                host_id,
                key,
                args: ScriptCallbackArgs::Json(args),
                once,
            },
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
    }
    pub fn stop(&self, reason: ScriptExitReason, signal: i32) -> Result<(), PoolError> {
        self.shared.enqueue(
            ScriptEventKind::Stop { reason, signal },
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
    }
    pub fn take_results(&self) -> Vec<ScriptResult> {
        self.shared.lock().results.drain(..).collect()
    }
    pub fn replay(&self) -> ScriptPatch {
        self.shared.lock().replay.clone()
    }
    pub fn has_on_ipc(&self) -> Option<bool> {
        self.shared.lock().has_on_ipc
    }
    pub fn is_stopped(&self) -> bool {
        let mailbox = self.shared.lock();
        mailbox.stopped && !mailbox.scheduled
    }
}

impl Drop for ScriptRuntime {
    fn drop(&mut self) {
        let _ = self.stop(ScriptExitReason::Shutdown, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        plugin_api::CURRENT_PLUGIN_API_VERSION, plugin_i18n::PluginTranslationCatalog,
        plugin_manifest::PluginEntryKind, script_api_context::ScriptApiContext,
    };
    use std::path::PathBuf;

    #[test]
    fn process_guard_clears_scheduled_flag_and_worker_state_on_panic() {
        let pool = ScriptRuntimePool::new(1, 4).expect("pool");
        let cx = PluginRuntimeContext {
            entry_id: "test/demo:widget".into(),
            kind: PluginEntryKind::Widget,
            plugin_api: CURRENT_PLUGIN_API_VERSION,
            plugin_dir: PathBuf::from("."),
            data_dir: None,
            source_path: PathBuf::from("main.luau"),
            api: ScriptApiContext::default(),
            translations: PluginTranslationCatalog::default(),
        };
        let rt = pool.runtime(cx, LuauLimits::default(), None);
        let shared = Arc::clone(&rt.shared);
        let mut worker = WorkerState::new();
        worker.insert(shared.id, RuntimeState::default());
        shared.lock().scheduled = true;

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = ProcessGuard {
                shared: &shared,
                worker: &mut worker,
                stop: false,
                armed: true,
            };
            panic!("simulated dispatch panic");
        }));
        assert!(panicked.is_err());
        assert!(!shared.lock().scheduled);
        assert!(!worker.contains_key(&shared.id));
    }
}
