use crate::{
    plugin_api::*,
    plugin_layer_config::{parse_layer_patch, PluginLayerCommand},
    plugin_manifest::PluginEntryKind,
    plugin_manifest_table::ManifestTable,
    plugin_runtime_context::PluginRuntimeContext,
    plugin_source_paths::{confined_file, read_bounded_file, valid_relative_file},
    script_api_context::{Invocation, ScriptCompletion},
    script_arg::{
        json_to_lua, lua_to_json, runtime_error, setting_to_lua, ScriptArgs, ScriptCallbackArgs,
    },
    script_runtime_types::{
        ScriptColorPatch, ScriptContextMenuRequest, ScriptImagePatch, ScriptLauncherResult,
        ScriptLauncherResultSet, ScriptSettings, ScriptSideEffect, ScriptTooltipPatch,
    },
    ui::ui_tree::read_ui_tree,
    ui_handler_table::UiHandlerTable,
};
use kaze_system::process;
use mlua::{Function, Lua, MultiValue, Table, Value};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_CALLBACKS: usize = 128;
const MAX_EFFECTS: usize = 128;
const MAX_LOG_BYTES: usize = 64 * 1024;
const MAX_NOTIFY_BYTES: usize = 64 * 1024;
const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;
const MAX_PATCH_STRING_BYTES: usize = 64 * 1024;
const MAX_TOOLTIP_BYTES: usize = 256 * 1024;
const MAX_TRANSLATION_SUBST_BYTES: usize = 256 * 1024;
const MAX_LAUNCHER_RESULTS_BYTES: usize = 4 * 1024 * 1024;

fn take_bounded_lua_string(
    value: &mlua::String,
    budget: &mut usize,
    limit: usize,
    message: &str,
) -> mlua::Result<String> {
    let bytes = value.as_bytes();
    *budget = budget.saturating_add(bytes.len());
    if *budget > limit {
        return Err(runtime_error(message));
    }
    Ok(value.to_str()?.to_owned())
}

fn check_string_limit(value: &str, limit: usize, message: &str) -> mlua::Result<()> {
    if value.len() > limit {
        return Err(runtime_error(message));
    }
    Ok(())
}

pub(crate) struct BindingState {
    pub context: PluginRuntimeContext,
    pub host_id: u64,
    pub invocation: RefCell<Invocation>,
    pub ui_handlers: RefCell<UiHandlerTable>,
    pub callbacks: RefCell<BTreeMap<u64, Function>>,
    pub http_streams: RefCell<BTreeMap<u64, u64>>,
    pub process_streams: RefCell<BTreeMap<u64, Arc<process::Cancellation>>>,
    completion: Option<ScriptCompletion>,
    next_callback: Cell<u64>,
}

