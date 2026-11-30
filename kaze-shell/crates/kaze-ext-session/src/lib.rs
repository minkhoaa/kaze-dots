#![deny(clippy::unwrap_used)]

use kaze_core::{
    t, Anchor, AppState, DirtyFlags, EdgeInsets, HitTarget, I18nKey, IconKind, IpcResult,
    KazeExtension, KeyEvent, KeyboardMode, Layer, PaintCmd, PointerButton, Rect, ShellAction,
    ShellContext, SurfaceSpec, SystemEvent, TextAlign,
};

const SURFACE_ID: &str = "session:main";
const NAMESPACE: &str = "kaze-session-menu";
const POWER_REFRESH_TIMER: &str = "session:refresh-power";

const KEY_ESCAPE: u32 = 0xff1b;
const KEY_RETURN: u32 = 0xff0d;
const KEY_KP_ENTER: u32 = 0xff8d;
const KEY_UP: u32 = 0xff52;
const KEY_DOWN: u32 = 0xff54;
const KEY_LEFT: u32 = 0xff51;
const KEY_RIGHT: u32 = 0xff53;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionActionKind {
    Lock,
    Suspend,
    Hibernate,
    Logout,
    Reboot,
    RebootUefi,
    Shutdown,
}

impl SessionActionKind {
    const ALL: &'static [Self] = &[
        Self::Lock,
        Self::Suspend,
        Self::Hibernate,
        Self::Logout,
        Self::Reboot,
        Self::RebootUefi,
        Self::Shutdown,
    ];

    pub fn shortcut_char(self) -> char {
        match self {
            Self::Lock => 'l',
            Self::Suspend => 's',
            Self::Hibernate => 'h',
            Self::Logout => 'e',
            Self::Reboot => 'r',
            Self::RebootUefi => 'u',
            Self::Shutdown => 'p',
        }
    }

    pub fn label(self, loc: kaze_core::Locale) -> &'static str {
        match self {
            Self::Lock => t(loc, I18nKey::PowerLock),
            Self::Suspend => t(loc, I18nKey::PowerSuspend),
            Self::Hibernate => t(loc, I18nKey::PowerHibernate),
            Self::Logout => t(loc, I18nKey::PowerLogout),
            Self::Reboot => t(loc, I18nKey::PowerReboot),
            Self::RebootUefi => t(loc, I18nKey::PowerRebootUefi),
            Self::Shutdown => t(loc, I18nKey::PowerShutdown),
        }
    }

    pub fn is_supported(self, state: &AppState) -> bool {
        let caps = &state.power_capabilities;
        match self {
            Self::Lock => true,
            Self::Logout => caps.uwsm_active || state.capabilities.session_exit,
            Self::Suspend => caps.can_suspend,
            Self::Hibernate => caps.can_hibernate,
            Self::Reboot => caps.can_reboot,
            Self::RebootUefi => caps.can_reboot_to_uefi,
            Self::Shutdown => caps.can_poweroff,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Lock => "lock",
            Self::Suspend => "suspend",
            Self::Hibernate => "hibernate",
            Self::Logout => "logout",
            Self::Reboot => "reboot",
            Self::RebootUefi => "reboot-uefi",
            Self::Shutdown => "poweroff",
        }
    }

    pub fn icon_kind(self) -> IconKind {
        match self {
            Self::Lock => IconKind::Lock,
            Self::Suspend => IconKind::Suspend,
            Self::Hibernate => IconKind::Hibernate,
            Self::Logout => IconKind::Logout,
            Self::Reboot => IconKind::Reboot,
            Self::RebootUefi => IconKind::Uefi,
            Self::Shutdown => IconKind::PowerOff,
        }
    }
}

pub struct SessionMenuExtension {
    open: bool,
    selected: SessionActionKind,
    pending_confirm: Option<SessionActionKind>,
    cached_spec: Option<SurfaceSpec>,
}

impl Default for SessionMenuExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionMenuExtension {
    pub fn new() -> Self {
        Self {
            open: false,
            selected: SessionActionKind::Lock,
            pending_confirm: None,
            cached_spec: None,
        }
    }

    pub fn visible_actions(state: &AppState) -> Vec<SessionActionKind> {
        SessionActionKind::ALL
            .iter()
            .copied()
            .filter(|a| a.is_supported(state))
            .collect()
    }

    fn open_menu(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        self.open = true;
        self.selected = SessionActionKind::Lock;
        self.pending_confirm = None;
        self.refresh_power(ctx);
        self.rebuild(ctx.state);
        DirtyFlags::SESSION | DirtyFlags::LAYOUT
    }

