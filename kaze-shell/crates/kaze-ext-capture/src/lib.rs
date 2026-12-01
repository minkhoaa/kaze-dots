#![deny(clippy::unwrap_used)]

pub mod color_picker;
pub mod editor;

use color_picker::{format_color, ColorFormat};
use editor::{default_screenshot_path, AnnotationCanvas, ToolKind};
use kaze_core::compositor::CompositorKind;
use kaze_core::design::{
    BackgroundRole, CaptureRole, ColorRole, ControlState, DesignTokens, ElevationLevel,
    ForegroundRole, TypeRole, FOCUS_LINE, HAIRLINE,
};
use kaze_core::surface::PICKER_CURSOR_GUARD_PREFIX;
use kaze_core::text_input::{TextInputOutcome, TextInputState};
use kaze_core::{
    t, Anchor, AppState, CapturedOutputFrame, Color, CornerRadii, DirtyFlags, EdgeInsets,
    HitTarget, I18nKey, IconKind, IpcResult, KazeExtension, KeyboardMode, Layer, PaintCmd,
    PointerButton, Rect, ShellAction, ShellContext, SurfaceSpec, SystemEvent, TextAlign,
    WindowGeometry,
};
use kaze_ui::primitives::{self as paint, Button, Content, Control, Input};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SURFACE_REGION: &str = "capture:region";
const SURFACE_EDITOR: &str = "capture:editor";
const PICKER_PREFIX: &str = "picker:output:";
const LOUPE_INSET: f32 = 8.0;
const LOUPE_GAP: f32 = 8.0;
const LOUPE_SWATCH: f32 = 24.0;
const LOUPE_HEIGHT: f32 = 40.0;
const EDITOR_INSET: f32 = 8.0;
const EDITOR_GAP: f32 = 4.0;
const EDITOR_TOOL_SIZE: f32 = 32.0;
const EDITOR_ACTION_SIZE: f32 = 64.0;
const EDITOR_FOOTER_HEIGHT: u32 = 24;
const EDITOR_MIN_IMAGE_HEIGHT: u32 = 32;
const EDITOR_ACTION_COUNT: usize = 7;
const PICKER_CURSOR_TIMEOUT: &str = "capture:picker-cursor-timeout";

const KEY_ESCAPE: u32 = 0xff1b;
const KEY_TAB: u32 = 0xff09;
const KEY_F4: u32 = 0xffc1;
const KEY_ENTER: u32 = 0xff0d;
const KEY_KP_ENTER: u32 = 0xff8d;

#[derive(Debug, Clone)]
enum PendingCaptureMode {
    Full {
        save_only: Option<PathBuf>,
        annotation_output: Option<PathBuf>,
    },
    Output {
        target: Option<String>,
        save_only: Option<PathBuf>,
    },
    Region {
        geom_only: bool,
    },
    Window,
    ColorPicker {
        format: ColorFormat,
        waiting_for_cursor: bool,
    },
}

enum ActiveCaptureUi {
    None,
    Region {
        frames: Vec<CapturedOutputFrame>,
        previews: Vec<Arc<[u8]>>,
        windows: Vec<WindowGeometry>,
        geom_only: bool,
        window_snap: bool,
        drag_start: Option<(f32, f32)>,
        cursor: (f32, f32),
        hover_window: Option<WindowGeometry>,
    },
    ColorPicker {
        frames: Vec<CapturedOutputFrame>,
        previews: Vec<Arc<[u8]>>,
        format: ColorFormat,
        cursor: Option<(String, f32, f32)>,
    },
    Editor {
        canvas: AnnotationCanvas,
        save_path: Option<PathBuf>,
        preview_premul: Arc<[u8]>,
        tool: ToolKind,
        color_idx: usize,
        stroke_width: f32,
        opaque_fill: bool,
        drag_start: Option<(f32, f32)>,
        cursor: (f32, f32),
        stroke_pts: Vec<(f32, f32)>,
        text_editing: Option<(f32, f32, TextInputState)>,
        status: Option<String>,
    },
}

const SWATCH_COLORS: &[[u8; 4]] = &[
    [243, 139, 168, 255],
    [122, 162, 247, 255],
    [166, 227, 161, 255],
    [249, 226, 175, 255],
    [255, 255, 255, 255],
    [230, 25, 25, 255],
];

pub struct CaptureExtension {
    next_req_id: u64,
    pending_req: Option<(u64, PendingCaptureMode)>,
    ui: ActiveCaptureUi,
    recent_swatches: VecDeque<String>,
    cached_specs: Vec<SurfaceSpec>,
}

impl Default for CaptureExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptureExtension {
    pub fn new() -> Self {
        Self {
            next_req_id: 1,
            pending_req: None,
            ui: ActiveCaptureUi::None,
            recent_swatches: VecDeque::with_capacity(8),
            cached_specs: Vec::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.ui, ActiveCaptureUi::None)
    }

    pub fn recent_swatches(&self) -> &VecDeque<String> {
        &self.recent_swatches
    }

    fn close_all(&mut self, ctx: &mut ShellContext, cancel_reply: bool) -> DirtyFlags {
        if cancel_reply {
            ctx.push_action(ShellAction::CaptureReply { text: None });
        }
        if matches!(self.ui, ActiveCaptureUi::None) && self.pending_req.is_none() {
            return DirtyFlags::NONE;
        }
        if let Some((
            _,
            PendingCaptureMode::ColorPicker {
                waiting_for_cursor: true,
                ..
            },
        )) = self.pending_req.take()
        {
            ctx.push_action(ShellAction::CancelTimer {
                id: PICKER_CURSOR_TIMEOUT.into(),
            });
        }
        self.ui = ActiveCaptureUi::None;
        self.cached_specs.clear();
        self.cached_specs.shrink_to_fit();
        DirtyFlags::CAPTURE | DirtyFlags::LAYOUT
    }

    fn copy_png(&self, ctx: &mut ShellContext) {
        if let ActiveCaptureUi::Editor { canvas, .. } = &self.ui {
            match canvas.encode_png() {
                Ok(bytes) => ctx.push_action(ShellAction::SetClipboardSelection {
                    mime: "image/png".into(),
                    bytes,
                }),
                Err(err) => eprintln!("kaze-ext-capture: {err}"),
            }
        }
    }

    fn close_editor(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if ctx.state.config.capture.auto_copy_on_close {
            self.copy_png(ctx);
        }
        self.close_all(ctx, false)
    }

    fn save_editor(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if let ActiveCaptureUi::Editor {
            canvas,
            save_path,
            status,
            ..
        } = &mut self.ui
        {
            let out = save_path.clone().unwrap_or_else(|| {
                default_screenshot_path(ctx.state.config.capture.save_dir.as_deref())
            });
            *status = Some(match canvas.save_png_to(&out) {
                Ok(()) => {
                    let summary = t(I18nKey::AnnotateSaved).to_string();
                    ctx.push_action(ShellAction::SendNotification {
                        app_name: "kaze-shell".into(),
                        summary: summary.clone(),
                        body: out.display().to_string(),
                        transient: true,
                    });
                    format!("{summary}: {}", out.display())
                }
                Err(err) => err,
            });
            self.rebuild(ctx.state);
        }
        DirtyFlags::CAPTURE
    }

    fn start_capture(&mut self, mut mode: PendingCaptureMode, ctx: &mut ShellContext) -> IpcResult {
        let mut dirty = self.close_editor(ctx);
        if !dirty.is_empty() {
            // Unmap the previous picker or editor before sampling the compositor again.
            ctx.push_action(ShellAction::SyncSurfaces);
        }
        let req_id = self.next_req_id;
        self.next_req_id = self.next_req_id.saturating_add(1);
        let focused_output = || {
            ctx.state
                .focused_monitor
                .as_ref()
                .filter(|name| {
                    !ctx.state.is_output_excluded(name) && ctx.state.outputs.contains_key(*name)
                })
                .cloned()
        };
        let output = match &mode {
            PendingCaptureMode::Output { target, .. } => target.clone().or_else(focused_output),
            PendingCaptureMode::Region { .. } | PendingCaptureMode::Window => focused_output(),
            PendingCaptureMode::Full { .. } | PendingCaptureMode::ColorPicker { .. } => None,
        };
        if let PendingCaptureMode::ColorPicker {
            waiting_for_cursor, ..
        } = &mut mode
        {
            if ctx.state.compositor == CompositorKind::Hyprland {
                // Hyprland can leave a software cursor in the render despite overlay_cursor=0.
                self.cached_specs.extend(
                    ctx.state
                        .outputs
                        .keys()
                        .filter(|name| *name != "kaze-share")
                        .map(|name| SurfaceSpec {
                            id: format!("{PICKER_CURSOR_GUARD_PREFIX}{name}"),
                            namespace: "kaze-capture-cursor-guard".into(),
                            keyboard_interactivity: KeyboardMode::OnDemand,
                            ..picker_surface(name)
                        }),
                );
                *waiting_for_cursor = !self.cached_specs.is_empty();
            }
        }
        if matches!(
            mode,
            PendingCaptureMode::ColorPicker {
                waiting_for_cursor: true,
                ..
            }
        ) {
            // No pointer enter if the seat has no pointer or it is on an excluded output.
            ctx.push_action(ShellAction::ScheduleTimer {
                id: PICKER_CURSOR_TIMEOUT.into(),
                after_ms: 150,
            });
            dirty |= DirtyFlags::CAPTURE;
        } else {
            ctx.push_action(ShellAction::RequestScreencopy {
                request_id: req_id,
                output,
            });
        }
        self.pending_req = Some((req_id, mode));
        IpcResult::Handled {
            ok: true,
            message: format!("requested screencopy {req_id}"),
            dirty,
        }
    }