impl BindingState {
    pub fn new(
        context: PluginRuntimeContext,
        settings: ScriptSettings,
        host_id: u64,
        completion: Option<ScriptCompletion>,
    ) -> Self {
        Self {
            context,
            host_id,
            invocation: RefCell::new(Invocation {
                settings,
                ..Invocation::default()
            }),
            ui_handlers: RefCell::default(),
            callbacks: RefCell::default(),
            http_streams: RefCell::default(),
            process_streams: RefCell::default(),
            completion,
            next_callback: Cell::new(1),
        }
    }
    fn effect(&self, value: ScriptSideEffect) -> mlua::Result<()> {
        let mut invocation = self.invocation.borrow_mut();
        if invocation.effects.len() >= MAX_EFFECTS {
            return Err(runtime_error("too many side effects in one invocation"));
        }
        invocation.effects.push(value);
        Ok(())
    }
    fn callback(&self, function: Function) -> mlua::Result<u64> {
        let mut callbacks = self.callbacks.borrow_mut();
        if self.completion.is_none() || callbacks.len() >= MAX_CALLBACKS {
            return Err(runtime_error(
                "script callback unavailable or callback limit exceeded",
            ));
        }
        let key = self.next_callback.get();
        self.next_callback.set(key + 1);
        callbacks.insert(key, function);
        self.invocation.borrow_mut().added_callbacks.push(key);
        Ok(key)
    }
    fn request(
        &self,
        method: &'static str,
        args: ScriptArgs,
        callback: Option<Function>,
    ) -> mlua::Result<Option<u64>> {
        let callback = callback.map(|f| self.callback(f)).transpose()?;
        if let Err(error) = self.effect(ScriptSideEffect::HostRequest {
            method,
            args,
            callback,
        }) {
            if let Some(key) = callback {
                self.callbacks.borrow_mut().remove(&key);
            }
            return Err(error);
        }
        Ok(callback)
    }
    fn read_path(&self, path: &str) -> io::Result<PathBuf> {
        let path = Path::new(path);
        let root = self
            .context
            .data_dir
            .as_ref()
            .filter(|root| path.is_absolute() && path.starts_with(root))
            .unwrap_or(&self.context.plugin_dir);
        confined_file(root, path)
    }
    fn data_path(&self, path: &str) -> io::Result<PathBuf> {
        let denied = || {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "path must be inside the plugin data directory and not cross symlinks",
            )
        };
        let root = self.context.data_dir.as_ref().ok_or_else(denied)?;
        let relative = if Path::new(path).is_absolute() {
            Path::new(path).strip_prefix(root).map_err(|_| denied())?
        } else {
            Path::new(path)
        };
        if !relative.to_str().is_some_and(valid_relative_file) {
            return Err(denied());
        }
        let mut target = root.clone();
        for part in relative.components() {
            target.push(part);
            match fs::symlink_metadata(&target) {
                Ok(meta) if meta.is_symlink() => return Err(denied()),
                Ok(_) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        Ok(target)
    }
}

macro_rules! bind {
    ($lua:expr, $table:expr, $state:expr, $name:expr, |$s:ident, $l:tt, $args:tt : $ty:ty| $body:expr) => {{
        let $s = Rc::clone($state);
        $table.raw_set($name, $lua.create_function(move |$l, $args: $ty| $body)?)?;
    }};
}

pub(crate) fn install_bindings(
    lua: &Lua,
    globals: &Table,
    state: &Rc<BindingState>,
) -> mlua::Result<()> {
    let library = lua.create_table()?;
    install_base(lua, &library, state)?;
    install_files(lua, &library, state)?;
    install_requests(lua, &library, state)?;
    install_state(lua, &library, state)?;
    install_utilities(lua, &library, state)?;
    globals.raw_set("kaze", library)?;
    install_entry(lua, globals, state)
}

fn install_base(lua: &Lua, table: &Table, state: &Rc<BindingState>) -> mlua::Result<()> {
    bind!(lua, table, state, "log", |s, _, message: mlua::String| {
        let mut used = 0;
        let message =
            take_bounded_lua_string(&message, &mut used, MAX_LOG_BYTES, "log message too large")?;
        s.effect(ScriptSideEffect::Log(message))
    });
    bind!(lua, table, state, "getConfig", |s, lua, key: String| {
        let invocation = s.invocation.borrow();
        setting_to_lua(
            lua,
            invocation.settings.get(&key).ok_or_else(|| {
                runtime_error(format_args!("kaze.getConfig: undeclared setting '{key}'"))
            })?,
        )
    });
    if state.context.plugin_api >= GET_SETTING_PLUGIN_API_VERSION {
        bind!(lua, table, state, "getSetting", |s, lua, key: String| {
            let invocation = s.invocation.borrow();
            invocation
                .values
                .get("settings")
                .and_then(|v| v.get(&key))
                .map_or(Ok(Value::Nil), |v| json_to_lua(lua, v))
        });
    }
    bind!(lua, table, state, "focusedOutputName", |s, _, _: ()| {
        non_empty(&s.invocation.borrow().snapshot.focused_output_name)
    });
    bind!(lua, table, state, "pluginDir", |s, _, _: ()| Ok(s
        .context
        .plugin_dir
        .to_string_lossy()
        .into_owned()));
    bind!(lua, table, state, "pluginDataDir", |s, _, _: ()| {
        if let Some(path) = &s.context.data_dir {
            kaze_core::util::file_utils::create_private_directories(path).map_err(runtime_error)?;
            Ok(Some(path.to_string_lossy().into_owned()))
        } else {
            Ok(None)
        }
    });
    bind!(
        lua,
        table,
        state,
        "setUpdateInterval",
        |s, _, value: i64| {
            s.invocation.borrow_mut().patch.update_interval_ms =
                Some(value.clamp(16, i64::from(u32::MAX)) as u32);
            Ok(())
        }
    );
    for (name, error) in [("notify", false), ("notifyError", true)] {
        bind!(lua, table, state, name, |s,
                                        _,
                                        (title, body, options): (
            mlua::String,
            Option<mlua::String>,
            Value
        )| {
            let mut used = 0;
            let title = take_bounded_lua_string(
                &title,
                &mut used,
                MAX_NOTIFY_BYTES,
                "notification text too large",
            )?;
            let body = match body {
                Some(body) => take_bounded_lua_string(
                    &body,
                    &mut used,
                    MAX_NOTIFY_BYTES,
                    "notification text too large",
                )?,
                None => String::new(),
            };
            let options = if options.is_nil() {
                None
            } else {
                Some(lua_to_json(options)?)
            };
            s.effect(ScriptSideEffect::Notify {
                error,
                title,
                body,
                options,
            })
        });
    }
    bind!(lua, table, state, "copyToClipboard", |s,
                                                 _,
                                                 (text, mime): (
        mlua::String,
        Option<mlua::String>
    )| {
        let mut used = 0;
        let text = take_bounded_lua_string(
            &text,
            &mut used,
            MAX_CLIPBOARD_BYTES,
            "clipboard payload too large",
        )?;
        let mime_type = match mime {
            Some(mime) => {
                let mut mime_used = 0;
                take_bounded_lua_string(
                    &mime,
                    &mut mime_used,
                    256,
                    "clipboard MIME type too large",
                )?
            }
            None => "text/plain;charset=utf-8".into(),
        };
        s.effect(ScriptSideEffect::CopyToClipboard { text, mime_type })
    });
    for (name, min) in [
        ("outputs", 3),
        ("systemStats", SYSTEM_STATS_PLUGIN_API_VERSION),
        ("cpuCores", EXTENDED_SYSTEM_STATS_PLUGIN_API_VERSION),
        ("diskMounts", EXTENDED_SYSTEM_STATS_PLUGIN_API_VERSION),
        ("diskStats", EXTENDED_SYSTEM_STATS_PLUGIN_API_VERSION),
        ("wallpaperPath", 3),
        ("wallpaperDirectory", 3),
        ("isDarkMode", 3),
        ("getColor", GET_COLOR_PLUGIN_API_VERSION),
        ("appIconPath", 3),
        ("clipboardText", 3),
        ("calendarEvents", CALENDAR_EVENTS_PLUGIN_API_VERSION),
        ("mediaPlayer", MEDIA_PLAYER_PLUGIN_API_VERSION),
        ("timeFormat", 3),
        ("dateFormat", 3),
    ] {
        if state.context.plugin_api >= min {
            snapshot_read(lua, table, state, name, name)?;
        }
    }
    Ok(())
}

fn non_empty(value: &str) -> mlua::Result<Option<String>> {
    Ok((!value.is_empty()).then(|| value.to_string()))
}

fn snapshot_read(
    lua: &Lua,
    table: &Table,
    state: &Rc<BindingState>,
    name: &str,
    key: &'static str,
) -> mlua::Result<()> {
    bind!(
        lua,
        table,
        state,
        name,
        |s, lua, selector: Option<String>| {
            let context = s.invocation.borrow();
            let value = context.values.get(key);
            let value = match selector {
                Some(selector) => value.and_then(|v| v.get(selector)),
                None => value,
            };
            value.map_or(Ok(Value::Nil), |v| json_to_lua(lua, v))
        }
    );
    Ok(())
}

fn install_files(lua: &Lua, table: &Table, state: &Rc<BindingState>) -> mlua::Result<()> {
    bind!(lua, table, state, "readFile", |s, lua, path: String| {
        match s
            .read_path(&path)
            .and_then(|p| read_bounded_file(&p, MAX_FILE_BYTES))
        {
            Ok(bytes) => Ok((Some(lua.create_string(bytes)?), None)),
            Err(error) => Ok((None, Some(error.to_string()))),
        }
    });
    if state.context.plugin_api >= ASYNC_FILE_READ_PLUGIN_API_VERSION {
        bind!(lua, table, state, "readFileAsync", |s,
                                                   _,
                                                   (path, callback): (
            String,
            Function
        )| {
            let (Some(io), Some(done)) = (&s.context.api.io, &s.completion) else {
                return Ok(false);
            };
            let key = s.callback(callback)?;
            let root = s.context.plugin_dir.clone();
            let data = s.context.data_dir.clone();
            let done = Arc::clone(done);
            let id = s.host_id;
            let result = io.schedule(move || {
                let path = Path::new(&path);
                let root = data
                    .as_ref()
                    .filter(|dir| path.is_absolute() && path.starts_with(dir))
                    .unwrap_or(&root);
                let result = confined_file(root, path)
                    .and_then(|file| read_bounded_file(&file, MAX_FILE_BYTES))
                    .map_err(|error| error.to_string());
                done(id, key, ScriptCallbackArgs::File(result), true);
            });
            if result.is_err() {
                s.callbacks.borrow_mut().remove(&key);
            }
            Ok(result.is_ok())
        });
    }
    bind!(lua, table, state, "writeFile", |s,
                                           _,
                                           (path, bytes): (
        String,
        mlua::String
    )| {
        let result = s.data_path(&path).and_then(|path| {
            if bytes.as_bytes().len() > MAX_FILE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file exceeds size limit",
                ));
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
                .open(path)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "writeFile target is not a regular file",
                ));
            }
            file.set_len(0)?;
            file.write_all(&bytes.as_bytes())
        });
        Ok(io_status(result))
    });
    bind!(lua, table, state, "mkdirAll", |s, _, path: String| Ok(
        io_status(
            s.data_path(&path)
                .and_then(kaze_core::util::file_utils::create_private_directories)
        )
    ));
    bind!(lua, table, state, "removeFile", |s, _, path: String| Ok(
        io_status(s.data_path(&path).and_then(fs::remove_file))
    ));
    bind!(lua, table, state, "renameFile", |s,
                                            _,
                                            (from, to): (
        String,
        String
    )| Ok(io_status(
        s.data_path(&from)
            .and_then(|from| fs::rename(from, s.data_path(&to)?))
    )));
    bind!(lua, table, state, "fileExists", |s, _, path: String| Ok(s
        .read_path(&path)
        .is_ok()
        || s.data_path(&path).is_ok_and(|p| p.exists())));
    bind!(lua, table, state, "fileInfo", |s, lua, path: String| {
        let metadata = s
            .read_path(&path)
            .or_else(|_| s.data_path(&path))
            .and_then(fs::metadata);
        let Ok(meta) = metadata else {
            return Ok(None);
        };
        let result = lua.create_table()?;
        result.raw_set("size", meta.len())?;
        result.raw_set(
            "mtime",
            meta.modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs()),
        )?;
        result.raw_set("isDir", meta.is_dir())?;
        Ok(Some(result))
    });
    bind!(lua, table, state, "listDir", |s, lua, path: String| {
        let plugin_root = s.context.plugin_dir.canonicalize().ok();
        let plugin = plugin_root.as_ref().and_then(|root| {
            root.join(&path)
                .canonicalize()
                .ok()
                .filter(|p| p.starts_with(root) && p.is_dir())
        });
        let path = plugin.or_else(|| s.data_path(&path).ok());
        let Some(dir) = path.and_then(|path| fs::read_dir(path).ok()) else {
            return Ok(None);
        };
        let mut names: Vec<_> = dir
            .take(4097)
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        if names.len() > 4096 {
            return Err(runtime_error("directory entry limit exceeded"));
        }
        names.sort();
        Ok(Some(lua.create_sequence_from(names)?))
    });
    Ok(())
}