    fn close_menu(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if !self.open {
            return DirtyFlags::NONE;
        }
        self.open = false;
        self.pending_confirm = None;
        self.cached_spec = None;
        ctx.push_action(ShellAction::CancelTimer {
            id: POWER_REFRESH_TIMER.into(),
        });
        DirtyFlags::SESSION | DirtyFlags::LAYOUT
    }

    fn refresh_power(&self, ctx: &mut ShellContext) {
        ctx.push_action(ShellAction::RefreshPowerCapabilities);
        ctx.push_action(ShellAction::ScheduleTimer {
            id: POWER_REFRESH_TIMER.into(),
            after_ms: 1000,
        });
    }

    fn trigger_action(&mut self, action: SessionActionKind, ctx: &mut ShellContext) -> DirtyFlags {
        self.selected = action;
        if ctx.state.config.session.confirm
            && action != SessionActionKind::Lock
            && self.pending_confirm != Some(action)
        {
            self.pending_confirm = Some(action);
            self.rebuild(ctx.state);
            return DirtyFlags::SESSION;
        }

        self.close_menu(ctx);
        match action {
            SessionActionKind::Lock => ctx.push_action(ShellAction::LockSession),
            SessionActionKind::Suspend => {
                ctx.push_action(ShellAction::RunHook {
                    event: "suspending".into(),
                    old: None,
                    new: None,
                    value: None,
                });
                ctx.push_action(ShellAction::SystemPower("suspend".into()));
            }
            SessionActionKind::Hibernate => {
                ctx.push_action(ShellAction::RunHook {
                    event: "suspending".into(),
                    old: None,
                    new: None,
                    value: None,
                });
                ctx.push_action(ShellAction::SystemPower("hibernate".into()));
            }
            SessionActionKind::Logout => {
                ctx.push_action(ShellAction::RunHook {
                    event: "stopping".into(),
                    old: None,
                    new: None,
                    value: None,
                });
                if ctx.state.power_capabilities.uwsm_active {
                    ctx.push_action(ShellAction::SpawnCommand {
                        program: "uwsm".into(),
                        args: vec!["stop".into()],
                    });
                } else {
                    ctx.push_action(ShellAction::Wm(kaze_core::compositor::WmAction::Exit));
                }
            }
            SessionActionKind::Reboot => {
                ctx.push_action(ShellAction::RunHook {
                    event: "rebooting".into(),
                    old: None,
                    new: None,
                    value: None,
                });
                ctx.push_action(ShellAction::SystemPower("reboot".into()));
            }
            SessionActionKind::RebootUefi => {
                ctx.push_action(ShellAction::RunHook {
                    event: "rebooting".into(),
                    old: None,
                    new: None,
                    value: None,
                });
                ctx.push_action(ShellAction::SystemPower("reboot-uefi".into()));
            }
            SessionActionKind::Shutdown => {
                ctx.push_action(ShellAction::RunHook {
                    event: "stopping".into(),
                    old: None,
                    new: None,
                    value: None,
                });
                ctx.push_action(ShellAction::SystemPower("poweroff".into()));
            }
        }
        DirtyFlags::SESSION | DirtyFlags::LAYOUT
    }

    fn handle_key(&mut self, key: &KeyEvent, ctx: &mut ShellContext) -> DirtyFlags {
        if !self.open || !key.pressed {
            return DirtyFlags::NONE;
        }
        let actions = Self::visible_actions(ctx.state);
        let index = actions
            .iter()
            .position(|&a| a == self.selected)
            .unwrap_or(0);
        if key.keysym == KEY_ESCAPE {
            return self.close_menu(ctx);
        }
        if matches!(key.keysym, KEY_RETURN | KEY_KP_ENTER) {
            return self.trigger_action(actions[index], ctx);
        }
        let step = match key.keysym {
            KEY_DOWN | KEY_RIGHT => Some(1),
            KEY_UP | KEY_LEFT => Some(actions.len() - 1),
            _ => None,
        };
        if let Some(step) = step {
            self.selected = actions[(index + step) % actions.len()];
            self.pending_confirm = None;
            self.rebuild(ctx.state);
            return DirtyFlags::SESSION;
        }
        if let Some(ch) = key.utf8.as_deref().and_then(|s| s.chars().next()) {
            if let Some(act) = actions
                .into_iter()
                .find(|a| a.shortcut_char() == ch.to_ascii_lowercase())
            {
                return self.trigger_action(act, ctx);
            }
        }
        DirtyFlags::NONE
    }

