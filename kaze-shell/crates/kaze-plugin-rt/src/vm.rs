use crate::{Effect, PluginStore, Source};
use kaze_core::plugin::{ExtensionPoint as Point, Permission, PluginCard, PluginUi};
use mlua::{ChunkMode, Error, Function, Lua, LuaOptions, StdLib, Table, Value, VmState};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::time::{Duration, Instant};

const HEAP_BYTES: usize = 16 * 1024 * 1024;
const TICK: Duration = Duration::from_millis(12);
const FUEL: u32 = 200_000;
const MAX_STATE_BYTES: u64 = 64 * 1024;
const LIMIT: &str = "plugin tick exhausted its 16 ms budget";

#[derive(Default)]
struct TickState {
    deadline: Option<Instant>,
    fuel: u32,
    deny: Option<&'static str>,
    offline: bool,
    timers: BTreeSet<String>,
    values: BTreeMap<String, String>,
    effects: Vec<Effect>,
}

pub(crate) struct Vm {
    lua: Lua,
    module: Table,
    state: Rc<RefCell<TickState>>,
    points: BTreeSet<Point>,
    prefix: Option<String>,
    id: String,
    store: PluginStore,
}

pub(crate) struct Failure {
    pub reason: String,
    pub fatal: bool,
}

impl Failure {
    fn error(error: Error, limit: Option<&str>) -> Self {
        Self {
            fatal: limit.is_some() || matches!(error, Error::MemoryError(_) | Error::StackError),
            reason: limit.map_or_else(
                || error.to_string().chars().take(360).collect(),
                str::to_string,
            ),
        }
    }
}

fn guard<T>(f: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(Failure {
            reason: "plugin VM panicked".into(),
            fatal: true,
        })
    })
}

impl Vm {
    pub fn load(
        source: Source,
        grants: BTreeSet<Permission>,
        offline: bool,
        store: PluginStore,
    ) -> Result<(Self, PluginUi, Vec<Effect>), Failure> {
        guard(|| {
            let lua = Lua::new_with(StdLib::MATH | StdLib::TABLE, LuaOptions::default())
                .map_err(|error| Failure::error(error, None))?;
            lua.set_memory_limit(HEAP_BYTES)
                .map_err(|error| Failure::error(error, None))?;
            let id = source.manifest.id;
            let mut tick = TickState {
                offline,
                ..TickState::default()
            };
            if grants.contains(&Permission::FsState) {
                if let Ok(path) = state_path(&store, &id) {
                    if let Ok(raw) = crate::store::read_regular(&path, MAX_STATE_BYTES) {
                        tick.values = toml::from_str(&raw).unwrap_or_default();
                    }
                }
            }
            let state = Rc::new(RefCell::new(tick));
            build_env(&lua, &state, grants).map_err(|err| Failure::error(err, None))?;
            let limit = Rc::clone(&state);
            lua.set_interrupt(move |_| {
                let mut tick = limit.borrow_mut();
                tick.fuel = tick.fuel.saturating_sub(1);
                if tick.fuel == 0
                    || tick
                        .deadline
                        .is_some_and(|deadline| Instant::now() >= deadline)
                {
                    tick.deny = Some(LIMIT);
                    return Err(Error::runtime(LIMIT));
                }
                Ok(VmState::Continue)
            });
            // Compilation is off the UI loop and the manifest limits the source bytes.
            let chunk = lua
                .load(&source.code)
                .set_name(&id)
                .set_mode(ChunkMode::Text)
                .into_function()
                .map_err(|err| Failure::error(err, None))?;
            begin(&state, offline);
            let loaded = chunk.call::<Table>(());
            let module = finish(&state, loaded)?;
            let vm = Self {
                lua,
                module,
                state,
                points: source.manifest.extension_points,
                prefix: source.manifest.prefix,
                id,
                store,
            };
            let ui = vm.run(offline, |vm| {
                if vm.points.contains(&Point::BackgroundService) {
                    vm.call("background_service", ("start", Value::Nil))?;
                }
                vm.view()
            })?;
            let effects = vm.effects();
            Ok((vm, ui, effects))
        })
    }

    fn run<T>(
        &self,
        offline: bool,
        f: impl FnOnce(&Self) -> mlua::Result<T>,
    ) -> Result<T, Failure> {
        guard(|| {
            begin(&self.state, offline);
            finish(&self.state, f(self))
        })
    }

    pub fn action(
        &self,
        name: &str,
        args: &[String],
        offline: bool,
    ) -> Result<(PluginUi, Vec<Effect>), Failure> {
        let view = self.run(offline, |vm| {
            let args = vm
                .lua
                .create_sequence_from(args.iter().map(String::as_str))?;
            if let Some(timer) = name.strip_prefix("timer:") {
                vm.state.borrow_mut().timers.remove(timer);
                if vm.points.contains(&Point::BackgroundService) {
                    vm.call("background_service", (timer, args.clone()))?;
                }
            }
            vm.call("on_action", (name, args))?;
            vm.view()
        })?;
        Ok((view, self.effects()))
    }

