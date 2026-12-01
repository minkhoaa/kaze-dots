#![deny(clippy::unwrap_used)]

use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, ColorRole, ControlState, ElevationLevel,
    ForegroundRole, TypeRole, TEXT_CONTRAST,
};
use kaze_core::text_input::{TextInputOutcome, TextInputState};
use kaze_core::{
    t, Anchor, Color, DirtyFlags, EdgeInsets, I18nKey, IpcResult, KazeExtension, KeyboardMode,
    Layer, PointerButton, PolkitRequest, Rect, ShellAction, ShellContext, SurfaceSpec, SystemEvent,
    TextAlign,
};
use kaze_ui::primitives::{self, Button, Content, Control, Input};
use unicode_segmentation::UnicodeSegmentation;

const SURFACE_ID: &str = "polkit:modal";
const NAMESPACE: &str = "kaze-polkit";
const PANEL_W: u32 = 448;
const PANEL_H: u32 = 290;

const KEY_TAB: u32 = 0xff09;

#[derive(Debug, Clone)]
struct PolkitSessionState {
    request: PolkitRequest,
    selected_identity: usize,
    prompt: String,
    echo: bool,
    error: Option<String>,
    submitting: bool,
}

pub struct PolkitExtension {
    active: Option<PolkitSessionState>,
    input: TextInputState,
    cached_spec: Option<SurfaceSpec>,
}

impl Default for PolkitExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl PolkitExtension {
    pub fn new() -> Self {
        Self {
            active: None,
            input: TextInputState::new(true),
            cached_spec: None,
        }
    }