fn io_status(result: io::Result<()>) -> (bool, Option<String>) {
    match result {
        Ok(()) => (true, None),
        Err(error) => (false, Some(error.to_string())),
    }
}

fn install_state(lua: &Lua, table: &Table, state: &Rc<BindingState>) -> mlua::Result<()> {
    let values = lua.create_table()?;
    bind!(lua, values, state, "set", |s,
                                      _,
                                      (key, value): (
        String,
        Value
    )| {
        s.context
            .api
            .state
            .try_set(s.context.plugin_id(), &key, lua_to_json(value)?)
            .map_err(runtime_error)?;
        Ok(())
    });
    bind!(lua, values, state, "get", |s, lua, key: String| {
        s.context
            .api
            .state
            .get(s.context.plugin_id(), &key)
            .map_or(Ok(Value::Nil), |value| json_to_lua(lua, &value))
    });
    bind!(lua, values, state, "watch", |s,
                                        _,
                                        (key, function): (
        String,
        Function
    )| {
        let done = s
            .completion
            .as_ref()
            .ok_or_else(|| runtime_error("state watches require a runtime mailbox"))?
            .clone();
        let key_ref = s.callback(function)?;
        let host = s.host_id;
        if let Err(err) = s.context.api.state.try_watch_with_id(
            s.context.plugin_id(),
            &key,
            host,
            key_ref,
            Arc::new(move |value| {
                done(
                    host,
                    key_ref,
                    ScriptCallbackArgs::Json(vec![(*value).clone()]),
                    false,
                )
            }),
        ) {
            s.callbacks.borrow_mut().remove(&key_ref);
            return Err(runtime_error(err));
        }
        s.invocation.borrow_mut().added_state_watchers.push(key_ref);
        Ok(())
    });
    values.set_readonly(true);
    table.raw_set("state", values)
}

fn json_args(args: MultiValue) -> mlua::Result<ScriptArgs> {
    if args.len() > 32 {
        return Err(runtime_error("too many request arguments"));
    }
    args.into_iter().map(lua_to_json).collect()
}

fn deferred(
    lua: &Lua,
    table: &Table,
    state: &Rc<BindingState>,
    name: &str,
    method: &'static str,
    callback_index: Option<usize>,
) -> mlua::Result<()> {
    bind!(lua, table, state, name, |s, _, args: MultiValue| {
        let mut args = args;
        let callback = callback_index.and_then(|index| match args.get(index) {
            Some(Value::Function(_)) => args.remove(index),
            _ => None,
        });
        let callback = match callback {
            Some(Value::Function(f)) => Some(f),
            _ => None,
        };
        let args = json_args(args)?;
        let accepted = matches!(
            method,
            "http"
                | "download"
                | "openColorPicker"
                | "sound.load"
                | "umbriel.action"
                | "runStream"
                | "runInTerminal"
        );
        if accepted && callback_index.is_some() && callback.is_none() && method != "umbriel.action"
        {
            return Err(runtime_error(format_args!("{method} requires a callback")));
        }
        if method == "http" {
            validate_http(args.first(), s.context.plugin_api)?;
        }
        let mut args = args;
        if method == "download" {
            let url = args
                .first()
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| runtime_error("download requires a URL"))?;
            validate_url(url)?;
            let path = args
                .get_mut(1)
                .ok_or_else(|| runtime_error("download requires a destination"))?;
            let name = path
                .as_str()
                .ok_or_else(|| runtime_error("invalid download destination"))?;
            *path = s
                .data_path(name)
                .map_err(runtime_error)?
                .to_string_lossy()
                .into_owned()
                .into();
        }
        let key = s.request(method, args, callback)?;
        Ok(if accepted {
            Value::Boolean(true)
        } else if let Some(id) = key {
            Value::Integer(id as i64)
        } else {
            Value::Nil
        })
    });
    Ok(())
}