    pub fn search(
        &self,
        query: &str,
        offline: bool,
    ) -> Result<(Vec<PluginCard>, Vec<Effect>), Failure> {
        let items = self.run(offline, |vm| {
            if !vm.points.contains(&Point::LauncherProvider) {
                return Ok(Vec::new());
            }
            let Some(function) = vm.module.raw_get::<Option<Function>>("launcher_provider")? else {
                return Ok(Vec::new());
            };
            let Some(table) = function.call::<Option<Table>>(query)? else {
                return Ok(Vec::new());
            };
            table
                .sequence_values::<Table>()
                .take(16)
                .map(|item| {
                    let item = item?;
                    let mut card = card(&item)?;
                    if card.text.is_empty() {
                        for key in ["title", "label"] {
                            if let Some(text) = item.raw_get::<Option<mlua::String>>(key)? {
                                card.text = bounded(text, 512)?;
                                break;
                            }
                        }
                    }
                    Ok(card)
                })
                .collect()
        })?;
        Ok((items, self.effects()))
    }

    fn call(&self, name: &str, args: impl mlua::IntoLuaMulti) -> mlua::Result<()> {
        if let Some(function) = self.module.raw_get::<Option<Function>>(name)? {
            function.call::<()>(args)?;
        }
        Ok(())
    }

    fn view(&self) -> mlua::Result<PluginUi> {
        let render = |point: Point| {
            if !self.points.contains(&point) {
                return Ok(None);
            }
            let value = self.module.raw_get::<Value>(point.as_str())?;
            let table = match value {
                Value::Function(function) => function.call::<Option<Table>>(())?,
                Value::Table(table) => Some(table),
                Value::Nil => None,
                _ => return Err(Error::runtime("expected plugin card or render function")),
            };
            table.map(|table| card(&table)).transpose()
        };
        Ok(PluginUi {
            bar: render(Point::BarWidget)?,
            desktop: render(Point::DesktopWidget)?,
            panel: render(Point::Panel)?,
            shortcut: render(Point::CcShortcut)?,
            prefix: self.prefix.clone(),
        })
    }