    fn request_picker_pixels(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if let Some((
            request_id,
            PendingCaptureMode::ColorPicker {
                waiting_for_cursor, ..
            },
        )) = &mut self.pending_req
        {
            if std::mem::take(waiting_for_cursor) {
                ctx.push_action(ShellAction::CancelTimer {
                    id: PICKER_CURSOR_TIMEOUT.into(),
                });
                ctx.push_action(ShellAction::RequestScreencopy {
                    request_id: *request_id,
                    output: None,
                });
            }
        }
        DirtyFlags::NONE
    }

    fn focused_frame<'a>(
        frames: &'a [CapturedOutputFrame],
        state: &AppState,
        target: Option<&str>,
    ) -> Option<&'a CapturedOutputFrame> {
        if let Some(name) = target {
            return frames.iter().find(|f| f.output_name == name);
        }
        if let Some(ref focused) = state.focused_monitor {
            if let Some(f) = frames.iter().find(|f| &f.output_name == focused) {
                return Some(f);
            }
        }
        frames.first()
    }

    fn crop_frame(
        frame: &CapturedOutputFrame,
        rx: i32,
        ry: i32,
        rw: i32,
        rh: i32,
    ) -> Option<AnnotationCanvas> {
        if frame.logical_w == 0 || frame.logical_h == 0 || frame.pixel_w == 0 || frame.pixel_h == 0
        {
            return None;
        }
        let sx_scale = frame.pixel_w as f32 / frame.logical_w as f32;
        let sy_scale = frame.pixel_h as f32 / frame.logical_h as f32;
        let px0 = (((rx - frame.logical_x).max(0) as f32) * sx_scale).round() as u32;
        let py0 = (((ry - frame.logical_y).max(0) as f32) * sy_scale).round() as u32;
        let pw = ((rw.max(1) as f32) * sx_scale).round().max(1.0) as u32;
        let ph = ((rh.max(1) as f32) * sy_scale).round().max(1.0) as u32;
        let x0 = px0.min(frame.pixel_w.saturating_sub(1));
        let y0 = py0.min(frame.pixel_h.saturating_sub(1));
        let cw = pw.min(frame.pixel_w - x0).max(1);
        let ch = ph.min(frame.pixel_h - y0).max(1);

        let mut rgba = vec![0u8; (cw * ch * 4) as usize];
        for row in 0..ch {
            let s = (((y0 + row) * frame.pixel_w + x0) as usize) * 4;
            let d = ((row * cw) as usize) * 4;
            rgba[d..d + (cw * 4) as usize].copy_from_slice(&frame.rgba[s..s + (cw * 4) as usize]);
        }
        AnnotationCanvas::from_rgba(cw, ch, rgba).ok()
    }

    fn open_editor(
        &mut self,
        mut canvas: AnnotationCanvas,
        save_path: Option<PathBuf>,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        canvas.backdrop_padding = ctx.state.config.capture.backdrop_padding;
        let preview_premul = rgba_to_premul_arc(&canvas.rgba);
        self.ui = ActiveCaptureUi::Editor {
            canvas,
            save_path,
            preview_premul,
            tool: ToolKind::Arrow,
            color_idx: 0,
            stroke_width: 3.0,
            opaque_fill: false,
            drag_start: None,
            cursor: (0.0, 0.0),
            stroke_pts: Vec::new(),
            text_editing: None,
            status: None,
        };
        self.rebuild(ctx.state);
        DirtyFlags::CAPTURE | DirtyFlags::LAYOUT
    }

    fn refresh_editor_preview(&mut self) {
        if let ActiveCaptureUi::Editor {
            ref canvas,
            ref mut preview_premul,
            ..
        } = self.ui
        {
            *preview_premul = rgba_to_premul_arc(&canvas.rgba);
        }
    }

    fn finish_capture(
        &mut self,
        canvas: Result<AnnotationCanvas, String>,
        save_only: Option<PathBuf>,
        annotation_output: Option<PathBuf>,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        let Ok(canvas) = canvas.inspect_err(|err| eprintln!("kaze-ext-capture: {err}")) else {
            return self.close_all(ctx, true);
        };
        if let Some(path) = save_only {
            let res = canvas.save_png_to(&path);
            ctx.push_action(ShellAction::CaptureReply {
                text: res
                    .inspect_err(|err| eprintln!("kaze-ext-capture: {err}"))
                    .ok()
                    .map(|()| path.display().to_string()),
            });
            return self.close_all(ctx, false);
        }
        self.open_editor(canvas, annotation_output, ctx)
    }

    fn choose_color(
        &mut self,
        surface_id: &str,
        x: f32,
        y: f32,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        let ActiveCaptureUi::ColorPicker { frames, format, .. } = &self.ui else {
            return DirtyFlags::NONE;
        };
        let Some(frame) = surface_id
            .strip_prefix(PICKER_PREFIX)
            .and_then(|name| frames.iter().find(|frame| frame.output_name == name))
        else {
            return DirtyFlags::NONE;
        };
        let [r, g, b, _] = Self::sample_pixel_in_frame(frame, x, y);
        let formatted = format_color(r, g, b, *format);
        if self.recent_swatches.len() >= 8 {
            self.recent_swatches.pop_front();
        }
        self.recent_swatches.push_back(formatted.clone());
        let dirty = self.close_all(ctx, false);
        // Finish the picker before publishing its result. A confirmation toast would be
        // part of the desktop sampled by the next picker invocation.
        ctx.push_action(ShellAction::SyncSurfaces);
        ctx.push_action(ShellAction::SetClipboardText(formatted));
        dirty
    }

    fn editor_history(&mut self, redo: bool, state: &AppState) -> DirtyFlags {
        let ActiveCaptureUi::Editor { canvas, .. } = &mut self.ui else {
            return DirtyFlags::NONE;
        };
        let changed = if redo { canvas.redo() } else { canvas.undo() };
        if !changed {
            return DirtyFlags::NONE;
        }
        self.refresh_editor_preview();
        self.rebuild(state);
        DirtyFlags::CAPTURE
    }

    fn sample_pixel_in_frame(frame: &CapturedOutputFrame, lx: f32, ly: f32) -> [u8; 4] {
        let nx = (lx / frame.logical_w.max(1) as f32).clamp(0.0, 0.999_999);
        let ny = (ly / frame.logical_h.max(1) as f32).clamp(0.0, 0.999_999);
        let px = ((nx * frame.pixel_w as f32).floor() as u32).min(frame.pixel_w.saturating_sub(1));
        let py = ((ny * frame.pixel_h as f32).floor() as u32).min(frame.pixel_h.saturating_sub(1));
        let idx = ((py * frame.pixel_w + px) as usize) * 4;
        if idx + 3 < frame.rgba.len() {
            [
                frame.rgba[idx],
                frame.rgba[idx + 1],
                frame.rgba[idx + 2],
                frame.rgba[idx + 3],
            ]
        } else {
            [0, 0, 0, 255]
        }
    }

    fn rebuild(&mut self, state: &AppState) {
        self.cached_specs.clear();
        let design = &state.design;
        let fg = design.color(ColorRole::Foreground(ForegroundRole::Primary));

        match &self.ui {
            ActiveCaptureUi::None => {}
            ActiveCaptureUi::Region {
                frames,
                previews,
                geom_only: _,
                window_snap,
                drag_start,
                cursor,
                hover_window,
                ..
            } => {
                let Some(frame) = Self::focused_frame(frames, state, None) else {
                    return;
                };
                let Some((_, preview)) = frames
                    .iter()
                    .zip(previews)
                    .find(|(candidate, _)| std::ptr::eq(*candidate, frame))
                else {
                    return;
                };
                let w = frame.logical_w.max(1);
                let h = frame.logical_h.max(1);
                let lw = w as f32;
                let lh = h as f32;
                let mut commands = Vec::new();
                commands.push(PaintCmd::Image {
                    rect: Rect::new(0.0, 0.0, lw, lh),
                    width: frame.pixel_w,
                    height: frame.pixel_h,
                    rgba_premul: Arc::clone(preview),
                });
                let active_rect = if let Some((sx, sy)) = *drag_start {
                    let rx = sx.min(cursor.0);
                    let ry = sy.min(cursor.1);
                    let rw = (cursor.0 - sx).abs().max(2.0);
                    let rh = (cursor.1 - sy).abs().max(2.0);
                    Some((rx, ry, rw, rh))
                } else if *window_snap {
                    hover_window.as_ref().map(|win| {
                        (
                            (win.x - frame.logical_x) as f32,
                            (win.y - frame.logical_y) as f32,
                            win.w as f32,
                            win.h as f32,
                        )
                    })
                } else {
                    None
                };

                let screen = Rect::new(0.0, 0.0, lw, lh);
                let selection = active_rect.map(|(x, y, w, h)| Rect::new(x, y, w, h));
                draw_crop_scrim(&mut commands, design, screen, selection);
                let hint_w = 340.0_f32.min(lw);
                let hint_rect = Rect::new((lw - hint_w) * 0.5, 14.0, hint_w, 26.0);
                paint::draw_popover(&mut commands, design, hint_rect);
                paint::draw_text(
                    &mut commands,
                    design,
                    hint_rect,
                    t(I18nKey::CaptureHint),
                    fg,
                    TypeRole::Caption,
                    TextAlign::Center,
                    1,
                );
                if let Some(rect) = selection {
                    draw_selection_outline(&mut commands, design, rect);
                    let label = format!("{}x{}", rect.w.round() as i32, rect.h.round() as i32);
                    let label_width = 110.0_f32.min(lw);
                    let label_rect = Rect::new(
                        rect.x.clamp(0.0, lw - label_width),
                        (rect.y - 28.0).clamp(0.0, (lh - 24.0).max(0.0)),
                        label_width,
                        24.0,
                    );
                    paint::draw_popover(&mut commands, design, label_rect);
                    paint::draw_text(
                        &mut commands,
                        design,
                        label_rect,
                        label,
                        fg,
                        TypeRole::MonoTabular,
                        TextAlign::Center,
                        1,
                    );
                }

                let [r, g, b, _] = Self::sample_pixel_in_frame(frame, cursor.0, cursor.1);
                draw_loupe(
                    &mut commands,
                    design,
                    screen,
                    *cursor,
                    Color::rgba(r, g, b, 255),
                    format_color(r, g, b, ColorFormat::Hex),
                    140.0,
                );

                self.cached_specs.push(SurfaceSpec {
                    id: SURFACE_REGION.into(),
                    namespace: "kaze-capture-region".into(),
                    output: Some(frame.output_name.clone()),
                    layer: Layer::Overlay,
                    keyboard_interactivity: KeyboardMode::Exclusive,
                    anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                    exclusive_zone: -1,
                    width: w,
                    height: h,
                    margin: EdgeInsets::default(),
                    corner_radius: 0.0,
                    background: design.color(ColorRole::Capture(CaptureRole::Chrome)),
                    border_color: Color::TRANSPARENT,
                    border_width: 0.0,
                    commands,
                    hit_targets: vec![HitTarget {
                        rect: Rect::new(0.0, 0.0, lw, lh),
                        id: "capture:canvas".into(),
                    }],
                    animating: false,
                    input_regions: None,
                    ime_cursor_rect: None,
                    track_pointer_motion: false,
                });
            }
            ActiveCaptureUi::ColorPicker {
                frames,
                previews,
                format,
                cursor,
            } => {
                for (frame, preview) in frames.iter().zip(previews) {
                    let (w, h) = (frame.logical_w.max(1), frame.logical_h.max(1));
                    let (lw, lh) = (w as f32, h as f32);
                    let mut commands = vec![PaintCmd::Image {
                        rect: Rect::new(0.0, 0.0, lw, lh),
                        width: frame.pixel_w,
                        height: frame.pixel_h,
                        rgba_premul: Arc::clone(preview),
                    }];
                    if let Some((_, x, y)) = cursor
                        .as_ref()
                        .filter(|(name, ..)| name == &frame.output_name)
                    {
                        let [r, g, b, _] = Self::sample_pixel_in_frame(frame, *x, *y);
                        draw_loupe(
                            &mut commands,
                            design,
                            Rect::new(0.0, 0.0, lw, lh),
                            (*x, *y),
                            Color::rgba(r, g, b, 255),
                            format_color(r, g, b, *format),
                            240.0,
                        );
                    }
                    self.cached_specs.push(SurfaceSpec {
                        width: w,
                        height: h,
                        commands,
                        hit_targets: vec![HitTarget {
                            rect: Rect::new(0.0, 0.0, lw, lh),
                            id: "picker:canvas".into(),
                        }],
                        track_pointer_motion: true,
                        ..picker_surface(&frame.output_name)
                    });
                }
            }
            ActiveCaptureUi::Editor {
                canvas,
                preview_premul,
                tool,
                color_idx,
                opaque_fill,
                drag_start,
                cursor,
                text_editing,
                status,
                ..
            } => {
                let (win_w, win_h, canvas_rect) = editor_layout(canvas, state);
                let fw = win_w as f32;
                let fh = win_h as f32;

                let mut commands = Vec::new();
                let mut hit_targets = Vec::new();

                let toolbar = EditorToolbar::new(win_w);
                let outer = Rect::new(0.0, 0.0, fw, fh);
                paint::draw_opaque_panel(
                    &mut commands,
                    design,
                    outer,
                    design.geometry.panel_radius.0,
                    ElevationLevel::Level3,
                );
                paint::draw_popover(
                    &mut commands,
                    design,
                    Rect::new(
                        EDITOR_INSET,
                        EDITOR_INSET,
                        fw - 2.0 * EDITOR_INSET,
                        toolbar.height - EDITOR_INSET,
                    ),
                );
                for (idx, tk) in ToolKind::ALL.iter().enumerate() {
                    let rect = toolbar.tool_rect(idx);
                    let control =
                        Control::new(rect, BackgroundRole::Popover).with_state(ControlState {
                            selected: *tk == *tool,
                            ..ControlState::default()
                        });
                    let layout = paint::draw_button(
                        &mut commands,
                        design,
                        control,
                        toolbar.icon_button(),
                        Content {
                            text: "",
                            icon: Some(tool_icon(*tk)),
                        },
                    );
                    hit_targets.extend(layout.hit_target(format!("capture:tool:{idx}")));
                }

                let action_btns = [
                    (
                        "capture:backdrop",
                        "Pad",
                        IconKind::FitScreen,
                        canvas.backdrop_enabled,
                    ),
                    ("capture:fill", "Fill", IconKind::PaintBucket, *opaque_fill),
                    ("capture:undo", "Undo", IconKind::Undo, false),
                    ("capture:redo", "Redo", IconKind::Redo, false),
                    ("capture:copy", "Copy", IconKind::ContentCopy, false),
                    ("capture:save", "Save", IconKind::Save, false),
                    ("capture:close", "Close", IconKind::Close, false),
                ];
                for (idx, (id, label, icon, selected)) in action_btns.into_iter().enumerate() {
                    let control = Control::new(toolbar.action_rect(idx), BackgroundRole::Popover)
                        .with_state(ControlState {
                            selected,
                            ..ControlState::default()
                        });
                    let (button, content) = if toolbar.action_labels {
                        (
                            Button::Secondary,
                            Content {
                                text: label,
                                icon: None,
                            },
                        )
                    } else {
                        (
                            toolbar.icon_button(),
                            Content {
                                text: "",
                                icon: Some(icon),
                            },
                        )
                    };
                    let layout =
                        paint::draw_button(&mut commands, design, control, button, content);
                    hit_targets.extend(layout.hit_target(id));
                }

                commands.push(PaintCmd::Image {
                    rect: canvas_rect,
                    width: canvas.width,
                    height: canvas.height,
                    rgba_premul: Arc::clone(preview_premul),
                });
                hit_targets.push(HitTarget {
                    rect: canvas_rect,
                    id: "capture:canvas".into(),
                });

                if let Some((sx, sy)) = *drag_start {
                    let rx = sx.min(cursor.0);
                    let ry = sy.min(cursor.1);
                    let rw = (cursor.0 - sx).abs().max(2.0);
                    let rh = (cursor.1 - sy).abs().max(2.0);
                    draw_selection_outline(&mut commands, design, Rect::new(rx, ry, rw, rh));
                }

                if let Some((tx_pos, ty_pos, ref ti)) = *text_editing {
                    let rect = Rect::new(
                        tx_pos.clamp(0.0, (fw - 260.0).max(0.0)),
                        ty_pos.clamp(0.0, (fh - 32.0).max(0.0)),
                        fw.min(260.0),
                        fh.min(32.0),
                    );
                    let control =
                        Control::new(rect, BackgroundRole::Modal).with_state(ControlState {
                            keyboard_focus: true,
                            ..ControlState::default()
                        });
                    paint::draw_input(
                        &mut commands,
                        design,
                        control,
                        Input {
                            text: &ti.text,
                            preedit: &ti.preedit,
                            cursor_byte: ti.cursor,
                            selection: ti.selection_range(),
                            placeholder: "Type annotation...",
                            password: false,
                            error: false,
                        },
                    );
                }

                let footer_y = fh - EDITOR_FOOTER_HEIGHT as f32;
                let [r, g, b, a] = SWATCH_COLORS[*color_idx % SWATCH_COLORS.len()];
                paint::draw_swatch(
                    &mut commands,
                    design,
                    Rect::new(EDITOR_INSET, footer_y + 4.0, 16.0, 16.0),
                    Color::rgba(r, g, b, a),
                );
                let footer = status.as_deref().map_or_else(
                    || tool.label().into(),
                    |message| format!("{}  |  {message}", tool.label()),
                );
                paint::draw_text(
                    &mut commands,
                    design,
                    Rect::new(
                        EDITOR_INSET + 24.0,
                        footer_y,
                        fw - 2.0 * EDITOR_INSET - 24.0,
                        EDITOR_FOOTER_HEIGHT as f32,
                    ),
                    footer,
                    design.color(ColorRole::Foreground(ForegroundRole::Primary)),
                    TypeRole::Caption,
                    TextAlign::Left,
                    1,
                );

                self.cached_specs.push(SurfaceSpec {
                    id: SURFACE_EDITOR.into(),
                    namespace: "kaze-capture-editor".into(),
                    output: state
                        .focused_monitor
                        .as_ref()
                        .filter(|n| state.outputs.contains_key(*n) && !state.is_output_excluded(n))
                        .cloned(),
                    layer: Layer::Overlay,
                    keyboard_interactivity: KeyboardMode::Exclusive,
                    anchor: Anchor::empty(),
                    exclusive_zone: -1,
                    width: win_w,
                    height: win_h,
                    margin: EdgeInsets::default(),
                    corner_radius: 0.0,
                    background: Color::TRANSPARENT,
                    border_color: Color::TRANSPARENT,
                    border_width: 0.0,
                    commands,
                    hit_targets,
                    animating: false,
                    input_regions: None,
                    ime_cursor_rect: None,
                    track_pointer_motion: false,
                });
            }
        }
    }
}

