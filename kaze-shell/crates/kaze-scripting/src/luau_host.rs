use crate::{
    plugin_api::{supports_plugin_api_version, MODULE_REQUIRE_PLUGIN_API_VERSION},
    plugin_bindings::{install_bindings, BindingState},
    plugin_id::is_valid_plugin_entry_id,
    plugin_runtime_context::PluginRuntimeContext,
    plugin_source_paths::{confined_file, read_bounded_text},
    script_api_context::ScriptCompletion,
    script_arg::{callback_args, runtime_error, ScriptArgs, ScriptCallbackArgs},
    script_runtime_types::{ScriptResult, ScriptSettings, ScriptSnapshot},
    ui_prelude::UI_PRELUDE,
};
use mlua::{ChunkMode, Function, Lua, MultiValue, Table, Value, VmState};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

pub const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
const MAX_MODULES: usize = 128;
const MAX_MODULE_DEPTH: usize = 32;
static NEXT_HOST: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug)]
pub struct LuauLimits {
    pub memory_bytes: usize,
    pub interrupts: u64,
}

impl Default for LuauLimits {
    fn default() -> Self {
        Self {
            memory_bytes: 128 * 1024 * 1024,
            interrupts: 1_000_000,
        }
    }
}

#[derive(Default)]
struct Budget {
    deadline: Option<Instant>,
    remaining: u64,
    exhausted: bool,
}

#[derive(Default)]
struct Modules {
    cache: BTreeMap<PathBuf, Value>,
    active: Vec<PathBuf>,
}

pub struct LuauHost {
    lua: Lua,
    env: Table,
    state: Rc<BindingState>,
    modules: Rc<RefCell<Modules>>,
    budget: Rc<RefCell<Budget>>,
    limits: LuauLimits,
}

impl LuauHost {
    pub fn new(
        context: PluginRuntimeContext,
        settings: ScriptSettings,
        limits: LuauLimits,
        completion: Option<ScriptCompletion>,
    ) -> mlua::Result<Self> {
        if !is_valid_plugin_entry_id(&context.entry_id)
            || !supports_plugin_api_version(context.plugin_api)
        {
            return Err(runtime_error(
                "invalid plugin entry id or plugin API version",
            ));
        }
        if limits.memory_bytes == 0 || limits.interrupts == 0 {
            return Err(runtime_error("Luau limits must be positive"));
        }
        let lua = Lua::new();
        lua.set_memory_limit(limits.memory_bytes)?;
        if lua.used_memory() >= limits.memory_bytes {
            return Err(runtime_error("Luau memory limit is below VM startup cost"));
        }
        let globals = lua.globals();
        for name in [
            "require",
            "loadstring",
            "loadfile",
            "dofile",
            "getfenv",
            "setfenv",
            "collectgarbage",
            "debug",
            "io",
            "package",
        ] {
            globals.raw_set(name, Value::Nil)?;
        }
        let state = Rc::new(BindingState::new(
            context,
            settings,
            NEXT_HOST.fetch_add(1, Ordering::Relaxed),
            completion,
        ));
        install_bindings(&lua, &globals, &state)?;
        lua.load(UI_PRELUDE)
            .set_name("=ui prelude")
            .set_mode(ChunkMode::Text)
            .exec()?;
        lua.sandbox(true)?;
        let env = new_environment(&lua, lua.globals())?;
        let modules = Rc::new(RefCell::new(Modules::default()));
        if state.context.plugin_api >= MODULE_REQUIRE_PLUGIN_API_VERSION {
            let base = state
                .context
                .source_path
                .parent()
                .unwrap_or(&state.context.plugin_dir)
                .to_owned();
            install_require(
                &lua,
                &env,
                env.clone(),
                state.context.plugin_dir.clone(),
                base,
                Rc::clone(&modules),
            )?;
        }
        let budget = Rc::new(RefCell::new(Budget::default()));
        let interrupt_budget = Rc::clone(&budget);
        lua.set_interrupt(move |_| {
            let mut budget = interrupt_budget.borrow_mut();
            if let Some(deadline) = budget.deadline {
                if budget.exhausted || budget.remaining == 0 || Instant::now() >= deadline {
                    budget.exhausted = true;
                    return Err(runtime_error("script execution budget exceeded"));
                }
                budget.remaining -= 1;
            }
            Ok(VmState::Continue)
        });
        Ok(Self {
            lua,
            env,
            state,
            modules,
            budget,
            limits,
        })
    }

