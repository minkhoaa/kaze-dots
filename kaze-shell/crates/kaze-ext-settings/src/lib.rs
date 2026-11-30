#![deny(clippy::unwrap_used)]

mod fields;
mod view;

use fields::{fields, parse, target, Field};
use kaze_core::config::SettingEdit;
use kaze_core::{
    surface::SETTINGS_SURFACE, AppState, DirtyFlags, IpcResult, KazeExtension, PointerButton,
    ShellAction, ShellContext, SurfaceSpec, SystemEvent, TextInputOutcome, TextInputState,
};
use std::path::PathBuf;
use std::sync::Arc;
use toml::Value;

const WRITE_TIMER: &str = "settings:write";
const DEBOUNCE_MS: u64 = 150;
const MAX_INPUT: usize = 128 * 1024;
type Thumbnails = Vec<(PathBuf, u32, u32, Arc<[u8]>)>;

#[derive(Default)]
pub struct SettingsExtension {
    view: Option<Box<SettingsView>>,
}

struct SettingsView {
    width: u32,
    height: u32,
    page: usize,
    sidebar: kaze_core::Spring,
    hovered: Option<String>,
    focus: Vec<String>,
    scroll: usize,
    query: TextInputState,
    search: bool,
    edit: Option<Editor>,
    items: Option<Items>,
    fields: Vec<Field>,
    pending: Option<SettingEdit>,
    directory: Option<PathBuf>,
    images: Thumbnails,
    show_images: bool,
    show_plugins: bool,
    plugin_count: usize,
    warnings: Vec<String>,
    diagnostics: Vec<String>,
    themes: Vec<String>,
    templates: Vec<String>,
    error: Option<String>,
    details: bool,
    can_undo: bool,
    spec: Option<SurfaceSpec>,
}

struct Items {
    field: Field,
    values: Vec<Value>,
    choices: Vec<String>,
}

struct Editor {
    field: Field,
    item: Option<usize>,
    input: TextInputState,
}

impl SettingsView {
    fn new() -> Self {
        Self {
            width: 980,
            height: 680,
            page: 0,
            sidebar: kaze_core::Spring::expressive_fast(60.0),
            hovered: None,
            focus: Vec::new(),
            scroll: 0,
            query: TextInputState::new(false),
            search: true,
            edit: None,
            items: None,
            fields: Vec::new(),
            pending: None,
            directory: None,
            images: Vec::new(),
            show_images: false,
            show_plugins: false,
            plugin_count: 0,
            warnings: Vec::new(),
            diagnostics: Vec::new(),
            themes: Vec::new(),
            templates: Vec::new(),
            error: None,
            details: false,
            can_undo: false,
            spec: None,
        }
    }

    fn navigate(&mut self, page: usize, key: Vec<String>) {
        self.page = page;
        self.focus = key;
        self.scroll = 0;
        self.query.clear();
        self.edit = None;
        self.items = None;
        self.show_images = false;
        self.show_plugins = false;
        self.details = false;
    }

    fn sync(&mut self, state: &AppState) {
        self.fields = fields(state, &self.focus);
        self.plugin_count = state.plugin_info.len();
        if let Some(items) = &mut self.items {
            if let Some(field) = self
                .fields
                .iter()
                .find(|field| field.key == items.field.key)
            {
                items.field.value = field.value.clone();
                if let Some(values) = field.value.as_array() {
                    items.values = values.clone();
                }
            }
        }
    }