fn validate_url(url: &str) -> mlua::Result<()> {
    let scheme = url
        .split_once(":\x2f\x2f")
        .filter(|(_, host)| !host.is_empty())
        .map(|(scheme, _)| scheme);
    if !matches!(scheme, Some("http" | "https"))
        || url.len() > 8192
        || url.bytes().any(|b| b.is_ascii_control())
    {
        return Err(runtime_error("expected HTTP or HTTPS URL"));
    }
    Ok(())
}

fn validate_http(request: Option<&serde_json::Value>, api: u32) -> mlua::Result<()> {
    let request = request
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| runtime_error("expected HTTP request table"))?;
    let url = request
        .get("url")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| runtime_error("HTTP request requires a URL"))?;
    validate_url(url)?;
    if api < ALLOW_INSECURE_TLS_PLUGIN_API_VERSION
        && request
            .get("allow_insecure_tls")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    {
        return Err(runtime_error("allow_insecure_tls requires plugin_api >= 7"));
    }
    Ok(())
}

fn install_requests(lua: &Lua, table: &Table, state: &Rc<BindingState>) -> mlua::Result<()> {
    for (name, min, callback) in [
        ("setWallpaperEnabled", 3, None),
        ("setWallpaper", 3, None),
        ("setWallpaperMask", WALLPAPER_MASK_PLUGIN_API_VERSION, None),
        ("openPath", 3, None),
        ("revealPath", 3, None),
        ("togglePanel", 3, None),
        ("openSettings", OPEN_SETTINGS_PLUGIN_API_VERSION, None),
        ("loadFont", 3, None),
        ("http", 3, Some(1)),
        ("download", 3, Some(2)),
        ("openColorPicker", COLOR_PICKER_PLUGIN_API_VERSION, Some(1)),
        ("setGpuMonitoring", GPU_MONITORING_PLUGIN_API_VERSION, None),
    ] {
        if state.context.plugin_api >= min {
            deferred(lua, table, state, name, name, callback)?;
        }
    }
    bind!(lua, table, state, "httpStream", |s,
                                            lua,
                                            (
        request,
        on_line,
        on_close,
    ): (
        Value,
        Function,
        Function
    )| {
        let request = lua_to_json(request)?;
        validate_http(Some(&request), s.context.plugin_api)?;
        if s.http_streams.borrow().len() >= 4 {
            return Ok(None);
        }
        let line = s.callback(on_line)?;
        let result = (|| {
            let close = s.callback(on_close)?;
            let built = (|| {
                let handle = lua.create_table()?;
                let state = Rc::clone(&s);
                handle.raw_set(
                    "stop",
                    lua.create_function(move |_, ()| {
                        if state.http_streams.borrow().contains_key(&close) {
                            state.request("httpStream.stop", vec![line.into()], None)?;
                            state.invocation.borrow_mut().stopped_http_lines.push(line);
                        }
                        Ok(())
                    })?,
                )?;
                handle.set_readonly(true);
                s.effect(ScriptSideEffect::HttpStream {
                    request,
                    on_line: line,
                    on_close: close,
                })?;
                s.http_streams.borrow_mut().insert(close, line);
                Ok(Some(handle))
            })();
            if built.is_err() {
                s.callbacks.borrow_mut().remove(&close);
            }
            built
        })();
        if result.is_err() {
            s.callbacks.borrow_mut().remove(&line);
        }
        result
    });
    for (name, min, methods) in [
        (
            "sound",
            SOUND_PLUGIN_API_VERSION,
            &[
                ("load", "sound.load", Some(2)),
                ("play", "sound.play", None),
            ][..],
        ),
        (
            "osd",
            OSD_PLUGIN_API_VERSION,
            &[("show", "osd.show", None)][..],
        ),
        (
            "idle",
            IDLE_WATCH_PLUGIN_API_VERSION,
            &[
                ("watch", "idle.watch", Some(1)),
                ("unwatch", "idle.unwatch", None),
            ][..],
        ),
        (
            "nightlight",
            NIGHT_LIGHT_PLUGIN_API_VERSION,
            &[
                ("setEnabled", "nightlight.setEnabled", None),
                ("toggle", "nightlight.toggle", None),
                ("setForce", "nightlight.setForce", None),
                ("toggleForce", "nightlight.toggleForce", None),
                ("watch", "nightlight.watch", Some(0)),
                ("unwatch", "nightlight.unwatch", None),
            ][..],
        ),
        (
            "umbriel",
            UMBRIEL_ACTION_PLUGIN_API_VERSION,
            &[("action", "umbriel.action", Some(2))][..],
        ),
        (
            "compositor",
            COMPOSITOR_SUBSCRIBE_PLUGIN_API_VERSION,
            &[
                ("subscribe", "compositor.subscribe", Some(0)),
                ("unsubscribe", "compositor.unsubscribe", None),
            ][..],
        ),
    ] {
        if state.context.plugin_api < min {
            continue;
        }
        let namespace = lua.create_table()?;
        for &(name, method, callback) in methods {
            deferred(lua, &namespace, state, name, method, callback)?;
        }
        if name == "nightlight" {
            snapshot_read(lua, &namespace, state, "state", "nightlight.state")?;
            if state.context.plugin_api >= NIGHT_LIGHT_TEMPERATURE_PLUGIN_API_VERSION {
                deferred(
                    lua,
                    &namespace,
                    state,
                    "setTemperature",
                    "nightlight.setTemperature",
                    None,
                )?;
            }
        }
        if name == "compositor" {
            snapshot_read(lua, &namespace, state, "name", "compositor.name")?;
        }
        namespace.set_readonly(true);
        table.raw_set(name, namespace)?;
    }
    if state.context.plugin_api >= LAYER_ENTRY_PLUGIN_API_VERSION {
        let layer = lua.create_table()?;
        for (name, command) in [
            ("show", PluginLayerCommand::Show),
            ("hide", PluginLayerCommand::Hide),
        ] {
            bind!(lua, layer, state, name, |s, _, id: String| s.effect(
                ScriptSideEffect::Layer {
                    id: layer_id(&s, id)?,
                    command: command.clone()
                }
            ));
        }
        bind!(lua, layer, state, "configure", |s,
                                               _,
                                               (id, config): (
            String,
            Value
        )| {
            let raw = toml::Value::try_from(lua_to_json(config)?).map_err(runtime_error)?;
            let raw = raw
                .as_table()
                .ok_or_else(|| runtime_error("layer configuration must be a table"))?;
            let problems = RefCell::default();
            let table = ManifestTable::new(raw, "layer configuration", &problems);
            let patch = parse_layer_patch(&table).map_err(runtime_error)?;
            table.report_unknown_keys();
            if let Some(problem) = problems.borrow().first() {
                return Err(runtime_error(problem));
            }
            s.effect(ScriptSideEffect::Layer {
                id: layer_id(&s, id)?,
                command: PluginLayerCommand::Configure(patch),
            })
        });
        layer.set_readonly(true);
        table.raw_set("layer", layer)?;
    }
    install_process(lua, table, state)
}