fn draw_crop_scrim(
    commands: &mut Vec<PaintCmd>,
    design: &DesignTokens,
    bounds: Rect,
    selection: Option<Rect>,
) {
    let scrim = design.color(ColorRole::Capture(CaptureRole::CropScrim));
    let pieces = if let Some(rect) = selection {
        let left = rect.x.clamp(0.0, bounds.w);
        let top = rect.y.clamp(0.0, bounds.h);
        let right = (rect.x + rect.w).clamp(left, bounds.w);
        let bottom = (rect.y + rect.h).clamp(top, bounds.h);
        [
            Rect::new(0.0, 0.0, bounds.w, top),
            Rect::new(0.0, bottom, bounds.w, bounds.h - bottom),
            Rect::new(0.0, top, left, bottom - top),
            Rect::new(right, top, bounds.w - right, bottom - top),
        ]
    } else {
        [bounds, Rect::default(), Rect::default(), Rect::default()]
    };
    for rect in pieces
        .into_iter()
        .filter(|rect| rect.w > 0.0 && rect.h > 0.0)
    {
        paint::draw_frame(
            commands,
            rect,
            CornerRadii::default(),
            scrim,
            Color::TRANSPARENT,
            0,
            Color::TRANSPARENT,
        );
    }
}

fn draw_selection_outline(commands: &mut Vec<PaintCmd>, design: &DesignTokens, rect: Rect) {
    paint::draw_frame(
        commands,
        rect,
        CornerRadii::default(),
        design.color(ColorRole::Capture(CaptureRole::SelectionFill)),
        design.color(ColorRole::Foreground(ForegroundRole::OnDark)),
        FOCUS_LINE.0,
        Color::TRANSPARENT,
    );
    paint::draw_frame(
        commands,
        rect,
        CornerRadii::default(),
        Color::TRANSPARENT,
        design.color(ColorRole::Foreground(ForegroundRole::OnLight)),
        HAIRLINE.0,
        Color::TRANSPARENT,
    );
}

