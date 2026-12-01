#![deny(clippy::unwrap_used)]

use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, ColorRole, ElevationLevel, ForegroundRole, IconSize,
    MotionTokens, TypeRole, MARK_CONTRAST, TEXT_CONTRAST, TRACK,
};
use kaze_core::{
    Anchor, AppState, Color, DirtyFlags, EdgeInsets, IconKind, IpcResult, KazeExtension,
    KeyboardMode, Layer, OsdKind, Rect, ShellAction, ShellContext, Spring, SurfaceSpec,
    SystemEvent, TextAlign,
};
use kaze_ui::primitives::{draw_icon, draw_panel, draw_progress, draw_text};

const OSD_TIMER_ID: &str = "osd:hide";

/// Ephemeral Overlay OSD (`kaze-osd`) for volume, mic mute, and screen brightness.
/// Timeout removes the interactive spec; the Wayland backend owns the visual exit.
pub struct OsdExtension {
    active_kind: Option<OsdKind>,
    value: Spring,
    cached_spec: Option<SurfaceSpec>,
    last_lock_bits: Option<(bool, bool, bool)>,
}

impl Default for OsdExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl OsdExtension {
    pub fn new() -> Self {
        Self {
            active_kind: None,
            value: MotionTokens::DEFAULT.snappy.spring(0.0, true),
            cached_spec: None,
            last_lock_bits: None,
        }
    }

    fn show(&mut self, kind: OsdKind, ctx: &mut ShellContext) -> DirtyFlags {
        if !ctx.state.config.osd.enabled
            || ctx.state.island_absorbs_osd(kind)
            || ctx.state.session_locked
        {
            return self.hide(ctx);
        }
        let (_, pct, _, _) = osd_content(ctx.state, kind);
        let target = f32::from(pct.min(100)) / 100.0;
        if self.active_kind == Some(kind) {
            self.value.set_target(target);
        } else {
            self.value.snap(target);
        }
        self.active_kind = Some(kind);
        self.cached_spec = Some(build_osd_surface(ctx.state, kind, self.value));
        ctx.push_action(ShellAction::ScheduleTimer {
            id: OSD_TIMER_ID.to_string(),
            after_ms: ctx.state.config.osd.timeout_ms.max(250),
        });
        DirtyFlags::OSD
    }

    fn hide(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if self.active_kind.is_none() && self.cached_spec.is_none() {
            return DirtyFlags::NONE;
        }
        self.active_kind = None;
        self.cached_spec = None;
        ctx.push_action(ShellAction::CancelTimer {
            id: OSD_TIMER_ID.to_string(),
        });
        DirtyFlags::OSD | DirtyFlags::LAYOUT
    }
}