fn layer_id(state: &BindingState, id: String) -> mlua::Result<String> {
    let id = if id.contains(':') {
        id
    } else {
        format!("{}:{id}", state.context.plugin_id())
    };
    if !crate::plugin_id::is_valid_plugin_entry_id(&id)
        || id
            .split_once(':')
            .is_none_or(|(plugin, _)| plugin != state.context.plugin_id())
    {
        return Err(runtime_error(
            "layer entry must belong to the calling plugin",
        ));
    }
    Ok(id)
}

fn install_process(lua: &Lua, table: &Table, state: &Rc<BindingState>) -> mlua::Result<()> {
    table.raw_set(
        "commandExists",
        lua.create_function(|_, name: String| Ok(process::command_exists(name)))?,
    )?;
    table.raw_set(
        "portalAvailable",
        lua.create_function(|_, ()| Ok(process::desktop_portal_available()))?,
    )?;
    if state.context.api.allow_environment {
        table.raw_set(
            "getenv",
            lua.create_function(|_, name: String| Ok(std::env::var(name).ok()))?,
        )?;
        table.raw_set(
            "expandPath",
            lua.create_function(|_, path: String| {
                Ok(kaze_core::util::file_utils::expand_user_path(path)
                    .to_string_lossy()
                    .into_owned())
            })?,
        )?;
    }
    if !state.context.api.allow_processes {
        return Ok(());
    }
    bind!(
        lua,
        table,
        state,
        "runInTerminal",
        |s, _, command: String| {
            let Some(io) = &s.context.api.io else {
                return Ok(false);
            };
            if command.is_empty() || command.len() > 65536 {
                return Ok(false);
            }
            Ok(io
                .schedule(move || {
                    let _ = kaze_system::terminal_launch::launch(&command, &Default::default());
                })
                .is_ok())
        }
    );
    bind!(lua, table, state, "runStream", |s,
                                           _,
                                           (command, callback): (
        String,
        Function
    )| {
        let (Some(io), Some(done)) = (&s.context.api.io, &s.completion) else {
            return Ok(false);
        };
        if command.is_empty() || command.len() > 65536 || s.process_streams.borrow().len() >= 4 {
            return Ok(false);
        }
        let cancel = Arc::new(process::Cancellation::new().map_err(runtime_error)?);
        let key = s.callback(callback)?;
        let id = s.host_id;
        let line = Arc::clone(done);
        let done = Arc::clone(done);
        let accepted = io
            .stream_lines(
                command,
                Arc::clone(&cancel),
                move |bytes| line(id, key, ScriptCallbackArgs::Bytes(bytes), false),
                move || done(id, key, ScriptCallbackArgs::Released, true),
            )
            .is_ok();
        if accepted {
            s.process_streams.borrow_mut().insert(key, cancel);
            s.invocation.borrow_mut().added_process_streams.push(key);
        } else {
            s.callbacks.borrow_mut().remove(&key);
        }
        Ok(accepted)
    });
    table.raw_set(
        "flatpakAppInstalled",
        lua.create_function(|_, id: String| Ok(process::flatpak_app_installed(&id)))?,
    )?;
    bind!(lua, table, state, "processMatches", |s,
                                                _,
                                                (
        callback,
        needles,
    ): (
        Function,
        mlua::Variadic<String>
    )| {
        let (Some(io), Some(done)) = (&s.context.api.io, &s.completion) else {
            return Ok(false);
        };
        if needles.is_empty()
            || needles.len() > 32
            || needles.iter().map(String::len).sum::<usize>() > 8192
        {
            return Ok(false);
        }
        let key = s.callback(callback)?;
        let done = Arc::clone(done);
        let id = s.host_id;
        let scheduled = io.schedule(move || {
            let needles: Vec<_> = needles.iter().map(String::as_str).collect();
            let matched = process::command_line_matches_all(&needles);
            done(
                id,
                key,
                ScriptCallbackArgs::Json(vec![serde_json::Value::Bool(matched)]),
                true,
            );
        });
        if scheduled.is_err() {
            s.callbacks.borrow_mut().remove(&key);
        }
        Ok(scheduled.is_ok())
    });
    bind!(lua, table, state, "runAsync", |s,
                                          _,
                                          (
        command,
        callback,
        options,
    ): (
        Value,
        Option<Function>,
        Option<Table>
    )| {
        let Some(io) = &s.context.api.io else {
            return Ok(false);
        };
        let argv: Vec<String> = match command {
            Value::String(command) => {
                vec!["/bin/sh".into(), "-c".into(), command.to_str()?.to_owned()]
            }
            Value::Table(argv) if s.context.plugin_api >= DIRECT_ARGV_PLUGIN_API_VERSION => argv
                .sequence_values::<String>()
                .take(129)
                .collect::<mlua::Result<_>>()?,
            _ => {
                return Err(runtime_error(
                    "expected shell command or supported argv table",
                ))
            }
        };
        if argv.is_empty()
            || argv.len() > 128
            || argv.iter().map(String::len).sum::<usize>() > 65536
        {
            return Ok(false);
        }
        let timeout = options
            .map_or(Ok(None), |t| t.raw_get::<Option<u64>>("timeoutMs"))?
            .unwrap_or(5000)
            .clamp(100, 60000);
        let key = callback.map(|f| s.callback(f)).transpose()?;
        let completion = s.completion.clone();
        let id = s.host_id;
        let accepted = io
            .schedule(move || {
                let result = process::run(
                    &argv,
                    &process::RunOptions {
                        timeout: Some(Duration::from_millis(timeout)),
                        max_output_bytes: 1024 * 1024,
                        ..process::RunOptions::default()
                    },
                );
                if let (Some(key), Some(done)) = (key, completion) {
                    let result = result.unwrap_or_else(|err| process::RunResult {
                        exit_code: -1,
                        out: Vec::new(),
                        err: err.to_string().into_bytes(),
                        timed_out: false,
                        out_truncated: false,
                        err_truncated: false,
                    });
                    done(id, key, ScriptCallbackArgs::Process(result), true);
                }
            })
            .is_ok();
        if let Some(key) = key.filter(|_| !accepted) {
            s.callbacks.borrow_mut().remove(&key);
        }
        Ok(accepted)
    });
    Ok(())
}