fn draw_loupe(
    commands: &mut Vec<PaintCmd>,
    design: &DesignTokens,
    screen: Rect,
    cursor: (f32, f32),
    sample: Color,
    label: String,
    width: f32,
) {
    let w = width.min(screen.w);
    let h = LOUPE_HEIGHT.min(screen.h);
    let x = (cursor.0 + 2.0 * LOUPE_GAP).clamp(0.0, screen.w - w);
    let y = (cursor.1 + 2.0 * LOUPE_GAP).clamp(0.0, screen.h - h);
    let rect = Rect::new(x, y, w, h);
    let radius = design.geometry.panel_radius.0.min(design.radius.sm.0);
    paint::draw_opaque_panel(commands, design, rect, radius, ElevationLevel::Level2);
    paint::draw_swatch(
        commands,
        design,
        Rect::new(x + LOUPE_INSET, y + LOUPE_INSET, LOUPE_SWATCH, LOUPE_SWATCH),
        sample,
    );
    let leading = LOUPE_INSET + LOUPE_SWATCH + LOUPE_GAP;
    paint::draw_text(
        commands,
        design,
        Rect::new(x + leading, y, (w - leading - LOUPE_INSET).max(0.0), h),
        label,
        design.color(ColorRole::Foreground(ForegroundRole::Primary)),
        TypeRole::MonoTabular,
        TextAlign::Left,
        1,
    );
}

fn tool_icon(tool: ToolKind) -> IconKind {
    match tool {
        ToolKind::Select => IconKind::SelectTool,
        ToolKind::Arrow => IconKind::ArrowOutward,
        ToolKind::Rect => IconKind::Rectangle,
        ToolKind::Ellipse => IconKind::Circle,
        ToolKind::Line => IconKind::HorizontalRule,
        ToolKind::Pen => IconKind::Pen,
        ToolKind::Highlighter => IconKind::Highlighter,
        ToolKind::Text => IconKind::TextStyle,
        ToolKind::Blur => IconKind::Blur,
        ToolKind::Pixelate => IconKind::Pixelate,
        ToolKind::StepCounter => IconKind::NumberedList,
        ToolKind::Crop => IconKind::Crop,
    }
}

struct EditorToolbar {
    width: f32,
    tool_size: f32,
    action_width: f32,
    action_labels: bool,
    tool_columns: usize,
    action_columns: usize,
    tool_rows: usize,
    height: f32,
}

impl EditorToolbar {
    fn new(width: u32) -> Self {
        let width = width as f32;
        let available = width - 2.0 * EDITOR_INSET + EDITOR_GAP;
        let action_labels =
            available >= (EDITOR_ACTION_SIZE + EDITOR_GAP) * EDITOR_ACTION_COUNT as f32;
        let tool_size = if available < (EDITOR_TOOL_SIZE + EDITOR_GAP) * EDITOR_ACTION_COUNT as f32
        {
            24.0
        } else {
            EDITOR_TOOL_SIZE
        };
        let action_width = if action_labels {
            EDITOR_ACTION_SIZE
        } else {
            tool_size
        };
        let tool_columns = (available / (tool_size + EDITOR_GAP)).floor() as usize;
        let action_columns =
            ((available / (action_width + EDITOR_GAP)).floor() as usize).min(EDITOR_ACTION_COUNT);
        let tool_rows = ToolKind::ALL.len().div_ceil(tool_columns);
        let rows = tool_rows + EDITOR_ACTION_COUNT.div_ceil(action_columns);
        let height = 2.0 * EDITOR_INSET + rows as f32 * (tool_size + EDITOR_GAP) - EDITOR_GAP;
        Self {
            width,
            tool_size,
            action_width,
            action_labels,
            tool_columns,
            action_columns,
            tool_rows,
            height,
        }
    }

    fn icon_button(&self) -> Button {
        if self.tool_size < EDITOR_TOOL_SIZE {
            Button::CompactIcon
        } else {
            Button::Icon
        }
    }

    fn tool_rect(&self, index: usize) -> Rect {
        Rect::new(
            EDITOR_INSET + (index % self.tool_columns) as f32 * (self.tool_size + EDITOR_GAP),
            EDITOR_INSET + (index / self.tool_columns) as f32 * (self.tool_size + EDITOR_GAP),
            self.tool_size,
            self.tool_size,
        )
    }

    fn action_rect(&self, index: usize) -> Rect {
        let row = index / self.action_columns;
        let count = (EDITOR_ACTION_COUNT - row * self.action_columns).min(self.action_columns);
        Rect::new(
            self.width
                - EDITOR_INSET
                - self.action_width
                - (count - 1 - (index % self.action_columns)) as f32
                    * (self.action_width + EDITOR_GAP),
            EDITOR_INSET + (self.tool_rows + row) as f32 * (self.tool_size + EDITOR_GAP),
            self.action_width,
            self.tool_size,
        )
    }
}

fn editor_layout(canvas: &AnnotationCanvas, state: &AppState) -> (u32, u32, Rect) {
    let output = state
        .focused_monitor
        .as_ref()
        .and_then(|name| state.outputs.get(name))
        .or_else(|| state.outputs.values().next());
    let max_w = output.map_or(1560, |o| (o.width - 24).clamp(240, 1560) as u32);
    let max_h = output.map_or(940, |o| (o.height - 24).clamp(180, 940) as u32);
    let w = (canvas.width + (2.0 * EDITOR_INSET) as u32)
        .max(760)
        .min(max_w);
    let toolbar_bottom = EditorToolbar::new(w).height + EDITOR_GAP;
    let chrome_h = toolbar_bottom as u32 + EDITOR_FOOTER_HEIGHT;
    let h = canvas
        .height
        .saturating_add(chrome_h)
        .max(360)
        .min(max_h)
        .max(chrome_h + EDITOR_MIN_IMAGE_HEIGHT);
    let scale = ((w as f32 - 2.0 * EDITOR_INSET) / canvas.width as f32)
        .min((h - chrome_h) as f32 / canvas.height as f32);
    let (image_w, image_h) = (canvas.width as f32 * scale, canvas.height as f32 * scale);
    let rect = Rect::new((w as f32 - image_w) / 2.0, toolbar_bottom, image_w, image_h);
    (w, h, rect)
}