    fn rebuild(&mut self, state: &AppState) {
        if !self.open {
            self.cached_spec = None;
            return;
        }
        self.cached_spec = Some(build_session_surface(
            state,
            self.selected,
            self.pending_confirm,
        ));
    }
}

impl KazeExtension for SessionMenuExtension {
    fn id(&self) -> &'static str {
        "session"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {}

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::KeyInput { surface_id, key } if surface_id == SURFACE_ID => {
                self.handle_key(key, ctx)
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => {
                if *button == PointerButton::Right {
                    return self.close_menu(ctx);
                }
                if *button == PointerButton::Left {
                    if let Some(act_id) = target_id.strip_prefix("session:act:") {
                        if let Some(act) = Self::visible_actions(ctx.state)
                            .into_iter()
                            .find(|a| a.id() == act_id)
                        {
                            return self.trigger_action(act, ctx);
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == SURFACE_ID =>
            {
                self.close_menu(ctx)
            }
            SystemEvent::TimerFired { id } if self.open && id == POWER_REFRESH_TIMER => {
                self.refresh_power(ctx);
                DirtyFlags::NONE
            }
            SystemEvent::PowerCapabilitiesChanged(_) if self.open => {
                if !self.selected.is_supported(ctx.state) {
                    self.selected = SessionActionKind::Lock;
                }
                self.pending_confirm = self.pending_confirm.filter(|a| a.is_supported(ctx.state));
                self.rebuild(ctx.state);
                DirtyFlags::SESSION | DirtyFlags::LAYOUT
            }
            SystemEvent::LocaleChanged(_)
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::ConfigReloaded => {
                if self.open {
                    self.rebuild(ctx.state);
                    DirtyFlags::SESSION | DirtyFlags::THEME
                } else {
                    DirtyFlags::NONE
                }
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, _args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "session-menu-toggle" => {
                let dirty = if self.open {
                    self.close_menu(ctx)
                } else {
                    self.open_menu(ctx)
                };
                IpcResult::Handled {
                    ok: true,
                    message: if self.open { "opened" } else { "closed" }.into(),
                    dirty,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.iter().cloned().collect()
    }
}

fn build_session_surface(
    state: &AppState,
    selected: SessionActionKind,
    pending_confirm: Option<SessionActionKind>,
) -> SurfaceSpec {
    let actions = SessionMenuExtension::visible_actions(state);
    let colors = state.palette.for_mode(state.theme_mode);
    let loc = state.locale;
    let bar = &state.config.bar;

    let bg = colors.surface_color().with_opacity(
        state
            .layout_preset
            .overlay_bg_opacity(bar.background_opacity),
    );
    let primary = colors.primary_color();
    let error = colors.error_color();
    let on_surface = colors.on_surface_color();
    let muted = colors.on_surface_variant_color();
    let outline_variant = colors.outline_variant_color();
    let surface_container = colors.surface_container_color();
    let surface_variant = colors.surface_variant_color();

    let border_w = state.layout_preset.overlay_border_width();
    let radius = bar
        .corner_radius
        .max(state.layout_preset.overlay_corner_radius());
    let inner_r = 16.0;
    let count = actions.len().max(1);
    let pad = border_w + 16.0;
    let header_h = 34.0f32;
    let card_w = 112.0f32;
    let card_h = 112.0f32;
    let gap = 10.0f32;
    let footer_h = 30.0f32;
    let row_w = count as f32 * card_w + count.saturating_sub(1) as f32 * gap;
    let w = ((pad * 2.0 + row_w).ceil() as u32).max(260);
    let total_h = (border_w * 2.0 + header_h + card_h + footer_h + 16.0).ceil() as u32;
    let start_x = ((w as f32 - row_w) * 0.5).max(pad);
    let card_y = border_w + header_h + 4.0;

    let mut commands = Vec::with_capacity(count * 5 + 4);
    let mut hit_targets = Vec::with_capacity(count);

    commands.push(PaintCmd::RichText {
        rect: Rect::new(pad, border_w + 8.0, w as f32 - pad * 2.0, 22.0),
        text: t(loc, I18nKey::SessionMenuTitle).to_string(),
        color: primary,
        size: 13.0,
        bold: true,
        align: TextAlign::Center,
        max_lines: 1,
    });

    for (idx, act) in actions.iter().enumerate() {
        let cx = start_x + idx as f32 * (card_w + gap);
        let rect = Rect::new(cx, card_y, card_w, card_h);
        let is_confirm = pending_confirm == Some(*act);
        let is_sel = *act == selected;
        let is_danger = *act == SessionActionKind::Shutdown;

        commands.push(PaintCmd::RoundedRect {
            rect,
            radius: inner_r,
            fill: Some(if is_confirm {
                colors.error_container_color().blend_over(error, 0.12)
            } else if is_danger {
                colors.error_container_color()
            } else if is_sel {
                colors.primary_container_color()
            } else {
                surface_container
            }),
            stroke: if is_confirm {
                Some(error)
            } else if is_sel {
                Some(primary)
            } else if is_danger {
                Some(error.with_opacity(0.45))
            } else {
                Some(outline_variant)
            },
            stroke_width: if is_confirm || is_sel { 1.5 } else { 1.0 },
        });

        let shortcut_rect = Rect::new(cx + card_w - 28.0, card_y + 7.0, 21.0, 16.0);
        commands.push(PaintCmd::RoundedRect {
            rect: shortcut_rect,
            radius: if inner_r > 4.0 { 4.0 } else { 2.0 },
            fill: Some(bg.with_opacity(0.65)),
            stroke: Some(outline_variant.with_opacity(0.6)),
            stroke_width: 0.75,
        });
        commands.push(PaintCmd::Text {
            rect: shortcut_rect,
            text: format!("{}", act.shortcut_char().to_ascii_uppercase()),
            color: if is_danger || is_confirm {
                error
            } else if is_sel {
                primary
            } else {
                muted
            },
            size: 10.0,
            bold: true,
            align: TextAlign::Center,
        });

        let icon_color = if is_confirm || is_danger {
            error
        } else if is_sel {
            primary
        } else {
            on_surface
        };
        let badge = Rect::new(cx + (card_w - 28.0) * 0.5, card_y + 28.0, 28.0, 28.0);
        commands.push(PaintCmd::Circle {
            cx: badge.x + 14.0,
            cy: badge.y + 14.0,
            radius: 21.0,
            fill: surface_variant,
        });
        commands.push(kaze_core::ui::icon(
            badge,
            act.icon_kind(),
            icon_color,
            is_sel || is_danger,
        ));

        commands.push(PaintCmd::RichText {
            rect: Rect::new(cx + 6.0, card_y + 66.0, card_w - 12.0, 36.0),
            text: act.label(loc).to_string(),
            color: if is_confirm || is_danger {
                error
            } else {
                on_surface
            },
            size: 11.5,
            bold: is_sel || is_confirm || is_danger,
            align: TextAlign::Center,
            max_lines: 2,
        });

        hit_targets.push(HitTarget {
            rect,
            id: format!("session:act:{}", act.id()),
        });
    }

    let footer_y = card_y + card_h + 8.0;
    let footer_rect = Rect::new(pad, footer_y, w as f32 - pad * 2.0, 22.0);
    if let Some(pending) = pending_confirm {
        commands.push(PaintCmd::RoundedRect {
            rect: footer_rect,
            radius: if inner_r > 4.0 { 4.0 } else { 2.0 },
            fill: Some(error.with_opacity(0.16)),
            stroke: Some(error.with_opacity(0.55)),
            stroke_width: 1.0,
        });
        commands.push(PaintCmd::RichText {
            rect: Rect::new(
                footer_rect.x + 8.0,
                footer_y + 1.0,
                footer_rect.w - 16.0,
                20.0,
            ),
            text: format!(
                "{} — {} ([{}])",
                pending.label(loc),
                t(loc, I18nKey::ConfirmPrompt),
                pending.shortcut_char().to_ascii_uppercase()
            ),
            color: error,
            size: 11.5,
            bold: true,
            align: TextAlign::Center,
            max_lines: 1,
        });
    } else {
        commands.push(PaintCmd::RichText {
            rect: footer_rect,
            text: "L Lock · S Suspend · H Hibernate · E Logout · R Reboot · U UEFI · P Shutdown · Esc Close".to_string(),
            color: muted,
            size: 10.5,
            bold: false,
            align: TextAlign::Center,
            max_lines: 1,
        });
    }

    let mut spec = SurfaceSpec {
        id: SURFACE_ID.to_string(),
        namespace: NAMESPACE.to_string(),
        output: None,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::Exclusive,
        anchor: Anchor::empty(),
        exclusive_zone: 0,
        width: w,
        height: total_h,
        margin: EdgeInsets::default(),
        corner_radius: radius,
        background: bg,
        border_color: outline_variant,
        border_width: border_w,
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

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Config, KeyModifiers, PowerCapabilities};

    #[test]
    fn escape_closes_both_menu_steps_without_activating_poweroff() {
        let mut state = AppState::new(Config::default());
        state.power_capabilities.can_poweroff = true;
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = SessionMenuExtension::new();
        let key = |keysym, utf8| SystemEvent::KeyInput {
            surface_id: SURFACE_ID.into(),
            key: KeyEvent {
                keysym,
                utf8,
                modifiers: KeyModifiers::default(),
                pressed: true,
            },
        };
        for confirm in [false, true] {
            ext.on_ipc("session-menu-toggle", &[], &mut ctx);
            assert_eq!(
                ext.surfaces()[0].keyboard_interactivity,
                KeyboardMode::Exclusive
            );
            ctx.actions.clear();
            if confirm {
                // Shortcut and confirmation must not execute in a single keypress.
                ext.on_event(&key(u32::from('p'), Some("p".into())), &mut ctx);
                assert_eq!(ext.pending_confirm, Some(SessionActionKind::Shutdown));
            }
            ext.on_event(&key(KEY_ESCAPE, None), &mut ctx);
            assert!(ext.surfaces().is_empty());
            assert!(ext.pending_confirm.is_none());
            assert_eq!(
                ctx.actions,
                [ShellAction::CancelTimer {
                    id: POWER_REFRESH_TIMER.into()
                }]
            );
        }
    }

    #[test]
    fn hides_unsupported_hibernate_and_uefi_and_uses_uwsm_logout() {
        let mut state = AppState::new(Config::default());
        state.power_capabilities = PowerCapabilities {
            can_suspend: true,
            can_hibernate: false,
            can_reboot: true,
            can_poweroff: true,
            can_reboot_to_uefi: false,
            uwsm_active: true,
        };
        let visible = SessionMenuExtension::visible_actions(&state);
        assert!(!visible.contains(&SessionActionKind::Hibernate));
        assert!(!visible.contains(&SessionActionKind::RebootUefi));
        assert!(visible.contains(&SessionActionKind::Logout));

        let mut ext = SessionMenuExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc("session-menu-toggle", &[], &mut ctx);
        assert_eq!(ext.surfaces().len(), 1);
        let initial = ext.surfaces().pop().expect("initial power menu");
        assert!(initial.width > initial.height);
        ctx.actions.clear();

        // Two-step confirmation for Logout ('e' -> armed, 'e' -> executes `uwsm stop`)
        let key_e = SystemEvent::KeyInput {
            surface_id: SURFACE_ID.into(),
            key: KeyEvent {
                keysym: b'e' as u32,
                utf8: Some("e".into()),
                modifiers: KeyModifiers::default(),
                pressed: true,
            },
        };
        ext.on_event(&key_e, &mut ctx);
        assert!(ctx.actions.is_empty());

        ctx.state.power_capabilities.can_hibernate = true;
        ext.on_event(
            &SystemEvent::PowerCapabilitiesChanged(ctx.state.power_capabilities.clone()),
            &mut ctx,
        );
        let surface = ext.surfaces().pop().expect("power menu");
        assert!(surface
            .hit_targets
            .iter()
            .any(|target| target.id == "session:act:hibernate"));
        assert!(surface
            .hit_targets
            .windows(2)
            .all(|cards| cards[0].rect.x < cards[1].rect.x));
        assert!(surface.commands.iter().any(|cmd| matches!(
            cmd,
            PaintCmd::Icon {
                kind: IconKind::Hibernate,
                ..
            }
        )));
        assert_eq!(ext.pending_confirm, Some(SessionActionKind::Logout));
        assert_eq!(ext.selected, SessionActionKind::Logout);
        let enter = SystemEvent::KeyInput {
            surface_id: SURFACE_ID.into(),
            key: KeyEvent {
                keysym: KEY_RETURN,
                utf8: None,
                modifiers: KeyModifiers::default(),
                pressed: true,
            },
        };
        ext.on_event(&enter, &mut ctx);
        assert!(ctx.actions.contains(&ShellAction::SpawnCommand {
            program: "uwsm".into(),
            args: vec!["stop".into()],
        }));
        assert!(ext.surfaces().is_empty());
        assert!(ctx.actions.contains(&ShellAction::CancelTimer {
            id: POWER_REFRESH_TIMER.into()
        }));
        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::TimerFired {
                id: POWER_REFRESH_TIMER.into(),
            },
            &mut ctx,
        );
        assert!(ctx.actions.is_empty());
    }
}