    fn effects(&self) -> Vec<Effect> {
        let mut tick = self.state.borrow_mut();
        let effects = std::mem::take(&mut tick.effects);
        let mut changed = false;
        for effect in &effects {
            match effect {
                Effect::Timer {
                    name,
                    millis: Some(_),
                } => {
                    tick.timers.insert(name.clone());
                }
                Effect::Timer { name, millis: None } => {
                    tick.timers.remove(name);
                }
                Effect::State(key, value) => {
                    tick.values.insert(key.clone(), value.clone());
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            let saved = state_path(&self.store, &self.id).and_then(|path| {
                let raw = toml::to_string(&tick.values).map_err(|err| err.to_string())?;
                if raw.len() as u64 > MAX_STATE_BYTES {
                    return Err("plugin state exceeds limit".into());
                }
                kaze_core::theme::write_atomic_bytes(&path, raw.as_bytes(), Some(0o600))
            });
            if let Err(err) = saved {
                eprintln!("kaze-shell: plugin {} state: {err}", self.id);
            }
        }
        effects
            .into_iter()
            .filter(|effect| !matches!(effect, Effect::State(..)))
            .collect()
    }
}

fn state_path(store: &PluginStore, id: &str) -> Result<std::path::PathBuf, String> {
    Ok(store
        .root()
        .parent()
        .ok_or("plugin state directory missing")?
        .join("plugin-state")
        .join(format!("{id}.toml")))
}

fn begin(state: &RefCell<TickState>, offline: bool) {
    let mut tick = state.borrow_mut();
    tick.deadline = Some(Instant::now() + TICK);
    tick.fuel = FUEL;
    tick.deny = None;
    tick.offline = offline;
}

fn finish<T>(state: &RefCell<TickState>, result: mlua::Result<T>) -> Result<T, Failure> {
    let mut tick = state.borrow_mut();
    let limit = tick.deny.or_else(|| {
        tick.deadline
            .is_some_and(|deadline| Instant::now() > deadline)
            .then_some(LIMIT)
    });
    tick.deadline = None;
    match (result, limit) {
        (Ok(value), None) => Ok(value),
        (result, limit) => {
            tick.effects.clear();
            Err(Failure::error(
                result.err().unwrap_or_else(|| Error::runtime(LIMIT)),
                limit,
            ))
        }
    }
}

fn bounded(value: mlua::String, limit: usize) -> mlua::Result<String> {
    if value.as_bytes().len() > limit {
        return Err(Error::runtime("plugin string exceeds bridge limit"));
    }
    Ok(value
        .to_str()?
        .chars()
        .filter(|ch| !ch.is_control())
        .collect())
}

fn card(table: &Table) -> mlua::Result<PluginCard> {
    let text = |key, limit| {
        table
            .raw_get::<Option<mlua::String>>(key)?
            .map(|value| bounded(value, limit))
            .transpose()
            .map(Option::unwrap_or_default)
    };
    Ok(PluginCard {
        text: text("text", 512)?,
        icon: text("icon", 48)?,
        color: text("color", 9)?,
        tooltip: text("tooltip", 512)?,
        action: text("action", 64)?,
    })
}

fn build_env(
    lua: &Lua,
    state: &Rc<RefCell<TickState>>,
    grants: BTreeSet<Permission>,
) -> mlua::Result<()> {
    let global = lua.globals();
    let env = lua.create_table()?;
    for name in [
        "assert", "error", "ipairs", "pairs", "next", "tonumber", "tostring", "type", "typeof",
        "select", "math",
    ] {
        env.raw_set(name, global.raw_get::<Value>(name)?)?;
    }
    let tables = lua.create_table()?;
    let raw_table: Table = global.raw_get("table")?;
    // Do not expose native sorting, string patterns, require, coroutines or pcall.
    tables.raw_set("create", raw_table.raw_get::<Value>("create")?)?;
    env.raw_set("table", tables)?;
    let api = lua.create_table()?;
    let context = Rc::clone(state);
    api.set(
        "after",
        lua.create_function(move |_, (name, millis): (mlua::String, u64)| {
            let name = bounded(name, 48)?;
            let mut tick = context.borrow_mut();
            let mut names = tick.timers.clone();
            for event in &tick.effects {
                match event {
                    Effect::Timer {
                        name,
                        millis: Some(_),
                    } => {
                        names.insert(name.clone());
                    }
                    Effect::Timer { name, millis: None } => {
                        names.remove(name);
                    }
                    _ => {}
                }
            }
            if name.is_empty() || (!names.contains(&name) && names.len() >= 4) {
                tick.deny = Some("plugin exceeded four active timers");
                return Err(Error::runtime("plugin exceeded four active timers"));
            }
            queue(
                &mut tick,
                Effect::Timer {
                    name,
                    millis: Some(millis.clamp(250, 86_400_000)),
                },
            )
        })?,
    )?;
    let context = Rc::clone(state);
    api.set(
        "cancel_timer",
        lua.create_function(move |_, name: mlua::String| {
            queue(
                &mut context.borrow_mut(),
                Effect::Timer {
                    name: bounded(name, 48)?,
                    millis: None,
                },
            )
        })?,
    )?;
    for (name, permission) in [
        ("ipc", Permission::Ipc),
        ("http", Permission::Http),
        ("exec", Permission::Exec),
        ("state_set", Permission::FsState),
    ] {
        let allowed = grants.contains(&permission);
        let context = Rc::clone(state);
        api.set(
            name,
            lua.create_function(move |_, (first, second): (mlua::String, Value)| {
                let mut tick = context.borrow_mut();
                permit(&mut tick, permission, allowed)?;
                let first = bounded(first, 1024)?;
                let effect = match permission {
                    Permission::Ipc => Effect::Ipc(first),
                    Permission::Http
                        if first.starts_with("https://") || first.starts_with("http://") =>
                    {
                        Effect::Http(first)
                    }
                    Permission::Http => {
                        return Err(Error::runtime("HTTP effect requires an http(s) URL"))
                    }
                    Permission::Exec => {
                        let args = match second {
                            Value::Nil => Vec::new(),
                            Value::Table(args) if args.raw_len() <= 16 => args
                                .sequence_values::<mlua::String>()
                                .take(16)
                                .map(|arg| bounded(arg?, 512))
                                .collect::<mlua::Result<Vec<_>>>()?,
                            _ => return Err(Error::runtime("expected up to 16 exec arguments")),
                        };
                        Effect::Exec(first, args)
                    }
                    Permission::FsState => {
                        if first.is_empty()
                            || first.len() > 48
                            || (!tick.values.contains_key(&first) && tick.values.len() >= 12)
                        {
                            return Err(Error::runtime("plugin state has at most 12 named values"));
                        }
                        let Value::String(value) = second else {
                            return Err(Error::runtime("state value must be a string"));
                        };
                        Effect::State(first, bounded(value, 2048)?)
                    }
                };
                queue(&mut tick, effect)
            })?,
        )?;
    }
    let context = Rc::clone(state);
    let allowed = grants.contains(&Permission::FsState);
    api.set(
        "state_get",
        lua.create_function(move |_, key: mlua::String| {
            let mut tick = context.borrow_mut();
            permit(&mut tick, Permission::FsState, allowed)?;
            Ok(tick.values.get(&bounded(key, 48)?).cloned())
        })?,
    )?;
    env.set("kaze", api)?;
    lua.set_globals(env)?;
    lua.sandbox(true)
}

fn permit(tick: &mut TickState, permission: Permission, allowed: bool) -> mlua::Result<()> {
    let reason = if !allowed {
        "plugin permission denied"
    } else if tick.offline && matches!(permission, Permission::Http | Permission::Exec) {
        "plugin network and exec are disabled in offline mode"
    } else {
        return Ok(());
    };
    tick.deny = Some(reason);
    Err(Error::runtime(reason))
}

fn queue(tick: &mut TickState, effect: Effect) -> mlua::Result<()> {
    if tick.effects.len() >= 8 {
        tick.deny = Some("plugin exceeded eight host operations per tick");
        return Err(Error::runtime(
            "plugin exceeded eight host operations per tick",
        ));
    }
    tick.effects.push(effect);
    Ok(())
}