fn editor_point(canvas: &AnnotationCanvas, state: &AppState, x: f32, y: f32) -> (f32, f32) {
    let (_, _, rect) = editor_layout(canvas, state);
    (
        (x - rect.x).clamp(0.0, rect.w) * canvas.width as f32 / rect.w,
        (y - rect.y).clamp(0.0, rect.h) * canvas.height as f32 / rect.h,
    )
}

fn picker_surface(output: &str) -> SurfaceSpec {
    SurfaceSpec {
        id: format!("{PICKER_PREFIX}{output}"),
        namespace: "kaze-color-picker".into(),
        output: Some(output.into()),
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::Exclusive,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        exclusive_zone: -1,
        width: 0,
        height: 0,
        margin: EdgeInsets::default(),
        corner_radius: 0.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands: Vec::new(),
        hit_targets: Vec::new(),
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: false,
    }
}

fn capture_preview(frame: &CapturedOutputFrame) -> Arc<[u8]> {
    if frame.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255) {
        Arc::clone(&frame.rgba)
    } else {
        rgba_to_premul_arc(&frame.rgba)
    }
}

fn rgba_to_premul_arc(rgba: &[u8]) -> Arc<[u8]> {
    let mut out = rgba.to_vec();
    for px in out.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        if a < 255 {
            px[0] = ((u16::from(px[0]) * a) / 255) as u8;
            px[1] = ((u16::from(px[1]) * a) / 255) as u8;
            px[2] = ((u16::from(px[2]) * a) / 255) as u8;
        }
    }
    Arc::<[u8]>::from(out)
}

