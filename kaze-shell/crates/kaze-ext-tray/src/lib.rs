#![deny(clippy::unwrap_used)]

use kaze_core::{
    system_icon_kind, AppState, DirtyFlags, IpcResult, KazeExtension, ShellAction, ShellContext,
    SurfaceSpec, SystemEvent, TrayMenuEntry, TrayMenuState, TrayMenuToggle,
};
use kaze_ui::menu::{
    build_menu_surface, visible_row_cap, MenuAnchor, MenuBarAlign, MenuBuildParams, MenuEntry,
    MenuNavState, MenuOutcome, MenuToggle,
};

const SURFACE_ID: &str = "tray:menu";
const NAMESPACE: &str = "kaze-tray-menu";

pub struct TrayExtension {
    menu: Option<TrayMenuState>,
    cached_spec: Option<SurfaceSpec>,
    nav: MenuNavState,
    submenu_stack: Vec<i32>,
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
            nav: MenuNavState::default(),
            submenu_stack: Vec::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    fn close(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if self.menu.take().is_some() {
            self.cached_spec = None;
            self.nav.reset();
            self.submenu_stack.clear();
            ctx.push_action(ShellAction::TrayMenuVisibility(false));
            DirtyFlags::TRAY | DirtyFlags::LAYOUT
        } else {
            DirtyFlags::NONE
        }
    }

    fn active_entries(&self) -> Option<(Option<String>, Vec<MenuEntry>)> {
        let menu = self.menu.as_ref()?;
        let (title, slice) = resolve_level(menu, &self.submenu_stack);
        Some((title.map(str::to_string), to_menu_entries(slice)))
    }

    fn rebuild(&mut self, state: &AppState) {
        let Some(menu) = self.menu.as_ref() else {
            self.cached_spec = None;
            return;
        };
        let (title, slice) = resolve_level(menu, &self.submenu_stack);
        let entries = to_menu_entries(slice);
        let output_height = active_output_height(state);
        self.cached_spec = Some(build_menu_surface(
            state,
            MenuBuildParams {
                id: SURFACE_ID,
                namespace: NAMESPACE,
                output_name: None,
                output_height,
                entries: &entries,
                header_back: title,
                nav: &self.nav,
                anchor: MenuAnchor::Bar {
                    bar: state.primary_bar_edge(),
                    align: MenuBarAlign::End,
                },
            },
        ));
    }

