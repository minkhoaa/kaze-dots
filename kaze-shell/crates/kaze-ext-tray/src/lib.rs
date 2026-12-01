#![deny(clippy::unwrap_used)]

use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ComponentId, ControlState,
    ElevationLevel, ForegroundRole, IconSize, TypeRole, MARK_CONTRAST, TEXT_CONTRAST,
};
use kaze_core::{
    Anchor, AppState, Color, DirtyFlags, EdgeInsets, IconKind, IpcResult, KazeExtension, KeyEvent,
    KeyboardMode, Layer, LayoutPreset, PointerButton, Rect, ShellAction, ShellContext, SurfaceSpec,
    SystemEvent, TextAlign, TrayMenuState,
};
use kaze_ui::primitives::{
    draw_hairline, draw_icon, draw_list_row, draw_surface_frame, draw_text, Content, Control,
};

const SURFACE_ID: &str = "tray:menu";
const NAMESPACE: &str = "kaze-tray-menu";
const KEY_ESCAPE: u32 = 0xff1b;

/// Transient System Tray DBusMenu popup extension (`kaze-tray-menu`).
///
/// Opens strictly on demand when `SystemEvent::TrayMenuLoaded` arrives (right-click on an SNI
/// tray icon in the bar), dispatches `ShellAction::TrayMenuClick` on selection, and immediately
/// drops its Wayland layer surface & SHM `SlotPool` on close.
pub struct TrayExtension {
    menu: Option<TrayMenuState>,
    cached_spec: Option<SurfaceSpec>,
    hovered_item: Option<String>,
}