impl KazeExtension for CaptureExtension {
    fn id(&self) -> &'static str {
        "capture"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {}

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::ScreencopyReady {
                request_id,
                frames,
                windows,
            } => {
                let Some((expected_id, mode)) = self.pending_req.take() else {
                    return DirtyFlags::NONE;
                };
                if expected_id != *request_id {
                    self.pending_req = Some((expected_id, mode));
                    return DirtyFlags::NONE;
                }
                match mode {
                    PendingCaptureMode::Full {
                        save_only,
                        annotation_output,
                    } => self.finish_capture(
                        AnnotationCanvas::from_outputs(frames),
                        save_only,
                        annotation_output,
                        ctx,
                    ),
                    PendingCaptureMode::Output { target, save_only } => {
                        let canvas = Self::focused_frame(frames, ctx.state, target.as_deref())
                            .ok_or_else(|| "requested output was not captured".to_string())
                            .and_then(|frame| {
                                AnnotationCanvas::from_outputs(std::slice::from_ref(frame))
                            });
                        self.finish_capture(canvas, save_only, None, ctx)
                    }
                    PendingCaptureMode::Region { .. } | PendingCaptureMode::Window => {
                        let window_snap = matches!(mode, PendingCaptureMode::Window);
                        self.ui = ActiveCaptureUi::Region {
                            frames: frames.clone(),
                            previews: frames.iter().map(capture_preview).collect(),
                            windows: windows.clone(),
                            geom_only: matches!(
                                mode,
                                PendingCaptureMode::Region { geom_only: true }
                            ),
                            window_snap,
                            drag_start: None,
                            cursor: (0.0, 0.0),
                            hover_window: windows.first().filter(|_| window_snap).cloned(),
                        };
                        self.rebuild(ctx.state);
                        DirtyFlags::CAPTURE | DirtyFlags::LAYOUT
                    }
                    PendingCaptureMode::ColorPicker { format, .. } => {
                        // The exclusive layer changes focus. Display the same pre-focus
                        // pixels we sample, rather than the live desktop beneath it.
                        let previews = frames.iter().map(capture_preview).collect();
                        self.ui = ActiveCaptureUi::ColorPicker {
                            frames: frames.clone(),
                            previews,
                            format,
                            cursor: None,
                        };
                        self.rebuild(ctx.state);
                        DirtyFlags::CAPTURE | DirtyFlags::LAYOUT
                    }
                }
            }
            SystemEvent::ScreencopyFailed { request_id, error } => {
                if self
                    .pending_req
                    .as_ref()
                    .is_some_and(|(id, _)| id == request_id)
                {
                    eprintln!("kaze-ext-capture: screencopy failed: {error}");
                    return self.close_all(ctx, true);
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerEnter { surface_id, .. }
                if surface_id.starts_with(PICKER_CURSOR_GUARD_PREFIX) =>
            {
                self.request_picker_pixels(ctx)
            }
            SystemEvent::TimerFired { id } if id == PICKER_CURSOR_TIMEOUT => {
                self.request_picker_pixels(ctx)
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y } => match &mut self.ui {
                ActiveCaptureUi::Region {
                    frames,
                    windows,
                    cursor,
                    hover_window,
                    window_snap,
                    ..
                } if surface_id == SURFACE_REGION => {
                    *cursor = (*x, *y);
                    if *window_snap {
                        if let Some(frame) = Self::focused_frame(frames, ctx.state, None) {
                            let gx = frame.logical_x + x.round() as i32;
                            let gy = frame.logical_y + y.round() as i32;
                            *hover_window = windows
                                .iter()
                                .find(|w| {
                                    gx >= w.x && gx < w.x + w.w && gy >= w.y && gy < w.y + w.h
                                })
                                .cloned();
                        }
                    }
                    self.rebuild(ctx.state);
                    DirtyFlags::CAPTURE
                }
                ActiveCaptureUi::ColorPicker { cursor, .. }
                    if surface_id.starts_with(PICKER_PREFIX) =>
                {
                    *cursor = surface_id
                        .strip_prefix(PICKER_PREFIX)
                        .map(|name| (name.to_owned(), *x, *y));
                    self.rebuild(ctx.state);
                    DirtyFlags::CAPTURE
                }
                _ => DirtyFlags::NONE,
            },
            SystemEvent::PointerDrag {
                surface_id,
                target_id,
                x,
                y,
            } if target_id == "capture:canvas" => match &mut self.ui {
                ActiveCaptureUi::Region { cursor, .. } if surface_id == SURFACE_REGION => {
                    *cursor = (*x, *y);
                    self.rebuild(ctx.state);
                    DirtyFlags::CAPTURE
                }
                ActiveCaptureUi::Editor {
                    canvas,
                    cursor,
                    stroke_pts,
                    ..
                } if surface_id == SURFACE_EDITOR => {
                    *cursor = (*x, *y);
                    stroke_pts.push(editor_point(canvas, ctx.state, *x, *y));
                    self.rebuild(ctx.state);
                    DirtyFlags::CAPTURE
                }
                _ => DirtyFlags::NONE,
            },
            SystemEvent::PointerClickAt {
                surface_id,
                target_id,
                button: PointerButton::Left,
                x,
                y,
            } => {
                if surface_id.starts_with(PICKER_PREFIX) {
                    return self.choose_color(surface_id, *x, *y, ctx);
                }
                if surface_id == SURFACE_REGION && target_id == "capture:canvas" {
                    if let ActiveCaptureUi::Region {
                        ref mut drag_start,
                        ref mut cursor,
                        ..
                    } = self.ui
                    {
                        *drag_start = Some((*x, *y));
                        *cursor = (*x, *y);
                        self.rebuild(ctx.state);
                        return DirtyFlags::CAPTURE;
                    }
                }
                if surface_id == SURFACE_EDITOR {
                    if let Some(idx_str) = target_id.strip_prefix("capture:tool:") {
                        if let Ok(idx) = idx_str.parse::<usize>() {
                            if let Some(&tk) = ToolKind::ALL.get(idx) {
                                if let ActiveCaptureUi::Editor { ref mut tool, .. } = self.ui {
                                    *tool = tk;
                                }
                                self.rebuild(ctx.state);
                                return DirtyFlags::CAPTURE;
                            }
                        }
                    }
                    match target_id.as_str() {
                        "capture:canvas" => {
                            if let ActiveCaptureUi::Editor {
                                ref canvas,
                                ref mut drag_start,
                                ref mut cursor,
                                ref mut stroke_pts,
                                ref tool,
                                ref mut text_editing,
                                ..
                            } = self.ui
                            {
                                if *tool == ToolKind::Text {
                                    *text_editing = Some((*x, *y, TextInputState::new(false)));
                                } else {
                                    *drag_start = Some((*x, *y));
                                    *cursor = (*x, *y);
                                    stroke_pts.clear();
                                    stroke_pts.push(editor_point(canvas, ctx.state, *x, *y));
                                }
                                self.rebuild(ctx.state);
                                return DirtyFlags::CAPTURE;
                            }
                        }
                        "capture:backdrop" => {
                            if let ActiveCaptureUi::Editor { ref mut canvas, .. } = self.ui {
                                canvas.backdrop_enabled = !canvas.backdrop_enabled;
                            }
                            self.rebuild(ctx.state);
                            return DirtyFlags::CAPTURE;
                        }
                        "capture:fill" => {
                            if let ActiveCaptureUi::Editor {
                                ref mut opaque_fill,
                                ..
                            } = self.ui
                            {
                                *opaque_fill = !*opaque_fill;
                            }
                            self.rebuild(ctx.state);
                            return DirtyFlags::CAPTURE;
                        }
                        "capture:undo" | "capture:redo" => {
                            return self.editor_history(target_id == "capture:redo", ctx.state);
                        }
                        "capture:copy" => {
                            self.copy_png(ctx);
                            return self.close_all(ctx, false);
                        }
                        "capture:save" => return self.save_editor(ctx),
                        "capture:close" => return self.close_editor(ctx),
                        _ => {}
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerRelease {
                surface_id,
                target_id,
                x,
                y,
            } if target_id == "capture:canvas" => {
                if surface_id == SURFACE_REGION {
                    let action_canvas = if let ActiveCaptureUi::Region {
                        ref frames,
                        geom_only,
                        window_snap,
                        drag_start,
                        ref hover_window,
                        ..
                    } = self.ui
                    {
                        let frame = Self::focused_frame(frames, ctx.state, None).cloned();
                        match (frame, drag_start, window_snap, hover_window) {
                            (Some(fr), Some((sx, sy)), _, _)
                                if (x - sx).abs() >= 4.0 && (y - sy).abs() >= 4.0 =>
                            {
                                let rx = fr.logical_x + sx.min(*x).round() as i32;
                                let ry = fr.logical_y + sy.min(*y).round() as i32;
                                let rw = (x - sx).abs().round() as i32;
                                let rh = (y - sy).abs().round() as i32;
                                if geom_only {
                                    ctx.push_action(ShellAction::CaptureReply {
                                        text: Some(format!(
                                            "{rx},{ry} {rw}x{rh}\n{}",
                                            fr.output_name
                                        )),
                                    });
                                    return self.close_all(ctx, false);
                                }
                                Self::crop_frame(&fr, rx, ry, rw, rh)
                            }
                            (Some(fr), _, true, Some(win)) => {
                                Self::crop_frame(&fr, win.x, win.y, win.w, win.h)
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(canvas) = action_canvas {
                        return self.open_editor(canvas, None, ctx);
                    }
                    self.rebuild(ctx.state);
                    return DirtyFlags::CAPTURE;
                }
                if surface_id == SURFACE_EDITOR {
                    if let ActiveCaptureUi::Editor {
                        ref mut canvas,
                        ref mut drag_start,
                        ref mut stroke_pts,
                        tool,
                        color_idx,
                        stroke_width,
                        opaque_fill,
                        ..
                    } = self.ui
                    {
                        if let Some((sx, sy)) = drag_start.take() {
                            let c = SWATCH_COLORS[color_idx % SWATCH_COLORS.len()];
                            let (x0, y0) = editor_point(canvas, ctx.state, sx, sy);
                            let (x1, y1) = editor_point(canvas, ctx.state, *x, *y);
                            stroke_pts.push((x1, y1));
                            canvas.apply_shape(
                                tool,
                                x0,
                                y0,
                                x1,
                                y1,
                                stroke_pts,
                                c,
                                stroke_width,
                                opaque_fill,
                            );
                        }
                    }
                    self.refresh_editor_preview();
                    self.rebuild(ctx.state);
                    return DirtyFlags::CAPTURE;
                }
                DirtyFlags::NONE
            }
            SystemEvent::KeyInput { surface_id, key } if key.pressed => {
                if !self.is_open() {
                    return DirtyFlags::NONE;
                }
                if surface_id.starts_with(PICKER_PREFIX) {
                    if key.keysym == KEY_ESCAPE {
                        return self.close_all(ctx, true);
                    }
                    if matches!(key.keysym, KEY_ENTER | KEY_KP_ENTER) {
                        if let ActiveCaptureUi::ColorPicker {
                            cursor: Some((name, x, y)),
                            ..
                        } = &self.ui
                        {
                            return self.choose_color(
                                &format!("{PICKER_PREFIX}{name}"),
                                *x,
                                *y,
                                ctx,
                            );
                        }
                    }
                    if key.keysym == KEY_TAB {
                        if let ActiveCaptureUi::ColorPicker { ref mut format, .. } = self.ui {
                            *format = format.next();
                            self.rebuild(ctx.state);
                            return DirtyFlags::CAPTURE;
                        }
                    }
                    return DirtyFlags::NONE;
                }
                if *surface_id == SURFACE_REGION {
                    if key.keysym == KEY_ESCAPE {
                        return self.close_all(ctx, true);
                    }
                    return DirtyFlags::NONE;
                }
                if *surface_id == SURFACE_EDITOR {
                    if let ActiveCaptureUi::Editor {
                        ref mut canvas,
                        ref mut text_editing,
                        color_idx,
                        ..
                    } = self.ui
                    {
                        if let Some((tx_pos, ty_pos, mut ti)) = text_editing.take() {
                            match ti.handle_key(key, &ctx.state.config.input.keybinds) {
                                TextInputOutcome::Submit => {
                                    let c = SWATCH_COLORS[color_idx % SWATCH_COLORS.len()];
                                    let (x, y) = editor_point(canvas, ctx.state, tx_pos, ty_pos);
                                    canvas.draw_text(x, y, &ti.text, c, 18.0, true);
                                    self.refresh_editor_preview();
                                }
                                TextInputOutcome::Cancel => {}
                                _ => {
                                    *text_editing = Some((tx_pos, ty_pos, ti));
                                }
                            }
                            self.rebuild(ctx.state);
                            return DirtyFlags::CAPTURE;
                        }
                    }
                    if key.keysym == KEY_ESCAPE || (key.keysym == KEY_F4 && key.modifiers.alt) {
                        return self.close_editor(ctx);
                    }
                    if key.modifiers.ctrl {
                        match u8::try_from(key.keysym)
                            .ok()
                            .map(|k| k.to_ascii_lowercase())
                        {
                            Some(b'z') => {
                                return self.editor_history(key.modifiers.shift, ctx.state)
                            }
                            Some(b'y') => return self.editor_history(true, ctx.state),
                            Some(b'c') => {
                                self.copy_png(ctx);
                                return self.close_all(ctx, false);
                            }
                            Some(b's') => return self.save_editor(ctx),
                            Some(b'w') => return self.close_editor(ctx),
                            _ => {}
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PrepareForSleep(true) | SystemEvent::LockWorkerCommitted => {
                self.close_all(ctx, true)
            }
            SystemEvent::SurfaceClosed { surface_id } if surface_id == SURFACE_EDITOR => {
                self.close_all(ctx, false)
            }
            SystemEvent::SurfaceClosed { surface_id } if surface_id == SURFACE_REGION => {
                self.close_all(ctx, true)
            }
            SystemEvent::SurfaceClosed { surface_id }
                if surface_id.starts_with(PICKER_PREFIX)
                    || surface_id.starts_with(PICKER_CURSOR_GUARD_PREFIX) =>
            {
                self.close_all(ctx, true)
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "annotate-close" if matches!(self.ui, ActiveCaptureUi::Editor { .. }) => {
                IpcResult::Handled {
                    ok: true,
                    message: "closed".into(),
                    dirty: self.close_editor(ctx),
                }
            }
            "annotate" => {
                match args {
                    [] => {
                        return self.start_capture(
                            PendingCaptureMode::Full {
                                save_only: None,
                                annotation_output: None,
                            },
                            ctx,
                        )
                    }
                    [flag, out] if matches!(flag.as_str(), "--output" | "-o") => {
                        return self.start_capture(
                            PendingCaptureMode::Full {
                                save_only: None,
                                annotation_output: Some(out.into()),
                            },
                            ctx,
                        );
                    }
                    _ => {}
                }
                let (path, save_path) = match args {
                    [file] => (Path::new(file), None),
                    [file, option, output] if matches!(option.as_str(), "--output" | "-o") => {
                        (Path::new(file), Some(PathBuf::from(output)))
                    }
                    _ => {
                        return IpcResult::Handled {
                            ok: false,
                            message: "usage: annotate <FILE> [--output PATH]".into(),
                            dirty: DirtyFlags::NONE,
                        }
                    }
                };
                match AnnotationCanvas::open_image(path) {
                    Ok(canvas) => {
                        self.close_editor(ctx);
                        IpcResult::Handled {
                            ok: true,
                            message: "annotation opened".into(),
                            dirty: self.open_editor(canvas, save_path, ctx),
                        }
                    }
                    Err(message) => IpcResult::Handled {
                        ok: false,
                        message,
                        dirty: DirtyFlags::NONE,
                    },
                }
            }
            "color-picker" => {
                let format = match args {
                    [] => ColorFormat::Hex,
                    [format]
                        if matches!(
                            format.to_ascii_lowercase().as_str(),
                            "hex" | "rgb" | "hsl" | "oklch"
                        ) =>
                    {
                        ColorFormat::parse(format)
                    }
                    _ => {
                        return IpcResult::Handled {
                            ok: false,
                            message: "usage: color-picker [hex|rgb|hsl|oklch]".into(),
                            dirty: DirtyFlags::NONE,
                        }
                    }
                };
                self.start_capture(
                    PendingCaptureMode::ColorPicker {
                        format,
                        waiting_for_cursor: false,
                    },
                    ctx,
                )
            }
            "capture" => {
                let (sub, options) = match args.split_first() {
                    Some((arg, _)) if arg.starts_with('-') => ("full", args),
                    Some((mode, rest)) => (mode.as_str(), rest),
                    None => ("full", &[][..]),
                };
                let args = options;
                let mut save_only: Option<PathBuf> = None;
                let mut geom_only = false;
                let mut positional: Option<String> = None;
                let mut i = 0;
                while i < args.len() {
                    match args[i].as_str() {
                        "--save-only" => {
                            if let Some(p) = args.get(i + 1) {
                                save_only = Some(PathBuf::from(p));
                                i += 2;
                            } else {
                                return IpcResult::Handled {
                                    ok: false,
                                    message: "--save-only requires a path".into(),
                                    dirty: DirtyFlags::NONE,
                                };
                            }
                        }
                        "--geom-only" => {
                            geom_only = true;
                            i += 1;
                        }
                        target
                            if !target.starts_with('-')
                                && sub == "output"
                                && positional.is_none() =>
                        {
                            positional = Some(target.to_string());
                            i += 1;
                        }
                        unknown => {
                            return IpcResult::Handled {
                                ok: false,
                                message: format!("unexpected capture argument '{unknown}'"),
                                dirty: DirtyFlags::NONE,
                            };
                        }
                    }
                }
                if (geom_only && (!matches!(sub, "region" | "window") || save_only.is_some()))
                    || (save_only.is_some() && !matches!(sub, "full" | "output"))
                {
                    return IpcResult::Handled {
                        ok: false,
                        message:
                            "--geom-only needs region or window; --save-only needs full or output"
                                .into(),
                        dirty: DirtyFlags::NONE,
                    };
                }
                if geom_only && sub == "window" {
                    let geometry = ctx
                        .state
                        .active_window()
                        .filter(|w| w.w > 0 && w.h > 0 && !ctx.state.is_output_excluded(&w.monitor))
                        .map(|w| format!("{},{} {}x{}\n{}", w.x, w.y, w.w, w.h, w.monitor));
                    let ok = geometry.is_some();
                    ctx.push_action(ShellAction::CaptureReply { text: geometry });
                    return IpcResult::Handled {
                        ok,
                        message: if ok {
                            "active window geometry"
                        } else {
                            "no capturable active window"
                        }
                        .into(),
                        dirty: DirtyFlags::NONE,
                    };
                }
                let mode = match sub {
                    "full" => PendingCaptureMode::Full {
                        save_only,
                        annotation_output: None,
                    },
                    "output" => PendingCaptureMode::Output {
                        target: positional,
                        save_only,
                    },
                    "region" => PendingCaptureMode::Region { geom_only },
                    "window" => PendingCaptureMode::Window,
                    _ => {
                        return IpcResult::Handled {
                            ok: false,
                            message: format!(
                                "unknown capture mode '{sub}' (expected full|output|region|window)"
                            ),
                            dirty: DirtyFlags::NONE,
                        };
                    }
                };
                self.start_capture(mode, ctx)
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_specs.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Config, KeyEvent};

    #[test]
    fn narrow_editor_keeps_every_tool_and_action_clear_of_the_source_preview() {
        let mut state = AppState::new(Config::default());
        state.outputs.insert(
            "Virtual-1".into(),
            kaze_core::OutputInfo::new("Virtual-1", 264, 204, 1),
        );
        let mut ext = CaptureExtension::new();
        let source = vec![255; 128 * 128 * 4];
        let canvas = AnnotationCanvas::from_rgba(128, 128, source.clone()).expect("valid source");
        ext.open_editor(canvas, None, &mut ShellContext::new(&mut state));
        let spec = ext.surfaces().remove(0);
        assert_eq!((spec.width, spec.height), (240, 180));
        assert_eq!(
            spec.hit_targets.len(),
            ToolKind::ALL.len() + EDITOR_ACTION_COUNT + 1
        );
        let preview = spec.hit_targets.last().expect("source preview");
        assert_eq!(preview.id, "capture:canvas");
        for hit in &spec.hit_targets[..spec.hit_targets.len() - 1] {
            assert!(hit.rect.w >= 24.0 && hit.rect.h >= 24.0);
            assert!(hit.rect.x >= 0.0 && hit.rect.y >= 0.0);
            assert!(hit.rect.x + hit.rect.w <= spec.width as f32);
            assert!(hit.rect.y + hit.rect.h <= preview.rect.y);
        }
        assert!(spec.commands.iter().any(|command| matches!(
            command,
            PaintCmd::Image { width: 128, height: 128, rgba_premul, .. } if rgba_premul.as_ref() == source
        )));
    }

    #[test]
    fn output_and_full_save_normalized_portrait_pixels_without_rescaling() {
        let dir = std::env::temp_dir().join(format!("kaze-rotated-save-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("private test dir");
        let path = dir.join("shot.png");
        let mut state = AppState::new(Config::default());
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = CaptureExtension::new();
        let frame = CapturedOutputFrame {
            output_name: "Virtual-1".into(),
            logical_x: 0,
            logical_y: 0,
            logical_w: 2,
            logical_h: 4,
            pixel_w: 3,
            pixel_h: 6,
            rgba: [230, 25, 25, 255].repeat(18).into(),
        };
        for mut args in [
            vec!["full".into()],
            vec!["output".into(), "Virtual-1".into()],
        ] {
            args.extend(["--save-only".into(), path.display().to_string()]);
            assert!(matches!(
                ext.on_ipc("capture", &args, &mut ctx),
                IpcResult::Handled { ok: true, .. }
            ));
            let id = ext.pending_req.as_ref().expect("capture scheduled").0;
            ext.on_event(
                &SystemEvent::ScreencopyReady {
                    request_id: id,
                    frames: vec![frame.clone()],
                    windows: vec![],
                },
                &mut ctx,
            );
            let saved = image::open(&path).expect("saved screenshot").into_rgba8();
            assert_eq!(saved.dimensions(), (3, 6));
            assert_eq!(saved.get_pixel(0, 0).0, [230, 25, 25, 255]);
            std::fs::remove_file(&path).expect("remove screenshot");
        }
        std::fs::remove_dir(&dir).expect("clean test directory");
    }

    #[test]
    fn sleep_and_lock_close_file_annotation_without_copying() {
        let path =
            std::env::temp_dir().join(format!("kaze-annotate-lock-{}.png", std::process::id()));
        AnnotationCanvas::from_rgba(1, 1, vec![230, 25, 25, 255])
            .expect("image")
            .save_png_to(&path)
            .expect("PNG fixture");
        let mut state = AppState::new(Config::default());
        state.config.capture.auto_copy_on_close = true;
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = CaptureExtension::new();
        for event in [
            SystemEvent::PrepareForSleep(true),
            SystemEvent::LockWorkerCommitted,
            SystemEvent::SurfaceClosed {
                surface_id: SURFACE_EDITOR.into(),
            },
        ] {
            assert!(matches!(
                ext.on_ipc("annotate", &[path.display().to_string()], &mut ctx),
                IpcResult::Handled { ok: true, .. }
            ));
            assert_eq!(ext.surfaces()[0].namespace, "kaze-capture-editor");
            ext.on_event(&event, &mut ctx);
            ext.on_event(&SystemEvent::PrepareForSleep(false), &mut ctx);
            ext.on_event(&SystemEvent::LockWorkerExited, &mut ctx);
            assert!(ext.surfaces().is_empty());
            assert!(ctx
                .actions
                .iter()
                .all(|action| !matches!(action, ShellAction::SetClipboardSelection { .. })));
        }
        std::fs::remove_file(&path).expect("remove PNG fixture");
    }

    #[test]
    fn editor_draws_at_image_coordinates_undoes_redoes_saves_and_copies() {
        let dir = std::env::temp_dir().join(format!("kaze-capture-editor-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("private test dir");
        let source = dir.join("source.png");
        let saved = dir.join("saved.png");
        let original = [40, 80, 120, 255].repeat(100 * 70);
        AnnotationCanvas::from_rgba(100, 70, original.clone())
            .expect("input")
            .save_png_to(&source)
            .expect("save input");
        let mut state = AppState::new(Config::default());
        state.config.capture.auto_copy_on_close = true;
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = CaptureExtension::new();
        let result = ext.on_ipc(
            "annotate",
            &[
                source.display().to_string(),
                "--output".into(),
                saved.display().to_string(),
            ],
            &mut ctx,
        );
        assert!(matches!(result, IpcResult::Handled { ok: true, .. }));
        assert_eq!(ext.surfaces()[0].layer, Layer::Overlay);
        let rect = ext.surfaces()[0]
            .hit_targets
            .iter()
            .find(|target| target.id == "capture:canvas")
            .expect("canvas viewport")
            .rect;
        let (x, y) = (rect.x + rect.w * 0.2, rect.y + rect.h * 0.2);
        let (end_x, end_y) = (rect.x + rect.w * 0.8, rect.y + rect.h * 0.8);
        let surface_id = || SURFACE_EDITOR.to_string();
        ext.on_event(
            &SystemEvent::PointerClickAt {
                surface_id: surface_id(),
                target_id: "capture:canvas".into(),
                button: PointerButton::Left,
                x,
                y,
            },
            &mut ctx,
        );
        ext.on_event(
            &SystemEvent::PointerRelease {
                surface_id: surface_id(),
                target_id: "capture:canvas".into(),
                x: end_x,
                y: end_y,
            },
            &mut ctx,
        );
        let rgba = |ext: &CaptureExtension| match &ext.ui {
            ActiveCaptureUi::Editor { canvas, .. } => canvas.rgba.clone(),
            _ => panic!("expected annotation layer"),
        };
        let edited = rgba(&ext);
        assert_ne!(edited, original);
        let key = |keysym, ctrl, shift| SystemEvent::KeyInput {
            surface_id: surface_id(),
            key: KeyEvent {
                keysym,
                utf8: None,
                modifiers: kaze_core::KeyModifiers {
                    ctrl,
                    shift,
                    ..Default::default()
                },
                pressed: true,
            },
        };
        ext.on_event(&key(u32::from(b'z'), true, false), &mut ctx);
        assert_eq!(rgba(&ext), original);
        ext.on_event(&key(u32::from(b'Z'), true, true), &mut ctx);
        assert_eq!(rgba(&ext), edited);
        ext.on_event(&key(u32::from(b's'), true, false), &mut ctx);
        assert_eq!(
            AnnotationCanvas::open_image(&saved)
                .expect("Ctrl+S saved PNG")
                .rgba,
            edited
        );
        ext.on_event(&key(KEY_ESCAPE, false, false), &mut ctx);
        assert!(ext.surfaces().is_empty());
        assert!(ctx.actions.iter().any(|action| matches!(action, ShellAction::SetClipboardSelection { mime, bytes } if mime == "image/png" && image::load_from_memory(bytes).is_ok_and(|img| img.into_rgba8().into_raw() == edited))));
        std::fs::remove_dir_all(&dir).expect("clean test dir");
    }

    #[test]
    fn repeated_hyprland_picks_wait_for_cursor_guard_and_sample_only_frozen_pixels() {
        let mut state = AppState::new(Config::default());
        state.compositor = CompositorKind::Hyprland;
        state
            .outputs
            .insert("DP-3".into(), kaze_core::OutputInfo::new("DP-3", 2, 1, 1));
        let mut ext = CaptureExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        let guard_enter = SystemEvent::PointerEnter {
            surface_id: format!("{PICKER_CURSOR_GUARD_PREFIX}DP-3"),
            x: 1.5,
            y: 0.5,
        };
        let timeout = SystemEvent::TimerFired {
            id: PICKER_CURSOR_TIMEOUT.into(),
        };
        for (format, cancel) in [
            ("hex", false),
            ("rgb", false),
            ("hsl", false),
            ("oklch", false),
            ("hex", true),
        ] {
            ctx.actions.clear();
            ext.on_ipc("color-picker", &[format.into()], &mut ctx);
            assert!(matches!(
                ctx.actions.as_slice(),
                [ShellAction::ScheduleTimer { .. }]
            ));
            let guards = ext.surfaces();
            assert_eq!(guards.len(), 1);
            assert!(guards[0].id.starts_with(PICKER_CURSOR_GUARD_PREFIX));
            assert_eq!(guards[0].background, Color::TRANSPARENT);
            assert!(guards[0].commands.is_empty());

            let id = ext.pending_req.as_ref().expect("capture scheduled").0;
            ctx.actions.clear();
            if !cancel {
                ext.on_event(&guard_enter, &mut ctx);
            }
            ext.on_event(&timeout, &mut ctx);
            assert!(
                matches!(ctx.actions.as_slice(), [ShellAction::CancelTimer { .. }, ShellAction::RequestScreencopy { request_id, output: None }] if *request_id == id)
            );
            ext.on_event(
                &SystemEvent::ScreencopyReady {
                    request_id: id,
                    windows: vec![],
                    frames: vec![CapturedOutputFrame {
                        output_name: "DP-3".into(),
                        logical_x: -2,
                        logical_y: 0,
                        logical_w: 2,
                        logical_h: 1,
                        pixel_w: 2,
                        pixel_h: 1,
                        rgba: Arc::from([10, 20, 30, 255, 230, 25, 25, 255]),
                    }],
                },
                &mut ctx,
            );
            let surface_id = format!("{PICKER_PREFIX}DP-3");
            assert_eq!(ext.surfaces()[0].id, surface_id);
            ext.on_event(
                &SystemEvent::PointerEnter {
                    surface_id: surface_id.clone(),
                    x: 1.5,
                    y: 0.5,
                },
                &mut ctx,
            );
            ctx.actions.clear();
            if cancel {
                ext.on_event(
                    &SystemEvent::KeyInput {
                        surface_id,
                        key: KeyEvent {
                            keysym: KEY_ESCAPE,
                            pressed: true,
                            utf8: None,
                            modifiers: Default::default(),
                        },
                    },
                    &mut ctx,
                );
                assert!(matches!(
                    ctx.actions.as_slice(),
                    [ShellAction::CaptureReply { text: None }]
                ));
                assert!(ext.surfaces().is_empty());
                continue;
            }
            ext.on_event(
                &SystemEvent::PointerClickAt {
                    surface_id,
                    target_id: "picker:canvas".into(),
                    button: PointerButton::Left,
                    x: 1.5,
                    y: 0.5,
                },
                &mut ctx,
            );
            let expected = format_color(230, 25, 25, ColorFormat::parse(format));
            assert!(
                matches!(ctx.actions.as_slice(), [ShellAction::SyncSurfaces, ShellAction::SetClipboardText(value)] if value == &expected)
            );
            assert!(ext.surfaces().is_empty());
        }
    }

    #[test]
    fn replacing_an_editor_unmaps_it_before_requesting_pixels() {
        let mut state = AppState::new(Config::default());
        state.config.capture.auto_copy_on_close = false;
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = CaptureExtension::new();
        let canvas = AnnotationCanvas::from_rgba(1, 1, vec![192, 16, 8, 255]).expect("pixel");
        ext.open_editor(canvas, None, &mut ctx);
        ext.on_ipc("capture", &["full".into()], &mut ctx);
        assert!(ext.surfaces().is_empty());
        assert!(matches!(
            ctx.actions.as_slice(),
            [
                ShellAction::SyncSurfaces,
                ShellAction::RequestScreencopy { .. }
            ]
        ));
    }

    #[test]
    fn region_escape_releases_frozen_pixels_and_preview() {
        let mut state = AppState::new(Config::default());
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = CaptureExtension::new();
        for alpha in [255, 128] {
            ext.on_ipc("capture", &["region".into()], &mut ctx);
            let Some((request_id, _)) = ext.pending_req else {
                panic!("region capture must request pixels");
            };
            let rgba: Arc<[u8]> = [192, 16, 8, alpha].repeat(1920 * 1080).into();
            let pixels = Arc::downgrade(&rgba);
            ext.on_event(
                &SystemEvent::ScreencopyReady {
                    request_id,
                    frames: vec![CapturedOutputFrame {
                        output_name: "Virtual-1".into(),
                        logical_x: 0,
                        logical_y: 0,
                        logical_w: 1920,
                        logical_h: 1080,
                        pixel_w: 1920,
                        pixel_h: 1080,
                        rgba,
                    }],
                    windows: Vec::new(),
                },
                &mut ctx,
            );
            let preview = {
                let [spec] = ext.surfaces().try_into().expect("one region surface");
                let PaintCmd::Image { rgba_premul, .. } = &spec.commands[0] else {
                    panic!("region shows the frozen pixels");
                };
                let preview = Arc::downgrade(rgba_premul);
                assert_eq!(preview.ptr_eq(&pixels), alpha == 255);
                preview
            };
            ext.on_event(
                &SystemEvent::PointerMotion {
                    surface_id: SURFACE_REGION.into(),
                    x: 52.0,
                    y: 40.0,
                },
                &mut ctx,
            );
            assert!(preview.upgrade().is_some(), "redraw must reuse the preview");
            let dirty = ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_REGION.into(),
                    key: KeyEvent {
                        keysym: KEY_ESCAPE,
                        utf8: None,
                        modifiers: Default::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
            assert!(dirty.contains(DirtyFlags::CAPTURE | DirtyFlags::LAYOUT));
            assert!(ext.surfaces().is_empty());
            assert!(pixels.upgrade().is_none());
            assert!(preview.upgrade().is_none());
        }
    }

    #[test]
    fn escape_cancels_editor_and_drops_all_capture_surfaces() {
        let mut state = AppState::new(Config::default());
        let mut ext = CaptureExtension::new();
        let mut ctx = ShellContext::new(&mut state);

        ext.on_ipc("capture", &["full".into()], &mut ctx);
        let req_id = ctx
            .actions
            .iter()
            .find_map(|a| match a {
                ShellAction::RequestScreencopy { request_id, .. } => Some(*request_id),
                _ => None,
            })
            .expect("screencopy requested");

        ext.on_event(
            &SystemEvent::ScreencopyReady {
                request_id: req_id,
                frames: vec![CapturedOutputFrame {
                    output_name: "eDP-1".into(),
                    logical_x: 0,
                    logical_y: 0,
                    logical_w: 800,
                    logical_h: 600,
                    pixel_w: 800,
                    pixel_h: 600,
                    rgba: Arc::<[u8]>::from(vec![255u8; 800 * 600 * 4]),
                }],
                windows: Vec::new(),
            },
            &mut ctx,
        );
        assert_eq!(ext.surfaces().len(), 1);

        ext.on_event(
            &SystemEvent::KeyInput {
                surface_id: SURFACE_EDITOR.into(),
                key: KeyEvent {
                    keysym: KEY_ESCAPE,
                    utf8: None,
                    modifiers: Default::default(),
                    pressed: true,
                },
            },
            &mut ctx,
        );
        assert!(ext.surfaces().is_empty());
        assert!(!ext.is_open());
    }
}