    fn apply_outcome(&mut self, outcome: MenuOutcome, ctx: &mut ShellContext) -> DirtyFlags {
        match outcome {
            MenuOutcome::Ignored => DirtyFlags::NONE,
            MenuOutcome::Redraw => {
                self.rebuild(ctx.state);
                DirtyFlags::TRAY
            }
            MenuOutcome::Close => self.close(ctx),
            MenuOutcome::Back => {
                let prev = self.submenu_stack.pop();
                self.nav.reset();
                if let Some(id) = prev {
                    self.nav.focused = Some(format!("tray:menu-item:{id}"));
                }
                self.rebuild(ctx.state);
                DirtyFlags::TRAY | DirtyFlags::LAYOUT
            }
            MenuOutcome::OpenSubmenu(target_id) => {
                let Some(item_id) = parse_item_id(&target_id) else {
                    return DirtyFlags::NONE;
                };
                let Some(menu) = self.menu.as_ref() else {
                    return DirtyFlags::NONE;
                };
                let (_, slice) = resolve_level(menu, &self.submenu_stack);
                if slice
                    .iter()
                    .any(|it| it.id == item_id && it.enabled && !it.children.is_empty())
                {
                    self.submenu_stack.push(item_id);
                    self.nav.reset();
                    self.rebuild(ctx.state);
                    DirtyFlags::TRAY | DirtyFlags::LAYOUT
                } else {
                    DirtyFlags::NONE
                }
            }
            MenuOutcome::Activate(target_id) => {
                let Some(item_id) = parse_item_id(&target_id) else {
                    return DirtyFlags::NONE;
                };
                let Some(menu) = self.menu.as_ref() else {
                    return DirtyFlags::NONE;
                };
                let (_, slice) = resolve_level(menu, &self.submenu_stack);
                let valid = slice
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
                DirtyFlags::NONE
            }
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<String> {
        self.cached_spec
            .as_ref()?
            .hit_targets
            .iter()
            .find(|hit| hit.rect.contains(x, y))
            .map(|hit| hit.id.clone())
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
                self.nav.reset();
                self.submenu_stack.clear();
                self.rebuild(ctx.state);
                DirtyFlags::TRAY | DirtyFlags::LAYOUT
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SURFACE_ID =>
            {
                let hit = self.hit_at(*x, *y);
                if self.nav.hover_at(hit.as_deref()) {
                    self.rebuild(ctx.state);
                    DirtyFlags::TRAY
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerLeave { surface_id } if surface_id == SURFACE_ID => {
                if self.nav.clear_hover() {
                    self.rebuild(ctx.state);
                    DirtyFlags::TRAY
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerScroll {
                surface_id,
                delta_y,
                ..
            } if surface_id == SURFACE_ID => {
                let Some((title, entries)) = self.active_entries() else {
                    return DirtyFlags::NONE;
                };
                let output_height = active_output_height(ctx.state);
                let cap =
                    visible_row_cap(ctx.state.design.as_ref(), output_height, title.is_some());
                if self.nav.scroll_by(*delta_y, &entries, cap) {
                    self.rebuild(ctx.state);
                    DirtyFlags::TRAY
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => {
                let Some((title, entries)) = self.active_entries() else {
                    return DirtyFlags::NONE;
                };
                let outcome = self
                    .nav
                    .handle_click(target_id, *button, &entries, title.is_some());
                self.apply_outcome(outcome, ctx)
            }
            SystemEvent::KeyInput { surface_id, key } if surface_id == SURFACE_ID => {
                let Some((title, entries)) = self.active_entries() else {
                    return DirtyFlags::NONE;
                };
                let output_height = active_output_height(ctx.state);
                let cap =
                    visible_row_cap(ctx.state.design.as_ref(), output_height, title.is_some());
                let outcome = self.nav.handle_key(key, &entries, title.is_some(), cap);
                self.apply_outcome(outcome, ctx)
            }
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
            SystemEvent::LockWorkerCommitted | SystemEvent::SessionLockRequested => self.close(ctx),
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

fn active_output_height(state: &AppState) -> u32 {
    if let Some(mon) = state.focused_monitor.as_deref() {
        if let Some(out) = state.outputs.get(mon) {
            return out.height.max(0) as u32;
        }
    }
    state
        .outputs
        .values()
        .next()
        .map(|o| o.height.max(0) as u32)
        .unwrap_or(1080)
}

fn parse_item_id(target_id: &str) -> Option<i32> {
    target_id
        .strip_prefix("tray:menu-item:")?
        .parse::<i32>()
        .ok()
}

fn resolve_level<'a>(
    menu: &'a TrayMenuState,
    stack: &[i32],
) -> (Option<&'a str>, &'a [TrayMenuEntry]) {
    let mut title = None;
    let mut slice = menu.items.as_slice();
    for &id in stack {
        let Some(next) = slice
            .iter()
            .find(|item| item.id == id && !item.children.is_empty())
        else {
            break;
        };
        title = Some(next.label.as_str());
        slice = next.children.as_slice();
    }
    (title, slice)
}

fn to_menu_entries(items: &[TrayMenuEntry]) -> Vec<MenuEntry> {
    items
        .iter()
        .map(|item| {
            if item.separator {
                return MenuEntry::Separator;
            }
            let toggle = match item.toggle_type {
                TrayMenuToggle::Check => MenuToggle::Check(item.toggle_state == 1),
                TrayMenuToggle::Radio => MenuToggle::Radio(item.toggle_state == 1),
                TrayMenuToggle::None => {
                    if item.toggle_state == 1 {
                        MenuToggle::Check(true)
                    } else {
                        MenuToggle::None
                    }
                }
            };
            let icon = (!item.icon_name.is_empty())
                .then(|| system_icon_kind(&item.icon_name))
                .flatten();
            MenuEntry::Action {
                id: format!("tray:menu-item:{}", item.id),
                label: item.label.clone(),
                icon,
                shortcut: item.shortcut.clone(),
                toggle,
                danger: false,
                enabled: item.enabled,
                has_submenu: !item.children.is_empty(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::design::{ComponentId, EDGE_MARGIN, POPOVER_GAP};
    use kaze_core::{Anchor, Config, KeyEvent, KeyModifiers, LayoutPreset, PointerButton};
    use kaze_ui::menu::BACK_TARGET_ID;

    fn key(keysym: u32) -> KeyEvent {
        KeyEvent {
            keysym,
            utf8: None,
            modifiers: KeyModifiers::default(),
            pressed: true,
        }
    }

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
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 2,
                    label: String::new(),
                    enabled: false,
                    separator: true,
                    toggle_state: -1,
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 3,
                    label: "Quit".into(),
                    enabled: true,
                    separator: false,
                    toggle_state: -1,
                    ..TrayMenuEntry::default()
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

    #[test]
    fn submenu_drill_down_and_back_reuse_single_surface() {
        let mut state = AppState::new(Config::default());
        let mut ext = TrayExtension::new();
        let menu = TrayMenuState {
            service: ":1.55".into(),
            menu_path: "/MenuBar".into(),
            items: vec![
                TrayMenuEntry {
                    id: 10,
                    label: "Profile".into(),
                    enabled: true,
                    children: vec![
                        TrayMenuEntry {
                            id: 11,
                            label: "Balanced".into(),
                            enabled: true,
                            toggle_type: TrayMenuToggle::Radio,
                            toggle_state: 1,
                            ..TrayMenuEntry::default()
                        },
                        TrayMenuEntry {
                            id: 12,
                            label: "Performance".into(),
                            enabled: true,
                            toggle_type: TrayMenuToggle::Radio,
                            toggle_state: 0,
                            ..TrayMenuEntry::default()
                        },
                    ],
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 20,
                    label: "Quit".into(),
                    enabled: true,
                    icon_name: "application-exit".into(),
                    shortcut: Some("Ctrl+Q".into()),
                    ..TrayMenuEntry::default()
                },
            ],
        };

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::TrayMenuLoaded(menu), &mut ctx);
        }
        assert_eq!(ext.surfaces().len(), 1);
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_ID.into(),
                    key: key(0xff54),
                },
                &mut ctx,
            );
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_ID.into(),
                    key: key(0xff53),
                },
                &mut ctx,
            );
            assert!(ctx.actions.is_empty());
        }
        let sub_specs = ext.surfaces();
        assert_eq!(sub_specs.len(), 1);
        assert!(sub_specs[0]
            .hit_targets
            .iter()
            .any(|h| h.id == BACK_TARGET_ID));
        assert!(sub_specs[0]
            .hit_targets
            .iter()
            .any(|h| h.id == "tray:menu-item:12"));

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_ID.into(),
                    key: key(0xff51),
                },
                &mut ctx,
            );
        }
        let back_specs = ext.surfaces();
        assert_eq!(back_specs.len(), 1);
        assert!(!back_specs[0]
            .hit_targets
            .iter()
            .any(|h| h.id == BACK_TARGET_ID));

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "tray:menu-item:10".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "tray:menu-item:12".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert_eq!(
                ctx.actions,
                [
                    ShellAction::TrayMenuClick {
                        service: ":1.55".into(),
                        menu_path: "/MenuBar".into(),
                        item_id: 12,
                    },
                    ShellAction::TrayMenuVisibility(false),
                ]
            );
        }
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn tray_menu_margin_stays_close_to_bar_on_all_presets() {
        let menu = TrayMenuState {
            service: ":1.99".into(),
            menu_path: "/MenuBar".into(),
            items: vec![TrayMenuEntry {
                id: 1,
                label: "Open".into(),
                enabled: true,
                separator: false,
                toggle_state: -1,
                ..TrayMenuEntry::default()
            }],
        };
        for (preset, expected_anchor, expected_perp) in [
            (
                LayoutPreset::Island,
                Anchor::TOP | Anchor::RIGHT,
                POPOVER_GAP,
            ),
            (
                LayoutPreset::Zentui,
                Anchor::BOTTOM | Anchor::LEFT,
                POPOVER_GAP,
            ),
            (
                LayoutPreset::Swiss,
                Anchor::TOP | Anchor::RIGHT,
                POPOVER_GAP,
            ),
            (
                LayoutPreset::Ghost,
                Anchor::TOP | Anchor::RIGHT,
                EDGE_MARGIN,
            ),
        ] {
            let mut cfg = Config::default();
            cfg.layout.preset = preset;
            let mut state = AppState::new(cfg);
            let mut ext = TrayExtension::new();
            ext.on_event(
                &SystemEvent::TrayMenuLoaded(menu.clone()),
                &mut ShellContext::new(&mut state),
            );
            let spec = &ext.surfaces()[0];
            assert_eq!(spec.exclusive_zone, 0);
            assert_eq!(spec.anchor, expected_anchor);
            let perp = if expected_anchor.contains(Anchor::LEFT) {
                spec.margin.left
            } else {
                spec.margin.top
            };
            assert_eq!(perp, expected_perp);
            assert!(perp <= 12);
            assert_eq!(
                spec.corner_radius,
                state
                    .design
                    .components
                    .metrics(ComponentId::ContextMenu)
                    .radius
                    .0
            );
        }
    }
}
