#![deny(clippy::unwrap_used)]

use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, ColorRole, ControlState, DesignTokens, ElevationLevel,
    ForegroundRole, TypeRole, MARK_CONTRAST,
};
use kaze_core::{
    Anchor, AppState, Color, CornerRadii, CustomActivity, DirtyFlags, DisplayActivity,
    DisplayStatus, EdgeInsets, HitTarget, IconKind, IpcResult, IslandStyle, KazeExtension,
    KeyboardMode, Layer, MediaPlayback, MediaSeek, NotificationItem, NotificationUrgency, OsdKind,
    PaintCmd, PointerButton, RecordActivity, Rect, ShellAction, ShellContext, Spring, SurfaceSpec,
    SystemEvent, TextAlign,
};
use kaze_ui::primitives;
use std::time::{SystemTime, UNIX_EPOCH};

struct Control<'a> {
    rect: Rect,
    id: &'a str,
}

const SURFACE_ID: &str = "island:main";
const NAMESPACE: &str = "kaze-island";
const SEEK_ID: &str = "island:slider:media";

const TIMER_OSD_EXPIRE: &str = "island:osd-expire";
const TIMER_NOTIFY_EXPIRE: &str = "island:notify-expire";
const TIMER_RECORD_TICK: &str = "island:record-tick";
const TIMER_MEDIA_TICK: &str = "island:media-tick";
const TIMER_AUTO_COLLAPSE: &str = "island:auto-collapse";

const ANIM_CANVAS_W: u32 = 448;
const ANIM_CANVAS_H: u32 = 344;
const NOTCH_FLARE: f32 = 12.0;
const PANEL_PAD: f32 = 12.0;
const ROW_GAP: f32 = 6.0;
const BODY_TOP: f32 = 48.0;
const MEDIA_HEIGHT: f32 = 116.0;
const MEDIA_TRACK_HEIGHT: f32 = 8.0;
const RECORD_HEIGHT: f32 = 48.0;
const DISPLAY_HEIGHT: f32 = 60.0;
const CUSTOM_HEIGHT: f32 = 36.0;
const EMPTY_HEIGHT: f32 = 40.0;

struct ExpandedRows {
    media: Option<f32>,
    record: Option<f32>,
    display: Option<f32>,
    custom: Option<f32>,
    height: f32,
}