    pub fn active_cookie(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.request.cookie.as_str())
    }

    fn close(&mut self) -> DirtyFlags {
        self.active = None;
        self.input.clear();
        self.cached_spec = None;
        DirtyFlags::POLKIT | DirtyFlags::LAYOUT
    }

    fn current_user(sess: &PolkitSessionState) -> Option<&str> {
        sess.request
            .identities
            .get(sess.selected_identity)
            .map(String::as_str)
    }

    fn submit(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        let Some(ref mut sess) = self.active else {
            return DirtyFlags::NONE;
        };
        if sess.submitting {
            return DirtyFlags::NONE;
        }
        let Some(user) = Self::current_user(sess).map(str::to_owned) else {
            return DirtyFlags::NONE;
        };
        sess.submitting = true;
        sess.error = None;
        let cookie = sess.request.cookie.clone();
        let password = std::mem::take(&mut self.input.text);
        self.input.clear();
        ctx.push_action(ShellAction::PolkitSubmitPassword {
            cookie,
            user,
            password,
        });
        self.rebuild(ctx.state);
        DirtyFlags::POLKIT
    }

    fn cancel_active(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        let Some(sess) = self.active.take() else {
            return DirtyFlags::NONE;
        };
        ctx.push_action(ShellAction::PolkitCancel {
            cookie: sess.request.cookie,
        });
        self.close()
    }

    fn next_identity(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if let Some(sess) = self
            .active
            .as_mut()
            .filter(|s| !s.submitting && s.request.identities.len() > 1)
        {
            sess.selected_identity = (sess.selected_identity + 1) % sess.request.identities.len();
            sess.prompt = t(I18nKey::LockPasswordPlaceholder).into();
            sess.echo = false;
            sess.error = None;
            self.input.clear();
            self.rebuild(ctx.state);
            DirtyFlags::POLKIT
        } else {
            DirtyFlags::NONE
        }
    }

    fn rebuild(&mut self, state: &kaze_core::AppState) {
        let Some(ref sess) = self.active else {
            self.cached_spec = None;
            return;
        };
        let tokens = state.design.as_ref();
        let bg = tokens.color(ColorRole::Background(BackgroundRole::Modal));
        let fg = tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Primary),
            bg,
            TEXT_CONTRAST,
        );
        let muted = tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Muted),
            bg,
            TEXT_CONTRAST,
        );
        let urgent = tokens.foreground_for(
            ColorRole::Accent(AccentRole::Danger, AccentPart::Ink),
            bg,
            TEXT_CONTRAST,
        );
        let w = PANEL_W as f32;
        let pad = tokens.geometry.panel_inset.0;
        let section_gap = tokens.geometry.section_gap.0;
        let gap = tokens.geometry.item_gap.0;
        let inner_w = w - pad * 2.0;

        let mut commands = Vec::new();
        let mut hit_targets = Vec::new();
        let mut y = pad;

        primitives::draw_text(
            &mut commands,
            tokens,
            Rect::new(pad, y, inner_w, 28.0),
            t(I18nKey::PolkitAuthenticate),
            fg,
            TypeRole::TitleLg,
            TextAlign::Left,
            1,
        );
        y += 32.0;

        let msg = if sess.request.message.trim().is_empty() {
            sess.request.action_id.as_str()
        } else {
            sess.request.message.as_str()
        };
        primitives::draw_text(
            &mut commands,
            tokens,
            Rect::new(pad, y, inner_w, 40.0),
            msg,
            muted,
            TypeRole::BodyMd,
            TextAlign::Left,
            2,
        );
        y += 40.0 + gap;

        let user = Self::current_user(sess);
        let id_label = match user {
            Some(user) if sess.request.identities.len() > 1 => {
                format!("{user} > ({})", sess.request.action_id)
            }
            Some(user) => format!("{user} - {}", sess.request.action_id),
            None => sess.request.action_id.clone(),
        };
        let id_h = tokens.geometry.row_height.0;
        let id_rect = Rect::new(pad, y, inner_w, id_h);
        let id_layout = primitives::draw_list_row(
            &mut commands,
            tokens,
            Control::new(id_rect, BackgroundRole::Modal),
            Content {
                text: &id_label,
                icon: None,
            },
        );
        if sess.request.identities.len() > 1 {
            hit_targets.extend(id_layout.hit_target("polkit:identity"));
        }
        y += id_h + section_gap;

        let error = sess.error.as_ref().filter(|_| !sess.submitting);
        let input_h = tokens.geometry.control_height.0.max(40.0);
        let input_rect = Rect::new(pad, y, inner_w, input_h);
        let (display_text, cursor_byte) = if sess.echo {
            (self.input.text.clone(), self.input.cursor)
        } else {
            let count = self.input.text.graphemes(true).count();
            let cursor = self.input.text[..self.input.cursor.min(self.input.text.len())]
                .graphemes(true)
                .count();
            ("*".repeat(count), cursor)
        };
        primitives::draw_input(
            &mut commands,
            tokens,
            Control::new(input_rect, BackgroundRole::Modal).with_state(ControlState {
                keyboard_focus: user.is_some() && !sess.submitting,
                disabled: user.is_none() || sess.submitting,
                ..ControlState::default()
            }),
            Input {
                text: &display_text,
                preedit: "",
                cursor_byte,
                selection: None,
                placeholder: if sess.submitting {
                    t(I18nKey::LockUnlocking)
                } else {
                    &sess.prompt
                },
                password: !sess.echo,
                error: error.is_some(),
            },
        );
        y += input_h + gap;
        if let Some(err) = error {
            primitives::draw_text(
                &mut commands,
                tokens,
                Rect::new(pad, y, inner_w, 32.0),
                err.as_str(),
                urgent,
                TypeRole::Caption,
                TextAlign::Left,
                2,
            );
            y += 32.0 + gap;
        }

        let metrics = tokens
            .components
            .metrics(kaze_core::design::ComponentId::PrimaryButton);
        let btn_h = metrics.height.0;
        let btn_w = 132.0;
        let btn_y = y.max(PANEL_H as f32 - pad - btn_h);
        let panel_h = (btn_y + btn_h + pad).ceil() as u32;
        for (id, rect, label, variant, disabled) in [
            (
                "polkit:cancel",
                Rect::new(w - pad - btn_w * 2.0 - gap, btn_y, btn_w, btn_h),
                t(I18nKey::PolkitCancel),
                Button::Secondary,
                false,
            ),
            (
                "polkit:auth",
                Rect::new(w - pad - btn_w, btn_y, btn_w, btn_h),
                t(I18nKey::PolkitAuthenticate),
                Button::Primary,
                user.is_none(),
            ),
        ] {
            let layout = primitives::draw_button(
                &mut commands,
                tokens,
                Control::new(rect, BackgroundRole::Modal).with_state(ControlState {
                    disabled,
                    ..ControlState::default()
                }),
                variant,
                Content {
                    text: label,
                    icon: None,
                },
            );
            hit_targets.extend(layout.hit_target(id));
        }

        let mut spec = SurfaceSpec {
            id: SURFACE_ID.into(),
            namespace: NAMESPACE.into(),
            output: None,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardMode::Exclusive,
            anchor: Anchor::empty(),
            exclusive_zone: 0,
            width: PANEL_W,
            height: panel_h,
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
        self.cached_spec = Some(spec);
    }
}

