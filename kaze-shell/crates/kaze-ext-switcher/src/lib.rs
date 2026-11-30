#![deny(clippy::unwrap_used)]

use kaze_core::{
    find_desktop_app_for_class, Anchor, AppState, Color, DirtyFlags, EdgeInsets, HitTarget,
    IconKind, IpcResult, KazeExtension, KeyboardMode, Layer, PaintCmd, PointerButton, Rect,
    ShellAction, ShellContext, SurfaceSpec, SystemEvent, TextAlign, WindowGeometry,
};
use std::collections::HashMap;
use std::sync::Arc;

use kaze_core::compositor::WmAction;

const SURFACE_ID: &str = "switcher";
const NAMESPACE: &str = "kaze-switcher";
pub const USAGE: &str = "switcher-open [next|prev] [--hold] [scope=all|workspace|monitor] [layout=carousel|compact|grid|icons] [query=TEXT]";

const KEY_TAB: u32 = 0xff09;
const KEY_ISO_LEFT_TAB: u32 = 0xfe20;
const KEY_RETURN: u32 = 0xff0d;
const KEY_KP_ENTER: u32 = 0xff8d;
const KEY_ESCAPE: u32 = 0xff1b;
const KEY_BACKSPACE: u32 = 0xff08;
const KEY_DELETE: u32 = 0xffff;
const KEY_LEFT: u32 = 0xff51;
const KEY_UP: u32 = 0xff52;
const KEY_RIGHT: u32 = 0xff53;
const KEY_DOWN: u32 = 0xff54;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwitcherLayout {
    Carousel,
    Compact,
    Grid,
    Icons,
}

impl SwitcherLayout {
    fn shows_previews(self) -> bool {
        matches!(self, Self::Carousel | Self::Grid)
    }

    fn page_size(self) -> usize {
        match self {
            Self::Carousel => 6,
            Self::Grid => 9,
            Self::Compact | Self::Icons => 10,
        }
    }

    fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            "grid" => Self::Grid,
            "icons" => Self::Icons,
            _ => Self::Carousel,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwitcherScope {
    Configured,
    All,
    Workspace,
    Monitor,
}

type PreviewBuf = (u32, u32, Arc<[u8]>);

/// Overlay `Alt+Tab` Window Switcher (`kaze-switcher`):
/// MRU ordering, 4 layouts (`carousel`, `compact`, `grid`, `icons`), hold-mode auto-commit on
/// modifier release, live `ext-image-copy-capture-v1` window previews with `.desktop` icon/monogram
/// fallback, close action, and zero memory/surface retention when closed.
pub struct SwitcherExtension {
    open: bool,
    selected: usize,
    scope: SwitcherScope,
    query: String,
    hold_pressed: bool,
    layout_override: Option<SwitcherLayout>,
    request_counter: u64,
    previews: HashMap<String, PreviewBuf>,
    indicator: [kaze_core::Spring; 2],
    cached_spec: Option<SurfaceSpec>,
}

impl Default for SwitcherExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl SwitcherExtension {
    pub fn new() -> Self {
        Self {
            open: false,
            selected: 0,
            scope: SwitcherScope::Configured,
            query: String::new(),
            hold_pressed: false,
            layout_override: None,
            request_counter: 0,
            previews: HashMap::new(),
            indicator: [kaze_core::Spring::expressive_fast(0.0); 2],
            cached_spec: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn cached_preview_count(&self) -> usize {
        self.previews.len()
    }

    fn effective_scope(&self, state: &AppState) -> SwitcherScope {
        match self.scope {
            SwitcherScope::Configured => {
                if state.config.switcher.current_workspace_only {
                    SwitcherScope::Workspace
                } else if state.config.switcher.current_monitor_only {
                    SwitcherScope::Monitor
                } else {
                    SwitcherScope::All
                }
            }
            explicit => explicit,
        }
    }

    fn ordered_windows(&self, state: &AppState) -> Vec<WindowGeometry> {
        let mut by_addr: HashMap<&str, &WindowGeometry> = state
            .windows
            .iter()
            .map(|w| (w.address.as_str(), w))
            .collect();
        let mut ordered = Vec::with_capacity(by_addr.len());
        for addr in &state.window_mru {
            if let Some(w) = by_addr.remove(addr.as_str()) {
                ordered.push(w.clone());
            }
        }
        let mut remaining: Vec<_> = by_addr.into_values().collect();
        remaining.sort_by(|a, b| {
            a.focus_history_id
                .cmp(&b.focus_history_id)
                .then_with(|| a.address.cmp(&b.address))
        });
        for w in remaining {
            ordered.push(w.clone());
        }

        let scope = self.effective_scope(state);
        let query = self.query.trim().to_lowercase();
        ordered.retain(|w| {
            let in_scope = match scope {
                SwitcherScope::All | SwitcherScope::Configured => true,
                SwitcherScope::Workspace => w.workspace_id == state.active_workspace_id,
                SwitcherScope::Monitor => state
                    .focused_monitor
                    .as_deref()
                    .is_none_or(|m| w.monitor.is_empty() || w.monitor == m),
            };
            in_scope
                && (query.is_empty()
                    || [&w.title, &w.class, &w.initial_class]
                        .iter()
                        .any(|value| value.to_lowercase().contains(&query)))
        });
        ordered
    }

    fn close_switcher(&mut self) -> DirtyFlags {
        if !self.open && self.cached_spec.is_none() && self.previews.is_empty() {
            return DirtyFlags::NONE;
        }
        self.open = false;
        self.selected = 0;
        self.scope = SwitcherScope::Configured;
        self.layout_override = None;
        self.hold_pressed = false;
        self.query.clear();
        self.previews = HashMap::new();
        self.cached_spec = None;
        DirtyFlags::SWITCHER | DirtyFlags::LAYOUT
    }

    fn commit(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if self.open {
            let windows = self.ordered_windows(ctx.state);
            if let Some(w) = windows.get(self.selected) {
                ctx.push_action(ShellAction::FocusAfterSwitcher(w.address.clone()));
            }
        }
        self.close_switcher()
    }

    fn step_selection(&mut self, delta: isize, state: &AppState) -> DirtyFlags {
        if !self.open {
            return DirtyFlags::NONE;
        }
        let len = self.ordered_windows(state).len();
        if len == 0 {
            self.selected = 0;
        } else {
            let cur = self.selected.min(len - 1) as isize;
            self.selected = (cur + delta).rem_euclid(len as isize) as usize;
        }
        self.rebuild(state);
        DirtyFlags::SWITCHER
    }

    fn open_switcher(&mut self, args: &[String], ctx: &mut ShellContext) -> DirtyFlags {
        if !ctx.state.config.switcher.enabled || ctx.state.session_locked {
            return self.close_switcher();
        }
        let mut reverse = false;
        let mut held = false;
        for arg in args {
            match arg.as_str() {
                "--hold" => held = ctx.state.config.switcher.hold_mode,
                "prev" | "back" => reverse = true,
                "next" => reverse = false,
                s if s.starts_with("scope=") => {
                    self.scope = match s.trim_start_matches("scope=") {
                        "workspace" | "ws" => SwitcherScope::Workspace,
                        "monitor" | "mon" => SwitcherScope::Monitor,
                        "all" => SwitcherScope::All,
                        _ => SwitcherScope::Configured,
                    };
                }
                s if s.starts_with("layout=") => {
                    self.layout_override =
                        Some(SwitcherLayout::from_str(s.trim_start_matches("layout=")));
                }
                "carousel" | "compact" | "grid" | "icons" => {
                    self.layout_override = Some(SwitcherLayout::from_str(arg))
                }
                s if s.starts_with("query=") => self.set_query(s.trim_start_matches("query=")),
                _ => {}
            }
        }

        if self.open {
            return self.step_selection(if reverse { -1 } else { 1 }, ctx.state);
        }

        let windows = self.ordered_windows(ctx.state);
        if windows.is_empty() && self.query.is_empty() {
            self.scope = SwitcherScope::Configured;
            self.layout_override = None;
            return DirtyFlags::NONE;
        }

        self.open = true;
        // The modifier may have been released before our new layer got Wayland focus.
        self.hold_pressed = held;
        self.selected = if windows.len() >= 2 && self.query.is_empty() {
            if reverse {
                windows.len() - 1
            } else {
                1
            }
        } else {
            0
        };
        self.previews.clear();

        if ctx.state.config.switcher.show_previews
            && ctx.state.capabilities.window_preview
            && self.layout(ctx.state).shows_previews()
            && !windows.is_empty()
        {
            self.request_counter = self.request_counter.wrapping_add(1);
            let req_list: Vec<(String, String, String)> = windows
                .iter()
                .map(|w| {
                    let cls = if w.class.is_empty() {
                        w.initial_class.clone()
                    } else {
                        w.class.clone()
                    };
                    (w.address.clone(), cls, w.title.clone())
                })
                .collect();
            ctx.push_action(ShellAction::RequestWindowPreviews {
                request_id: self.request_counter,
                windows: req_list,
            });
        }

        self.rebuild(ctx.state);
        DirtyFlags::SWITCHER | DirtyFlags::LAYOUT
    }

    fn set_query(&mut self, query: &str) {
        self.query = query.chars().take(128).collect();
        self.selected = 0;
    }

    fn layout(&self, state: &AppState) -> SwitcherLayout {
        self.layout_override
            .unwrap_or_else(|| SwitcherLayout::from_str(&state.config.switcher.layout))
    }

    fn rebuild(&mut self, state: &AppState) {
        if !self.open || !state.config.switcher.enabled || state.session_locked {
            self.close_switcher();
            return;
        }
        let windows = self.ordered_windows(state);
        self.selected = self.selected.min(windows.len().saturating_sub(1));
        let layout = self.layout(state);
        let start = self.selected / layout.page_size() * layout.page_size();
        let end = (start + layout.page_size()).min(windows.len());
        let windows = &windows[start..end];

        let mut resolved_icons: HashMap<String, String> = HashMap::new();
        for w in windows {
            let cls = if w.class.is_empty() {
                &w.initial_class
            } else {
                &w.class
            };
            if let Some(d) = find_desktop_app_for_class(&state.desktop_apps, cls) {
                let icon = d.icon.trim();
                if !icon.is_empty() {
                    resolved_icons.insert(w.address.clone(), icon.to_string());
                }
            }
        }

        let mut spec = build_switcher_surface(
            state,
            windows,
            self.selected - start,
            layout,
            &self.previews,
            &resolved_icons,
            &self.query,
        );
        if let Some(win) = windows.get(self.selected - start) {
            let id = format!("switcher:item:{}", win.address);
            if let Some(hit) = spec.hit_targets.iter().find(|hit| hit.id == id) {
                let snap = self.cached_spec.as_ref().is_none_or(|old| {
                    old.width != spec.width
                        || old.height != spec.height
                        || !old.hit_targets.iter().any(|hit| hit.id == id)
                });
                let mut rect = hit.rect;
                for (spring, target) in self.indicator.iter_mut().zip([rect.x, rect.y]) {
                    if snap {
                        spring.snap(target);
                    } else {
                        spring.set_target(target);
                    }
                }
                rect.x = self.indicator[0].value;
                rect.y = self.indicator[1].value;
                spec.commands.push(PaintCmd::RoundedRect {
                    rect,
                    radius: 13.0,
                    fill: None,
                    stroke: Some(state.palette.for_mode(state.theme_mode).primary_color()),
                    stroke_width: 2.0,
                });
                spec.animating = self.indicator.iter().any(|spring| !spring.is_settled());
            }
        }
        self.cached_spec = Some(spec);
    }
}

impl KazeExtension for SwitcherExtension {
    fn id(&self) -> &'static str {
        "switcher"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {}

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } if surface_id == SURFACE_ID && self.open => {
                for spring in &mut self.indicator {
                    spring.step(*dt_secs);
                }
                self.rebuild(ctx.state);
                DirtyFlags::SWITCHER
            }
            SystemEvent::WindowPreviewReady {
                request_id,
                address,
                width,
                height,
                rgba_premul,
            } => {
                if !self.open || *request_id != self.request_counter {
                    return DirtyFlags::NONE;
                }
                self.previews
                    .insert(address.clone(), (*width, *height, Arc::clone(rgba_premul)));
                self.rebuild(ctx.state);
                DirtyFlags::SWITCHER
            }
            SystemEvent::WindowsUpdated { .. } => {
                if !self.open {
                    return DirtyFlags::NONE;
                }
                self.previews
                    .retain(|address, _| ctx.state.windows.iter().any(|w| w.address == *address));
                if ctx.state.windows.is_empty() && self.query.is_empty() {
                    self.close_switcher()
                } else {
                    self.rebuild(ctx.state);
                    DirtyFlags::SWITCHER
                }
            }
            SystemEvent::ModifiersChanged {
                surface_id,
                modifiers,
                ..
            } => {
                if self.open && surface_id == SURFACE_ID && ctx.state.config.switcher.hold_mode {
                    let pressed = modifiers.alt || modifiers.logo;
                    if std::mem::replace(&mut self.hold_pressed, pressed) && !pressed {
                        return self.commit(ctx);
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::KeyInput { surface_id, key } if surface_id == SURFACE_ID => {
                if !key.pressed {
                    return DirtyFlags::NONE;
                }
                match key.keysym {
                    KEY_ESCAPE => self.close_switcher(),
                    KEY_RETURN | KEY_KP_ENTER => self.commit(ctx),
                    KEY_TAB => {
                        let delta = if key.modifiers.shift { -1 } else { 1 };
                        self.step_selection(delta, ctx.state)
                    }
                    KEY_ISO_LEFT_TAB | KEY_LEFT | KEY_UP => self.step_selection(-1, ctx.state),
                    KEY_RIGHT | KEY_DOWN => self.step_selection(1, ctx.state),
                    KEY_DELETE => {
                        let windows = self.ordered_windows(ctx.state);
                        if let Some(w) = windows.get(self.selected) {
                            ctx.push_action(ShellAction::Wm(WmAction::Close(w.address.clone())));
                        }
                        DirtyFlags::NONE
                    }
                    KEY_BACKSPACE => {
                        self.query
                            .truncate(kaze_core::text_input::prev_grapheme_boundary(
                                &self.query,
                                self.query.len(),
                            ));
                        self.selected = 0;
                        self.rebuild(ctx.state);
                        DirtyFlags::SWITCHER
                    }
                    _ if !key.modifiers.ctrl && !key.modifiers.alt && !key.modifiers.logo => {
                        if let Some(text) = &key.utf8 {
                            let left = 128usize.saturating_sub(self.query.chars().count());
                            self.query
                                .extend(text.chars().filter(|ch| !ch.is_control()).take(left));
                            self.selected = 0;
                            self.rebuild(ctx.state);
                            return DirtyFlags::SWITCHER;
                        }
                        DirtyFlags::NONE
                    }
                    _ => DirtyFlags::NONE,
                }
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => {
                if self.open {
                    if let Some(addr) = target_id.strip_prefix("switcher:close:") {
                        if *button == PointerButton::Left {
                            ctx.push_action(ShellAction::Wm(WmAction::Close(addr.into())));
                        }
                    } else if let Some(addr) = target_id.strip_prefix("switcher:item:") {
                        if let Some(index) = self
                            .ordered_windows(ctx.state)
                            .iter()
                            .position(|w| w.address == addr)
                        {
                            self.selected = index;
                            if *button == PointerButton::Left {
                                return self.commit(ctx);
                            }
                            self.rebuild(ctx.state);
                            return DirtyFlags::SWITCHER;
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == SURFACE_ID =>
            {
                self.close_switcher()
            }
            SystemEvent::SessionLockRequested | SystemEvent::LockWorkerCommitted => {
                self.close_switcher()
            }
            SystemEvent::ConfigReloaded
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::CompositorSynced { .. }
            | SystemEvent::WorkspaceChanged { .. }
            | SystemEvent::FocusedMonitorChanged { .. }
                if self.open =>
            {
                self.rebuild(ctx.state);
                DirtyFlags::SWITCHER | DirtyFlags::THEME
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "switcher-open" | "switcher" | "kaze-switcher" => {
                if args
                    .iter()
                    .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
                {
                    return IpcResult::Handled {
                        ok: true,
                        message: USAGE.into(),
                        dirty: DirtyFlags::NONE,
                    };
                }
                let dirty = self.open_switcher(args, ctx);
                IpcResult::Handled {
                    ok: true,
                    message: if self.open {
                        "switcher opened".into()
                    } else {
                        "no windows".into()
                    },
                    dirty,
                }
            }
            "switcher-filter" if self.open => {
                self.set_query(&args.join(" "));
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: format!("matches={}", self.ordered_windows(ctx.state).len()),
                    dirty: DirtyFlags::SWITCHER,
                }
            }
            "switcher-next" => {
                let dirty = if self.open {
                    self.step_selection(1, ctx.state)
                } else {
                    self.open_switcher(&[], ctx)
                };
                IpcResult::Handled {
                    ok: true,
                    message: format!("selected={}", self.selected),
                    dirty,
                }
            }
            "switcher-prev" => {
                let dirty = if self.open {
                    self.step_selection(-1, ctx.state)
                } else {
                    self.open_switcher(&["prev".into()], ctx)
                };
                IpcResult::Handled {
                    ok: true,
                    message: format!("selected={}", self.selected),
                    dirty,
                }
            }
            "switcher-commit" => {
                let dirty = self.commit(ctx);
                IpcResult::Handled {
                    ok: true,
                    message: "committed".into(),
                    dirty,
                }
            }
            "switcher-cancel" => {
                let dirty = self.close_switcher();
                IpcResult::Handled {
                    ok: true,
                    message: "cancelled".into(),
                    dirty,
                }
            }
            "switcher-close-selected" => {
                if self.open {
                    let windows = self.ordered_windows(ctx.state);
                    if let Some(w) = windows.get(self.selected) {
                        ctx.push_action(ShellAction::Wm(WmAction::Close(w.address.clone())));
                    }
                }
                IpcResult::Handled {
                    ok: true,
                    message: "close dispatched".into(),
                    dirty: DirtyFlags::NONE,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.clone().into_iter().collect()
    }
}

fn build_switcher_surface(
    state: &AppState,
    windows: &[WindowGeometry],
    selected: usize,
    layout: SwitcherLayout,
    previews: &HashMap<String, PreviewBuf>,
    icons: &HashMap<String, String>,
    query: &str,
) -> SurfaceSpec {
    let colors = state.palette.for_mode(state.theme_mode);
    let bar = &state.config.bar;
    let bg = colors.surface_color().with_opacity(
        state
            .layout_preset
            .overlay_bg_opacity(bar.background_opacity),
    );
    let border = colors.outline_variant_color();
    let primary = colors.primary_color();
    let error = colors.error_color();
    let on_surface = colors.on_surface_color();
    let muted = colors.on_surface_variant_color();
    let card_bg = colors.surface_container_color();
    let card_sel = colors.primary_container_color();
    let radius = bar
        .corner_radius
        .max(state.layout_preset.overlay_corner_radius())
        .max(12.0);
    let pad = 14.0f32;
    let gap = 10.0f32;

    let mut commands = Vec::new();
    let mut hit_targets = Vec::new();

    let (mut surf_w, mut surf_h) = match layout {
        SwitcherLayout::Carousel => {
            let visible = windows.len().min(6);
            let card_w = 188.0f32;
            let card_h = 152.0f32;
            let strip_w = visible as f32 * card_w + visible.saturating_sub(1) as f32 * gap;
            let w = ((pad * 2.0 + strip_w).ceil() as u32).max(240);
            let h = (pad * 2.0 + card_h).ceil() as u32;
            let start_x = ((w as f32 - strip_w) * 0.5).max(pad);
            for (idx, win) in windows.iter().take(visible).enumerate() {
                let cx = start_x + idx as f32 * (card_w + gap);
                let rect = Rect::new(cx, pad, card_w, card_h);
                draw_preview_card(
                    &mut commands,
                    &mut hit_targets,
                    win,
                    rect,
                    idx == selected,
                    previews.get(&win.address),
                    icons.get(&win.address),
                    card_bg,
                    card_sel,
                    primary,
                    border,
                    on_surface,
                    muted,
                    state.capabilities.window_close.then_some(error),
                );
            }
            (w, h)
        }
        SwitcherLayout::Compact => {
            let visible = windows.len().min(10);
            let w = 440u32;
            let row_h = 40.0f32;
            let row_gap = 6.0f32;
            let h =
                (pad * 2.0 + visible as f32 * row_h + visible.saturating_sub(1) as f32 * row_gap)
                    .ceil() as u32;
            for (idx, win) in windows.iter().take(visible).enumerate() {
                let y = pad + idx as f32 * (row_h + row_gap);
                let rect = Rect::new(pad, y, w as f32 - pad * 2.0, row_h);
                let is_sel = idx == selected;
                commands.push(PaintCmd::RoundedRect {
                    rect,
                    radius: 8.0,
                    fill: Some(if is_sel { card_sel } else { card_bg }),
                    stroke: Some(if is_sel { primary } else { border }),
                    stroke_width: 1.0,
                });
                let icon_rect = Rect::new(rect.x + 8.0, rect.y + 8.0, 24.0, 24.0);
                draw_icon_or_monogram(
                    &mut commands,
                    icon_rect,
                    win,
                    icons.get(&win.address),
                    primary,
                    on_surface,
                );
                let label = format!("{} - {}", win.class, win.title);
                commands.push(PaintCmd::RichText {
                    rect: Rect::new(rect.x + 40.0, rect.y + 9.0, rect.w - 78.0, 22.0),
                    text: label,
                    color: on_surface,
                    size: 12.5,
                    bold: is_sel,
                    align: TextAlign::Left,
                    max_lines: 1,
                });
                if state.capabilities.window_close {
                    let close_rect = Rect::new(rect.x + rect.w - 30.0, rect.y + 9.0, 22.0, 22.0);
                    commands.push(PaintCmd::Icon {
                        rect: Rect::new(close_rect.x + 4.0, close_rect.y + 4.0, 14.0, 14.0),
                        kind: IconKind::Close,
                        color: error,
                        stroke_width: 1.6,
                        level: None,
                    });
                    hit_targets.push(HitTarget {
                        rect: close_rect,
                        id: format!("switcher:close:{}", win.address),
                    });
                }
                hit_targets.push(HitTarget {
                    rect,
                    id: format!("switcher:item:{}", win.address),
                });
            }
            (w, h)
        }
        SwitcherLayout::Grid => {
            let visible = windows.len().min(9);
            let cols = if visible <= 2 { visible.max(1) } else { 3 };
            let rows = visible.div_ceil(cols);
            let card_w = 176.0f32;
            let card_h = 132.0f32;
            let w = (pad * 2.0 + cols as f32 * card_w + cols.saturating_sub(1) as f32 * gap).ceil()
                as u32;
            let h = (pad * 2.0 + rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap).ceil()
                as u32;
            for (idx, win) in windows.iter().take(visible).enumerate() {
                let c = idx % cols;
                let r = idx / cols;
                let rect = Rect::new(
                    pad + c as f32 * (card_w + gap),
                    pad + r as f32 * (card_h + gap),
                    card_w,
                    card_h,
                );
                draw_preview_card(
                    &mut commands,
                    &mut hit_targets,
                    win,
                    rect,
                    idx == selected,
                    previews.get(&win.address),
                    icons.get(&win.address),
                    card_bg,
                    card_sel,
                    primary,
                    border,
                    on_surface,
                    muted,
                    state.capabilities.window_close.then_some(error),
                );
            }
            (w, h)
        }
        SwitcherLayout::Icons => {
            let visible = windows.len().min(10);
            let tile = 68.0f32;
            let strip_w = visible as f32 * tile + visible.saturating_sub(1) as f32 * gap;
            let w = ((pad * 2.0 + strip_w).ceil() as u32).max(220);
            let h = (pad * 2.0 + tile + 8.0 + 20.0).ceil() as u32;
            let start_x = ((w as f32 - strip_w) * 0.5).max(pad);
            for (idx, win) in windows.iter().take(visible).enumerate() {
                let x = start_x + idx as f32 * (tile + gap);
                let rect = Rect::new(x, pad, tile, tile);
                let is_sel = idx == selected;
                commands.push(PaintCmd::RoundedRect {
                    rect,
                    radius: 12.0,
                    fill: Some(if is_sel { card_sel } else { card_bg }),
                    stroke: Some(if is_sel { primary } else { border }),
                    stroke_width: 1.0,
                });
                draw_icon_or_monogram(
                    &mut commands,
                    Rect::new(rect.x + 14.0, rect.y + 14.0, 40.0, 40.0),
                    win,
                    icons.get(&win.address),
                    primary,
                    on_surface,
                );
                hit_targets.push(HitTarget {
                    rect,
                    id: format!("switcher:item:{}", win.address),
                });
            }
            if let Some(sel) = windows.get(selected) {
                commands.push(PaintCmd::RichText {
                    rect: Rect::new(pad, pad + tile + 8.0, w as f32 - pad * 2.0, 20.0),
                    text: sel.title.clone(),
                    color: on_surface,
                    size: 12.0,
                    bold: true,
                    align: TextAlign::Center,
                    max_lines: 1,
                });
            }
            (w, h)
        }
    };
    if windows.is_empty() {
        (surf_w, surf_h) = (280, 56);
        commands.push(PaintCmd::Text {
            rect: Rect::new(0.0, 0.0, surf_w as f32, surf_h as f32),
            text: "No matching windows".into(),
            color: on_surface,
            size: 14.0,
            bold: false,
            align: TextAlign::Center,
        });
    }
    if !query.is_empty() {
        commands.push(PaintCmd::RichText {
            rect: Rect::new(pad, (surf_h - 8) as f32, surf_w as f32 - pad * 2.0, 24.0),
            text: query.into(),
            color: muted,
            size: 12.0,
            bold: false,
            align: TextAlign::Center,
            max_lines: 1,
        });
        surf_h += 24;
    }

    let mut spec = SurfaceSpec {
        id: SURFACE_ID.to_string(),
        namespace: NAMESPACE.to_string(),
        output: None,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::Exclusive,
        anchor: Anchor::empty(),
        exclusive_zone: -1,
        width: surf_w,
        height: surf_h,
        margin: EdgeInsets::default(),
        corner_radius: radius,
        background: bg,
        border_color: border,
        border_width: state.layout_preset.overlay_border_width(),
        commands,
        hit_targets,
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: true,
    };
    kaze_core::ui::frame_surface(&mut spec, kaze_core::ui::M3Theme::from_state(state));
    spec
}

#[allow(clippy::too_many_arguments)]
fn draw_preview_card(
    commands: &mut Vec<PaintCmd>,
    hit_targets: &mut Vec<HitTarget>,
    win: &WindowGeometry,
    rect: Rect,
    is_sel: bool,
    preview: Option<&PreviewBuf>,
    icon: Option<&String>,
    card_bg: Color,
    card_sel: Color,
    primary: Color,
    border: Color,
    on_surface: Color,
    muted: Color,
    close_color: Option<Color>,
) {
    commands.push(PaintCmd::RoundedRect {
        rect,
        radius: 10.0,
        fill: Some(if is_sel { card_sel } else { card_bg }),
        stroke: Some(border),
        stroke_width: 1.0,
    });

    let media_rect = Rect::new(rect.x + 8.0, rect.y + 8.0, rect.w - 16.0, rect.h - 46.0);
    if let Some((pw, ph, rgba)) = preview {
        commands.push(PaintCmd::ClipPush {
            rect: media_rect,
            radii: kaze_core::CornerRadii::uniform(8.0),
        });
        commands.push(PaintCmd::Image {
            rect: media_rect,
            width: *pw,
            height: *ph,
            rgba_premul: Arc::clone(rgba),
        });
        commands.push(PaintCmd::ClipPop);
    } else {
        let icon_side = 44.0f32.min(media_rect.h);
        let icon_rect = Rect::new(
            media_rect.x + (media_rect.w - icon_side) * 0.5,
            media_rect.y + (media_rect.h - icon_side) * 0.5,
            icon_side,
            icon_side,
        );
        draw_icon_or_monogram(commands, icon_rect, win, icon, primary, on_surface);
    }

    commands.push(PaintCmd::RichText {
        rect: Rect::new(rect.x + 8.0, rect.y + rect.h - 31.0, rect.w - 16.0, 22.0),
        text: if win.title.is_empty() {
            win.class.clone()
        } else {
            win.title.clone()
        },
        color: if is_sel { on_surface } else { muted },
        size: 11.5,
        bold: is_sel,
        align: TextAlign::Left,
        max_lines: 1,
    });

    if let Some(color) = close_color {
        let close_rect = Rect::new(rect.x + rect.w - 30.0, rect.y + 12.0, 22.0, 22.0);
        commands.push(PaintCmd::Circle {
            cx: close_rect.x + 11.0,
            cy: close_rect.y + 11.0,
            radius: 11.0,
            fill: Color::rgba(18, 18, 24, 225),
        });
        commands.push(kaze_core::ui::icon(
            Rect::new(close_rect.x + 4.0, close_rect.y + 4.0, 14.0, 14.0),
            IconKind::Close,
            Color::rgba(255, 255, 255, color.a),
            true,
        ));
        hit_targets.push(HitTarget {
            rect: close_rect,
            id: format!("switcher:close:{}", win.address),
        });
    }
    hit_targets.push(HitTarget {
        rect,
        id: format!("switcher:item:{}", win.address),
    });
}

fn draw_icon_or_monogram(
    commands: &mut Vec<PaintCmd>,
    rect: Rect,
    win: &WindowGeometry,
    icon: Option<&String>,
    primary: Color,
    on_surface: Color,
) {
    if let Some(icon_name) = icon {
        commands.push(PaintCmd::theme_icon(
            rect,
            icon_name.as_str(),
            on_surface,
            None,
        ));
    } else {
        commands.push(PaintCmd::RoundedRect {
            rect,
            radius: (rect.w * 0.22).min(10.0),
            fill: Some(primary.with_opacity(0.2)),
            stroke: Some(primary),
            stroke_width: 1.0,
        });
        let ch = win
            .class
            .chars()
            .chain(win.title.chars())
            .find(|c| !c.is_whitespace())
            .unwrap_or('W')
            .to_ascii_uppercase();
        commands.push(PaintCmd::Text {
            rect,
            text: ch.to_string(),
            color: on_surface,
            size: (rect.w * 0.45).clamp(11.0, 22.0),
            bold: true,
            align: TextAlign::Center,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Config, KeyModifiers};

    fn win(addr: &str, class: &str, title: &str, ws: i32, mon: &str) -> WindowGeometry {
        WindowGeometry {
            address: addr.into(),
            class: class.into(),
            title: title.into(),
            workspace_id: ws,
            monitor: mon.into(),
            ..WindowGeometry::default()
        }
    }

    #[test]
    fn mru_ordering_all_layouts_and_hold_mode_commit() {
        let mut state = AppState::new(Config::default());
        state.capabilities.window_preview = true;
        state.windows = vec![
            win("0x1", "foot", "Terminal", 1, "DP-1"),
            win("0x2", "firefox", "Browser", 1, "DP-1"),
            win("0x3", "code", "Editor", 2, "DP-2"),
        ];
        state.window_mru = vec!["0x2".into(), "0x1".into(), "0x3".into()];

        let mut ext = SwitcherExtension::new();
        for layout in ["carousel", "compact", "grid", "icons"] {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("switcher-open", &[format!("layout={layout}")], &mut ctx);
            assert!(ext.is_open());
            assert_eq!(ext.surfaces().len(), 1);
            assert_eq!(
                ctx.actions
                    .iter()
                    .any(|a| matches!(a, ShellAction::RequestWindowPreviews { .. })),
                matches!(layout, "carousel" | "grid")
            );

            // Initial modifier report on focus is not an Alt release.
            ctx.actions.clear();
            let modifiers = |alt| SystemEvent::ModifiersChanged {
                surface_id: SURFACE_ID.into(),
                modifiers: KeyModifiers {
                    alt,
                    ..KeyModifiers::default()
                },
                caps_lock: false,
                num_lock: false,
                scroll_lock: false,
                layout_idx: 0,
            };
            ext.on_event(&modifiers(false), &mut ctx);
            assert!(ext.is_open() && ctx.actions.is_empty());
            ext.on_event(&modifiers(true), &mut ctx);
            // Release Alt in hold mode commits selected window (index 1 in MRU = 0x1).
            ext.on_event(&modifiers(false), &mut ctx);
            assert_eq!(
                ctx.actions,
                vec![ShellAction::FocusAfterSwitcher("0x1".into())]
            );
            assert!(ext.surfaces().is_empty());
            assert_eq!(ext.cached_preview_count(), 0);
        }
    }

    #[test]
    fn aliases_filter_by_title_close_by_identity_and_release_preview_memory() {
        let mut state = AppState::new(Config::default());
        state.windows = vec![
            win("0x1", "foot", "Terminal", 1, "DP-1"),
            win("0x2", "code", "Editor", 1, "DP-1"),
        ];
        state.capabilities.window_preview = true;
        state.capabilities.window_close = true;
        let mut ext = SwitcherExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc("kaze-switcher", &[], &mut ctx);
        ext.on_ipc("switcher-filter", &["term".into()], &mut ctx);
        assert!(ext.surfaces()[0]
            .hit_targets
            .iter()
            .all(|hit| hit.id.ends_with("0x1")));
        ctx.actions.clear();
        ext.on_ipc("switcher-close-selected", &[], &mut ctx);
        assert_eq!(
            ctx.actions,
            [ShellAction::Wm(WmAction::Close("0x1".into()))]
        );
        let pixels = Arc::<[u8]>::from([0; 4]);
        ext.on_event(
            &SystemEvent::WindowPreviewReady {
                request_id: ext.request_counter,
                address: "0x1".into(),
                width: 1,
                height: 1,
                rgba_premul: Arc::clone(&pixels),
            },
            &mut ctx,
        );
        assert!(Arc::strong_count(&pixels) > 1);
        ext.on_ipc("switcher-commit", &[], &mut ctx);
        assert_eq!(
            ctx.actions.last(),
            Some(&ShellAction::FocusAfterSwitcher("0x1".into()))
        );
        assert!(ext.surfaces().is_empty());
        assert_eq!(Arc::strong_count(&pixels), 1);
        assert_eq!(ext.previews.capacity(), 0);
    }

    #[test]
    fn scope_filter_escape_cancel_and_close_selected() {
        let mut state = AppState::new(Config::default());
        state.capabilities.window_close = true;
        state.active_workspace_id = 1;
        state.windows = vec![
            win("0x1", "foot", "One", 1, "DP-1"),
            win("0x2", "firefox", "Two", 2, "DP-1"),
        ];
        state.window_mru = vec!["0x2".into(), "0x1".into()];

        let mut ext = SwitcherExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("switcher-open", &["scope=workspace".into()], &mut ctx);
            assert_eq!(ext.surfaces()[0].hit_targets.len(), 2); // close + item for single ws=1 win
        }

        // Escape closes without focusing
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_ID.into(),
                    key: kaze_core::KeyEvent {
                        keysym: KEY_ESCAPE,
                        utf8: None,
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
            assert!(ctx.actions.is_empty());
            assert!(ext.surfaces().is_empty());
        }
    }
}