    fn choices_for(&self, field: &Field) -> Vec<String> {
        if field.key == ["theme", "palette"] {
            return self.themes.clone();
        }
        if field.key == ["theming", "templates"] {
            let mut choices = self.templates.clone();
            for value in field
                .value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !choices.iter().any(|choice| choice == value) {
                    choices.push(value.into());
                }
            }
            return choices;
        }
        if field.key == ["launcher", "providers"] {
            return ["apps", "calculator", "emoji", "panels", "wallpaper"]
                .map(String::from)
                .to_vec();
        }
        Vec::new()
    }

    fn visible(&self) -> impl Iterator<Item = (usize, &Field)> {
        self.fields.iter().enumerate().filter(|(_, field)| {
            if self.query.text.trim().is_empty() {
                field.page == self.page && field.key.starts_with(&self.focus)
            } else {
                field.matches(&self.query.text)
            }
        })
    }

    fn edit_field(&mut self, field: Field, item: Option<usize>) {
        let mut input = TextInputState::new(false);
        let text = match &field.value {
            Value::String(text) => text.clone(),
            value => value.to_string(),
        };
        input.set_text(&text);
        input.anchor = Some(0);
        self.edit = Some(Editor { field, item, input });
    }

    fn flush(&mut self, ctx: &mut ShellContext) {
        if let Some(edit) = self.pending.take() {
            ctx.push_action(ShellAction::CancelTimer {
                id: WRITE_TIMER.into(),
            });
            ctx.push_action(ShellAction::SettingsEdit(edit));
        }
    }

    fn set(
        &mut self,
        ctx: &mut ShellContext,
        key: Vec<String>,
        value: Option<Value>,
        preview: bool,
    ) {
        self.error = None;
        let value = match value {
            Some(Value::String(text))
                if text.is_empty()
                    && (key.as_slice() == ["compositor", "backend"]
                        || key.as_slice() == ["greeter", "avatar"]) =>
            {
                None
            }
            other => other,
        };
        if value.is_none() && self.pending.as_ref().is_some_and(|edit| edit.key == key) {
            self.pending = None;
            ctx.push_action(ShellAction::CancelTimer {
                id: WRITE_TIMER.into(),
            });
        } else if self.pending.as_ref().is_some_and(|edit| edit.key != key) || !preview {
            self.flush(ctx);
        }
        let edit = SettingEdit { key, value };
        if preview {
            ctx.push_action(ShellAction::SettingsPreview(edit.clone()));
            self.pending = Some(edit);
            ctx.push_action(ShellAction::ScheduleTimer {
                id: WRITE_TIMER.into(),
                after_ms: DEBOUNCE_MS,
            });
        } else {
            ctx.push_action(ShellAction::SettingsEdit(edit));
        }
    }

    fn set_items(&mut self, ctx: &mut ShellContext, items: Vec<Value>) {
        if let Some(view) = &mut self.items {
            view.values = items.clone();
            let key = view.field.key.clone();
            self.set(ctx, key, Some(Value::Array(items)), false);
        }
    }

    fn file_library(&mut self, ctx: &mut ShellContext) {
        let path = ctx.state.config.wallpaper.directory.clone().or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Pictures/Wallpapers"))
        });
        if self.directory != path || self.images.is_empty() {
            self.images.clear();
            self.directory = path.clone();
            if let Some(path) = path {
                ctx.push_action(ShellAction::SettingsLoadThumbnails(path));
            }
        }
        self.show_images = true;
        self.scroll = 0;
    }

    fn count(&self) -> usize {
        if self.show_images {
            self.images.len()
        } else if self.show_plugins {
            self.plugin_count
        } else if self.details {
            self.warnings.len() + self.diagnostics.len()
        } else if let Some(items) = &self.items {
            if items.choices.is_empty() {
                items.values.len()
            } else {
                items.choices.len()
            }
        } else {
            self.visible().count()
        }
    }

    fn slider(&mut self, id: &str, x: f32, ctx: &mut ShellContext) {
        let Some(index) = number(id, "settings:slider:") else {
            return;
        };
        let Some(field) = self.fields.get(index) else {
            return;
        };
        let Some((min, max, step)) = field.slider() else {
            return;
        };
        let Some(hit) = self
            .spec
            .as_ref()
            .and_then(|spec| spec.hit_targets.iter().find(|hit| hit.id == id))
        else {
            return;
        };
        let position = f64::from(((x - hit.rect.x) / hit.rect.w.max(1.0)).clamp(0.0, 1.0));
        let value = (min + ((max - min) * position / step).round() * step).min(max);
        let value = if field.value.is_integer() {
            Value::Integer(value as i64)
        } else {
            Value::Float(((value * 100.0).round()) / 100.0)
        };
        if self.pending.as_ref().is_some_and(|pending| {
            pending.value.as_ref() == Some(&value) && pending.key == field.key
        }) {
            return;
        }
        self.set(ctx, field.key.clone(), Some(value), true);
    }

    fn select(&mut self, id: &str, ctx: &mut ShellContext) {
        if let Some(page) = number(id, "settings:page:") {
            self.navigate(page, Vec::new());
            self.sync(ctx.state);
        } else if let Some((index, choice)) = id
            .strip_prefix("settings:choice:")
            .and_then(|s| s.split_once(':'))
        {
            if let (Ok(index), Ok(choice)) = (index.parse::<usize>(), choice.parse::<usize>()) {
                if let Some(field) = self.fields.get(index) {
                    if let Some(value) = field.choices().get(choice) {
                        self.set(
                            ctx,
                            field.key.clone(),
                            Some(Value::String((*value).into())),
                            false,
                        );
                    }
                }
            }
        } else if let Some(index) = number(id, "settings:field:") {
            let Some(field) = self.fields.get(index).cloned() else {
                return;
            };
            if !self.query.text.trim().is_empty() {
                self.navigate(field.page, field.key);
                self.sync(ctx.state);
                return;
            }
            self.search = false;
            if let Some(enabled) = field.value.as_bool() {
                self.set(ctx, field.key, Some(Value::Boolean(!enabled)), false);
            } else if field.value.is_array() || field.key == ["theme", "palette"] {
                let choices = self.choices_for(&field);
                if choices.is_empty() && !field.value.is_array() {
                    self.edit_field(field, None);
                    return;
                }
                self.items = Some(Items {
                    values: field.value.as_array().cloned().unwrap_or_default(),
                    field,
                    choices,
                });
                self.scroll = 0;
            } else if !field.choices().is_empty() {
                let current = field
                    .choices()
                    .iter()
                    .position(|choice| Some(*choice) == field.value.as_str());
                let next = current.map_or(0, |i| (i + 1) % field.choices().len());
                let value = field.choices()[next].to_string();
                self.set(ctx, field.key, Some(value.into()), false);
            } else {
                self.edit_field(field, None);
            }
        } else if let Some(index) = number(id, "settings:reset:") {
            if let Some(field) = self.fields.get(index) {
                self.set(ctx, field.key.clone(), None, false);
            }
        } else if let Some(index) = number(id, "settings:image:") {
            if let Some((path, ..)) = self.images.get(index) {
                self.set(
                    ctx,
                    vec!["wallpaper".into(), "path".into()],
                    Some(path.to_string_lossy().into_owned().into()),
                    false,
                );
            }
        } else if let Some(color) = id.strip_prefix("settings:swatch:") {
            if let Some(editor) = self.edit.as_mut().filter(|editor| editor.field.color()) {
                editor.input.set_text(color);
                if editor.item.is_none() {
                    let key = editor.field.key.clone();
                    self.set(ctx, key, Some(color.to_string().into()), true);
                }
            }
        } else if let Some(index) = number(id, "settings:option:") {
            if let Some(items) = &self.items {
                if let Some(choice) = items.choices.get(index) {
                    let value = Value::String(choice.clone());
                    if items.field.value.is_array() {
                        let mut values = items.values.clone();
                        if let Some(index) = values.iter().position(|existing| *existing == value) {
                            values.remove(index);
                        } else {
                            values.push(value);
                        }
                        self.set_items(ctx, values);
                    } else {
                        let key = items.field.key.clone();
                        self.set(ctx, key, Some(value), false);
                    }
                }
            }
        } else if let Some(index) = number(id, "settings:power:") {
            if let Some(profile) = ctx.state.power_profile.available_profiles.get(index) {
                ctx.push_action(ShellAction::SetPowerProfile(profile.clone()));
            }
        } else if let Some((verb, plugin)) = id
            .strip_prefix("settings:plugin:")
            .and_then(|target| target.split_once(':'))
        {
            if let Some(info) = ctx.state.plugin_info.get(plugin) {
                let args = match verb {
                    "enable" | "disable" | "reload" | "remove" => {
                        Some(vec!["plugin".into(), verb.into(), plugin.into()])
                    }
                    "grant" if !info.permissions.is_empty() => {
                        let perms = info
                            .permissions
                            .iter()
                            .copied()
                            .map(perm_name)
                            .collect::<Vec<_>>()
                            .join(",");
                        Some(vec![
                            "plugin".into(),
                            "enable".into(),
                            plugin.into(),
                            "--grant".into(),
                            perms,
                        ])
                    }
                    _ => None,
                };
                if let Some(args) = args {
                    self.error = None;
                    ctx.push_action(ShellAction::SettingsRunTool { args });
                }
            }
        } else if let Some(index) = number(id, "settings:remove:") {
            if let Some(items) = &self.items {
                let mut values = items.values.clone();
                if index < values.len() {
                    values.remove(index);
                    self.set_items(ctx, values);
                }
            }
        } else if let Some(index) = number(id, "settings:item:") {
            if let Some(items) = &self.items {
                if let Some(value) = items.values.get(index).cloned() {
                    let mut field = items.field.clone();
                    field.value = value;
                    self.edit_field(field, Some(index));
                }
            }
        } else {
            match id {
                "settings:search" => {
                    self.search = true;
                    self.show_images = false;
                    self.show_plugins = false;
                    self.items = None;
                    self.details = false;
                    self.edit = None;
                }
                "settings:undo" => {
                    self.flush(ctx);
                    ctx.push_action(ShellAction::SettingsUndo);
                }
                "settings:details" => {
                    self.details = !self.details;
                    self.scroll = 0;
                    if self.details {
                        ctx.push_action(ShellAction::SettingsDoctor);
                    }
                }
                "settings:retry" => {
                    ctx.push_action(ShellAction::SettingsRefreshStatus);
                    ctx.push_action(ShellAction::ApplyTemplates);
                    if self.page == fields::PAGES.len() - 1 {
                        ctx.push_action(ShellAction::SettingsDoctor);
                    }
                }
                "settings:library" => self.file_library(ctx),
                "settings:plugins" => {
                    self.show_plugins = true;
                    self.scroll = 0;
                }
                "settings:greeter" => {
                    self.error = None;
                    ctx.push_action(ShellAction::SettingsRunTool {
                        args: vec!["greeter-sync".into()],
                    });
                }
                "settings:back" => {
                    self.items = None;
                    self.show_images = false;
                    self.show_plugins = false;
                    self.details = false;
                    self.edit = None;
                    self.focus.clear();
                    self.scroll = 0;
                }
                "settings:list-add" => {
                    if let Some(items) = &self.items {
                        if items.field.key == ["bar", "bars"] {
                            let values = &items.values;
                            let id = (1..=values.len() + 1)
                                .map(|n| format!("bar-{n}"))
                                .find(|id| {
                                    !values.iter().any(|value| {
                                        value.get("id").and_then(Value::as_str) == Some(id)
                                    })
                                })
                                .unwrap_or_else(|| "bar-new".into());
                            let bar = kaze_core::config::BarInstanceConfig {
                                id,
                                ..Default::default()
                            };
                            if let Ok(value) = Value::try_from(&bar) {
                                let mut values = values.clone();
                                values.push(value);
                                self.set_items(ctx, values);
                            }
                        } else {
                            let mut field = items.field.clone();
                            field.value = Value::String(String::new());
                            self.edit_field(field, Some(items.values.len()));
                        }
                    }
                }
                "settings:save" => self.submit(ctx),
                "settings:cancel" => self.edit = None,
                "settings:overview" => ctx.push_action(ShellAction::InvokeCommand {
                    cmd: "overview-backdrop".into(),
                    args: vec!["toggle".into()],
                }),
                "settings:canvas" => ctx.push_action(ShellAction::InvokeCommand {
                    cmd: "canvas-edit-toggle".into(),
                    args: Vec::new(),
                }),
                "settings:calendar" => ctx.push_action(ShellAction::CalendarSyncNow),
                "settings:display" => ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-display".into(),
                    args: vec!["--menu".into()],
                }),
                "settings:session" => ctx.push_action(ShellAction::InvokeCommand {
                    cmd: "session-menu-toggle".into(),
                    args: Vec::new(),
                }),
                _ => {}
            }
        }
    }

    fn submit(&mut self, ctx: &mut ShellContext) {
        let Some(editor) = self.edit.as_ref() else {
            return;
        };
        let value = match parse(&editor.field, &editor.input.text) {
            Ok(value) => value,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let item = editor.item;
        let key = editor.field.key.clone();
        self.edit = None;
        if let Some(index) = item {
            if let Some(items) = &self.items {
                let mut values = items.values.clone();
                if index < values.len() {
                    values[index] = value;
                } else if index == values.len() {
                    values.push(value);
                }
                self.set_items(ctx, values);
            }
        } else {
            let preview = key
                .last()
                .is_some_and(|key| key.ends_with("color") || key == "fill_background");
            self.set(ctx, key, Some(value), preview);
        }
    }

    fn drop_item(&mut self, id: &str, y: f32, ctx: &mut ShellContext) {
        let Some(from) = number(id, "settings:reorder:") else {
            return;
        };
        let Some(items) = &self.items else { return };
        let Some(spec) = &self.spec else { return };
        let to = spec.hit_targets.iter().find_map(|hit| {
            (y >= hit.rect.y && y <= hit.rect.y + hit.rect.h)
                .then(|| number(&hit.id, "settings:reorder:"))
                .flatten()
        });
        if let Some(to) = to {
            if from != to && from < items.values.len() && to < items.values.len() {
                let mut values = items.values.clone();
                let value = values.remove(from);
                values.insert(to, value);
                self.set_items(ctx, values);
            }
        }
    }

    fn input(&mut self) -> Option<&mut TextInputState> {
        if let Some(editor) = &mut self.edit {
            Some(&mut editor.input)
        } else if self.search {
            Some(&mut self.query)
        } else {
            None
        }
    }
}