    pub fn host_id(&self) -> u64 {
        self.state.host_id
    }
    pub fn used_memory(&self) -> usize {
        self.lua.used_memory()
    }
    pub fn has_global(&self, name: &str) -> bool {
        self.env.raw_get::<Function>(name).is_ok()
    }
    pub fn module_paths(&self) -> Vec<PathBuf> {
        self.modules.borrow().cache.keys().cloned().collect()
    }
    pub fn set_settings(&self, settings: ScriptSettings) {
        self.state.invocation.borrow_mut().settings = settings;
    }

    pub fn load(
        &self,
        source: &str,
        chunk_name: &str,
        snapshot: ScriptSnapshot,
        timeout: Duration,
    ) -> ScriptResult {
        self.invoke(chunk_name, snapshot, timeout, || {
            if source.len() > MAX_SOURCE_BYTES {
                return Err(runtime_error("script source exceeds size limit"));
            }
            self.lua
                .load(source)
                .set_name(chunk_name)
                .set_mode(ChunkMode::Text)
                .set_environment(self.env.clone())
                .exec()
        })
    }

    pub fn call(
        &self,
        name: &str,
        args: &ScriptArgs,
        snapshot: ScriptSnapshot,
        timeout: Duration,
    ) -> ScriptResult {
        self.invoke(name, snapshot, timeout, || {
            let function = if name.starts_with('@') {
                self.state.ui_handlers.borrow().get(name)
            } else {
                self.env.raw_get::<Option<Function>>(name)?
            };
            if let Some(function) = function {
                function.call::<()>(callback_args(&self.lua, args)?)?;
            }
            Ok(())
        })
    }

    pub fn callback(
        &self,
        key: u64,
        args: ScriptCallbackArgs,
        once: bool,
        snapshot: ScriptSnapshot,
        timeout: Duration,
    ) -> ScriptResult {
        self.invoke("<async callback>", snapshot, timeout, || {
            let function = if once {
                self.state.process_streams.borrow_mut().remove(&key);
                let mut callbacks = self.state.callbacks.borrow_mut();
                if let Some(line) = self.state.http_streams.borrow_mut().remove(&key) {
                    callbacks.remove(&line);
                }
                callbacks.remove(&key)
            } else {
                self.state.callbacks.borrow().get(&key).cloned()
            };
            if let Some(function) =
                function.filter(|_| !matches!(args, ScriptCallbackArgs::Released))
            {
                function.call::<()>(args.into_lua_args(&self.lua)?)?;
            }
            Ok(())
        })
    }

    fn invoke(
        &self,
        name: &str,
        snapshot: ScriptSnapshot,
        timeout: Duration,
        call: impl FnOnce() -> mlua::Result<()>,
    ) -> ScriptResult {
        let previous_handlers = self.state.ui_handlers.borrow().clone();
        {
            let mut invocation = self.state.invocation.borrow_mut();
            invocation.snapshot = snapshot;
            invocation.values = self.state.context.api.snapshot();
        }
        let deadline = Instant::now().checked_add(timeout.min(Duration::from_secs(60)));
        *self.budget.borrow_mut() = Budget {
            deadline,
            remaining: self.limits.interrupts,
            exhausted: false,
        };
        let result = call();
        let timed_out = {
            let budget = std::mem::take(&mut *self.budget.borrow_mut());
            budget.exhausted || budget.deadline.is_some_and(|time| Instant::now() >= time)
        };
        let error = if timed_out {
            Some("script execution budget exceeded".into())
        } else {
            result.err().map(|e| e.to_string())
        };
        let mut invocation = self.state.invocation.borrow_mut();
        let patch = std::mem::take(&mut invocation.patch);
        let side_effects = std::mem::take(&mut invocation.effects);
        let context_menu = invocation.context_menu.take();
        let added_callbacks = std::mem::take(&mut invocation.added_callbacks);
        let added_process_streams = std::mem::take(&mut invocation.added_process_streams);
        let added_state_watchers = std::mem::take(&mut invocation.added_state_watchers);
        let stopped_http_lines = std::mem::take(&mut invocation.stopped_http_lines);
        drop(invocation);
        let mut output = ScriptResult {
            host_id: self.host_id(),
            callback_name: name.into(),
            error,
            timed_out,
            has_on_ipc: Some(self.has_global("onIpc")),
            has_update: Some(self.has_global("update")),
            module_paths: Some(self.module_paths()),
            ..ScriptResult::default()
        };
        if output.is_ok() {
            let mut callbacks = self.state.callbacks.borrow_mut();
            for line in stopped_http_lines {
                callbacks.remove(&line);
            }
            output.patch = patch;
            output.side_effects = side_effects;
            output.context_menu = context_menu;
        } else {
            *self.state.ui_handlers.borrow_mut() = previous_handlers;
            use crate::script_runtime_types::ScriptSideEffect;
            let mut callbacks = self.state.callbacks.borrow_mut();
            for key in added_callbacks {
                callbacks.remove(&key);
            }
            let mut process_streams = self.state.process_streams.borrow_mut();
            for key in added_process_streams {
                if let Some(cancel) = process_streams.remove(&key) {
                    cancel.cancel();
                }
            }
            for watcher_id in added_state_watchers {
                self.state
                    .context
                    .api
                    .state
                    .remove_watcher(self.host_id(), watcher_id);
            }
            for effect in side_effects {
                match effect {
                    ScriptSideEffect::HostRequest {
                        callback: Some(key),
                        ..
                    } => {
                        callbacks.remove(&key);
                    }
                    ScriptSideEffect::HttpStream {
                        on_line, on_close, ..
                    } => {
                        callbacks.remove(&on_line);
                        callbacks.remove(&on_close);
                        self.state.http_streams.borrow_mut().remove(&on_close);
                    }
                    _ => {}
                }
            }
        }
        output
    }
}