impl KazeExtension for PolkitExtension {
    fn id(&self) -> &'static str {
        "polkit"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {}

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::PolkitBegin(req) => {
                if self.active.is_some() {
                    return DirtyFlags::NONE;
                }
                self.active = Some(PolkitSessionState {
                    request: req.clone(),
                    selected_identity: 0,
                    prompt: if req.identities.is_empty() {
                        String::new()
                    } else {
                        t(I18nKey::LockPasswordPlaceholder).into()
                    },
                    echo: false,
                    error: req
                        .identities
                        .is_empty()
                        .then(|| "No usable authentication identity".into()),
                    submitting: false,
                });
                self.rebuild(ctx.state);
                DirtyFlags::POLKIT | DirtyFlags::LAYOUT
            }
            SystemEvent::PolkitCancel { cookie } => {
                if self
                    .active
                    .as_ref()
                    .is_some_and(|a| &a.request.cookie == cookie)
                {
                    return self.close();
                }
                DirtyFlags::NONE
            }
            SystemEvent::PolkitPrompt {
                cookie,
                prompt,
                echo,
            } => {
                if let Some(ref mut a) = self.active {
                    if &a.request.cookie == cookie {
                        a.prompt = if prompt.is_empty() {
                            t(I18nKey::LockPasswordPlaceholder).into()
                        } else {
                            prompt.clone()
                        };
                        a.echo = *echo;
                        a.submitting = false;
                        self.rebuild(ctx.state);
                        return DirtyFlags::POLKIT;
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PolkitError { cookie, message } => {
                if let Some(ref mut a) = self.active {
                    if &a.request.cookie == cookie {
                        if !message.trim().is_empty() {
                            a.error = Some(message.clone());
                            self.rebuild(ctx.state);
                        }
                        return DirtyFlags::POLKIT;
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PolkitComplete { cookie, success } => {
                if let Some(ref mut a) = self.active {
                    if &a.request.cookie == cookie {
                        if *success {
                            return self.close();
                        }
                        // Wrong password or helper error: keep modal open for retry with clear error.
                        a.submitting = false;
                        a.echo = false;
                        a.prompt = t(I18nKey::LockPasswordPlaceholder).into();
                        if a.error.is_none() {
                            a.error = Some(t(I18nKey::LockWrongPassword).to_string());
                        }
                        self.input.clear();
                        self.rebuild(ctx.state);
                        return DirtyFlags::POLKIT;
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::KeyInput { surface_id, key }
                if surface_id == SURFACE_ID && key.pressed =>
            {
                if key.keysym == 0xff1b {
                    // Escape can always cancel an in-flight conversation.
                    return self.cancel_active(ctx);
                }
                if key.keysym == KEY_TAB {
                    return self.next_identity(ctx);
                }
                if self
                    .active
                    .as_ref()
                    .is_none_or(|s| s.submitting || Self::current_user(s).is_none())
                {
                    return DirtyFlags::NONE;
                }
                match self.input.handle_key(key, &ctx.state.config.input.keybinds) {
                    TextInputOutcome::Cancel => self.cancel_active(ctx),
                    TextInputOutcome::Submit => self.submit(ctx),
                    TextInputOutcome::Changed => {
                        if let Some(ref mut a) = self.active {
                            a.error = None;
                        }
                        self.rebuild(ctx.state);
                        DirtyFlags::POLKIT
                    }
                    _ => DirtyFlags::NONE,
                }
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button: PointerButton::Left,
            } if surface_id == SURFACE_ID => match target_id.as_str() {
                "polkit:cancel" => self.cancel_active(ctx),
                "polkit:auth" => self.submit(ctx),
                "polkit:identity" => self.next_identity(ctx),
                _ => DirtyFlags::NONE,
            },
            SystemEvent::SurfaceClosed { surface_id } if surface_id == SURFACE_ID => {
                self.cancel_active(ctx)
            }
            SystemEvent::ConfigReloaded | SystemEvent::ThemeChanged(_) if self.active.is_some() => {
                self.rebuild(ctx.state);
                DirtyFlags::POLKIT
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, _cmd: &str, _args: &[String], _ctx: &mut ShellContext) -> IpcResult {
        IpcResult::Unhandled
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{surface::DesignPaint, PaintCmd};
    use kaze_core::{AppState, Config, KeyEvent, KeyModifiers};

    fn make_req(cookie: &str) -> PolkitRequest {
        PolkitRequest {
            cookie: cookie.into(),
            action_id: "org.freedesktop.policykit.exec".into(),
            message: "Authentication is required".into(),
            icon_name: String::new(),
            identities: vec!["alice".into(), "root".into()],
            details: Vec::new(),
        }
    }

    #[test]
    fn escape_releases_surface_before_the_coordinator_presents_the_next_cookie() {
        let mut state = AppState::new(Config::default());
        let mut ext = PolkitExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(&SystemEvent::PolkitBegin(make_req("c1")), &mut ctx);
            assert_eq!(ext.active_cookie(), Some("c1"));
            assert_eq!(ext.surfaces().len(), 1);

            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_ID.into(),
                    key: KeyEvent {
                        keysym: 0xff1b,
                        utf8: None,
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
            assert!(ctx.actions.contains(&ShellAction::PolkitCancel {
                cookie: "c1".into(),
            }));
            assert!(ext.surfaces().is_empty());
            ext.on_event(&SystemEvent::PolkitBegin(make_req("c2")), &mut ctx);
            ext.on_event(
                &SystemEvent::PolkitCancel {
                    cookie: "c1".into(),
                },
                &mut ctx,
            );
            assert_eq!(ext.active_cookie(), Some("c2"));

            ext.on_event(
                &SystemEvent::PolkitComplete {
                    cookie: "c2".into(),
                    success: true,
                },
                &mut ctx,
            );
        }
        assert_eq!(ext.active_cookie(), None);
        assert!(ext.surfaces().is_empty());
    }

    fn type_key(keysym: u32, utf8: Option<&str>) -> SystemEvent {
        SystemEvent::KeyInput {
            surface_id: SURFACE_ID.into(),
            key: KeyEvent {
                keysym,
                utf8: utf8.map(str::to_owned),
                modifiers: KeyModifiers::default(),
                pressed: true,
            },
        }
    }

    #[test]
    fn unavailable_identity_opens_a_cancellable_modal_without_accepting_credentials() {
        let mut state = AppState::new(Config::default());
        let mut ext = PolkitExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        let mut request = make_req("unavailable");
        request.identities.clear();
        ext.on_event(&SystemEvent::PolkitBegin(request), &mut ctx);
        assert_eq!(ext.active_cookie(), Some("unavailable"));
        assert!(ext.surfaces()[0].commands.iter().any(|cmd| matches!(cmd,
            PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "No usable authentication identity"
        )));
        ext.on_event(&type_key('x' as u32, Some("x")), &mut ctx);
        ext.on_event(&type_key(0xff0d, None), &mut ctx);
        assert!(ext.input.text.is_empty());
        assert!(ctx.actions.is_empty());
        ext.on_event(&type_key(0xff1b, None), &mut ctx);
        assert!(ctx.actions.contains(&ShellAction::PolkitCancel {
            cookie: "unavailable".into(),
        }));
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn wrong_password_keeps_modal_open_for_retry_and_clears_input() {
        let mut state = AppState::new(Config::default());
        let mut ext = PolkitExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(&SystemEvent::PolkitBegin(make_req("c1")), &mut ctx);
        ext.on_event(&type_key('x' as u32, Some("x")), &mut ctx);
        ext.on_event(&type_key(0xff0d, None), &mut ctx);
        assert!(ext.input.text.is_empty());
        assert!(ctx.actions.iter().any(|a| matches!(
            a,
            ShellAction::PolkitSubmitPassword { cookie, .. } if cookie == "c1"
        )));

        let expected = "Incorrect password";
        ext.on_event(
            &SystemEvent::PolkitError {
                cookie: "c1".into(),
                message: expected.into(),
            },
            &mut ctx,
        );
        let shows_error = |ext: &PolkitExtension| {
            ext.surfaces()[0].commands.iter().any(|cmd| {
                matches!(cmd,
                    PaintCmd::Design(DesignPaint::Text { text, .. }) if text == expected
                )
            })
        };
        assert!(!shows_error(&ext));
        ext.on_event(
            &SystemEvent::PolkitComplete {
                cookie: "c1".into(),
                success: false,
            },
            &mut ctx,
        );
        assert_eq!(ext.active_cookie(), Some("c1"));
        assert!(shows_error(&ext));
        assert!(ext.input.text.is_empty());
        assert_eq!(
            ext.surfaces()[0].keyboard_interactivity,
            KeyboardMode::Exclusive
        );
        ext.on_event(&type_key('y' as u32, Some("y")), &mut ctx);
        assert!(!shows_error(&ext));
        ext.on_event(&type_key(0xff0d, None), &mut ctx);
        assert!(
            matches!(ctx.actions.last(), Some(ShellAction::PolkitSubmitPassword {
            cookie, password, user
        }) if cookie == "c1" && password == "y" && user == "alice")
        );
    }
}