fn install_utilities(lua: &Lua, table: &Table, state: &Rc<BindingState>) -> mlua::Result<()> {
    use kaze_core::time::time_format;
    let api = state.context.plugin_api;
    table.raw_set(
        "formatTime",
        lua.create_function(
            move |_, (format, time, zone): (String, Option<f64>, Option<String>)| {
                if format.len() > 4096 {
                    return Err(runtime_error("time format is too long"));
                }
                let time = match time {
                    Some(n)
                        if n.is_finite() && (i64::MIN as f64..-(i64::MIN as f64)).contains(&n) =>
                    {
                        n as i64
                    }
                    Some(_) => return Err(runtime_error("expected a finite Unix timestamp")),
                    None => SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64),
                };
                if let Some(zone) = zone.filter(|s| !s.is_empty()) {
                    if api < FORMAT_TIME_TIMEZONE_PLUGIN_API_VERSION {
                        return Err(runtime_error(
                            "formatTime timezone requires plugin_api >= 19",
                        ));
                    }
                    Ok(time_format::format_timezone_unix_time(time, &format, &zone))
                } else {
                    Ok(time_format::format_local_unix_time(time, &format))
                }
            },
        )?,
    )?;
    table.raw_set(
        "isValidTimezone",
        lua.create_function(|_, timezone: String| Ok(time_format::is_valid_timezone(&timezone)))?,
    )?;
    table.raw_set(
        "nowMs",
        lua.create_function(|_, ()| {
            Ok(SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64() * 1000.0))
        })?,
    )?;
    for (name, plural) in [("tr", false), ("trp", true)] {
        bind!(lua, table, state, name, |s,
                                        _,
                                        (key, count_or_subst, subst): (
            String,
            Value,
            Option<Table>
        )| {
            let (key, subst, count) = if plural {
                let n = match count_or_subst {
                    Value::Integer(n) => n as f64,
                    Value::Number(n) if n.is_finite() => n,
                    _ => return Err(runtime_error("plural count must be a finite number")),
                };
                let suffix = if n == 1.0 { "one" } else { "other" };
                let variant = format!("{key}.{suffix}");
                (
                    if s.context.translations.has(&variant) {
                        variant
                    } else {
                        key
                    },
                    subst,
                    Some(n),
                )
            } else {
                (key, count_or_subst.as_table().cloned(), None)
            };
            check_string_limit(&key, 4096, "translation key too large")?;
            let mut substitutions = BTreeMap::new();
            let mut subst_bytes = key.len();
            if let Some(subst) = subst {
                for pair in subst.pairs::<mlua::String, Value>().take(256) {
                    let (key, value) = pair?;
                    let key = take_bounded_lua_string(
                        &key,
                        &mut subst_bytes,
                        MAX_TRANSLATION_SUBST_BYTES,
                        "translation substitutions exceed byte limit",
                    )?;
                    let value = match value {
                        Value::String(v) => take_bounded_lua_string(
                            &v,
                            &mut subst_bytes,
                            MAX_TRANSLATION_SUBST_BYTES,
                            "translation substitutions exceed byte limit",
                        )?,
                        Value::Integer(v) => v.to_string(),
                        Value::Number(v) => v.to_string(),
                        Value::Boolean(v) => v.to_string(),
                        _ => continue,
                    };
                    substitutions.insert(key, value);
                }
            }
            if let Some(n) = count {
                substitutions
                    .entry("count".into())
                    .or_insert_with(|| n.to_string());
            }
            Ok(s.context.translations.translate(&key, &substitutions))
        });
    }
    let json_lib = lua.create_table()?;
    json_lib.raw_set(
        "encode",
        lua.create_function(|_, value: Value| {
            serde_json::to_string(&lua_to_json(value)?).map_err(runtime_error)
        })?,
    )?;
    json_lib.raw_set(
        "decode",
        lua.create_function(|lua, text: String| {
            if text.len() > MAX_FILE_BYTES {
                return Err(runtime_error("JSON byte limit exceeded"));
            }
            let value = serde_json::from_str(&text).map_err(runtime_error)?;
            json_to_lua(lua, &value)
        })?,
    )?;
    json_lib.set_readonly(true);
    table.raw_set("json", json_lib)?;
    let strings = lua.create_table()?;
    strings.raw_set(
        "trim",
        lua.create_function(|_, text: String| {
            if text.len() > MAX_FILE_BYTES {
                return Err(runtime_error("string byte limit exceeded"));
            }
            Ok(text.trim().to_owned())
        })?,
    )?;
    strings.raw_set(
        "urlEncode",
        lua.create_function(|_, text: mlua::String| {
            use std::fmt::Write as _;
            let bytes = text.as_bytes();
            if bytes.len() > MAX_FILE_BYTES / 3 {
                return Err(runtime_error("urlEncode input byte limit exceeded"));
            }
            let mut encoded = String::with_capacity(bytes.len());
            for &byte in bytes.iter() {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    encoded.push(char::from(byte));
                } else {
                    let _ = write!(&mut encoded, "%{byte:02X}");
                }
            }
            Ok(encoded)
        })?,
    )?;
    strings.raw_set(
        "urlDecode",
        lua.create_function(|lua, text: mlua::String| {
            let text = text.as_bytes();
            if text.len() > MAX_FILE_BYTES {
                return Err(runtime_error("urlDecode input byte limit exceeded"));
            }
            let mut decoded = Vec::with_capacity(text.len());
            let mut index = 0;
            while index < text.len() {
                if let Some(hex) = text
                    .get(index + 1..index + 3)
                    .filter(|_| text[index] == b'%')
                    .and_then(|b| std::str::from_utf8(b).ok())
                    .and_then(|s| u8::from_str_radix(s, 16).ok())
                {
                    decoded.push(hex);
                    index += 3;
                } else {
                    decoded.push(text[index]);
                    index += 1;
                }
            }
            lua.create_string(decoded)
        })?,
    )?;
    strings.set_readonly(true);
    table.raw_set("string", strings)?;
    table.raw_set(
        "fuzzyScore",
        lua.create_function(|_, (query, text): (String, String)| {
            if query.len() > 4096 || text.len() > 65536 {
                return Err(runtime_error("fuzzyScore input byte limit exceeded"));
            }
            let query = query.to_lowercase();
            let text = text.to_lowercase();
            if query.is_empty() {
                return Ok(0.0);
            }
            let mut needle = query.chars();
            let mut next = needle.next();
            let mut score = 0.0;
            let mut previous_match = false;
            let mut word_start = true;
            for c in text.chars() {
                let matched = next == Some(c);
                if matched {
                    score += 1.0
                        + if previous_match { 1.0 } else { 0.0 }
                        + if word_start { 0.5 } else { 0.0 };
                    next = needle.next();
                    if next.is_none() {
                        return Ok(score);
                    }
                }
                word_start = !c.is_alphanumeric();
                previous_match = matched;
            }
            Ok(0.0)
        })?,
    )?;
    Ok(())
}