impl Drop for LuauHost {
    fn drop(&mut self) {
        self.state.context.api.state.remove_watchers(self.host_id());
        for cancellation in self.state.process_streams.borrow().values() {
            cancellation.cancel();
        }
    }
}

fn new_environment(lua: &Lua, fallback: Table) -> mlua::Result<Table> {
    let env = lua.create_table()?;
    let mt = lua.create_table()?;
    mt.raw_set("__index", fallback)?;
    mt.raw_set("__metatable", false)?;
    mt.set_readonly(true);
    env.set_metatable(Some(mt))?;
    env.raw_set("_G", env.clone())?;
    Ok(env)
}

fn install_require(
    lua: &Lua,
    env: &Table,
    parent: Table,
    root: PathBuf,
    base: PathBuf,
    modules: Rc<RefCell<Modules>>,
) -> mlua::Result<()> {
    let parent_key = lua.create_registry_value(parent)?;
    env.raw_set(
        "require",
        lua.create_function(move |lua, request: String| {
            if !(request.starts_with("./") || request.starts_with("../"))
                || Path::new(&request).extension().is_none_or(|e| e != "luau")
                || request.contains('\0')
            {
                return Err(runtime_error(
                    "require path must be relative and end in .luau",
                ));
            }
            let path = confined_file(&root, &base.join(&request)).map_err(runtime_error)?;
            {
                let mut modules = modules.borrow_mut();
                if let Some(value) = modules.cache.get(&path) {
                    return Ok(value.clone());
                }
                if modules.active.contains(&path) {
                    return Err(runtime_error(format_args!(
                        "circular require: {}",
                        path.display()
                    )));
                }
                if modules.cache.len() + modules.active.len() >= MAX_MODULES
                    || modules.active.len() >= MAX_MODULE_DEPTH
                {
                    return Err(runtime_error("module count or nesting limit exceeded"));
                }
                modules.active.push(path.clone());
            }
            let result = (|| {
                let source = read_bounded_text(&path, MAX_SOURCE_BYTES).map_err(runtime_error)?;
                let parent: Table = lua.registry_value(&parent_key)?;
                let env = new_environment(lua, parent.clone())?;
                install_require(
                    lua,
                    &env,
                    parent,
                    root.clone(),
                    path.parent().unwrap_or(&root).to_path_buf(),
                    Rc::clone(&modules),
                )?;
                let mut values = lua
                    .load(&source)
                    .set_name(format!("@{}", path.display()))
                    .set_environment(env)
                    .set_mode(ChunkMode::Text)
                    .eval::<MultiValue>()?;
                if values.len() != 1 {
                    return Err(runtime_error("module must return exactly one value"));
                }
                Ok(values.pop_front().unwrap_or(Value::Nil))
            })();
            let mut modules = modules.borrow_mut();
            modules.active.pop();
            if let Ok(value) = &result {
                modules.cache.insert(path, value.clone());
            }
            result
        })?,
    )
}