impl ExpandedRows {
    fn new(state: &AppState) -> Self {
        let mut bottom = BODY_TOP;
        let mut row = |visible: bool, height| {
            visible.then(|| {
                let y = bottom;
                bottom += height + ROW_GAP;
                y
            })
        };
        let media = row(state.media.active, MEDIA_HEIGHT);
        let record = row(
            state
                .record_activity
                .as_ref()
                .is_some_and(|record| record.active),
            RECORD_HEIGHT,
        );
        let display = row(
            state.display_activity.is_some() || state.display_status.is_active(),
            DISPLAY_HEIGHT,
        );
        let custom = row(!state.custom_activities.is_empty(), CUSTOM_HEIGHT);
        Self {
            media,
            record,
            display,
            custom,
            height: (bottom - ROW_GAP).max(BODY_TOP + EMPTY_HEIGHT) + PANEL_PAD,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IslandMode {
    Collapsed,
    Compact,
    Expanded,
    AbsorbedOsd,
    AbsorbedNotify,
}

/// Dynamic Island (`kaze-island`) with spring-morphing states (`Collapsed`, `Compact`, `Expanded`),
/// `floating` pill and `notch` concave-ear geometry, and native Kaze Live Activities
/// (MPRIS media, `kaze-display` share/present, `kaze-record` timer, absorbed OSD/notifications).
pub struct IslandExtension {
    expanded: bool,
    force_visible: bool,
    absorbed_osd: Option<OsdKind>,
    last_lock_bits: Option<(bool, bool, bool)>,
    absorbed_notify: Option<NotificationItem>,
    width_spring: Spring,
    height_spring: Spring,
    radius_spring: Spring,
    content_opacity: Spring,
    outgoing: Option<(u32, u32, Vec<PaintCmd>)>,
    rendered_mode: Option<IslandMode>,
    content_start: usize,
    osd_value: Spring,
    hovered: Option<String>,
    scrubbing: Option<MediaSeek>,
    record_timer_armed: bool,
    media_timer_armed: bool,
    cached_spec: Option<SurfaceSpec>,
}

impl Default for IslandExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandExtension {
    pub fn new() -> Self {
        Self {
            expanded: false,
            force_visible: false,
            absorbed_osd: None,
            last_lock_bits: None,
            absorbed_notify: None,
            width_spring: Spring::expressive_default(196.0),
            height_spring: Spring::expressive_default(34.0),
            radius_spring: Spring::expressive_default(18.0),
            content_opacity: Spring::effects_fast(1.0),
            outgoing: None,
            rendered_mode: None,
            content_start: 0,
            osd_value: Spring::effects_fast(0.0),
            hovered: None,
            scrubbing: None,
            record_timer_armed: false,
            media_timer_armed: false,
            cached_spec: None,
        }
    }

    fn has_live_activity(state: &AppState) -> bool {
        state.record_activity.as_ref().is_some_and(|r| r.active)
            || state.display_activity.is_some()
            || state.display_status.is_active()
            || state.media.active
            || !state.custom_activities.is_empty()
    }

    fn is_visible(&self, state: &AppState) -> bool {
        if state.island_always_visible() {
            return true;
        }
        if self.force_visible || self.expanded {
            return true;
        }
        if state.island_blocked_by_top_bar() {
            return false;
        }
        self.absorbed_osd.is_some()
            || self.absorbed_notify.is_some()
            || Self::has_live_activity(state)
    }

    fn visual_mode(&self, state: &AppState) -> IslandMode {
        if self.absorbed_osd.is_some() {
            IslandMode::AbsorbedOsd
        } else if self.expanded {
            IslandMode::Expanded
        } else if self.absorbed_notify.is_some() {
            IslandMode::AbsorbedNotify
        } else if Self::has_live_activity(state) {
            IslandMode::Compact
        } else {
            IslandMode::Collapsed
        }
    }

    fn target_geometry(state: &AppState, mode: IslandMode) -> (f32, f32, f32) {
        let base_r = state.config.island.corner_radius.clamp(16.0, 22.0);
        match mode {
            IslandMode::Collapsed => (196.0, 34.0, base_r.min(17.0)),
            IslandMode::Compact => (320.0, 38.0, base_r.min(19.0)),
            IslandMode::AbsorbedOsd => (296.0, 52.0, base_r.min(20.0)),
            IslandMode::AbsorbedNotify => (384.0, 96.0, base_r),
            IslandMode::Expanded => (420.0, ExpandedRows::new(state).height, base_r),
        }
    }

    fn is_animating(&self) -> bool {
        !self.width_spring.is_settled()
            || !self.height_spring.is_settled()
            || !self.radius_spring.is_settled()
            || !self.content_opacity.is_settled()
            || !self.osd_value.is_settled()
    }

    fn update_spring_targets(&mut self, state: &AppState, snap: bool) {
        let mode = self.visual_mode(state);
        let (tw, th, tr) = Self::target_geometry(state, mode);
        if snap {
            self.width_spring.snap(tw);
            self.height_spring.snap(th);
            self.radius_spring.snap(tr);
            self.content_opacity.snap(1.0);
            self.rendered_mode = None;
            self.outgoing = None;
            self.hovered = None;
            self.scrubbing = None;
        } else {
            self.width_spring.set_target(tw);
            self.height_spring.set_target(th);
            self.radius_spring.set_target(tr);
        }
    }

    fn sync_timers(&mut self, ctx: &mut ShellContext) {
        let rec_active = ctx.state.record_activity.as_ref().is_some_and(|r| r.active);
        if rec_active && !self.record_timer_armed {
            self.record_timer_armed = true;
            ctx.push_action(ShellAction::ScheduleTimer {
                id: TIMER_RECORD_TICK.to_string(),
                after_ms: 1000,
            });
        } else if !rec_active && self.record_timer_armed {
            self.record_timer_armed = false;
            ctx.push_action(ShellAction::CancelTimer {
                id: TIMER_RECORD_TICK.to_string(),
            });
        }

        // Interpolate media progress ONLY while Expanded and actively Playing (0 polling when collapsed).
        let need_media_tick = self.expanded
            && ctx.state.media.active
            && ctx.state.media.status == MediaPlayback::Playing;
        if need_media_tick && !self.media_timer_armed {
            self.media_timer_armed = true;
            ctx.push_action(ShellAction::ScheduleTimer {
                id: TIMER_MEDIA_TICK.to_string(),
                after_ms: 1000,
            });
        } else if !need_media_tick && self.media_timer_armed {
            self.media_timer_armed = false;
            ctx.push_action(ShellAction::CancelTimer {
                id: TIMER_MEDIA_TICK.to_string(),
            });
        }
    }

    fn sync_auto_collapse_timer(&self, ctx: &mut ShellContext) {
        let ms = ctx.state.config.island.auto_collapse_ms;
        if self.expanded && ms > 0 {
            ctx.push_action(ShellAction::ScheduleTimer {
                id: TIMER_AUTO_COLLAPSE.to_string(),
                after_ms: ms,
            });
        } else {
            ctx.push_action(ShellAction::CancelTimer {
                id: TIMER_AUTO_COLLAPSE.to_string(),
            });
        }
    }

    fn rebuild(&mut self, state: &mut AppState) {
        state.island_expanded = self.expanded;
        let output = select_primary_output(state).filter(|_| self.is_visible(state));
        let Some(target_output) = output else {
            self.cached_spec = None;
            self.rendered_mode = None;
            self.outgoing = None;
            self.hovered = None;
            self.scrubbing = None;
            self.content_opacity.snap(1.0);
            self.osd_value.snap(0.0);
            return;
        };
        let mode = self.visual_mode(state);
        let value = self.absorbed_osd.map_or(0.0, |kind| {
            f32::from(osd_value(state, kind).1.min(100)) / 100.0
        });
        if self.rendered_mode != Some(mode) || mode != IslandMode::AbsorbedOsd {
            self.osd_value.snap(value);
        } else {
            self.osd_value.set_target(value);
        }
        if self.rendered_mode.is_some_and(|last| last != mode) {
            self.hovered = None;
            if let Some(old) = self.cached_spec.as_mut() {
                let mut content = old.commands.split_off(self.content_start);
                // Interruptions retain a single outgoing snapshot, not nested fade groups.
                let latest = content
                    .iter_mut()
                    .rev()
                    .find_map(|cmd| match cmd {
                        PaintCmd::TransformedGroup { commands, .. } => {
                            Some(std::mem::take(commands))
                        }
                        _ => None,
                    })
                    .unwrap_or(content);
                self.outgoing = Some((old.width, old.height, latest));
                self.content_opacity.snap(0.0);
                self.content_opacity.set_target(1.0);
            }
        }
        self.rendered_mode = Some(mode);
        if mode != IslandMode::Expanded
            || self.scrubbing.as_ref().is_some_and(|seek| {
                seek.player != state.media.player
                    || Some(seek.track_id.as_str()) != state.media.seek_track.as_deref()
                    || state.media.length_us <= 0
            })
        {
            self.scrubbing = None;
        }
        let preview = self
            .scrubbing
            .as_ref()
            .map(|seek| (seek.position_us as f64 / state.media.length_us as f64) as f32);
        let (mut spec, content_start) = build_island_surface(
            state,
            &target_output,
            mode,
            self.width_spring.value,
            self.height_spring.value,
            self.radius_spring.value,
            self.is_animating(),
            self.absorbed_osd,
            self.absorbed_notify.as_ref(),
            self.osd_value.value,
            preview,
            self.hovered.as_deref(),
        );
        self.content_start = content_start;
        if self.content_opacity.is_settled() {
            self.outgoing = None;
        }
        let morphing = !self.width_spring.is_settled()
            || !self.height_spring.is_settled()
            || !self.radius_spring.is_settled();
        if let Some(pill) = spec
            .input_regions
            .as_ref()
            .and_then(|r| r.first())
            .filter(|_| morphing || self.outgoing.is_some())
        {
            let incoming = spec.commands.split_off(content_start);
            let group = |w, h, opacity, commands| PaintCmd::TransformedGroup {
                rect: Rect::new(
                    (spec.width as f32 - w as f32) * 0.5,
                    0.0,
                    w as f32,
                    h as f32,
                ),
                scale: 1.0,
                rotation_deg: 0.0,
                flip_x: false,
                flip_y: false,
                opacity,
                commands,
            };
            spec.commands.push(PaintCmd::ClipPush {
                rect: *pill,
                radii: CornerRadii::uniform(self.radius_spring.value),
            });
            if let Some((w, h, ref old)) = self.outgoing {
                if self.content_opacity.value < 0.99 {
                    spec.commands
                        .push(group(w, h, 1.0 - self.content_opacity.value, old.clone()));
                }
                spec.commands.push(group(
                    spec.width,
                    spec.height,
                    self.content_opacity.value,
                    incoming,
                ));
            } else {
                spec.commands.extend(incoming);
            }
            spec.commands.push(PaintCmd::ClipPop);
        }
        if self.expanded {
            spec.keyboard_interactivity = KeyboardMode::OnDemand;
        }
        self.cached_spec = Some(spec);
    }

    fn seek_from_pointer(&self, state: &AppState, x: f32) -> Option<MediaSeek> {
        let track = self
            .cached_spec
            .as_ref()?
            .hit_targets
            .iter()
            .find(|hit| hit.id == SEEK_ID)?
            .rect;
        let fraction = ((x - track.x) / track.w).clamp(0.0, 1.0);
        Some(MediaSeek {
            player: state.media.player.clone(),
            track_id: state.media.seek_track.clone()?,
            position_us: (f64::from(fraction) * state.media.length_us as f64).round() as i64,
        })
    }

    fn collapse(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        let had_anything = self.expanded
            || self.force_visible
            || self.absorbed_osd.is_some()
            || self.absorbed_notify.is_some();
        if !had_anything {
            return DirtyFlags::NONE;
        }
        self.expanded = false;
        self.force_visible = false;
        self.absorbed_osd = None;
        self.absorbed_notify = None;
        ctx.push_action(ShellAction::CancelTimer {
            id: TIMER_OSD_EXPIRE.to_string(),
        });
        ctx.push_action(ShellAction::CancelTimer {
            id: TIMER_NOTIFY_EXPIRE.to_string(),
        });
        ctx.push_action(ShellAction::CancelTimer {
            id: TIMER_AUTO_COLLAPSE.to_string(),
        });
        self.sync_timers(ctx);
        self.sync_auto_collapse_timer(ctx);
        let snap = !self.is_visible(ctx.state);
        self.update_spring_targets(ctx.state, snap);
        self.rebuild(ctx.state);
        DirtyFlags::ISLAND | DirtyFlags::LAYOUT
    }

    fn handle_activity_ipc(&mut self, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        let Some(id) = args.first().map(String::as_str) else {
            return IpcResult::Handled {
                ok: false,
                message: "usage: island-activity <id> <json>".into(),
                dirty: DirtyFlags::NONE,
            };
        };
        let raw_json = args.get(1).map(String::as_str).unwrap_or("{}");
        let parsed: serde_json::Value = match serde_json::from_str(raw_json) {
            Ok(v) => v,
            Err(err) => {
                return IpcResult::Handled {
                    ok: false,
                    message: format!("invalid activity JSON: {err}"),
                    dirty: DirtyFlags::NONE,
                };
            }
        };

        match id {
            "display" => {
                let mode = parsed
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("virtual-share")
                    .to_string();
                if matches!(mode.as_str(), "idle" | "off" | "none" | "") {
                    ctx.state.display_activity = None;
                    ctx.state.display_status = DisplayStatus::Idle;
                } else {
                    let ws = parsed
                        .get("ws")
                        .and_then(|v| v.as_i64())
                        .and_then(|n| i32::try_from(n).ok());
                    let control = parsed
                        .get("control")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let output = parsed
                        .get("output")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let detail = ws.map(|w| format!("WS {w}")).unwrap_or_default();
                    ctx.state.display_status = match mode.as_str() {
                        "present" | "live" => DisplayStatus::Present { detail },
                        "virtual-control" | "control" => DisplayStatus::VirtualControl { detail },
                        _ => DisplayStatus::VirtualShare { detail },
                    };
                    ctx.state.display_activity = Some(DisplayActivity {
                        mode,
                        ws,
                        control,
                        output,
                    });
                }
            }
            "record" => {
                let active = parsed
                    .get("active")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if !active {
                    ctx.state.record_activity = None;
                } else {
                    let now_secs = now_epoch_secs();
                    let started_at = parsed
                        .get("started_at")
                        .and_then(|v| v.as_u64())
                        .filter(|&t| t > 0)
                        .unwrap_or(now_secs);
                    let audio = parsed
                        .get("audio")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let gif = parsed.get("gif").and_then(|v| v.as_bool()).unwrap_or(false);
                    ctx.state.record_activity = Some(RecordActivity {
                        active: true,
                        started_at,
                        audio,
                        gif,
                    });
                }
            }
            custom_id => {
                let active = parsed
                    .get("active")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if !active {
                    ctx.state.custom_activities.remove(custom_id);
                } else {
                    let badge = parsed
                        .get("badge")
                        .and_then(|v| v.as_str())
                        .unwrap_or("LIVE")
                        .to_string();
                    let title = parsed
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or(custom_id)
                        .to_string();
                    let subtitle = parsed
                        .get("subtitle")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    ctx.state.custom_activities.insert(
                        custom_id.to_string(),
                        CustomActivity {
                            id: custom_id.to_string(),
                            badge,
                            title,
                            subtitle,
                        },
                    );
                }
            }
        }

        if self.expanded && !Self::has_live_activity(ctx.state) {
            self.expanded = false;
            self.force_visible = false;
        }
        let was_visible = self.cached_spec.is_some();
        self.sync_timers(ctx);
        self.sync_auto_collapse_timer(ctx);
        self.update_spring_targets(ctx.state, !was_visible);
        self.rebuild(ctx.state);
        IpcResult::Handled {
            ok: true,
            message: format!("activity '{id}' updated"),
            dirty: DirtyFlags::ISLAND | DirtyFlags::BAR | DirtyFlags::LAYOUT,
        }
    }

    fn handle_clear_ipc(&mut self, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        let Some(id) = args.first().map(String::as_str) else {
            return IpcResult::Handled {
                ok: false,
                message: "usage: island-clear <id|all>".into(),
                dirty: DirtyFlags::NONE,
            };
        };
        match id {
            "all" => {
                ctx.state.display_activity = None;
                ctx.state.record_activity = None;
                ctx.state.custom_activities.clear();
                ctx.state.display_status = DisplayStatus::Idle;
                self.absorbed_osd = None;
                self.absorbed_notify = None;
                self.expanded = false;
                self.force_visible = false;
            }
            "display" => {
                ctx.state.display_activity = None;
                ctx.state.display_status = DisplayStatus::Idle;
            }
            "record" => {
                ctx.state.record_activity = None;
            }
            other => {
                ctx.state.custom_activities.remove(other);
            }
        }
        if self.expanded && !Self::has_live_activity(ctx.state) {
            self.expanded = false;
            self.force_visible = false;
        }
        self.sync_timers(ctx);
        self.sync_auto_collapse_timer(ctx);
        let snap = !self.is_visible(ctx.state);
        self.update_spring_targets(ctx.state, snap);
        self.rebuild(ctx.state);
        IpcResult::Handled {
            ok: true,
            message: format!("cleared '{id}'"),
            dirty: DirtyFlags::ISLAND | DirtyFlags::BAR | DirtyFlags::LAYOUT,
        }
    }

    fn handle_click(
        &mut self,
        target_id: &str,
        button: PointerButton,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        if button == PointerButton::Right {
            return self.collapse(ctx);
        }
        if button != PointerButton::Left {
            return DirtyFlags::NONE;
        }
        match target_id {
            "island:pill" => {
                self.expanded = !self.expanded;
                self.absorbed_osd = None;
                if self.expanded {
                    self.absorbed_notify = None;
                }
                self.sync_timers(ctx);
                self.sync_auto_collapse_timer(ctx);
                self.update_spring_targets(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND | DirtyFlags::LAYOUT
            }
            "island:collapse" => self.collapse(ctx),
            "island:media:prev" => {
                self.sync_auto_collapse_timer(ctx);
                ctx.push_action(ShellAction::MediaCommand("prev".into()));
                DirtyFlags::NONE
            }
            "island:media:play" => {
                self.sync_auto_collapse_timer(ctx);
                ctx.push_action(ShellAction::MediaCommand("play-pause".into()));
                DirtyFlags::NONE
            }
            "island:media:next" => {
                self.sync_auto_collapse_timer(ctx);
                ctx.push_action(ShellAction::MediaCommand("next".into()));
                DirtyFlags::NONE
            }
            "island:display:preview" => {
                self.sync_auto_collapse_timer(ctx);
                ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-display".into(),
                    args: vec!["toggle-preview".into()],
                });
                DirtyFlags::NONE
            }
            "island:display:control" => {
                self.sync_auto_collapse_timer(ctx);
                ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-display".into(),
                    args: vec!["toggle-control".into()],
                });
                DirtyFlags::NONE
            }
            "island:display:stop" => {
                let is_present = ctx
                    .state
                    .display_activity
                    .as_ref()
                    .is_some_and(|d| d.mode == "present")
                    || matches!(ctx.state.display_status, DisplayStatus::Present { .. });
                ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-display".into(),
                    args: vec![if is_present {
                        "stop-present".into()
                    } else {
                        "stop-virtual".into()
                    }],
                });
                DirtyFlags::NONE
            }
            "island:record:stop" => {
                ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-record".into(),
                    args: vec!["stop".into()],
                });
                DirtyFlags::NONE
            }
            "island:notify:dismiss" => {
                self.absorbed_notify = None;
                ctx.push_action(ShellAction::CancelTimer {
                    id: TIMER_NOTIFY_EXPIRE.to_string(),
                });
                self.update_spring_targets(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND | DirtyFlags::LAYOUT
            }
            _ => DirtyFlags::NONE,
        }
    }
}