impl Default for TrayExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl TrayExtension {
    pub fn new() -> Self {
        Self {
            menu: None,
            cached_spec: None,
            hovered_item: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    fn close(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if self.menu.take().is_some() {
            self.cached_spec = None;
            self.hovered_item = None;
            ctx.push_action(ShellAction::TrayMenuVisibility(false));
            DirtyFlags::TRAY | DirtyFlags::LAYOUT
        } else {
            DirtyFlags::NONE
        }
    }

    fn rebuild(&mut self, state: &AppState) {
        self.cached_spec = self
            .menu
            .as_ref()
            .map(|m| build_tray_menu_surface(state, m, self.hovered_item.as_deref()));
    }

    fn set_hover(&mut self, state: &AppState, at: Option<(f32, f32)>) -> DirtyFlags {
        let next = at.and_then(|(x, y)| {
            self.cached_spec
                .as_ref()?
                .hit_targets
                .iter()
                .find(|hit| hit.rect.contains(x, y))
                .map(|hit| hit.id.as_str())
        });
        if next == self.hovered_item.as_deref() {
            return DirtyFlags::NONE;
        }
        self.hovered_item = next.map(str::to_owned);
        self.rebuild(state);
        DirtyFlags::TRAY
    }
}

impl KazeExtension for TrayExtension {
    fn id(&self) -> &'static str {
        "tray"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {}

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::TrayMenuLoaded(menu) => {
                if menu.items.is_empty() {
                    return self.close(ctx);
                }
                if self.menu.replace(menu.clone()).is_none() {
                    ctx.push_action(ShellAction::TrayMenuVisibility(true));
                }
                self.hovered_item = None;
                self.rebuild(ctx.state);
                DirtyFlags::TRAY | DirtyFlags::LAYOUT
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SURFACE_ID =>
            {
                self.set_hover(ctx.state, Some((*x, *y)))
            }
            SystemEvent::PointerLeave { surface_id } if surface_id == SURFACE_ID => {
                self.set_hover(ctx.state, None)
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => {
                if *button == PointerButton::Right {
                    return self.close(ctx);
                }
                if *button == PointerButton::Left {
                    if let Some(id_str) = target_id.strip_prefix("tray:menu-item:") {
                        if let Ok(item_id) = id_str.parse::<i32>() {
                            if let Some(ref menu) = self.menu {
                                let valid = menu
                                    .items
                                    .iter()
                                    .any(|it| it.id == item_id && it.enabled && !it.separator);
                                if valid {
                                    ctx.push_action(ShellAction::TrayMenuClick {
                                        service: menu.service.clone(),
                                        menu_path: menu.menu_path.clone(),
                                        item_id,
                                    });
                                    return self.close(ctx);
                                }
                            }
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::KeyInput {
                surface_id,
                key:
                    KeyEvent {
                        keysym: KEY_ESCAPE,
                        pressed: true,
                        ..
                    },
            } if surface_id == SURFACE_ID => self.close(ctx),
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == SURFACE_ID =>
            {
                self.close(ctx)
            }
            SystemEvent::TrayItemsChanged(items)
                if self.menu.as_ref().is_some_and(|menu| {
                    !items.iter().any(|item| {
                        item.service == menu.service && item.menu_path == menu.menu_path
                    })
                }) =>
            {
                self.close(ctx)
            }
            SystemEvent::LockWorkerCommitted => self.close(ctx),
            SystemEvent::ConfigReloaded
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::LayoutPresetChanged(_) => {
                if self.menu.is_some() {
                    self.rebuild(ctx.state);
                    DirtyFlags::TRAY
                } else {
                    DirtyFlags::NONE
                }
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "tray-menu-close" => {
                let dirty = self.close(ctx);
                IpcResult::Handled {
                    ok: true,
                    message: "closed".into(),
                    dirty,
                }
            }
            "tray-list" => {
                let list: Vec<String> = ctx
                    .state
                    .tray_items
                    .iter()
                    .map(|i| format!("{}\t{}\t{}", i.id, i.service, i.menu_path))
                    .collect();
                IpcResult::Handled {
                    ok: true,
                    message: list.join("\n"),
                    dirty: DirtyFlags::NONE,
                }
            }
            "tray-open-menu" => {
                let target = args.first().map(String::as_str);
                let found =
                    match target {
                        Some(query) => ctx.state.tray_items.iter().find(|i| {
                            (i.id == query || i.service == query) && !i.menu_path.is_empty()
                        }),
                        None => ctx
                            .state
                            .tray_items
                            .iter()
                            .find(|i| !i.menu_path.is_empty()),
                    }
                    .map(|it| (it.id.clone(), it.service.clone(), it.menu_path.clone()));
                if let Some((id, service, menu_path)) = found {
                    ctx.push_action(ShellAction::TrayOpenMenu { service, menu_path });
                    IpcResult::Handled {
                        ok: true,
                        message: format!("requested menu for {id}"),
                        dirty: DirtyFlags::NONE,
                    }
                } else {
                    IpcResult::Handled {
                        ok: false,
                        message: "no tray item with dbusmenu".into(),
                        dirty: DirtyFlags::NONE,
                    }
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.clone().into_iter().collect()
    }
}

fn build_tray_menu_surface(
    state: &AppState,
    menu: &TrayMenuState,
    hovered_item: Option<&str>,
) -> SurfaceSpec {
    let tokens = &state.design;
    let menu_metrics = tokens.components.metrics(ComponentId::ContextMenu);
    let row_height = tokens.geometry.row_height.0;
    let spacing = tokens.geometry.item_gap.0;
    let width = menu
        .items
        .iter()
        .take(18)
        .map(|item| item.label.chars().count())
        .max()
        .map_or(menu_metrics.min_width.0, |len| {
            let label = tokens.typography.style(TypeRole::LabelMd);
            let check = tokens.icons.style(IconSize::Px12).slot.0;
            len.min(32) as f32 * label.size_px.0 * 0.6 * state.effective_font_scale
                + check
                + spacing * 2.0
                + menu_metrics.pad_x.0 * 4.0
        })
        .clamp(menu_metrics.min_width.0, 360.0);
    let mut commands = Vec::with_capacity(menu.items.len() * 3 + 1);
    let mut hit_targets = Vec::with_capacity(menu.items.len());
    let mut y = menu_metrics.pad_y.0;
    let mut has_item = false;

    for item in menu.items.iter().take(18) {
        if item.separator {
            if has_item {
                y -= spacing;
            }
            draw_hairline(
                &mut commands,
                Rect::new(
                    menu_metrics.pad_x.0,
                    y + spacing,
                    width - menu_metrics.pad_x.0 * 2.0,
                    0.0,
                ),
                false,
                tokens.color(ColorRole::Border(BorderRole::Divider)),
            );
            y += spacing * 2.0;
            has_item = false;
            continue;
        }
        let rect = Rect::new(
            menu_metrics.pad_x.0,
            y,
            width - menu_metrics.pad_x.0 * 2.0,
            row_height,
        );
        let id = format!("tray:menu-item:{}", item.id);
        let control = ControlState {
            hovered: hovered_item == Some(id.as_str()),
            selected: item.toggle_state == 1,
            disabled: !item.enabled,
            ..ControlState::default()
        };
        let layout = draw_list_row(
            &mut commands,
            tokens,
            Control::new(rect, BackgroundRole::Popover).with_state(control),
            Content::default(),
        );
        if let Some(hit) = layout.hit_target(id) {
            hit_targets.push(hit);
        }
        let fill = tokens.tonal_background(BackgroundRole::Popover, control, AccentRole::Accent);
        let role = ColorRole::Foreground(if item.enabled {
            ForegroundRole::Primary
        } else {
            ForegroundRole::Disabled
        });
        let ink = if item.enabled {
            tokens.foreground_for(role, fill, TEXT_CONTRAST)
        } else {
            tokens.color(role)
        };
        let mut label_rect = layout.content;
        if item.toggle_state == 1 {
            let side = tokens.icons.style(IconSize::Px12).slot.0;
            let check = Rect::new(
                label_rect.x,
                label_rect.y + (label_rect.h - side) * 0.5,
                side,
                side,
            );
            draw_icon(
                &mut commands,
                check,
                IconKind::Check,
                if item.enabled {
                    tokens.foreground_for(
                        ColorRole::Accent(AccentRole::Accent, AccentPart::Mark),
                        fill,
                        MARK_CONTRAST,
                    )
                } else {
                    ink
                },
                false,
                None,
            );
            label_rect.x += side + spacing;
            label_rect.w -= side + spacing;
        }
        draw_text(
            &mut commands,
            tokens,
            label_rect,
            &item.label,
            ink,
            TypeRole::LabelMd,
            TextAlign::Left,
            1,
        );
        y += row_height + spacing;
        has_item = true;
    }
    if has_item {
        y -= spacing;
    }
    y += menu_metrics.pad_y.0;

    let (anchor, margin) = match state.layout_preset {
        LayoutPreset::Omarchy => (
            Anchor::BOTTOM | Anchor::LEFT,
            EdgeInsets {
                bottom: 12,
                left: (state.config.bar.thickness as i32) + state.config.bar.margin_edge + 10,
                ..EdgeInsets::default()
            },
        ),
        LayoutPreset::Island | LayoutPreset::Swiss | LayoutPreset::Ghost => (
            Anchor::TOP | Anchor::RIGHT,
            EdgeInsets {
                top: 48,
                right: 12,
                ..EdgeInsets::default()
            },
        ),
    };

    let mut spec = SurfaceSpec {
        id: SURFACE_ID.to_string(),
        namespace: NAMESPACE.to_string(),
        output: None,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::Exclusive,
        anchor,
        exclusive_zone: 0,
        width: width.ceil() as u32,
        height: y.max(menu_metrics.height.0).ceil() as u32,
        margin,
        corner_radius: menu_metrics.radius.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets,
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: true,
    };
    draw_surface_frame(&mut spec, tokens, ElevationLevel::Level2);
    spec
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Config, TrayMenuEntry};

    #[test]
    fn opens_on_menu_loaded_dispatches_click_and_frees_surface() {
        let mut state = AppState::new(Config::default());
        let mut ext = TrayExtension::new();
        assert!(ext.surfaces().is_empty());

        let menu = TrayMenuState {
            service: ":1.99".into(),
            menu_path: "/MenuBar".into(),
            items: vec![
                TrayMenuEntry {
                    id: 1,
                    label: "Open App".into(),
                    enabled: true,
                    separator: false,
                    toggle_state: -1,
                },
                TrayMenuEntry {
                    id: 2,
                    label: String::new(),
                    enabled: false,
                    separator: true,
                    toggle_state: -1,
                },
                TrayMenuEntry {
                    id: 3,
                    label: "Quit".into(),
                    enabled: true,
                    separator: false,
                    toggle_state: -1,
                },
            ],
        };

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::TrayMenuLoaded(menu.clone()), &mut ctx);
            assert_eq!(ctx.actions, [ShellAction::TrayMenuVisibility(true)]);
        }
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].namespace, "kaze-tray-menu");
        assert_eq!(specs[0].hit_targets.len(), 2);

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "tray:menu-item:3".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert_eq!(
                ctx.actions,
                [
                    ShellAction::TrayMenuClick {
                        service: ":1.99".into(),
                        menu_path: "/MenuBar".into(),
                        item_id: 3,
                    },
                    ShellAction::TrayMenuVisibility(false),
                ]
            );
        }
        assert!(ext.surfaces().is_empty());

        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(&SystemEvent::TrayMenuLoaded(menu), &mut ctx);
        ctx.actions.clear();
        ext.on_event(&SystemEvent::TrayItemsChanged(Vec::new()), &mut ctx);
        assert!(ext.surfaces().is_empty());
        assert_eq!(ctx.actions, [ShellAction::TrayMenuVisibility(false)]);
    }
}