fn tooltip_row(table: &Table, budget: &mut usize) -> mlua::Result<(String, String)> {
    let mut read = |key, index| -> mlua::Result<String> {
        let raw = match table.raw_get::<Value>(key)? {
            Value::String(s) => Some(s),
            _ => match table.raw_get::<Value>(index)? {
                Value::String(s) => Some(s),
                _ => None,
            },
        };
        match raw {
            Some(s) => {
                take_bounded_lua_string(&s, budget, MAX_TOOLTIP_BYTES, "tooltip exceeds byte limit")
            }
            None => Ok(String::new()),
        }
    };
    Ok((read("key", 1)?, read("value", 2)?))
}

fn tooltip(value: Value) -> mlua::Result<ScriptTooltipPatch> {
    let mut patch = ScriptTooltipPatch::default();
    let mut budget = 0usize;
    match value {
        Value::Nil => {}
        Value::String(text) => {
            patch.text = take_bounded_lua_string(
                &text,
                &mut budget,
                MAX_TOOLTIP_BYTES,
                "tooltip exceeds byte limit",
            )?;
        }
        Value::Table(table) => {
            let row = tooltip_row(&table, &mut budget)?;
            if row.0.is_empty() && row.1.is_empty() {
                for row in table.sequence_values::<Table>().take(256) {
                    let row = tooltip_row(&row?, &mut budget)?;
                    if !row.0.is_empty() || !row.1.is_empty() {
                        patch.rows.push(row);
                    }
                }
            } else {
                patch.rows.push(row);
            }
        }
        _ => return Err(runtime_error("tooltip must be a string, row table, or nil")),
    }
    patch.clear = patch.text.is_empty() && patch.rows.is_empty();
    Ok(patch)
}