impl KazeExtension for IslandExtension {
    fn id(&self) -> &'static str {
        "island"
    }

    fn on_init(&mut self, ctx: &mut ShellContext) {
        self.update_spring_targets(ctx.state, true);
        self.rebuild(ctx.state);
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        if let Some(kind) = event.osd_kind(&ctx.state.config.osd, &mut self.last_lock_bits) {
            if ctx.state.island_absorbs_osd(kind) && !ctx.state.session_locked {
                self.absorbed_osd = Some(kind);
                ctx.push_action(ShellAction::ScheduleTimer {
                    id: TIMER_OSD_EXPIRE.to_string(),
                    after_ms: ctx.state.config.osd.timeout_ms.max(400),
                });
                self.update_spring_targets(ctx.state, false);
                self.rebuild(ctx.state);
                return DirtyFlags::ISLAND | DirtyFlags::LAYOUT;
            }
        }
        match event {
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } if surface_id == SURFACE_ID => {
                let mut changed = false;
                for spring in [
                    &mut self.width_spring,
                    &mut self.height_spring,
                    &mut self.radius_spring,
                    &mut self.content_opacity,
                    &mut self.osd_value,
                ] {
                    if !spring.is_settled() {
                        spring.step(*dt_secs);
                        changed = true;
                    }
                }
                if changed {
                    self.rebuild(ctx.state);
                    DirtyFlags::ISLAND
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::LayoutPresetChanged(_)
            | SystemEvent::OutputAdded(_)
            | SystemEvent::OutputUpdated(_)
            | SystemEvent::OutputRemoved { .. }
            | SystemEvent::ConfigReloaded
            | SystemEvent::ThemeChanged(_) => {
                if !ctx.state.island_always_visible() && !Self::has_live_activity(ctx.state) {
                    self.expanded = false;
                    self.force_visible = false;
                }
                if self.absorbed_osd.is_some_and(|kind| {
                    !ctx.state.config.osd.enabled || !ctx.state.island_absorbs_osd(kind)
                }) {
                    self.absorbed_osd = None;
                    ctx.push_action(ShellAction::CancelTimer {
                        id: TIMER_OSD_EXPIRE.into(),
                    });
                }
                if (!ctx.state.config.notifications.enabled || !ctx.state.island_absorbs_notify())
                    && self.absorbed_notify.take().is_some()
                {
                    ctx.push_action(ShellAction::CancelTimer {
                        id: TIMER_NOTIFY_EXPIRE.into(),
                    });
                }
                self.sync_timers(ctx);
                self.update_spring_targets(ctx.state, true);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND | DirtyFlags::LAYOUT
            }
            SystemEvent::ClockTick(_)
            | SystemEvent::CompositorSynced { .. }
            | SystemEvent::WorkspaceChanged { .. }
            | SystemEvent::FocusedMonitorChanged { .. }
            | SystemEvent::DndChanged(_)
            | SystemEvent::NotificationsCountChanged(_) => {
                if self.is_visible(ctx.state) {
                    self.rebuild(ctx.state);
                    DirtyFlags::ISLAND
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::MediaChanged(_) => {
                if self.expanded && !Self::has_live_activity(ctx.state) {
                    self.expanded = false;
                    self.force_visible = false;
                    self.sync_auto_collapse_timer(ctx);
                }
                let was_visible = self.cached_spec.is_some();
                self.sync_timers(ctx);
                self.update_spring_targets(ctx.state, !was_visible);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND | DirtyFlags::LAYOUT
            }
            SystemEvent::NotificationReceived(item)
                if ctx.state.island_absorbs_notify()
                    && ctx.state.config.notifications.enabled
                    && !ctx.state.dnd
                    && item.urgency != NotificationUrgency::Critical =>
            {
                let timeout_ms = if item.expire_timeout_ms > 0 {
                    (item.expire_timeout_ms as u64).max(500)
                } else {
                    match item.urgency {
                        NotificationUrgency::Low => ctx.state.config.notifications.low_timeout_ms,
                        _ => ctx.state.config.notifications.default_timeout_ms,
                    }
                    .max(1000)
                };
                self.absorbed_notify = Some(item.clone());
                ctx.push_action(ShellAction::ScheduleTimer {
                    id: TIMER_NOTIFY_EXPIRE.to_string(),
                    after_ms: timeout_ms,
                });
                self.update_spring_targets(ctx.state, false);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND | DirtyFlags::LAYOUT
            }
            SystemEvent::NotificationClearAll => {
                if self.absorbed_notify.take().is_some() {
                    ctx.push_action(ShellAction::CancelTimer {
                        id: TIMER_NOTIFY_EXPIRE.to_string(),
                    });
                    self.update_spring_targets(ctx.state, false);
                    self.rebuild(ctx.state);
                    DirtyFlags::ISLAND | DirtyFlags::LAYOUT
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::TimerFired { id } => match id.as_str() {
                TIMER_OSD_EXPIRE => {
                    if self.absorbed_osd.take().is_some() {
                        self.update_spring_targets(ctx.state, false);
                        self.rebuild(ctx.state);
                        DirtyFlags::ISLAND | DirtyFlags::LAYOUT
                    } else {
                        DirtyFlags::NONE
                    }
                }
                TIMER_NOTIFY_EXPIRE => {
                    if self.absorbed_notify.take().is_some() {
                        self.update_spring_targets(ctx.state, false);
                        self.rebuild(ctx.state);
                        DirtyFlags::ISLAND | DirtyFlags::LAYOUT
                    } else {
                        DirtyFlags::NONE
                    }
                }
                TIMER_RECORD_TICK => {
                    if ctx.state.record_activity.as_ref().is_some_and(|r| r.active) {
                        ctx.push_action(ShellAction::ScheduleTimer {
                            id: TIMER_RECORD_TICK.to_string(),
                            after_ms: 1000,
                        });
                        self.rebuild(ctx.state);
                        DirtyFlags::ISLAND
                    } else {
                        self.record_timer_armed = false;
                        DirtyFlags::NONE
                    }
                }
                TIMER_MEDIA_TICK => {
                    if self.expanded
                        && ctx.state.media.active
                        && ctx.state.media.status == MediaPlayback::Playing
                    {
                        ctx.push_action(ShellAction::ScheduleTimer {
                            id: TIMER_MEDIA_TICK.to_string(),
                            after_ms: 1000,
                        });
                        self.rebuild(ctx.state);
                        DirtyFlags::ISLAND
                    } else {
                        self.media_timer_armed = false;
                        DirtyFlags::NONE
                    }
                }
                TIMER_AUTO_COLLAPSE => self.collapse(ctx),
                _ => DirtyFlags::NONE,
            },
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SURFACE_ID =>
            {
                let next = self
                    .cached_spec
                    .as_ref()
                    .and_then(|spec| {
                        spec.hit_targets
                            .iter()
                            .find(|hit| hit.id != "island:pill" && hit.rect.contains(*x, *y))
                    })
                    .map(|hit| hit.id.as_str());
                if next == self.hovered.as_deref() {
                    return DirtyFlags::NONE;
                }
                self.hovered = next.map(str::to_owned);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND
            }
            SystemEvent::PointerLeave { surface_id } if surface_id == SURFACE_ID => {
                if self.hovered.take().is_some() | self.scrubbing.take().is_some() {
                    self.rebuild(ctx.state);
                    DirtyFlags::ISLAND
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PointerClickAt {
                surface_id,
                target_id,
                button: PointerButton::Left,
                x,
                ..
            } if surface_id == SURFACE_ID && target_id == SEEK_ID => {
                self.scrubbing = self.seek_from_pointer(ctx.state, *x);
                self.sync_auto_collapse_timer(ctx);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND
            }
            SystemEvent::PointerDrag {
                surface_id,
                target_id,
                x,
                ..
            } if surface_id == SURFACE_ID && target_id == SEEK_ID && self.scrubbing.is_some() => {
                self.scrubbing = self.seek_from_pointer(ctx.state, *x);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND
            }
            SystemEvent::PointerRelease {
                surface_id,
                target_id,
                x,
                ..
            } if surface_id == SURFACE_ID
                && target_id == SEEK_ID
                && self.scrubbing.take().is_some() =>
            {
                if let Some(seek) = self.seek_from_pointer(ctx.state, *x) {
                    ctx.push_action(ShellAction::MediaSeek(seek));
                }
                self.sync_auto_collapse_timer(ctx);
                self.rebuild(ctx.state);
                DirtyFlags::ISLAND
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => self.handle_click(target_id, *button, ctx),
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == SURFACE_ID && self.expanded =>
            {
                self.collapse(ctx)
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "island-toggle" => {
                let was_visible = self.cached_spec.is_some();
                if self.expanded {
                    self.expanded = false;
                    self.force_visible = false;
                } else {
                    self.expanded = true;
                    self.force_visible = true;
                    self.absorbed_osd = None;
                    self.absorbed_notify = None;
                }
                self.sync_timers(ctx);
                ctx.push_action(ShellAction::CancelTimer {
                    id: TIMER_AUTO_COLLAPSE.to_string(),
                });
                let snap = !was_visible && !self.is_visible(ctx.state);
                self.update_spring_targets(ctx.state, snap);
                self.rebuild(ctx.state);
                IpcResult::Handled {
                    ok: true,
                    message: if self.expanded {
                        "expanded".into()
                    } else {
                        "collapsed".into()
                    },
                    dirty: DirtyFlags::ISLAND | DirtyFlags::LAYOUT,
                }
            }
            "island-activity" => self.handle_activity_ipc(args, ctx),
            "island-clear" => self.handle_clear_ipc(args, ctx),
            "island-style" => {
                let Some(raw) = args.first().map(String::as_str) else {
                    return IpcResult::Handled {
                        ok: true,
                        message: ctx.state.config.island.style.as_str().into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                match IslandStyle::from_name(raw) {
                    Some(style) => {
                        if ctx.state.config.island.style != style {
                            ctx.state.config.island.style = style;
                            ctx.push_action(ShellAction::IslandStyleChanged);
                            self.rebuild(ctx.state);
                        }
                        IpcResult::Handled {
                            ok: true,
                            message: style.as_str().into(),
                            dirty: DirtyFlags::ISLAND | DirtyFlags::LAYOUT,
                        }
                    }
                    None => IpcResult::Handled {
                        ok: false,
                        message: format!("unknown island-style '{raw}' (expected floating|notch)"),
                        dirty: DirtyFlags::NONE,
                    },
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.clone().into_iter().collect()
    }
}

/// Keep normal Island overlays off the presentation output, but show recording there.
/// Never attach an Island to the virtual share output.
fn select_primary_output(state: &AppState) -> Option<String> {
    let presenting_output = state
        .display_activity
        .as_ref()
        .filter(|d| matches!(d.mode.as_str(), "present" | "live"))
        .and_then(|d| d.output.as_deref());
    let recording = state.record_activity.as_ref().is_some_and(|r| r.active);

    let is_eligible = |name: &str| -> bool {
        if name == "kaze-share" {
            return false;
        }
        if recording {
            return true;
        }
        if presenting_output == Some(name) {
            return false;
        }
        if state.hidden_bars.contains(name)
            && matches!(state.display_status, DisplayStatus::Present { .. })
        {
            return false;
        }
        true
    };

    if let Some(ref focused) = state.focused_monitor {
        if state.outputs.contains_key(focused) && is_eligible(focused) {
            return Some(focused.clone());
        }
    }
    state.outputs.keys().find(|name| is_eligible(name)).cloned()
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn osd_value(state: &AppState, kind: OsdKind) -> (IconKind, u8, AccentRole, String) {
    let primary = AccentRole::Accent;
    let secondary = AccentRole::Info;
    let tertiary = AccentRole::Warning;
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
                (IconKind::VolumeMuted, 0u8, error_col, "MUTE".into())
            } else {
                (
                    IconKind::Volume,
                    state.audio.volume_pct,
                    primary,
                    format!("{}%", state.audio.volume_pct),
                )
            }
        }
        OsdKind::Mic => {
            if state.audio.mic_muted {
                (IconKind::MicMuted, 0u8, error_col, "MIC OFF".into())
            } else {
                (IconKind::MicMuted, 100u8, primary, "MIC ON".into())
            }
        }
        OsdKind::Brightness => (
            IconKind::Brightness,
            state.backlight.percentage,
            tertiary,
            format!("{}%", state.backlight.percentage),
        ),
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
                "LOCK"
            };
            (IconKind::LockKey, 100u8, secondary, txt.into())
        }
    }
}

fn format_mm_ss(total_secs: u64) -> String {
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

#[allow(clippy::too_many_arguments)]
fn build_island_surface(
    state: &AppState,
    output_name: &str,
    mode: IslandMode,
    cur_w: f32,
    cur_h: f32,
    cur_r: f32,
    animating: bool,
    absorbed_osd: Option<OsdKind>,
    absorbed_notify: Option<&NotificationItem>,
    osd_progress: f32,
    media_preview: Option<f32>,
    hovered: Option<&str>,
) -> (SurfaceSpec, usize) {
    let tokens = state.design.as_ref();
    let is_notch = state.config.island.style == IslandStyle::Notch;
    let bg = tokens.color(ColorRole::Background(BackgroundRole::Popover));
    let hover = |id: &str| hovered == Some(id);
    let on_surface = tokens.color(ColorRole::Foreground(ForegroundRole::Primary));
    let muted = tokens.color(ColorRole::Foreground(ForegroundRole::Muted));

    let ear_extra = if is_notch { NOTCH_FLARE * 2.0 } else { 0.0 };
    let pill_w = (cur_w + ear_extra).clamp(160.0, ANIM_CANVAS_W as f32);
    let pill_h = cur_h.clamp(32.0, ANIM_CANVAS_H as f32);

    // Keep the expanded controls in the same surface coordinates through the last
    // morph frame: a queued wl_pointer press can still carry the old surface origin.
    let fixed_canvas = animating || mode == IslandMode::Expanded;
    let (content_w, content_h) = if fixed_canvas {
        (ANIM_CANVAS_W, ANIM_CANVAS_H)
    } else {
        (pill_w.ceil() as u32, pill_h.ceil() as u32)
    };
    let surf_w = content_w;
    let surf_h = content_h;
    let pill_x = (surf_w as f32 - pill_w) * 0.5;

    let pill_rect = Rect::new(pill_x, 0.0, pill_w, pill_h);
    let inner_x = pill_x + if is_notch { NOTCH_FLARE } else { 0.0 };
    let inner_w = (pill_w - ear_extra).max(120.0);

    let mut commands = Vec::with_capacity(24);
    let mut hit_targets = Vec::with_capacity(8);

    // 1. Pill / Hardware-Notch container silhouette
    if is_notch {
        primitives::draw_notch(&mut commands, tokens, pill_rect, cur_r, NOTCH_FLARE);
    } else {
        primitives::draw_panel(
            &mut commands,
            tokens,
            pill_rect,
            cur_r,
            ElevationLevel::Level2,
        );
    }
    let content_start = commands.len();

    let ws_id = state.active_workspace_for_output(output_name);
    let now_secs = now_epoch_secs();

    match mode {
        IslandMode::Collapsed => {
            workspace_chip(
                &mut commands,
                Rect::new(inner_x + PANEL_PAD, (pill_h - 22.0) * 0.5, 44.0, 22.0),
                ws_id,
                tokens,
            );
            commands.push(primitives::text(
                tokens,
                Rect::new(inner_x + 60.0, 0.0, inner_w - 120.0, pill_h),
                state.clock.format_hh_mm(),
                on_surface,
                TypeRole::MonoTabular,
                TextAlign::Center,
                1,
            ));
            if state.dnd {
                primitives::draw_icon(
                    &mut commands,
                    Rect::new(inner_x + inner_w - 32.0, (pill_h - 16.0) * 0.5, 16.0, 16.0),
                    IconKind::BellOff,
                    tokens.color(ColorRole::Accent(AccentRole::Warning, AccentPart::Mark)),
                    false,
                    None,
                );
            }
        }
        IslandMode::Compact => {
            let leading = Rect::new(inner_x + 8.0, (pill_h - 28.0) * 0.5, 28.0, 28.0);
            let trailing = inner_x + inner_w - PANEL_PAD;
            let label_x = leading.x + leading.w + 8.0;
            if let Some(record) = state
                .record_activity
                .as_ref()
                .filter(|record| record.active)
            {
                let stop = Rect::new(trailing - 58.0, leading.y, 58.0, leading.h);
                let timer_width = if inner_w >= 240.0 { 66.0 } else { 0.0 };
                icon_chip(
                    &mut commands,
                    leading,
                    IconKind::Record,
                    tokens,
                    AccentRole::Danger,
                );
                commands.push(primitives::text(
                    tokens,
                    Rect::new(
                        label_x,
                        0.0,
                        (stop.x - label_x - timer_width - 12.0).max(0.0),
                        pill_h,
                    ),
                    if record.gif { "GIF" } else { "Recording" },
                    on_surface,
                    TypeRole::LabelSm,
                    TextAlign::Left,
                    1,
                ));
                if timer_width > 0.0 {
                    commands.push(primitives::text(
                        tokens,
                        Rect::new(stop.x - timer_width - 6.0, 0.0, timer_width, pill_h),
                        format_mm_ss(now_secs.saturating_sub(record.started_at)),
                        muted,
                        TypeRole::MonoTabular,
                        TextAlign::Right,
                        1,
                    ));
                }
                let id = "island:record:stop";
                activity_button(
                    &mut commands,
                    &mut hit_targets,
                    Control { rect: stop, id },
                    "Stop",
                    hover(id),
                    tokens,
                    true,
                );
            } else if state.display_activity.is_some() || state.display_status.is_active() {
                let (badge, role, detail) = describe_display_activity(state);
                primitives::draw_badge(
                    &mut commands,
                    tokens,
                    Rect::new(leading.x, leading.y, 58.0, leading.h),
                    badge,
                    role,
                );
                commands.push(primitives::text(
                    tokens,
                    Rect::new(leading.x + 66.0, 0.0, (inner_w - 146.0).max(0.0), pill_h),
                    detail,
                    on_surface,
                    TypeRole::LabelSm,
                    TextAlign::Left,
                    1,
                ));
                commands.push(primitives::text(
                    tokens,
                    Rect::new(trailing - 55.0, 0.0, 55.0, pill_h),
                    state.clock.format_hh_mm(),
                    muted,
                    TypeRole::MonoTabular,
                    TextAlign::Right,
                    1,
                ));
            } else if state.media.active {
                let id = "island:media:play";
                icon_button(
                    &mut commands,
                    &mut hit_targets,
                    Control { rect: leading, id },
                    playback_icon(state),
                    true,
                    hover(id),
                    tokens,
                );
                let (title, byline) = media_labels(state);
                let label = if byline.is_empty() {
                    title.to_owned()
                } else {
                    format!("{title} - {byline}")
                };
                commands.push(primitives::text(
                    tokens,
                    Rect::new(label_x, 0.0, trailing - label_x - 63.0, pill_h),
                    label,
                    on_surface,
                    TypeRole::LabelSm,
                    TextAlign::Left,
                    1,
                ));
                commands.push(primitives::text(
                    tokens,
                    Rect::new(trailing - 55.0, 0.0, 55.0, pill_h),
                    state.clock.format_hh_mm(),
                    muted,
                    TypeRole::MonoTabular,
                    TextAlign::Right,
                    1,
                ));
            } else if let Some(custom) = state.custom_activities.values().next() {
                primitives::draw_badge(
                    &mut commands,
                    tokens,
                    Rect::new(leading.x, leading.y, 64.0, leading.h),
                    &custom.badge,
                    AccentRole::Accent,
                );
                commands.push(primitives::text(
                    tokens,
                    Rect::new(leading.x + 72.0, 0.0, trailing - leading.x - 72.0, pill_h),
                    custom.title.clone(),
                    on_surface,
                    TypeRole::LabelSm,
                    TextAlign::Left,
                    1,
                ));
            }
        }
        IslandMode::AbsorbedOsd => {
            let kind = absorbed_osd.unwrap_or(OsdKind::Volume);
            let (icon, _, accent, label) = osd_value(state, kind);
            let metrics = tokens
                .components
                .metrics(kaze_core::design::ComponentId::Slider);
            let side = metrics.icon_size.0;
            let text_w = if label.len() > 8 { inner_w * 0.4 } else { 64.0 };
            let marker = tokens.foreground_for(
                ColorRole::Accent(accent, AccentPart::Mark),
                bg,
                MARK_CONTRAST,
            );
            primitives::draw_icon(
                &mut commands,
                Rect::new(inner_x + PANEL_PAD, (pill_h - side) * 0.5, side, side),
                icon,
                marker,
                false,
                None,
            );
            primitives::draw_text(
                &mut commands,
                tokens,
                Rect::new(
                    trailing_region(inner_x, inner_w, text_w),
                    0.0,
                    text_w,
                    pill_h,
                ),
                label,
                on_surface,
                TypeRole::MonoTabular,
                TextAlign::Right,
                1,
            );
            let left = inner_x + PANEL_PAD + side + metrics.icon_gap.0;
            let width =
                (trailing_region(inner_x, inner_w, text_w) - left - metrics.icon_gap.0).max(0.0);
            let track = kaze_core::design::TRACK.0;
            primitives::draw_progress(
                &mut commands,
                tokens,
                Rect::new(left, (pill_h - track) * 0.5, width, track),
                osd_progress,
                accent,
            );
        }
        IslandMode::AbsorbedNotify => {
            if let Some(item) = absorbed_notify {
                icon_chip(
                    &mut commands,
                    Rect::new(inner_x + PANEL_PAD, PANEL_PAD, 30.0, 30.0),
                    IconKind::Bell,
                    tokens,
                    AccentRole::Accent,
                );
                let app = if item.app_name.is_empty() {
                    "Notification"
                } else {
                    item.app_name.as_str()
                };
                let text_x = inner_x + 52.0;
                commands.push(primitives::text(
                    tokens,
                    Rect::new(text_x, 10.0, inner_w - 100.0, 16.0),
                    app,
                    muted,
                    TypeRole::Caption,
                    TextAlign::Left,
                    1,
                ));
                commands.push(primitives::text(
                    tokens,
                    Rect::new(text_x, 27.0, inner_w - 100.0, 21.0),
                    item.summary.clone(),
                    on_surface,
                    TypeRole::TitleMd,
                    TextAlign::Left,
                    1,
                ));
                if !item.body.trim().is_empty() {
                    primitives::draw_text(
                        &mut commands,
                        tokens,
                        Rect::new(text_x, 49.0, inner_w - 64.0, 36.0),
                        item.body.trim(),
                        muted,
                        TypeRole::BodyMd,
                        TextAlign::Left,
                        2,
                    );
                }
                let id = "island:notify:dismiss";
                icon_button(
                    &mut commands,
                    &mut hit_targets,
                    Control {
                        rect: Rect::new(inner_x + inner_w - 40.0, 10.0, 28.0, 28.0),
                        id,
                    },
                    IconKind::Close,
                    false,
                    hover(id),
                    tokens,
                );
            }
        }
        IslandMode::Expanded => {
            let rows = ExpandedRows::new(state);
            let content_x = inner_x + PANEL_PAD;
            let content_w = (inner_w - PANEL_PAD * 2.0).max(96.0);
            let right = content_x + content_w;
            workspace_chip(
                &mut commands,
                Rect::new(right - 110.0, 12.0, 66.0, 24.0),
                ws_id,
                tokens,
            );
            commands.push(primitives::text(
                tokens,
                Rect::new(content_x + 4.0, 6.0, (content_w - 120.0).max(0.0), 36.0),
                state.clock.format_hh_mm(),
                on_surface,
                TypeRole::MonoTabular,
                TextAlign::Left,
                1,
            ));
            let id = "island:collapse";
            icon_button(
                &mut commands,
                &mut hit_targets,
                Control {
                    rect: Rect::new(right - 32.0, 8.0, 32.0, 32.0),
                    id,
                },
                IconKind::Close,
                false,
                hover(id),
                tokens,
            );

            if let Some(y) = rows.media {
                let card = Rect::new(content_x, y, content_w, MEDIA_HEIGHT);
                media_card(
                    &mut commands,
                    &mut hit_targets,
                    state,
                    tokens,
                    card,
                    pill_h,
                    animating,
                    media_preview,
                    hovered,
                );
            }

            if let (Some(y), Some(record)) = (rows.record, state.record_activity.as_ref()) {
                let card = Rect::new(content_x, y, content_w, RECORD_HEIGHT);
                primitives::draw_card(&mut commands, tokens, card, tokens.geometry.card_radius.0);
                let stop = Rect::new(right - 76.0, y + 8.0, 68.0, 32.0);
                let timer_width = if content_w >= 244.0 { 82.0 } else { 0.0 };
                icon_chip(
                    &mut commands,
                    Rect::new(content_x + 8.0, y + 8.0, 32.0, 32.0),
                    IconKind::Record,
                    tokens,
                    AccentRole::Danger,
                );
                let detail = match (record.gif, record.audio) {
                    (true, _) => "GIF",
                    (false, true) => "With audio",
                    (false, false) => "",
                };
                let label_x = content_x + 50.0;
                let label_w = (stop.x - label_x - timer_width - 16.0).max(0.0);
                let label_rect = if detail.is_empty() {
                    Rect::new(label_x, y, label_w, card.h)
                } else {
                    Rect::new(label_x, y + 5.0, label_w, 22.0)
                };
                commands.push(primitives::text(
                    tokens,
                    label_rect,
                    "Recording",
                    on_surface,
                    TypeRole::TitleMd,
                    TextAlign::Left,
                    1,
                ));
                if !detail.is_empty() {
                    commands.push(primitives::text(
                        tokens,
                        Rect::new(label_x, y + 27.0, label_w, 16.0),
                        detail,
                        muted,
                        TypeRole::BodyMd,
                        TextAlign::Left,
                        1,
                    ));
                }
                if timer_width > 0.0 {
                    commands.push(primitives::text(
                        tokens,
                        Rect::new(stop.x - timer_width - 12.0, y, timer_width, card.h),
                        format_mm_ss(now_secs.saturating_sub(record.started_at)),
                        on_surface,
                        TypeRole::MonoTabular,
                        TextAlign::Right,
                        1,
                    ));
                }
                let id = "island:record:stop";
                activity_button(
                    &mut commands,
                    &mut hit_targets,
                    Control { rect: stop, id },
                    "Stop",
                    hover(id),
                    tokens,
                    true,
                );
            }

            if let Some(y) = rows.display {
                let card = Rect::new(content_x, y, content_w, DISPLAY_HEIGHT);
                primitives::draw_card(&mut commands, tokens, card, tokens.geometry.card_radius.0);
                let (badge, role, detail) = describe_display_activity(state);
                let title = match badge {
                    "LIVE" => "Presenting",
                    "CTRL" => "Remote control",
                    "REC" => "Screen recording",
                    _ => "Screen sharing",
                };
                let gap = 6.0;
                let action_area = (content_w * 0.53).min(208.0);
                let action_x = right - action_area - 8.0;
                icon_chip(
                    &mut commands,
                    Rect::new(content_x + 8.0, y + 14.0, 32.0, 32.0),
                    IconKind::Cast,
                    tokens,
                    role,
                );
                let x = content_x + 50.0;
                let w = (action_x - x - 8.0).max(0.0);
                commands.push(primitives::text(
                    tokens,
                    Rect::new(x, y + 10.0, w, 22.0),
                    title,
                    on_surface,
                    TypeRole::TitleMd,
                    TextAlign::Left,
                    1,
                ));
                commands.push(primitives::text(
                    tokens,
                    Rect::new(x, y + 33.0, w, 17.0),
                    detail,
                    muted,
                    TypeRole::BodyMd,
                    TextAlign::Left,
                    1,
                ));

                let action_width = action_area - 2.0 * gap;
                let mut x = action_x;
                for (id, label, proportion, destructive) in [
                    ("island:display:preview", "Preview PiP", 0.41, false),
                    ("island:display:control", "Control", 0.31, false),
                    ("island:display:stop", "Stop", 0.28, true),
                ] {
                    let w = action_width * proportion;
                    let control = Control {
                        rect: Rect::new(x, y + 14.0, w, 32.0),
                        id,
                    };
                    activity_button(
                        &mut commands,
                        &mut hit_targets,
                        control,
                        label,
                        hover(id),
                        tokens,
                        destructive,
                    );
                    x += w + gap;
                }
            }

            if let (Some(y), Some(custom)) = (rows.custom, state.custom_activities.values().next())
            {
                let card = Rect::new(content_x, y, content_w, CUSTOM_HEIGHT);
                primitives::draw_card(&mut commands, tokens, card, tokens.geometry.card_radius.0);
                primitives::draw_badge(
                    &mut commands,
                    tokens,
                    Rect::new(content_x + 8.0, y + 6.0, 64.0, 24.0),
                    &custom.badge,
                    AccentRole::Accent,
                );
                let label_y = if custom.subtitle.is_empty() {
                    y + 9.0
                } else {
                    y + 2.0
                };
                commands.push(primitives::text(
                    tokens,
                    Rect::new(content_x + 80.0, label_y, content_w - 88.0, 18.0),
                    custom.title.clone(),
                    on_surface,
                    TypeRole::LabelSm,
                    TextAlign::Left,
                    1,
                ));
                if !custom.subtitle.is_empty() {
                    commands.push(primitives::text(
                        tokens,
                        Rect::new(content_x + 80.0, y + 19.0, content_w - 88.0, 14.0),
                        custom.subtitle.clone(),
                        muted,
                        TypeRole::Caption,
                        TextAlign::Left,
                        1,
                    ));
                }
            }

            if !IslandExtension::has_live_activity(state) {
                commands.push(primitives::text(
                    tokens,
                    Rect::new(content_x, BODY_TOP, content_w, EMPTY_HEIGHT),
                    "No active Live Activities",
                    muted,
                    TypeRole::BodyMd,
                    TextAlign::Center,
                    1,
                ));
            }
        }
    }

    // Whole-pill click target pushed AFTER specific inner buttons so buttons win hit-testing.
    hit_targets.push(HitTarget {
        rect: pill_rect,
        id: "island:pill".into(),
    });

    let top_margin = if is_notch {
        0
    } else {
        state.config.island.margin_top.clamp(6, 12)
    };

    (
        SurfaceSpec {
            id: SURFACE_ID.to_string(),
            namespace: NAMESPACE.to_string(),
            output: Some(output_name.to_string()),
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardMode::None,
            anchor: Anchor::TOP,
            // -1 ignores the split top bar's exclusive zone so notch mode anchors flush at y=0
            // and floating mode sits cleanly at margin.top (8px).
            exclusive_zone: -1,
            width: surf_w,
            height: surf_h,
            margin: EdgeInsets {
                top: top_margin,
                ..EdgeInsets::default()
            },
            corner_radius: 0.0,
            background: Color::TRANSPARENT,
            border_color: Color::TRANSPARENT,
            border_width: 0.0,
            commands,
            hit_targets,
            animating,
            input_regions: Some(vec![pill_rect]),
            ime_cursor_rect: None,
            track_pointer_motion: true,
        },
        content_start,
    )
}

fn trailing_region(origin: f32, width: f32, content: f32) -> f32 {
    origin + width - PANEL_PAD - content
}

fn workspace_chip(commands: &mut Vec<PaintCmd>, rect: Rect, workspace: i32, tokens: &DesignTokens) {
    primitives::draw_badge(
        commands,
        tokens,
        rect,
        &format!("WS {workspace}"),
        AccentRole::Accent,
    );
}

fn icon_chip(
    commands: &mut Vec<PaintCmd>,
    rect: Rect,
    icon: IconKind,
    tokens: &DesignTokens,
    role: AccentRole,
) {
    let fill = tokens.tonal_background(
        BackgroundRole::Card,
        ControlState {
            selected: true,
            ..ControlState::default()
        },
        role,
    );
    let ink = tokens.foreground_for(
        ColorRole::Accent(role, AccentPart::Mark),
        fill,
        MARK_CONTRAST,
    );
    primitives::draw_frame(
        commands,
        rect,
        CornerRadii::uniform(tokens.geometry.control_radius.0),
        fill,
        Color::TRANSPARENT,
        0,
        Color::TRANSPARENT,
    );
    let side = tokens
        .components
        .metrics(kaze_core::design::ComponentId::IconButton)
        .icon_size
        .0;
    primitives::draw_icon(
        commands,
        Rect::new(
            rect.x + (rect.w - side) * 0.5,
            rect.y + (rect.h - side) * 0.5,
            side,
            side,
        ),
        icon,
        ink,
        true,
        None,
    );
}

fn activity_button(
    commands: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    control: Control<'_>,
    text: &str,
    hovered: bool,
    tokens: &DesignTokens,
    destructive: bool,
) {
    let state = ControlState {
        hovered,
        ..ControlState::default()
    };
    let style = if destructive {
        primitives::Button::Danger
    } else {
        primitives::Button::Secondary
    };
    let layout = primitives::draw_button(
        commands,
        tokens,
        primitives::Control::new(control.rect, BackgroundRole::Card).with_state(state),
        style,
        primitives::Content { text, icon: None },
    );
    hits.extend(layout.hit_target(control.id));
}

fn icon_button(
    commands: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    control: Control<'_>,
    icon: IconKind,
    selected: bool,
    hovered: bool,
    tokens: &DesignTokens,
) {
    let state = ControlState {
        hovered,
        selected,
        ..ControlState::default()
    };
    let layout = primitives::draw_button(
        commands,
        tokens,
        primitives::Control::new(control.rect, BackgroundRole::Popover).with_state(state),
        primitives::Button::Icon,
        primitives::Content {
            text: "",
            icon: Some(icon),
        },
    );
    hits.extend(layout.hit_target(control.id));
}

fn playback_icon(state: &AppState) -> IconKind {
    if state.media.status == MediaPlayback::Playing {
        IconKind::Pause
    } else {
        IconKind::Play
    }
}

fn media_labels(state: &AppState) -> (&str, &str) {
    let media = &state.media;
    if media.title.is_empty() {
        let title = if media.player.is_empty() {
            "Media"
        } else {
            &media.player
        };
        (title, &media.artist)
    } else {
        let byline = if media.artist.is_empty() {
            &media.player
        } else {
            &media.artist
        };
        (&media.title, byline)
    }
}

#[allow(clippy::too_many_arguments)]
fn media_card(
    commands: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    state: &AppState,
    tokens: &DesignTokens,
    card: Rect,
    pill_height: f32,
    animating: bool,
    preview: Option<f32>,
    hovered: Option<&str>,
) {
    let ink = tokens.color(ColorRole::Foreground(ForegroundRole::Primary));
    let muted = tokens.color(ColorRole::Foreground(ForegroundRole::Muted));
    let hover = |id| hovered == Some(id);
    primitives::draw_card(commands, tokens, card, tokens.geometry.card_radius.0);
    icon_chip(
        commands,
        Rect::new(card.x + card.w - 50.0, card.y + 12.0, 36.0, 36.0),
        IconKind::Music,
        tokens,
        AccentRole::Accent,
    );
    let x = card.x + 14.0;
    let width = card.w - 74.0;
    let (title, byline) = media_labels(state);
    let title_y = card.y + if byline.is_empty() { 14.0 } else { 7.0 };
    commands.push(primitives::text(
        tokens,
        Rect::new(x, title_y, width, 32.0),
        title,
        ink,
        TypeRole::TitleLg,
        TextAlign::Left,
        1,
    ));
    if !byline.is_empty() {
        commands.push(primitives::text(
            tokens,
            Rect::new(x, card.y + 37.0, width, 20.0),
            byline,
            muted,
            TypeRole::LabelSm,
            TextAlign::Left,
            1,
        ));
    }

    let progress = preview.or_else(|| state.media.interpolated_progress(now_epoch_ms()));
    let track = Rect::new(
        card.x + 14.0,
        card.y + 62.0,
        card.w - 28.0,
        MEDIA_TRACK_HEIGHT,
    );
    if let Some(fraction) = progress.filter(|_| card.w >= 240.0) {
        let duration = state.media.length_us.max(0) as u64;
        let elapsed = (duration as f64 * f64::from(fraction)) as u64;
        let time_width = (card.w * 0.20).min(78.0);
        commands.push(primitives::text(
            tokens,
            Rect::new(track.x, card.y + 80.0, time_width, 24.0),
            format_mm_ss(elapsed / 1_000_000),
            ink,
            TypeRole::MonoTabular,
            TextAlign::Left,
            1,
        ));
        commands.push(primitives::text(
            tokens,
            Rect::new(
                track.x + track.w - time_width,
                card.y + 80.0,
                time_width,
                24.0,
            ),
            format_mm_ss(duration / 1_000_000),
            muted,
            TypeRole::MonoTabular,
            TextAlign::Right,
            1,
        ));
    }
    let hit = Rect::new(track.x, card.y + 58.0, track.w, 16.0);
    let seekable = state.media.seek_track.is_some() && progress.is_some();
    if !animating && hit.y + hit.h <= pill_height {
        hits.push(HitTarget {
            rect: hit,
            id: if seekable {
                SEEK_ID
            } else {
                "island:media:progress"
            }
            .into(),
        });
    }
    primitives::draw_progress(
        commands,
        tokens,
        track,
        progress.unwrap_or(0.0),
        AccentRole::Accent,
    );
    if let Some(fraction) = progress.filter(|_| seekable && track.w > 0.0) {
        let dot = kaze_core::design::THUMB.0;
        let center = track.x + track.w * fraction;
        primitives::draw_status_dot(
            commands,
            tokens,
            Rect::new(
                center - dot * 0.5,
                track.y + (track.h - dot) * 0.5,
                dot,
                dot,
            ),
            BackgroundRole::Track,
            AccentRole::Accent,
        );
    }

    let button_y = card.y + 76.0;
    if button_y + 32.0 <= pill_height {
        let center = card.x + card.w * 0.5;
        for (index, (id, kind)) in [
            ("island:media:prev", IconKind::Prev),
            ("island:media:play", playback_icon(state)),
            ("island:media:next", IconKind::Next),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(
                center - 16.0 + (index as f32 - 1.0) * 40.0,
                button_y,
                32.0,
                32.0,
            );
            icon_button(
                commands,
                hits,
                Control { rect, id },
                kind,
                index == 1,
                hover(id),
                tokens,
            );
        }
    }
}

fn describe_display_activity(state: &AppState) -> (&'static str, AccentRole, String) {
    let (badge, detail) = if let Some(ref act) = state.display_activity {
        let ws_label = act
            .ws
            .map(|w| format!("WS {w}"))
            .unwrap_or_else(|| "Screen".into());
        let suffix = if act.control { " | CTRL" } else { "" };
        match act.mode.as_str() {
            "present" | "live" => ("LIVE", format!("{ws_label}{suffix}")),
            "virtual-control" | "control" => ("CTRL", ws_label),
            _ => ("SHARE", format!("{ws_label}{suffix}")),
        }
    } else {
        match &state.display_status {
            DisplayStatus::Present { detail } => ("LIVE", detail.clone()),
            DisplayStatus::VirtualControl { detail } => ("CTRL", detail.clone()),
            DisplayStatus::VirtualShare { detail } => ("SHARE", detail.clone()),
            DisplayStatus::Recording { detail } => ("REC", detail.clone()),
            DisplayStatus::Idle => ("IDLE", String::new()),
        }
    };
    let role = match badge {
        "LIVE" => AccentRole::Accent,
        "CTRL" => AccentRole::Warning,
        "REC" => AccentRole::Danger,
        _ => AccentRole::Info,
    };
    (badge, role, detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Config, LayoutPreset, MediaState, OutputInfo};

    fn state_with_outputs() -> AppState {
        let mut cfg = Config::default();
        cfg.layout.preset = LayoutPreset::Island;
        let mut st = AppState::new(cfg);
        st.outputs.insert(
            "Virtual-1".into(),
            OutputInfo {
                name: "Virtual-1".into(),
                width: 1920,
                height: 1080,
                scale: 1,
                ..OutputInfo::default()
            },
        );
        st.outputs.insert(
            "kaze-share".into(),
            OutputInfo {
                name: "kaze-share".into(),
                width: 1920,
                height: 1080,
                scale: 1,
                ..OutputInfo::default()
            },
        );
        st
    }

    #[test]
    fn island_targets_primary_output_never_kaze_share_and_supports_floating_and_notch() {
        let mut st = state_with_outputs();
        let mut ext = IslandExtension::new();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_init(&mut ctx);
        }
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].namespace, "kaze-island");
        assert_eq!(specs[0].output.as_deref(), Some("Virtual-1"));
        assert_eq!(specs[0].margin.top, 8);

        {
            let mut ctx = ShellContext::new(&mut st);
            let res = ext.on_ipc("island-style", &["notch".into()], &mut ctx);
            assert!(matches!(res, IpcResult::Handled { ok: true, .. }));
            assert!(ctx.actions.contains(&ShellAction::IslandStyleChanged));
        }
        let notch_specs = ext.surfaces();
        assert_eq!(notch_specs[0].margin.top, 0);
        assert_eq!(notch_specs[0].exclusive_zone, -1);
        assert!(notch_specs[0]
            .commands
            .iter()
            .any(|c| matches!(c, PaintCmd::NotchPill { .. })));
    }

    #[test]
    fn recording_overrides_presentation_exclusion_until_cleared() {
        let mut state = state_with_outputs();
        state.focused_monitor = Some("kaze-share".into());
        state.hidden_bars.insert("Virtual-1".into());
        let mut ext = IslandExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc(
            "island-activity",
            &[
                "display".into(),
                r#"{"mode":"present","output":"Virtual-1"}"#.into(),
            ],
            &mut ctx,
        );
        assert!(ext.surfaces().is_empty());
        ext.on_ipc(
            "island-activity",
            &["record".into(), r#"{"label":"REC","active":true}"#.into()],
            &mut ctx,
        );
        assert_eq!(ext.surfaces()[0].output.as_deref(), Some("Virtual-1"));
        assert!(ext.surfaces()[0]
            .commands
            .iter()
            .any(|cmd| matches!(cmd, PaintCmd::Design(kaze_core::surface::DesignPaint::Text { text, .. }) if text == "Recording")));
        assert!(ext.record_timer_armed);
        ctx.state
            .record_activity
            .as_mut()
            .expect("recording")
            .started_at = now_epoch_secs().saturating_sub(61);
        ctx.actions.clear();
        ext.on_event(
            &SystemEvent::TimerFired {
                id: TIMER_RECORD_TICK.into(),
            },
            &mut ctx,
        );
        assert!(ext.surfaces()[0].commands.iter().any(|cmd| matches!(cmd,
            PaintCmd::Design(kaze_core::surface::DesignPaint::Text { text, .. }) if text.starts_with("01:")
        )));
        assert!(
            matches!(ctx.actions.as_slice(), [ShellAction::ScheduleTimer { id, after_ms: 1000 }] if id == TIMER_RECORD_TICK)
        );
        ext.on_ipc("island-clear", &["record".into()], &mut ctx);
        assert!(!ext.record_timer_armed);
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn expanded_transport_icon_hits_play_pause_at_each_morph_size() {
        let mut state = state_with_outputs();
        state.media.active = true;
        let mut ext = IslandExtension::new();
        ext.on_ipc(
            "island-activity",
            &[
                "media".into(),
                r#"{"title":"Activity title","compact":true}"#.into(),
            ],
            &mut ShellContext::new(&mut state),
        );
        ext.on_ipc("island-toggle", &[], &mut ShellContext::new(&mut state));
        assert!(state.island_expanded);
        let (_, height, radius) = IslandExtension::target_geometry(&state, IslandMode::Expanded);
        let mut previous_geometry = None;
        for (status, icon) in [
            (MediaPlayback::Playing, IconKind::Pause),
            (MediaPlayback::Paused, IconKind::Play),
        ] {
            state.media.status = status;
            for (width, animating) in [(320.0, true), (420.0, false)] {
                let (spec, _) = build_island_surface(
                    &state,
                    "Virtual-1",
                    IslandMode::Expanded,
                    width,
                    height,
                    radius,
                    animating,
                    None,
                    None,
                    0.0,
                    None,
                    None,
                );
                let glyph = spec
                    .commands
                    .iter()
                    .find_map(|cmd| match cmd {
                        PaintCmd::Design(kaze_core::surface::DesignPaint::Icon {
                            kind,
                            rect,
                            ..
                        }) if *kind == icon => Some(rect),
                        _ => None,
                    })
                    .expect("playback glyph");
                let (x, y) = (glyph.x + glyph.w / 2.0, glyph.y + glyph.h / 2.0);
                let geometry = (spec.width, spec.anchor, spec.margin.top, x, y);
                if let Some(previous) = previous_geometry.replace(geometry) {
                    assert_eq!(
                        geometry, previous,
                        "queued pointer coordinates must still hit"
                    );
                }
                assert!(spec
                    .input_regions
                    .as_ref()
                    .is_none_or(|regions| regions.iter().any(|r| r.contains(x, y))));
                let target = spec
                    .hit_targets
                    .iter()
                    .find(|t| t.rect.contains(x, y))
                    .expect("button hit");
                assert_eq!(target.id, "island:media:play");
                assert!(spec.commands.iter().any(|cmd| matches!(cmd,
                    PaintCmd::Design(kaze_core::surface::DesignPaint::Frame { rect, .. })
                        if rect.h == MEDIA_TRACK_HEIGHT && rect.y + rect.h < target.rect.y
                )));
                let mut ctx = ShellContext::new(&mut state);
                ext.on_event(
                    &SystemEvent::PointerClick {
                        surface_id: spec.id,
                        target_id: target.id.clone(),
                        button: PointerButton::Left,
                    },
                    &mut ctx,
                );
                assert!(ctx
                    .actions
                    .contains(&ShellAction::MediaCommand("play-pause".into())));
            }
        }
    }

    #[test]
    fn expanded_activity_rows_fit_without_moving_the_media_controls() {
        let mut state = state_with_outputs();
        state.media.active = true;
        let media_only = ExpandedRows::new(&state);
        state.record_activity = Some(RecordActivity {
            active: true,
            started_at: 0,
            audio: false,
            gif: false,
        });
        state.display_status = DisplayStatus::VirtualShare {
            detail: "Virtual-1".into(),
        };
        state.custom_activities.insert(
            "test".into(),
            CustomActivity {
                title: "Activity".into(),
                ..CustomActivity::default()
            },
        );

        let rows = ExpandedRows::new(&state);
        assert_eq!(rows.media, media_only.media);
        let (width, height, radius) =
            IslandExtension::target_geometry(&state, IslandMode::Expanded);
        assert!(height <= ANIM_CANVAS_H as f32);
        assert_eq!(
            height,
            rows.custom.expect("last card") + CUSTOM_HEIGHT + PANEL_PAD
        );
        let (surface, _) = build_island_surface(
            &state,
            "Virtual-1",
            IslandMode::Expanded,
            width,
            height,
            radius,
            false,
            None,
            None,
            0.0,
            None,
            None,
        );
        for target in &surface.hit_targets {
            assert!(target.rect.y + target.rect.h <= height);
        }
    }

    #[test]
    fn explicitly_absorbs_hardware_osd_without_an_always_visible_island() {
        let mut state = state_with_outputs();
        state.layout_preset = kaze_core::LayoutPreset::Omarchy;
        state.config.island.enabled = false;
        state.config.island.absorb_osd = Some(true);
        let mut ext = IslandExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        assert!(ext.surfaces().is_empty());
        ext.on_event(
            &SystemEvent::BacklightChanged {
                state: ctx.state.backlight.clone(),
                trigger_osd: true,
            },
            &mut ctx,
        );
        assert_eq!(ext.visual_mode(ctx.state), IslandMode::AbsorbedOsd);
        assert_eq!(ext.surfaces()[0].namespace, "kaze-island");
        ext.on_event(
            &SystemEvent::TimerFired {
                id: TIMER_OSD_EXPIRE.into(),
            },
            &mut ctx,
        );
        assert!(ext.surfaces().is_empty());

        ext.on_ipc("island-toggle", &[], &mut ctx);
        ext.on_event(&SystemEvent::OsdRequested(OsdKind::Volume), &mut ctx);
        assert_eq!(ext.visual_mode(ctx.state), IslandMode::AbsorbedOsd);
        assert_eq!(
            ext.surfaces()[0].keyboard_interactivity,
            KeyboardMode::OnDemand
        );
        ext.on_event(
            &SystemEvent::TimerFired {
                id: TIMER_OSD_EXPIRE.into(),
            },
            &mut ctx,
        );
        assert_eq!(ext.visual_mode(ctx.state), IslandMode::Expanded);
    }

    #[test]
    fn expanded_island_auto_collapses_when_mpris_exits() {
        let mut st = state_with_outputs();
        let mut ext = IslandExtension::new();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_init(&mut ctx);
        }
        st.media = MediaState {
            active: true,
            player: "mock".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            status: MediaPlayback::Playing,
            position_us: 0,
            length_us: 60_000_000,
            rate_milli: 1000,
            updated_at_epoch_ms: now_epoch_ms(),
            seek_track: None,
        };
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_event(
                &SystemEvent::MediaChanged(ctx.state.media.clone()),
                &mut ctx,
            );
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "island:pill".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert_eq!(ext.visual_mode(ctx.state), IslandMode::Expanded);
        }
        st.media = MediaState::default();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_event(
                &SystemEvent::MediaChanged(ctx.state.media.clone()),
                &mut ctx,
            );
            assert_eq!(ext.visual_mode(ctx.state), IslandMode::Collapsed);
        }
    }

    #[test]
    fn media_drag_previews_and_seeks_once_on_release() {
        let mut state = state_with_outputs();
        state.media = kaze_core::MediaState {
            active: true,
            player: "mock".into(),
            seek_track: Some("/track/1".into()),
            length_us: 100_000_000,
            ..kaze_core::MediaState::default()
        };
        let mut ext = IslandExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_init(&mut ctx);
        ext.on_ipc("island-toggle", &[], &mut ctx);
        let frame = SystemEvent::FrameTick {
            surface_id: SURFACE_ID.into(),
            dt_secs: 1.0 / 60.0,
        };
        assert!(ext.surfaces()[0]
            .commands
            .iter()
            .any(|cmd| matches!(cmd, PaintCmd::TransformedGroup { .. })));
        for _ in 0..60 {
            ext.on_event(&frame, &mut ctx);
        }
        assert!(!ext.surfaces()[0].animating);
        let track = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|hit| hit.id == SEEK_ID)
            .expect("seek track")
            .rect;
        ext.on_event(
            &SystemEvent::PointerClickAt {
                surface_id: SURFACE_ID.into(),
                target_id: SEEK_ID.into(),
                button: PointerButton::Left,
                x: track.x,
                y: track.y,
            },
            &mut ctx,
        );
        let x = track.x + track.w * 0.5;
        ext.on_event(
            &SystemEvent::PointerDrag {
                surface_id: SURFACE_ID.into(),
                target_id: SEEK_ID.into(),
                x,
                y: track.y,
            },
            &mut ctx,
        );
        assert!(!ctx
            .actions
            .iter()
            .any(|action| matches!(action, ShellAction::MediaSeek(_))));
        ext.on_event(
            &SystemEvent::PointerRelease {
                surface_id: SURFACE_ID.into(),
                target_id: SEEK_ID.into(),
                x,
                y: track.y,
            },
            &mut ctx,
        );
        assert!(ctx.actions.contains(&ShellAction::MediaSeek(MediaSeek {
            player: "mock".into(),
            track_id: "/track/1".into(),
            position_us: 50_000_000
        })));
        ctx.state.media.seek_track = None;
        ext.on_event(
            &SystemEvent::MediaChanged(ctx.state.media.clone()),
            &mut ctx,
        );
        assert!(ext.surfaces()[0]
            .hit_targets
            .iter()
            .any(|hit| hit.id == "island:media:progress"));
        let non_seek = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|hit| hit.rect.contains(x, track.y + 1.0))
            .expect("progress hit")
            .id
            .clone();
        assert_eq!(non_seek, "island:media:progress");
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: SURFACE_ID.into(),
                target_id: non_seek,
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        assert_eq!(ext.visual_mode(ctx.state), IslandMode::Expanded);
    }

    #[test]
    fn island_toggle_springs_converge_and_stop_animating() {
        let mut st = state_with_outputs();
        let mut ext = IslandExtension::new();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_init(&mut ctx);
        }
        assert!(!ext.surfaces()[0].animating);

        {
            let mut ctx = ShellContext::new(&mut st);
            let res = ext.on_ipc("island-toggle", &[], &mut ctx);
            assert!(matches!(res, IpcResult::Handled { ok: true, .. }));
        }
        assert!(ext.surfaces()[0].animating);
        assert!(ext.surfaces()[0].input_regions.is_some());

        for _ in 0..160 {
            if !ext.surfaces()[0].animating {
                break;
            }
            let mut ctx = ShellContext::new(&mut st);
            ext.on_event(
                &SystemEvent::FrameTick {
                    surface_id: SURFACE_ID.into(),
                    dt_secs: 1.0 / 60.0,
                },
                &mut ctx,
            );
        }
        assert!(!ext.surfaces()[0].animating, "island springs must settle");
        assert!(ext.surfaces()[0].width >= 400);
    }

    #[test]
    fn record_and_media_timers_arm_only_when_active_and_cancel_on_clear() {
        let mut st = state_with_outputs();
        let mut ext = IslandExtension::new();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_init(&mut ctx);
        }

        // Start recording activity -> arms 1s timer
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_ipc(
                "island-activity",
                &[
                    "record".into(),
                    r#"{"active":true,"started_at":1700000000,"audio":true}"#.into(),
                ],
                &mut ctx,
            );
            assert!(ctx.actions.iter().any(|a| matches!(
                a,
                ShellAction::ScheduleTimer { id, after_ms: 1000 } if id == TIMER_RECORD_TICK
            )));
        }
        // Clear recording -> immediately cancels 1s timer
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_ipc("island-clear", &["record".into()], &mut ctx);
            assert!(ctx.actions.iter().any(|a| matches!(
                a,
                ShellAction::CancelTimer { id } if id == TIMER_RECORD_TICK
            )));
        }

        // Playing media while collapsed must NOT arm media progress timer (0 polling when collapsed)
        st.media = MediaState {
            active: true,
            player: "spotify".into(),
            title: "Nh\u{1ea1}c Vi\u{1ec7}t Nam \u{1f3b5}".into(),
            artist: "Ngh\u{1ec7} s\u{129}".into(),
            status: MediaPlayback::Playing,
            position_us: 30_000_000,
            length_us: 180_000_000,
            rate_milli: 1000,
            updated_at_epoch_ms: now_epoch_ms(),
            seek_track: None,
        };
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_event(
                &SystemEvent::MediaChanged(ctx.state.media.clone()),
                &mut ctx,
            );
            assert!(!ctx.actions.iter().any(|a| matches!(
                a,
                ShellAction::ScheduleTimer { id, .. } if id == TIMER_MEDIA_TICK
            )));
        }
        // Expanding arms media progress timer; collapsing cancels it immediately
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_ipc("island-toggle", &[], &mut ctx);
            assert!(ctx.actions.iter().any(|a| matches!(
                a,
                ShellAction::ScheduleTimer { id, .. } if id == TIMER_MEDIA_TICK
            )));
        }
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_ipc("island-toggle", &[], &mut ctx);
            assert!(ctx.actions.iter().any(|a| matches!(
                a,
                ShellAction::CancelTimer { id } if id == TIMER_MEDIA_TICK
            )));
        }
    }

    #[test]
    fn display_activity_buttons_emit_kaze_display_commands() {
        let mut st = state_with_outputs();
        let mut ext = IslandExtension::new();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_init(&mut ctx);
            ext.on_ipc(
                "island-activity",
                &[
                    "display".into(),
                    r#"{"mode":"virtual-share","ws":9,"control":false}"#.into(),
                ],
                &mut ctx,
            );
            ext.on_ipc("island-toggle", &[], &mut ctx);
        }
        let mut ctx = ShellContext::new(&mut st);
        ext.on_event(
            &SystemEvent::PointerClick {
                surface_id: SURFACE_ID.into(),
                target_id: "island:display:preview".into(),
                button: PointerButton::Left,
            },
            &mut ctx,
        );
        assert!(ctx.actions.contains(&ShellAction::SpawnCommand {
            program: "kaze-display".into(),
            args: vec!["toggle-preview".into()],
        }));
    }

    #[test]
    fn explicitly_absorbs_normal_notification_on_a_transient_island() {
        let mut st = state_with_outputs();
        st.layout_preset = kaze_core::LayoutPreset::Omarchy;
        st.config.island.absorb_notify = Some(true);
        st.config.island.absorb_osd = Some(true);
        let mut ext = IslandExtension::new();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_init(&mut ctx);
        }
        assert!(ext.surfaces().is_empty());
        let notif = NotificationItem {
            id: 7,
            app_name: "Zalo".into(),
            summary: "Ti\u{1ebf}ng Vi\u{1ec7}t \u{1f680}".into(),
            body: "N\u{1ed9}i dung tin nh\u{1eaf}n".into(),
            app_icon: String::new(),
            urgency: NotificationUrgency::Normal,
            actions: vec![],
            expire_timeout_ms: -1,
            resident: false,
            transient: false,
            sync_tag: None,
            timestamp_epoch_secs: 1_700_000_000,
            progress_value: None,
        };
        {
            let mut ctx = ShellContext::new(&mut st);
            let critical = NotificationItem {
                urgency: NotificationUrgency::Critical,
                ..notif.clone()
            };
            ext.on_event(&SystemEvent::NotificationReceived(critical), &mut ctx);
            assert!(ext.surfaces().is_empty());
            let dirty = ext.on_event(&SystemEvent::NotificationReceived(notif), &mut ctx);
            assert!(dirty.contains(DirtyFlags::ISLAND));
            assert_eq!(ext.visual_mode(ctx.state), IslandMode::AbsorbedNotify);
            assert_eq!(ext.surfaces()[0].namespace, "kaze-island");
            let dirty = ext.on_event(&SystemEvent::OsdRequested(OsdKind::Volume), &mut ctx);
            assert!(dirty.contains(DirtyFlags::ISLAND));
            assert_eq!(ext.visual_mode(ctx.state), IslandMode::AbsorbedOsd);
        }
    }

    #[test]
    fn suppresses_auto_island_overlap_when_top_bar_occupies_center() {
        let mut st = state_with_outputs();
        st.layout_preset = kaze_core::LayoutPreset::Omarchy;
        st.config.island.enabled = false;
        st.config.bar.position = kaze_core::BarPosition::Top;
        st.media = MediaState {
            active: true,
            player: "mpv".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            status: MediaPlayback::Playing,
            ..MediaState::default()
        };
        let mut ext = IslandExtension::new();
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_init(&mut ctx);
        }
        assert!(
            ext.surfaces().is_empty(),
            "island must not auto-overlap Top bar when island.enabled == false"
        );
        // Switching to Swiss top strip also blocks auto-overlap.
        st.layout_preset = kaze_core::LayoutPreset::Swiss;
        st.config.bar.position = kaze_core::BarPosition::Left;
        let preset = st.layout_preset;
        {
            let mut ctx = ShellContext::new(&mut st);
            ext.on_event(&SystemEvent::LayoutPresetChanged(preset), &mut ctx);
        }
        assert!(ext.surfaces().is_empty());
    }
}