impl KazeExtension for OsdExtension {
    fn id(&self) -> &'static str {
        "osd"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {}

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        if let Some(kind) = event.osd_kind(&ctx.state.config.osd, &mut self.last_lock_bits) {
            return self.show(kind, ctx);
        }
        match event {
            SystemEvent::TimerFired { id } if id == OSD_TIMER_ID => self.hide(ctx),
            SystemEvent::SessionLockRequested | SystemEvent::LockWorkerCommitted => self.hide(ctx),
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } if surface_id == "osd:main" => {
                if let Some(kind) = self.active_kind.filter(|_| !self.value.is_settled()) {
                    self.value.step(*dt_secs);
                    self.cached_spec = Some(build_osd_surface(ctx.state, kind, self.value));
                    return DirtyFlags::OSD;
                }
                DirtyFlags::NONE
            }
            SystemEvent::ConfigReloaded
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::LayoutPresetChanged(_) => {
                if let Some(kind) = self.active_kind {
                    if ctx.state.config.osd.enabled && !ctx.state.island_absorbs_osd(kind) {
                        self.cached_spec = Some(build_osd_surface(ctx.state, kind, self.value));
                        return DirtyFlags::OSD | DirtyFlags::THEME;
                    }
                    return self.hide(ctx);
                }
                DirtyFlags::NONE
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, _args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "osd-hide" => {
                let dirty = self.hide(ctx);
                IpcResult::Handled {
                    ok: true,
                    message: "hidden".into(),
                    dirty,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.clone().into_iter().collect()
    }
}

fn resolve_osd_anchor(position: &str, ox: i32, oy: i32) -> (Anchor, EdgeInsets) {
    match position {
        "center" => (Anchor::empty(), EdgeInsets::default()),
        "top_left" => (
            Anchor::TOP | Anchor::LEFT,
            EdgeInsets {
                top: oy,
                left: ox,
                ..EdgeInsets::default()
            },
        ),
        "top_center" | "top" => (
            Anchor::TOP,
            EdgeInsets {
                top: oy,
                ..EdgeInsets::default()
            },
        ),
        "bottom_right" => (
            Anchor::BOTTOM | Anchor::RIGHT,
            EdgeInsets {
                bottom: oy,
                right: ox,
                ..EdgeInsets::default()
            },
        ),
        "bottom_center" | "bottom" => (
            Anchor::BOTTOM,
            EdgeInsets {
                bottom: oy,
                ..EdgeInsets::default()
            },
        ),
        _ => (
            Anchor::TOP | Anchor::RIGHT,
            EdgeInsets {
                top: oy,
                right: ox,
                ..EdgeInsets::default()
            },
        ),
    }
}

fn osd_content(state: &AppState, kind: OsdKind) -> (IconKind, u8, AccentRole, String) {
    let primary = AccentRole::Accent;
    let error_col = AccentRole::Danger;
    match kind {
        OsdKind::Volume if !state.audio.available => (IconKind::Volume, 0, error_col, "N/A".into()),
        OsdKind::Mic if state.audio.source_name.is_empty() => {
            (IconKind::MicMuted, 0, error_col, "N/A".into())
        }
        OsdKind::Brightness if !state.backlight.present => {
            (IconKind::Brightness, 0, error_col, "N/A".into())
        }
        OsdKind::Volume => {
            if state.audio.muted {
                (IconKind::VolumeMuted, 0u8, error_col, "MUTE".to_string())
            } else {
                let p = state.audio.volume_pct;
                (IconKind::Volume, p, primary, format!("{p}%"))
            }
        }
        OsdKind::Mic => {
            if state.audio.mic_muted {
                (IconKind::MicMuted, 0u8, error_col, "MIC OFF".to_string())
            } else {
                (IconKind::MicMuted, 100u8, primary, "MIC ON".to_string())
            }
        }
        OsdKind::Brightness => {
            let p = state.backlight.percentage;
            (IconKind::Brightness, p, primary, format!("{p}%"))
        }
        OsdKind::KeyboardLayout => (
            IconKind::Keyboard,
            100u8,
            primary,
            state.keyboard.layout_label.clone(),
        ),
        OsdKind::LockKeys => {
            let txt = if state.keyboard.caps_lock {
                "CAPS"
            } else if state.keyboard.num_lock {
                "NUM"
            } else {
                "SCROLL"
            };
            (IconKind::LockKey, 100u8, primary, txt.to_string())
        }
    }
}

fn build_osd_surface(state: &AppState, kind: OsdKind, value: Spring) -> SurfaceSpec {
    let osd = &state.config.osd;
    let tokens = &state.design;
    let (icon, pct, role, status) = osd_content(state, kind);
    let w = osd.width.max(160) as f32;
    let h = osd.height.max(48) as f32;
    let panel = Rect::new(0.0, 0.0, w, h);
    let mut commands = Vec::with_capacity(6);
    draw_panel(
        &mut commands,
        tokens,
        panel,
        tokens.radius.md.0.min(tokens.geometry.panel_radius.0),
        ElevationLevel::Level2,
    );

    let background = tokens.color(ColorRole::Background(BackgroundRole::Popover));
    let icon_size = tokens.icons.style(IconSize::Px20).slot.0;
    let icon_x = 12.0;
    let content_x = icon_x + icon_size + 8.0;
    let content_w = w - content_x - 12.0;
    let ink = tokens.foreground_for(
        ColorRole::Foreground(ForegroundRole::Primary),
        background,
        TEXT_CONTRAST,
    );
    let icon_ink = tokens.foreground_for(
        ColorRole::Accent(role, AccentPart::Mark),
        background,
        MARK_CONTRAST,
    );
    draw_icon(
        &mut commands,
        Rect::new(icon_x, (h - icon_size) * 0.5, icon_size, icon_size),
        icon,
        icon_ink,
        true,
        matches!(kind, OsdKind::Volume | OsdKind::Brightness).then_some(pct.min(100)),
    );
    if kind == OsdKind::KeyboardLayout {
        let name = state.keyboard.layout_raw.trim();
        let text = if name.is_empty() {
            status
        } else if status.is_empty() || name.eq_ignore_ascii_case(&status) {
            name.to_owned()
        } else {
            format!("{status} - {name}")
        };
        draw_text(
            &mut commands,
            tokens,
            Rect::new(content_x, 8.0, content_w, h - 16.0),
            text,
            ink,
            TypeRole::LabelMd,
            TextAlign::Left,
            1,
        );
    } else {
        let has_progress = matches!(kind, OsdKind::Volume | OsdKind::Mic | OsdKind::Brightness);
        let status_w = if has_progress { 64.0 } else { content_w };
        let status_x = w - 12.0 - status_w;
        if has_progress {
            draw_progress(
                &mut commands,
                tokens,
                Rect::new(
                    content_x,
                    (h - TRACK.0) * 0.5,
                    status_x - content_x - 8.0,
                    TRACK.0,
                ),
                value.value,
                role,
            );
        }
        draw_text(
            &mut commands,
            tokens,
            Rect::new(status_x, 8.0, status_w, h - 16.0),
            status,
            ink,
            if matches!(kind, OsdKind::Volume | OsdKind::Brightness) {
                TypeRole::MonoTabular
            } else {
                TypeRole::LabelMd
            },
            if has_progress {
                TextAlign::Right
            } else {
                TextAlign::Left
            },
            1,
        );
    }
    let (anchor, margin) =
        resolve_osd_anchor(&osd.position, osd.offset_x.max(0), osd.offset_y.max(0));
    SurfaceSpec {
        id: "osd:main".to_string(),
        namespace: "kaze-osd".to_string(),
        output: state
            .focused_monitor
            .as_ref()
            .filter(|name| state.outputs.contains_key(*name))
            .cloned(),
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::None,
        anchor,
        exclusive_zone: -1,
        width: w as u32,
        height: h as u32,
        margin,
        corner_radius: 0.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets: Vec::new(),
        animating: !value.is_settled(),
        input_regions: Some(Vec::new()),
        ime_cursor_rect: None,
        track_pointer_motion: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::surface::DesignPaint;
    use kaze_core::{AudioState, Config, PaintCmd};

    #[test]
    fn volume_burst_resets_timer_on_one_surface_then_dismisses() {
        let mut state = AppState::new(Config::default());
        let mut ext = OsdExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        assert!(ext.surfaces().is_empty());

        for (volume_pct, muted) in [
            (0, false),
            (50, false),
            (100, false),
            (100, true),
            (100, false),
            (25, false),
            (75, false),
            (40, false),
            (60, false),
        ] {
            let audio = AudioState {
                available: true,
                volume_pct,
                muted,
                sink_name: "default".into(),
                ..AudioState::default()
            };
            state.audio = audio.clone();
            let mut ctx = ShellContext::new(&mut state);
            let dirty = ext.on_event(
                &SystemEvent::AudioChanged {
                    state: audio,
                    trigger_osd: Some(OsdKind::Volume),
                },
                &mut ctx,
            );
            assert!(dirty.contains(DirtyFlags::OSD));
            assert!(matches!(
                ctx.actions.as_slice(),
                [ShellAction::ScheduleTimer { id, after_ms: 1500 }] if id == OSD_TIMER_ID
            ));
            let specs = ext.surfaces();
            assert_eq!(specs.len(), 1);
            assert_eq!(specs[0].id, "osd:main");
            assert_eq!(specs[0].namespace, "kaze-osd");
            assert_eq!(specs[0].layer, Layer::Overlay);
            assert_eq!(
                specs[0].margin,
                EdgeInsets {
                    top: state.config.osd.offset_y,
                    right: state.config.osd.offset_x,
                    ..EdgeInsets::default()
                },
            );
            assert_eq!(specs[0].width, state.config.osd.width);
            assert_eq!(specs[0].height, state.config.osd.height);
        }

        {
            let mut ctx = ShellContext::new(&mut state);
            let dirty = ext.on_event(
                &SystemEvent::TimerFired {
                    id: OSD_TIMER_ID.into(),
                },
                &mut ctx,
            );
            assert!(dirty.contains(DirtyFlags::OSD));
        }
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn explicit_island_absorption_clears_standalone_volume_but_not_keyboard_layout() {
        let mut ext = OsdExtension::new();
        let mut state = AppState::new(Config::default());
        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(&SystemEvent::OsdRequested(OsdKind::Volume), &mut ctx);
        assert_eq!(ext.surfaces().len(), 1);
        ctx.state.config.island.absorb_osd = Some(true);
        ctx.state.config.osd.position = "center".into();
        ext.on_event(&SystemEvent::ConfigReloaded, &mut ctx);
        assert!(ext.surfaces().is_empty());
        ext.on_event(&SystemEvent::OsdRequested(OsdKind::Brightness), &mut ctx);
        assert!(ext.surfaces().is_empty());
        ext.on_event(
            &SystemEvent::KeyboardLayoutChanged {
                raw_name: "English".into(),
                source: "test".into(),
            },
            &mut ctx,
        );
        assert_eq!(ext.surfaces()[0].anchor, Anchor::empty());
        ctx.state.config.island.absorb_osd = Some(false);
        ext.on_event(&SystemEvent::OsdRequested(OsdKind::Volume), &mut ctx);
        assert_eq!(ext.surfaces()[0].anchor, Anchor::empty());
    }

    #[test]
    fn compositor_layout_switch_shows_an_ephemeral_centered_osd() {
        let mut state = AppState::new(Config::default());
        state.config.osd.position = "center".into();
        let mut ext = OsdExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_event(
            &SystemEvent::KeyboardLayoutChanged {
                raw_name: "English (US)".into(),
                source: "compositor-initial".into(),
            },
            &mut ctx,
        );
        assert!(ext.surfaces().is_empty());
        assert!(ctx.actions.is_empty());
        ctx.state.keyboard.layout_raw = "German".into();
        ctx.state.keyboard.layout_label = "DE".into();
        ext.on_event(
            &SystemEvent::KeyboardLayoutChanged {
                raw_name: "German".into(),
                source: "compositor".into(),
            },
            &mut ctx,
        );
        assert_eq!(ext.surfaces()[0].anchor, Anchor::empty());
        assert!(ext.surfaces()[0]
            .commands
            .iter()
            .any(|cmd| matches!(cmd, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "DE - German")));
        assert!(
            matches!(ctx.actions.as_slice(), [ShellAction::ScheduleTimer { id, .. }] if id == OSD_TIMER_ID)
        );
        ext.on_event(
            &SystemEvent::TimerFired {
                id: OSD_TIMER_ID.into(),
            },
            &mut ctx,
        );
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn osd_center_keyboard_layout_and_lock_keys_work() {
        let mut cfg = Config::default();
        cfg.osd.position = "center".into();
        let mut state = AppState::new(cfg);
        state.keyboard.layout_raw = "bamboo".into();
        state.keyboard.layout_label = "VI".into();

        let mut ext = OsdExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            let dirty = ext.on_event(
                &SystemEvent::KeyboardLayoutChanged {
                    raw_name: "bamboo".into(),
                    source: "fcitx5".into(),
                },
                &mut ctx,
            );
            assert!(dirty.contains(DirtyFlags::OSD));
        }
        let spec = ext.surfaces();
        assert_eq!(spec[0].anchor, Anchor::empty());
        assert_eq!(spec[0].exclusive_zone, -1);
        assert_eq!(spec[0].input_regions, Some(Vec::new()));
        assert!(spec[0]
            .commands
            .iter()
            .any(|c| matches!(c, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "VI - bamboo")));

        state.keyboard.caps_lock = true;
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::LockKeysChanged {
                    caps_lock: true,
                    num_lock: false,
                    scroll_lock: false,
                },
                &mut ctx,
            );
        }
        assert!(ext.surfaces()[0].commands.iter().any(
            |c| matches!(c, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "CAPS")
        ));
    }
}