fn number(id: &str, prefix: &str) -> Option<usize> {
    id.strip_prefix(prefix)?.parse().ok()
}

impl SettingsExtension {
    fn open(&mut self, raw: &str, ctx: &mut ShellContext) -> Result<(), String> {
        let (page, key) = target(raw)?;
        let first = self.view.is_none();
        let view = self
            .view
            .get_or_insert_with(|| Box::new(SettingsView::new()));
        view.navigate(page, key);
        view.sync(ctx.state);
        view.draw(ctx.state);
        if first {
            ctx.push_action(ShellAction::SettingsRefreshStatus);
        }
        ctx.state.last_settings_target = Some(raw.into());
        Ok(())
    }

    fn close(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if let Some(mut view) = self.view.take() {
            view.flush(ctx);
        }
        DirtyFlags::SETTINGS
    }
}

impl KazeExtension for SettingsExtension {
    fn id(&self) -> &'static str {
        "settings"
    }
    fn on_init(&mut self, _: &mut ShellContext) {}

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        let result = match cmd {
            "settings-open" if args.len() <= 1 => {
                self.open(args.first().map(String::as_str).unwrap_or(""), ctx)
            }
            "settings-open" => Err("usage: settings-open [section[:target_id]]".into()),
            "settings-toggle" if self.view.is_some() => {
                self.close(ctx);
                Ok(())
            }
            "settings-toggle" => self.open("", ctx),
            _ => return IpcResult::Unhandled,
        };
        match result {
            Ok(()) => IpcResult::Handled {
                ok: true,
                message: "ok".into(),
                dirty: DirtyFlags::SETTINGS,
            },
            Err(message) => IpcResult::Handled {
                ok: false,
                message,
                dirty: DirtyFlags::NONE,
            },
        }
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        if let SystemEvent::SettingsOpenRequested { target } = event {
            return if self.open(target, ctx).is_ok() {
                DirtyFlags::SETTINGS
            } else {
                DirtyFlags::NONE
            };
        }
        let Some(view) = self.view.as_mut() else {
            return DirtyFlags::NONE;
        };
        match event {
            SystemEvent::SurfaceClosed { surface_id } if surface_id == SETTINGS_SURFACE => {
                return self.close(ctx)
            }
            SystemEvent::SurfaceResized {
                surface_id,
                width,
                height,
            } if surface_id == SETTINGS_SURFACE => {
                view.width = *width;
                view.height = *height;
            }
            SystemEvent::ConfigReloaded
            | SystemEvent::LayoutPresetChanged(_)
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::LocaleChanged(_)
            | SystemEvent::WallpaperReady { .. } => view.sync(ctx.state),
            SystemEvent::PluginsChanged => view.plugin_count = ctx.state.plugin_info.len(),
            SystemEvent::CompositorConnectionChanged { .. }
            | SystemEvent::CompositorSynced { .. }
                if view.details => {}
            SystemEvent::SettingsToolDone { .. } => return DirtyFlags::NONE,
            SystemEvent::CalendarUpdated(_) | SystemEvent::PowerProfileChanged(_) => {}
            SystemEvent::SettingsStatus {
                warnings,
                error,
                can_undo,
                themes,
                templates,
            } => {
                view.warnings.clone_from(warnings);
                view.error.clone_from(error);
                view.can_undo = *can_undo;
                view.themes.clone_from(themes);
                view.templates.clone_from(templates);
                view.sync(ctx.state);
            }
            SystemEvent::SettingsDiagnostics(lines) => view.diagnostics.clone_from(lines),
            SystemEvent::SettingsThumbnails { directory, images }
                if view.directory.as_ref() == Some(directory) =>
            {
                view.images.clone_from(images)
            }
            SystemEvent::TimerFired { id } if id == WRITE_TIMER => view.flush(ctx),
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } if surface_id == SETTINGS_SURFACE && !view.sidebar.is_settled() => {
                view.sidebar.step(*dt_secs);
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SETTINGS_SURFACE =>
            {
                let hit = view
                    .spec
                    .as_ref()
                    .and_then(|s| s.hit_targets.iter().find(|hit| hit.rect.contains(*x, *y)))
                    .map(|hit| hit.id.as_str());
                if hit == view.hovered.as_deref() {
                    return DirtyFlags::NONE;
                }
                view.hovered = hit.map(str::to_owned);
            }
            SystemEvent::PointerLeave { surface_id }
                if surface_id == SETTINGS_SURFACE && view.hovered.take().is_some() => {}
            SystemEvent::PointerClickAt {
                surface_id,
                target_id,
                button: PointerButton::Left,
                x,
                ..
            } if surface_id == SETTINGS_SURFACE => {
                if target_id == "settings:close" {
                    return self.close(ctx);
                }
                if target_id.starts_with("settings:slider:") {
                    view.slider(target_id, *x, ctx);
                } else {
                    view.select(target_id, ctx);
                }
            }
            SystemEvent::PointerDrag {
                surface_id,
                target_id,
                x,
                ..
            } if surface_id == SETTINGS_SURFACE => view.slider(target_id, *x, ctx),
            SystemEvent::PointerRelease {
                surface_id,
                target_id,
                y,
                ..
            } if surface_id == SETTINGS_SURFACE => view.drop_item(target_id, *y, ctx),
            SystemEvent::PointerScroll {
                surface_id,
                delta_y,
                ..
            } if surface_id == SETTINGS_SURFACE => {
                if *delta_y > 0.0 {
                    view.scroll += 1;
                } else {
                    view.scroll = view.scroll.saturating_sub(1);
                }
            }
            SystemEvent::KeyInput { surface_id, key }
                if surface_id == SETTINGS_SURFACE && key.pressed =>
            {
                if key.modifiers.ctrl && key.keysym == u32::from(b'f') {
                    view.select("settings:search", ctx);
                } else if key.modifiers.ctrl && key.keysym == u32::from(b'z') {
                    view.select("settings:undo", ctx);
                } else if key.keysym == 0xff1b {
                    if view.edit.is_some() {
                        view.edit = None;
                    } else if !view.query.text.is_empty() {
                        view.query.clear();
                        view.scroll = 0;
                    } else if view.items.is_some()
                        || view.show_images
                        || view.show_plugins
                        || view.details
                    {
                        view.select("settings:back", ctx);
                    } else {
                        return self.close(ctx);
                    }
                } else {
                    let outcome = view
                        .input()
                        .map(|input| input.handle_key(key, &ctx.state.config.input.keybinds))
                        .unwrap_or(TextInputOutcome::None);
                    match outcome {
                        TextInputOutcome::Submit if view.edit.is_some() => view.submit(ctx),
                        TextInputOutcome::Submit => {
                            let selected = view
                                .visible()
                                .next()
                                .map(|(_, field)| (field.page, field.key.clone()));
                            if let Some((page, key)) = selected {
                                view.navigate(page, key);
                            }
                        }
                        TextInputOutcome::Changed if view.edit.is_none() => view.scroll = 0,
                        TextInputOutcome::RequestPaste => {
                            ctx.push_action(ShellAction::RequestClipboardPaste {
                                surface_id: SETTINGS_SURFACE.into(),
                            })
                        }
                        TextInputOutcome::Copy(text) | TextInputOutcome::Cut(text) => {
                            ctx.push_action(ShellAction::SetClipboardText(text))
                        }
                        _ => {}
                    }
                }
            }
            SystemEvent::ImeInput { surface_id, ime } if surface_id == SETTINGS_SURFACE => {
                if let Some(input) = view.input().filter(|input| input.text.len() < MAX_INPUT) {
                    input.handle_ime(ime);
                }
                if view.edit.is_none() {
                    view.scroll = 0;
                }
            }
            SystemEvent::ClipboardTextPasted { surface_id, text }
                if surface_id == SETTINGS_SURFACE =>
            {
                if let Some(input) = view
                    .input()
                    .filter(|input| input.text.len().saturating_add(text.len()) <= MAX_INPUT)
                {
                    input.paste_text(text);
                }
                if view.edit.is_none() {
                    view.scroll = 0;
                }
            }
            _ => return DirtyFlags::NONE,
        }
        view.scroll = view.scroll.min(view.count().saturating_sub(1));
        view.draw(ctx.state);
        DirtyFlags::SETTINGS
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.view
            .as_ref()
            .and_then(|view| view.spec.clone())
            .into_iter()
            .collect()
    }
}

