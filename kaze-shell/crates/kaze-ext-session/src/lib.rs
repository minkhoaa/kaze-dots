#![deny(clippy::unwrap_used)]

use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ControlState, ElevationLevel,
    ForegroundRole, TypeRole, FOCUS_LINE, HAIRLINE, MARK_CONTRAST, TEXT_CONTRAST,
};
use kaze_core::{
    t, Anchor, AppState, Color, CornerRadii, DirtyFlags, EdgeInsets, HitTarget, I18nKey, IconKind,
    IpcResult, KazeExtension, KeyEvent, KeyboardMode, Layer, PointerButton, Rect, ShellAction,
    ShellContext, SurfaceSpec, SystemEvent, TextAlign,
};
use kaze_ui::primitives;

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

const CARD_W: f32 = 112.0;
const CARD_H: f32 = 112.0;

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

    pub fn label(self) -> &'static str {
        t(match self {
            Self::Lock => I18nKey::PowerLock,
            Self::Suspend => I18nKey::PowerSuspend,
            Self::Hibernate => I18nKey::PowerHibernate,
            Self::Logout => I18nKey::PowerLogout,
            Self::Reboot => I18nKey::PowerReboot,
            Self::RebootUefi => I18nKey::PowerRebootUefi,
            Self::Shutdown => I18nKey::PowerShutdown,
        })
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
    hovered: Option<SessionActionKind>,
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
            hovered: None,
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
        self.hovered = None;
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
        self.hovered = None;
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
            if self.pending_confirm.take().is_some() {
                self.rebuild(ctx.state);
                return DirtyFlags::SESSION;
            }
            return self.close_menu(ctx);
        }
        if matches!(key.keysym, KEY_RETURN | KEY_KP_ENTER) {
            return self.trigger_action(actions[index], ctx);
        }
        let (rows, cols) = session_grid_shape(ctx.state, actions.len());
        let next_idx = if rows > 1 {
            match key.keysym {
                KEY_RIGHT => Some((index + 1) % actions.len()),
                KEY_LEFT => Some((index + actions.len() - 1) % actions.len()),
                KEY_DOWN | KEY_UP => {
                    let row = index / cols;
                    let col = index % cols;
                    let next_row = (row + 1) % rows;
                    Some((next_row * cols + col).min(actions.len() - 1))
                }
                _ => None,
            }
        } else {
            match key.keysym {
                KEY_DOWN | KEY_RIGHT => Some((index + 1) % actions.len()),
                KEY_UP | KEY_LEFT => Some((index + actions.len() - 1) % actions.len()),
                _ => None,
            }
        };
        if let Some(next_idx) = next_idx {
            self.selected = actions[next_idx];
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

    fn set_hover(&mut self, state: &AppState, at: Option<(f32, f32)>) -> DirtyFlags {
        if !self.open {
            return DirtyFlags::NONE;
        }
        let next = at.and_then(|(x, y)| {
            let id = self
                .cached_spec
                .as_ref()?
                .hit_targets
                .iter()
                .find(|hit| hit.rect.contains(x, y))?
                .id
                .strip_prefix("session:act:")?;
            Self::visible_actions(state)
                .into_iter()
                .find(|a| a.id() == id)
        });
        if next == self.hovered {
            return DirtyFlags::NONE;
        }
        self.hovered = next;
        self.rebuild(state);
        DirtyFlags::SESSION
    }

    fn rebuild(&mut self, state: &AppState) {
        if !self.open {
            self.cached_spec = None;
            return;
        }
        self.cached_spec = Some(build_session_surface(
            state,
            self.selected,
            self.hovered,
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
            SystemEvent::LockWorkerCommitted | SystemEvent::SessionLockRequested => {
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
                self.hovered = self.hovered.filter(|a| a.is_supported(ctx.state));
                self.pending_confirm = self.pending_confirm.filter(|a| a.is_supported(ctx.state));
                self.rebuild(ctx.state);
                DirtyFlags::SESSION | DirtyFlags::LAYOUT
            }
            SystemEvent::ThemeChanged(_)
            | SystemEvent::ConfigReloaded
            | SystemEvent::LayoutPresetChanged(_)
            | SystemEvent::OutputAdded(_)
            | SystemEvent::OutputUpdated(_) => {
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

fn active_output_width(state: &AppState) -> u32 {
    if let Some(mon) = state.focused_monitor.as_deref() {
        if let Some(out) = state.outputs.get(mon) {
            if out.width > 0 {
                return out.width as u32;
            }
        }
    }
    state
        .outputs
        .values()
        .find(|o| o.width > 0)
        .map(|o| o.width as u32)
        .unwrap_or(1920)
}

fn session_grid_shape(state: &AppState, count: usize) -> (usize, usize) {
    let count = count.max(1);
    let tokens = state.design.as_ref();
    let pad = tokens.geometry.panel_inset.0;
    let gap = tokens.geometry.item_gap.0.max(10.0);
    let single_row_w = pad * 2.0 + count as f32 * CARD_W + count.saturating_sub(1) as f32 * gap;
    let max_w = (active_output_width(state) as f32 - 64.0).max(260.0);
    if count > 2 && single_row_w > max_w {
        (2, count.div_ceil(2))
    } else {
        (1, count)
    }
}

fn dynamic_footer_hint(actions: &[SessionActionKind]) -> String {
    let mut parts: Vec<String> = actions
        .iter()
        .map(|act| {
            format!(
                "{} {}",
                act.shortcut_char().to_ascii_uppercase(),
                act.label()
            )
        })
        .collect();
    parts.push("Esc Close".into());
    parts.join(" | ")
}

fn build_session_surface(
    state: &AppState,
    selected: SessionActionKind,
    hovered: Option<SessionActionKind>,
    pending_confirm: Option<SessionActionKind>,
) -> SurfaceSpec {
    let actions = SessionMenuExtension::visible_actions(state);
    let tokens = state.design.as_ref();
    let bg = tokens.color(ColorRole::Background(BackgroundRole::Modal));
    let muted = tokens.foreground_for(
        ColorRole::Foreground(ForegroundRole::Muted),
        bg,
        TEXT_CONTRAST,
    );
    let on_surface = tokens.foreground_for(
        ColorRole::Foreground(ForegroundRole::Primary),
        bg,
        TEXT_CONTRAST,
    );
    let inner_r = tokens.geometry.card_radius.0;
    let count = actions.len().max(1);
    let (rows, cols) = session_grid_shape(state, count);
    let pad = tokens.geometry.panel_inset.0;
    let pad_y = pad;
    let title_h = 22.0f32;
    let section_gap = tokens.geometry.section_gap.0;
    let card_pad = 12.0f32;
    let gap = tokens.geometry.item_gap.0.max(10.0);
    let footer_h = if rows > 1 { 34.0f32 } else { 22.0f32 };
    let grid_w = cols as f32 * CARD_W + cols.saturating_sub(1) as f32 * gap;
    let grid_h = rows as f32 * CARD_H + rows.saturating_sub(1) as f32 * gap;
    let w = ((pad * 2.0 + grid_w).ceil() as u32).max(260);
    let total_h = (pad_y * 2.0 + title_h + section_gap * 2.0 + grid_h + footer_h).ceil() as u32;
    let grid_y = pad_y + title_h + section_gap;

    let mut commands = Vec::with_capacity(count * 5 + 4);
    let mut hit_targets = Vec::with_capacity(count);

    primitives::draw_text(
        &mut commands,
        tokens,
        Rect::new(pad, pad_y, w as f32 - pad * 2.0, title_h),
        t(I18nKey::SessionMenuTitle),
        on_surface,
        TypeRole::TitleMd,
        TextAlign::Center,
        1,
    );

    for (idx, act) in actions.iter().enumerate() {
        let row = idx / cols;
        let col = idx % cols;
        let row_items = if row + 1 == rows {
            count - row * cols
        } else {
            cols
        };
        let row_w = row_items as f32 * CARD_W + row_items.saturating_sub(1) as f32 * gap;
        let row_start_x = ((w as f32 - row_w) * 0.5).max(pad);
        let cx = row_start_x + col as f32 * (CARD_W + gap);
        let cy = grid_y + row as f32 * (CARD_H + gap);
        let rect = Rect::new(cx, cy, CARD_W, CARD_H);
        let is_confirm = pending_confirm == Some(*act);
        let is_sel = *act == selected;
        let is_hov = hovered == Some(*act);
        let is_danger = *act == SessionActionKind::Shutdown;
        let role = if is_danger || is_confirm {
            AccentRole::Danger
        } else {
            AccentRole::Accent
        };
        let control = ControlState {
            hovered: is_hov,
            selected: is_sel,
            ..ControlState::default()
        };
        let fill = if is_confirm {
            tokens.solid_background(AccentRole::Danger, control)
        } else {
            tokens.tonal_background(BackgroundRole::Card, control, role)
        };
        let ink_role = if is_confirm {
            ColorRole::Accent(AccentRole::Danger, AccentPart::OnFill)
        } else if is_danger {
            ColorRole::Accent(AccentRole::Danger, AccentPart::Ink)
        } else {
            ColorRole::Foreground(ForegroundRole::Primary)
        };
        let ink = tokens.foreground_for(ink_role, fill, TEXT_CONTRAST);
        let edge = if is_confirm {
            if tokens.high_contrast {
                tokens.foreground_for(
                    ColorRole::Border(BorderRole::ControlEmphasis),
                    bg,
                    MARK_CONTRAST,
                )
            } else {
                Color::TRANSPARENT
            }
        } else if is_sel {
            tokens.foreground_for(ColorRole::Border(BorderRole::Focus), fill, MARK_CONTRAST)
        } else if is_hov {
            tokens.color(ColorRole::Border(BorderRole::Control))
        } else if tokens.high_contrast {
            tokens.color(ColorRole::Border(BorderRole::ControlEmphasis))
        } else {
            Color::TRANSPARENT
        };
        let edge_w = if is_confirm {
            if tokens.high_contrast {
                FOCUS_LINE.0
            } else {
                0
            }
        } else if is_sel {
            FOCUS_LINE.0
        } else if is_hov || tokens.high_contrast {
            HAIRLINE.0
        } else {
            0
        };
        primitives::draw_frame(
            &mut commands,
            rect,
            CornerRadii::uniform(inner_r),
            fill,
            edge,
            edge_w,
            Color::TRANSPARENT,
        );

        let shortcut_rect = Rect::new(cx + CARD_W - card_pad - 18.0, cy + card_pad, 18.0, 16.0);
        primitives::draw_text(
            &mut commands,
            tokens,
            shortcut_rect,
            act.shortcut_char().to_ascii_uppercase().to_string(),
            ink,
            TypeRole::Micro,
            TextAlign::Center,
            1,
        );
        let badge = Rect::new(cx + (CARD_W - 24.0) * 0.5, cy + 30.0, 24.0, 24.0);
        primitives::draw_icon(
            &mut commands,
            badge,
            act.icon_kind(),
            ink,
            is_sel || is_confirm,
            None,
        );
        primitives::draw_text(
            &mut commands,
            tokens,
            Rect::new(
                cx + card_pad,
                cy + 64.0,
                CARD_W - card_pad * 2.0,
                CARD_H - 64.0 - card_pad,
            ),
            act.label(),
            ink,
            TypeRole::LabelMd,
            TextAlign::Center,
            2,
        );

        hit_targets.push(HitTarget {
            rect,
            id: format!("session:act:{}", act.id()),
        });
    }

    let footer_y = grid_y + grid_h + section_gap;
    let footer_rect = Rect::new(pad, footer_y, w as f32 - pad * 2.0, footer_h);
    let (hint, ink) = if let Some(pending) = pending_confirm {
        (
            format!(
                "{} - {} ([{}] / Esc Cancel)",
                pending.label(),
                t(I18nKey::ConfirmPrompt),
                pending.shortcut_char().to_ascii_uppercase()
            ),
            tokens.foreground_for(
                ColorRole::Accent(AccentRole::Danger, AccentPart::Ink),
                bg,
                TEXT_CONTRAST,
            ),
        )
    } else {
        (dynamic_footer_hint(&actions), muted)
    };
    primitives::draw_text(
        &mut commands,
        tokens,
        footer_rect,
        hint,
        ink,
        TypeRole::Caption,
        TextAlign::Center,
        if rows > 1 { 2 } else { 1 },
    );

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
        corner_radius: tokens.geometry.panel_radius.0,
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
    primitives::draw_surface_frame(&mut spec, tokens, ElevationLevel::Level3);
    spec
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::surface::DesignPaint;
    use kaze_core::{Config, KeyModifiers, OutputInfo, PowerCapabilities};

    #[test]
    fn escape_cancels_confirm_first_then_closes_menu_on_second_press() {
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

        ext.on_ipc("session-menu-toggle", &[], &mut ctx);
        assert_eq!(
            ext.surfaces()[0].keyboard_interactivity,
            KeyboardMode::Exclusive
        );
        ctx.actions.clear();

        ext.on_event(&key(u32::from('p'), Some("p".into())), &mut ctx);
        assert_eq!(ext.pending_confirm, Some(SessionActionKind::Shutdown));

        ext.on_event(&key(KEY_ESCAPE, None), &mut ctx);
        assert_eq!(ext.surfaces().len(), 1);
        assert!(ext.pending_confirm.is_none());
        assert!(ctx.actions.is_empty());

        ext.on_event(&key(KEY_ESCAPE, None), &mut ctx);
        assert!(ext.surfaces().is_empty());
        assert_eq!(
            ctx.actions,
            [ShellAction::CancelTimer {
                id: POWER_REFRESH_TIMER.into()
            }]
        );
    }

    #[test]
    fn pointer_hover_and_unselected_shutdown_stay_visually_distinct() {
        let mut state = AppState::new(Config::default());
        state.power_capabilities = PowerCapabilities {
            can_suspend: true,
            can_hibernate: false,
            can_reboot: true,
            can_poweroff: true,
            can_reboot_to_uefi: false,
            uwsm_active: true,
        };
        let mut ext = SessionMenuExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc("session-menu-toggle", &[], &mut ctx);

        let before = ext.surfaces().pop().expect("session menu");
        let shutdown_hit = before
            .hit_targets
            .iter()
            .find(|h| h.id == "session:act:poweroff")
            .expect("shutdown hit")
            .rect;

        let shutdown_icon_filled = before.commands.iter().find_map(|cmd| match cmd {
            kaze_core::PaintCmd::Design(DesignPaint::Icon {
                kind: IconKind::PowerOff,
                filled,
                ..
            }) => Some(*filled),
            _ => None,
        });
        assert_eq!(shutdown_icon_filled, Some(false));

        let footer_text = before
            .commands
            .iter()
            .rev()
            .find_map(|cmd| match cmd {
                kaze_core::PaintCmd::Design(DesignPaint::Text { text, .. }) => Some(text.as_str()),
                _ => None,
            })
            .expect("footer hint");
        assert!(!footer_text.contains("Hibernate"));
        assert!(!footer_text.contains("UEFI"));
        assert!(footer_text.contains("L Lock"));
        assert!(footer_text.contains("P Shutdown"));

        let dirty = ext.on_event(
            &SystemEvent::PointerMotion {
                surface_id: SURFACE_ID.into(),
                x: shutdown_hit.x + 10.0,
                y: shutdown_hit.y + 10.0,
            },
            &mut ctx,
        );
        assert!(dirty.contains(DirtyFlags::SESSION));
        assert_eq!(ext.hovered, Some(SessionActionKind::Shutdown));
        let hovered_spec = ext.surfaces().pop().expect("hovered session menu");
        assert_ne!(before.commands, hovered_spec.commands);

        let leave_dirty = ext.on_event(
            &SystemEvent::PointerLeave {
                surface_id: SURFACE_ID.into(),
            },
            &mut ctx,
        );
        assert!(leave_dirty.contains(DirtyFlags::SESSION));
        assert_eq!(ext.hovered, None);
    }

    #[test]
    fn narrow_output_switches_session_menu_to_two_balanced_rows() {
        let mut state = AppState::new(Config::default());
        state.outputs.insert(
            "eDP-1".into(),
            OutputInfo {
                name: "eDP-1".into(),
                width: 720,
                height: 1280,
                scale: 1,
                ..OutputInfo::default()
            },
        );
        state.power_capabilities = PowerCapabilities {
            can_suspend: true,
            can_hibernate: true,
            can_reboot: true,
            can_poweroff: true,
            can_reboot_to_uefi: true,
            uwsm_active: true,
        };
        let mut ext = SessionMenuExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc("session-menu-toggle", &[], &mut ctx);
        let spec = ext.surfaces().pop().expect("narrow session menu");
        assert!(spec.width <= 720 - 64);
        assert_eq!(spec.hit_targets.len(), 7);
        let row0_y = spec.hit_targets[0].rect.y;
        let row1_y = spec.hit_targets[4].rect.y;
        assert!(row1_y > row0_y);
        assert_eq!(spec.hit_targets[0].rect.y, spec.hit_targets[3].rect.y);
        assert_eq!(spec.hit_targets[4].rect.y, spec.hit_targets[6].rect.y);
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
            kaze_core::PaintCmd::Design(DesignPaint::Icon {
                kind: IconKind::Hibernate,
                ..
            })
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