fn install_entry(lua: &Lua, globals: &Table, state: &Rc<BindingState>) -> mlua::Result<()> {
    use PluginEntryKind as Kind;
    let kind = state.context.kind;
    let name = match kind {
        Kind::Widget => "widget",
        Kind::Panel => "panel",
        Kind::DesktopWidget => "desktopWidget",
        Kind::Shortcut => "shortcut",
        Kind::LauncherProvider => "launcher",
        Kind::Layer => "layer",
        Kind::Service => return Ok(()),
    };
    let table = lua.create_table()?;
    macro_rules! set_prop {
        ($name:literal, $field:ident, $ty:ty) => {
            bind!(lua, table, state, $name, |s, _, value: $ty| {
                s.invocation.borrow_mut().patch.$field = Some(value);
                Ok(())
            });
        };
    }
    if matches!(
        kind,
        Kind::Widget | Kind::Panel | Kind::DesktopWidget | Kind::Layer
    ) {
        bind!(lua, table, state, "render", |s, _, value: Table| {
            let tree = read_ui_tree(value, s.context.plugin_api, &mut s.ui_handlers.borrow_mut())?;
            s.invocation.borrow_mut().patch.ui_tree = Some(tree);
            Ok(())
        });
    }
    if matches!(kind, Kind::Widget | Kind::Layer) {
        bind!(lua, table, state, "outputName", |s, _, _: ()| non_empty(
            &s.invocation.borrow().snapshot.output_name
        ));
    }
    if matches!(kind, Kind::Panel | Kind::DesktopWidget | Kind::Layer) {
        if kind != Kind::Layer {
            set_prop!("setWantsSecondTicks", wants_second_ticks, bool);
        }
        set_prop!("setNeedsFrameTick", needs_frame_tick, bool);
    }
    if matches!(kind, Kind::Widget | Kind::DesktopWidget) {
        set_prop!("setVisible", visible, bool);
    }
    match kind {
        Kind::Widget => {
            bind!(lua, table, state, "setText", |s, _, value: mlua::String| {
                let mut used = 0;
                let text = take_bounded_lua_string(
                    &value,
                    &mut used,
                    MAX_PATCH_STRING_BYTES,
                    "widget text too large",
                )?;
                s.invocation.borrow_mut().patch.text = Some(text);
                Ok(())
            });
            bind!(
                lua,
                table,
                state,
                "setGlyph",
                |s, _, glyph: mlua::String| {
                    let mut used = 0;
                    let glyph = take_bounded_lua_string(
                        &glyph,
                        &mut used,
                        MAX_PATCH_STRING_BYTES,
                        "widget glyph too large",
                    )?;
                    let mut v = s.invocation.borrow_mut();
                    v.patch.glyph = Some(glyph);
                    v.patch.image = None;
                    Ok(())
                }
            );
            bind!(lua, table, state, "setImage", |s,
                                                  _,
                                                  (
                path,
                watch,
                width,
                height,
            ): (
                mlua::String,
                Option<bool>,
                Option<f32>,
                Option<f32>
            )| {
                let mut used = 0;
                let path = take_bounded_lua_string(
                    &path,
                    &mut used,
                    MAX_PATCH_STRING_BYTES,
                    "widget image path too large",
                )?;
                let clean_dim = |v: Option<f32>| v.filter(|n| n.is_finite() && *n >= 0.0);
                let width = clean_dim(width);
                let height = clean_dim(height);
                let mut v = s.invocation.borrow_mut();
                v.patch.image = Some(ScriptImagePatch {
                    path,
                    watch: watch.unwrap_or(false),
                    width: width.unwrap_or(0.0),
                    height: height.or(width).unwrap_or(0.0),
                });
                v.patch.glyph = None;
                Ok(())
            });
            bind!(lua, table, state, "isVertical", |s, _, _: ()| Ok(s
                .invocation
                .borrow()
                .snapshot
                .is_vertical));
            bind!(lua, table, state, "setTooltip", |s, _, value: Value| {
                s.invocation.borrow_mut().patch.tooltip = Some(tooltip(value)?);
                Ok(())
            });
            bind!(lua, table, state, "clearTooltip", |s, _, _: ()| {
                s.invocation.borrow_mut().patch.tooltip = Some(tooltip(Value::Nil)?);
                Ok(())
            });
            bind!(lua, table, state, "setFont", |s,
                                                 _,
                                                 (family, baseline): (
                mlua::String,
                Option<mlua::String>
            )| {
                let mut used = 0;
                let family = take_bounded_lua_string(
                    &family,
                    &mut used,
                    MAX_PATCH_STRING_BYTES,
                    "widget font too large",
                )?;
                let baseline = baseline
                    .map(|b| {
                        take_bounded_lua_string(
                            &b,
                            &mut used,
                            MAX_PATCH_STRING_BYTES,
                            "widget font baseline too large",
                        )
                    })
                    .transpose()?;
                let mut v = s.invocation.borrow_mut();
                v.patch.font_family = Some(family);
                v.patch.font_baseline = baseline;
                Ok(())
            });
            for (name, glyph) in [("setColor", false), ("setGlyphColor", true)] {
                bind!(lua, table, state, name, |s,
                                                _,
                                                (role, mode): (
                    mlua::String,
                    Option<mlua::String>
                )| {
                    let mut used = 0;
                    let role = take_bounded_lua_string(
                        &role,
                        &mut used,
                        MAX_PATCH_STRING_BYTES,
                        "widget color role too large",
                    )?;
                    let mode = match mode {
                        Some(mode) => take_bounded_lua_string(
                            &mode,
                            &mut used,
                            MAX_PATCH_STRING_BYTES,
                            "widget color mode too large",
                        )?,
                        None => String::new(),
                    };
                    let mut v = s.invocation.borrow_mut();
                    let color = Some(ScriptColorPatch { role, mode });
                    if glyph {
                        v.patch.glyph_color = color;
                    } else {
                        v.patch.text_color = color;
                    }
                    Ok(())
                });
            }
        }
        Kind::Shortcut => {
            bind!(
                lua,
                table,
                state,
                "setLabel",
                |s, _, value: mlua::String| {
                    let mut used = 0;
                    let label = take_bounded_lua_string(
                        &value,
                        &mut used,
                        MAX_PATCH_STRING_BYTES,
                        "shortcut label too large",
                    )?;
                    s.invocation.borrow_mut().patch.label = Some(label);
                    Ok(())
                }
            );
            set_prop!("setActive", active, bool);
            set_prop!("setEnabled", enabled, bool);
            bind!(lua, table, state, "setIcon", |s,
                                                 _,
                                                 (on, off): (
                mlua::String,
                Option<mlua::String>
            )| {
                let mut used = 0;
                let on = take_bounded_lua_string(
                    &on,
                    &mut used,
                    MAX_PATCH_STRING_BYTES,
                    "shortcut icon too large",
                )?;
                let off = match off {
                    Some(off) => take_bounded_lua_string(
                        &off,
                        &mut used,
                        MAX_PATCH_STRING_BYTES,
                        "shortcut icon too large",
                    )?,
                    None => on.clone(),
                };
                let mut v = s.invocation.borrow_mut();
                v.patch.icon_off = Some(off);
                v.patch.icon_on = Some(on);
                Ok(())
            });
        }
        Kind::LauncherProvider => {
            bind!(
                lua,
                table,
                state,
                "setQuery",
                |s, _, value: mlua::String| {
                    let mut used = 0;
                    let query = take_bounded_lua_string(
                        &value,
                        &mut used,
                        MAX_PATCH_STRING_BYTES,
                        "launcher query too large",
                    )?;
                    s.invocation.borrow_mut().patch.launcher_query = Some(query);
                    Ok(())
                }
            );
            bind!(lua, table, state, "setResults", |s,
                                                    _,
                                                    (query, rows): (
                mlua::String,
                Table
            )| {
                let mut total_bytes = 0usize;
                let query = take_bounded_lua_string(
                    &query,
                    &mut total_bytes,
                    MAX_LAUNCHER_RESULTS_BYTES,
                    "launcher results exceed byte limit",
                )?;
                let mut results = Vec::new();
                for row in rows.sequence_values::<Table>().take(2048) {
                    let row = row?;
                    let mut opt_text = |name| -> mlua::Result<Option<String>> {
                        match row.raw_get::<Option<mlua::String>>(name)? {
                            Some(value) => Ok(Some(take_bounded_lua_string(
                                &value,
                                &mut total_bytes,
                                MAX_LAUNCHER_RESULTS_BYTES,
                                "launcher results exceed byte limit",
                            )?)),
                            None => Ok(None),
                        }
                    };
                    let result = ScriptLauncherResult {
                        id: opt_text("id")?.unwrap_or_default(),
                        title: opt_text("title")?.unwrap_or_default(),
                        subtitle: opt_text("subtitle")?.unwrap_or_default(),
                        glyph: opt_text("glyph")?.unwrap_or_default(),
                        icon: opt_text("icon")?.unwrap_or_default(),
                        badge: opt_text("badge")?.unwrap_or_default(),
                        category: opt_text("category")?.unwrap_or_default(),
                        presentation: opt_text("presentation")?.unwrap_or_default(),
                        query: opt_text("query")?,
                        score: row
                            .raw_get::<Option<f64>>("score")?
                            .filter(|n| n.is_finite())
                            .unwrap_or_default(),
                    };
                    if !result.id.is_empty() || !result.title.is_empty() {
                        results.push(result);
                    }
                }
                s.invocation.borrow_mut().patch.launcher_results =
                    Some(ScriptLauncherResultSet { query, results });
                Ok(())
            });
        }
        Kind::Panel => {
            bind!(lua, table, state, "close", |s, _, _: ()| {
                s.invocation.borrow_mut().patch.request_close = Some(true);
                Ok(())
            });
            if state.context.plugin_api >= PANEL_CONTEXT_MENU_PLUGIN_API_VERSION {
                bind!(lua, table, state, "openContextMenu", |s,
                                                             _,
                                                             (items, opts): (
                    Value,
                    Table
                )| {
                    let mut invocation = s.invocation.borrow_mut();
                    let Some(pointer) = invocation.snapshot.pointer_context.clone() else {
                        return Ok(false);
                    };
                    let on_activate: String = opts.raw_get("onActivate")?;
                    let context = opts
                        .raw_get::<Option<Value>>("context")?
                        .map(lua_to_json)
                        .transpose()?;
                    let max_visible = opts
                        .raw_get::<Option<usize>>("maxVisible")?
                        .unwrap_or(12)
                        .clamp(1, 128);
                    invocation.context_menu = Some(ScriptContextMenuRequest {
                        items: lua_to_json(items)?,
                        on_activate,
                        context,
                        max_visible,
                        pointer,
                    });
                    Ok(true)
                });
            }
        }
        _ => {}
    }
    globals.raw_set(name, table)
}