pub(crate) fn perm_name(perm: kaze_core::plugin::Permission) -> &'static str {
    use kaze_core::plugin::Permission;
    match perm {
        Permission::Ipc => "ipc",
        Permission::Http => "http",
        Permission::Exec => "exec",
        Permission::FsState => "fs_state",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::compositor::CompositorKind;
    use kaze_core::plugin::{Permission, PluginInfo, PluginStatus};
    use kaze_core::{Config, PaintCmd, SettingsStore};
    use std::collections::BTreeSet;
    use std::fs;

    fn click(ext: &mut SettingsExtension, target_id: &str, ctx: &mut ShellContext) {
        let hit = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|hit| hit.id == target_id)
            .cloned()
            .unwrap_or_else(|| panic!("missing hit target {target_id}"));
        ext.on_event(
            &SystemEvent::PointerClickAt {
                surface_id: SETTINGS_SURFACE.into(),
                target_id: hit.id,
                button: PointerButton::Left,
                x: hit.rect.x + hit.rect.w * 0.5,
                y: hit.rect.y + hit.rect.h * 0.5,
            },
            ctx,
        );
    }

    fn rendered_texts(spec: &SurfaceSpec) -> Vec<String> {
        spec.commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCmd::UiText { text, .. }
                | PaintCmd::Text { text, .. }
                | PaintCmd::RichText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn drag_previews_without_writing_until_the_final_timer() {
        let mut ext = SettingsExtension::default();
        let mut state = AppState::new(Default::default());
        let mut ctx = ShellContext::new(&mut state);
        ext.open("bar:corner_radius", &mut ctx).expect("deep link");
        let hit = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|hit| hit.id.contains(":slider:"))
            .expect("slider on the deep linked page")
            .clone();
        for step in 0..50 {
            ctx.actions.clear();
            ext.on_event(
                &SystemEvent::PointerDrag {
                    surface_id: SETTINGS_SURFACE.into(),
                    target_id: hit.id.clone(),
                    x: hit.rect.x + (step as f32 / 50.0) * hit.rect.w,
                    y: hit.rect.y,
                },
                &mut ctx,
            );
            assert!(ctx
                .actions
                .iter()
                .all(|action| !matches!(action, ShellAction::SettingsEdit(_))));
        }
        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::TimerFired {
                id: WRITE_TIMER.into(),
            },
            &mut ctx,
        );
        let commits: Vec<_> = ctx
            .actions
            .iter()
            .filter_map(|action| {
                if let ShellAction::SettingsEdit(edit) = action {
                    Some(edit)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].key, ["bar", "corner_radius"]);
        assert!(commits[0]
            .value
            .as_ref()
            .and_then(Value::as_float)
            .is_some_and(|radius| radius > 60.0));
        ext.close(&mut ctx);
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn resetting_font_scale_from_search_removes_only_the_override_and_cancels_preview() {
        let dir = std::env::temp_dir().join(format!("kaze-font-reset-{}", std::process::id()));
        fs::create_dir(&dir).expect("private settings directory");
        let config = dir.join("config.toml");
        let overlay = dir.join("settings.toml");
        let base = "# Handwritten\n[accessibility]\nfont_scale = 0.90\n";
        fs::write(&config, base).expect("base config");
        fs::write(&overlay, "# Keep this\n[accessibility]\nfont_scale = 1.40 # Reading size\nhigh_contrast = true\n")
            .expect("settings override");
        let mut state =
            AppState::new(Config::load_layered(&config, Some(&overlay)).expect("load config"));
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = SettingsExtension::default();
        ext.open("accessibility:font_scale", &mut ctx)
            .expect("open font scale");
        let slider = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|h| h.id.starts_with("settings:slider:"))
            .expect("font scale slider")
            .id
            .clone();
        click(&mut ext, &slider, &mut ctx);
        assert!(ctx
            .actions
            .iter()
            .any(|a| matches!(a, ShellAction::SettingsPreview(_))));
        click(&mut ext, "settings:search", &mut ctx);
        ext.on_event(
            &SystemEvent::ImeInput {
                surface_id: SETTINGS_SURFACE.into(),
                ime: kaze_core::ImeEvent::Commit("font scale".into()),
            },
            &mut ctx,
        );
        let reset = slider.replace(":slider:", ":reset:");
        ctx.actions.clear();
        click(&mut ext, &reset, &mut ctx);
        let [ShellAction::CancelTimer { id }, ShellAction::SettingsEdit(edit)] =
            ctx.actions.as_slice()
        else {
            panic!(
                "expected preview cancellation followed by reset: {:?}",
                ctx.actions
            );
        };
        assert_eq!(id, WRITE_TIMER);
        assert_eq!(edit.key, ["accessibility", "font_scale"]);
        assert!(edit.value.is_none());
        SettingsStore::edit(&config, &overlay, edit.clone()).expect("apply Reset");
        let text = fs::read_to_string(&overlay).expect("updated overlay");
        assert!(!text.contains("font_scale"));
        for preserved in ["# Keep this", "# Reading size", "high_contrast = true"] {
            assert_eq!(text.matches(preserved).count(), 1, "{text}");
        }
        let cfg = Config::load_layered(&config, Some(&overlay)).expect("effective reset");
        assert_eq!(cfg.accessibility.font_scale, 0.90);
        assert_eq!(fs::read(&config).expect("base bytes"), base.as_bytes());
        fs::remove_dir_all(dir).expect("test cleanup");
    }

    #[test]
    fn compositor_backend_and_greeter_avatar_clear_to_none_and_validate() {
        let mut ext = SettingsExtension::default();
        let mut cfg = Config::default();
        cfg.compositor.backend = Some(CompositorKind::Generic);
        cfg.greeter.avatar = Some(PathBuf::from("/tmp/avatar.png"));
        let mut state = AppState::new(cfg);

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.open("compositor", &mut ctx).expect("open compositor");
            let view = ext.view.as_ref().expect("settings view");
            assert_eq!(view.page, fields::PAGES.len() - 1);
            assert!(view
                .visible()
                .any(|(_, f)| f.key == ["compositor", "backend"]));
            let idx = view
                .fields
                .iter()
                .position(|f| f.key == ["compositor", "backend"])
                .expect("backend field");

            ctx.actions.clear();
            click(&mut ext, &format!("settings:field:{idx}"), &mut ctx);
            assert_eq!(
                ctx.actions,
                vec![ShellAction::SettingsEdit(SettingEdit {
                    key: vec!["compositor".into(), "backend".into()],
                    value: None,
                })]
            );

            ext.open("greeter", &mut ctx).expect("open greeter");
            let view = ext.view.as_ref().expect("settings view");
            assert_eq!(view.page, fields::PAGES.len() - 1);
            assert!(view.visible().any(|(_, f)| f.key == ["greeter", "avatar"]));
            let avatar_idx = view
                .fields
                .iter()
                .position(|f| f.key == ["greeter", "avatar"])
                .expect("avatar field");
            click(&mut ext, &format!("settings:field:{avatar_idx}"), &mut ctx);
            if let Some(view) = ext.view.as_mut() {
                view.edit
                    .as_mut()
                    .expect("avatar editor")
                    .input
                    .set_text("");
            }
            ctx.actions.clear();
            click(&mut ext, "settings:save", &mut ctx);
            assert_eq!(
                ctx.actions,
                vec![ShellAction::SettingsEdit(SettingEdit {
                    key: vec!["greeter".into(), "avatar".into()],
                    value: None,
                })]
            );
        }

        let dir = std::env::temp_dir().join(format!("kaze-ext-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let base_cfg = dir.join("config.toml");
        let settings_cfg = dir.join("settings.toml");
        fs::write(&base_cfg, "[bar]\nthickness = 42\n").expect("base config");

        SettingsStore::edit(
            &base_cfg,
            &settings_cfg,
            SettingEdit {
                key: vec!["compositor".into(), "backend".into()],
                value: Some(Value::String("niri".into())),
            },
        )
        .expect("write backend=niri");
        let layered = Config::load_layered(&base_cfg, Some(&settings_cfg)).expect("load niri");
        assert_eq!(layered.compositor.backend, Some(CompositorKind::Niri));

        SettingsStore::edit(
            &base_cfg,
            &settings_cfg,
            SettingEdit {
                key: vec!["compositor".into(), "backend".into()],
                value: None,
            },
        )
        .expect("reset backend to None");
        let reset = Config::load_layered(&base_cfg, Some(&settings_cfg)).expect("load reset");
        assert_eq!(reset.compositor.backend, None);
        assert!(Config::validate_file(&settings_cfg).ok);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn language_setting_displays_a_localized_name_not_a_code() {
        for (code, locale, label) in [
            ("en", kaze_core::Locale::En, "English"),
            (
                "vi_VN.UTF-8",
                kaze_core::Locale::Vi,
                "Ti\u{1ebf}ng Vi\u{1ec7}t",
            ),
            ("", kaze_core::Locale::En, "Follow system"),
        ] {
            let mut state = AppState::new(Config::default());
            state.locale = locale;
            state.config.general.locale = code.into();
            let mut ext = SettingsExtension::default();
            ext.open("general:locale", &mut ShellContext::new(&mut state))
                .expect("open language");
            assert!(rendered_texts(&ext.surfaces()[0])
                .iter()
                .any(|text| text == label));
        }
    }

    #[test]
    fn diagnostics_renders_non_hyprland_compositors_and_capabilities() {
        let mut ext = SettingsExtension::default();
        let mut state = AppState::new(Default::default());
        state.compositor = CompositorKind::Niri;
        state.compositor_connected = true;
        state.capabilities.workspaces = true;
        state.capabilities.toplevels = true;

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.open("system", &mut ctx).expect("open system");
            click(&mut ext, "settings:details", &mut ctx);
        }
        let texts = rendered_texts(&ext.surfaces()[0]);
        assert!(texts.iter().any(|t| t == "Wayland · Niri IPC connected"));
        assert!(texts
            .iter()
            .any(|t| t.contains("workspaces") && t.contains("toplevels")));

        state.compositor_connected = false;
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::CompositorConnectionChanged { connected: false },
                &mut ctx,
            );
        }
        let texts = rendered_texts(&ext.surfaces()[0]);
        assert!(texts
            .iter()
            .any(|t| t == "Wayland · Niri (IPC disconnected)"));

        state.compositor = CompositorKind::Labwc;
        state.capabilities = Default::default();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::CompositorConnectionChanged { connected: false },
                &mut ctx,
            );
        }
        let texts = rendered_texts(&ext.surfaces()[0]);
        assert!(texts.iter().any(|t| t == "Wayland · Labwc"));
    }

    #[test]
    fn plugin_manager_and_greeter_sync_emit_tool_actions_and_show_permissions() {
        let mut ext = SettingsExtension::default();
        let mut state = AppState::new(Default::default());
        state.plugin_info.insert(
            "alpha".into(),
            PluginInfo {
                id: "alpha".into(),
                version: "1.0.0".into(),
                source_revision: None,
                status: PluginStatus::Disabled,
                extension_points: BTreeSet::new(),
                permissions: BTreeSet::from([Permission::Ipc, Permission::Http]),
                granted: BTreeSet::new(),
            },
        );
        state.plugin_info.insert(
            "beta".into(),
            PluginInfo {
                id: "beta".into(),
                version: "2.0.0".into(),
                source_revision: None,
                status: PluginStatus::Running,
                extension_points: BTreeSet::new(),
                permissions: BTreeSet::from([Permission::Http]),
                granted: BTreeSet::from([Permission::Http]),
            },
        );
        state.plugin_info.insert(
            "gamma".into(),
            PluginInfo {
                id: "gamma".into(),
                version: "0.1.0".into(),
                source_revision: None,
                status: PluginStatus::Disabled,
                extension_points: BTreeSet::new(),
                permissions: BTreeSet::new(),
                granted: BTreeSet::new(),
            },
        );

        let mut ctx = ShellContext::new(&mut state);
        ext.open("system", &mut ctx).expect("open system");
        ctx.actions.clear();
        click(&mut ext, "settings:greeter", &mut ctx);
        assert_eq!(
            ctx.actions,
            vec![ShellAction::SettingsRunTool {
                args: vec!["greeter-sync".into()],
            }]
        );

        click(&mut ext, "settings:plugins", &mut ctx);
        let spec = &ext.surfaces()[0];
        let texts = rendered_texts(spec);
        assert!(texts
            .iter()
            .any(|t| t.contains("perms: ipc (denied), http (denied)")));
        assert!(texts.iter().any(|t| t.contains("perms: http (granted)")));

        let hit_ids: Vec<&str> = spec.hit_targets.iter().map(|h| h.id.as_str()).collect();
        assert!(hit_ids.contains(&"settings:plugin:grant:alpha"));
        assert!(hit_ids.contains(&"settings:plugin:enable:alpha"));
        assert!(hit_ids.contains(&"settings:plugin:reload:alpha"));
        assert!(hit_ids.contains(&"settings:plugin:remove:alpha"));
        assert!(!hit_ids.contains(&"settings:plugin:grant:beta"));
        assert!(!hit_ids.contains(&"settings:plugin:grant:gamma"));

        let mut alpha_buttons: Vec<_> = spec
            .hit_targets
            .iter()
            .filter(|h| h.id.starts_with("settings:plugin:") && h.id.ends_with(":alpha"))
            .collect();
        alpha_buttons.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        assert_eq!(alpha_buttons.len(), 4);
        for pair in alpha_buttons.windows(2) {
            assert!(pair[0].rect.x + pair[0].rect.w <= pair[1].rect.x);
        }
        assert!(alpha_buttons[3].rect.x + alpha_buttons[3].rect.w <= 980.0);

        ctx.actions.clear();
        click(&mut ext, "settings:plugin:grant:alpha", &mut ctx);
        assert_eq!(
            ctx.actions,
            vec![ShellAction::SettingsRunTool {
                args: vec![
                    "plugin".into(),
                    "enable".into(),
                    "alpha".into(),
                    "--grant".into(),
                    "ipc,http".into(),
                ],
            }]
        );

        ctx.actions.clear();
        click(&mut ext, "settings:plugin:remove:alpha", &mut ctx);
        assert_eq!(
            ctx.actions,
            vec![ShellAction::SettingsRunTool {
                args: vec!["plugin".into(), "remove".into(), "alpha".into()],
            }]
        );

        ctx.actions.clear();
        click(&mut ext, "settings:plugin:enable:gamma", &mut ctx);
        assert_eq!(
            ctx.actions,
            vec![ShellAction::SettingsRunTool {
                args: vec!["plugin".into(), "enable".into(), "gamma".into()],
            }]
        );

        ext.on_event(
            &SystemEvent::SettingsStatus {
                warnings: Vec::new(),
                error: Some("greeter-sync failed: permission denied".into()),
                can_undo: false,
                themes: Vec::new(),
                templates: Vec::new(),
            },
            &mut ctx,
        );
        let texts = rendered_texts(&ext.surfaces()[0]);
        assert!(texts
            .iter()
            .any(|t| t == "greeter-sync failed: permission denied"));
    }
}
