use super::*;

pub(super) enum CaptureJobResult {
    OcrDone(Result<String, (String, String)>),
    QrDone(Result<String, (String, String)>),
    PinPngCopied(Vec<u8>),
    PinSaved(Result<String, String>),
    AnnotationSaved(Result<String, String>),
    RegionSaved(Result<String, String>),
    KeybindsLoaded {
        generation: u64,
        items: Vec<(String, String, String)>,
    },
    VmHubLoaded {
        generation: u64,
        cli_available: bool,
        kvm_ready: bool,
        items: Vec<crate::live_features::VmLauncherEntry>,
    },
    VmSnapshotsLoaded {
        generation: u64,
        vm_name: String,
        result: Result<Vec<crate::live_features::VmSnapshotEntry>, String>,
    },
    VmSnapshotOpDone {
        generation: u64,
        vm_name: String,
        action: String,
        tag: String,
        result: Result<Vec<crate::live_features::VmSnapshotEntry>, String>,
    },
    ScreenCaptureReady {
        generation: u64,
        payload: ScreenCapturePayload,
    },
}

pub(super) const SCREEN_CAPTURE_HIDE_DELAY: Duration = Duration::from_millis(60);
pub(super) const SCREEN_CAPTURE_OUTPUT_TIMEOUT: Duration = Duration::from_millis(1500);
pub(super) const SCREEN_CAPTURE_TOTAL_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const SCREEN_CAPTURE_GRIM_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const SCREEN_CAPTURE_WORKER_HARD_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const MAX_CONCURRENT_CAPTURE_WORKERS: usize = 2;

#[derive(Clone, Debug)]
pub(super) struct PendingRegionPostCapture {
    pub(super) rect: kaze_capture::screenshot_geometry::LogicalRect,
    pub(super) confirm: kaze_capture::ConfirmAction,
    pub(super) focused_output: Option<String>,
    pub(super) show_cursor: bool,
}

pub(super) enum ScreenCaptureRequest {
    Eyedropper {
        reopen_color_picker: bool,
        monitor_w: u32,
        monitor_h: u32,
    },
    Region {
        freeze: bool,
        confirm: bool,
        remember: bool,
        last_region: Option<kaze_capture::screenshot_geometry::LogicalRect>,
        desktop: kaze_capture::screenshot_geometry::LogicalRect,
        focused_output: Option<String>,
    },
    Annotate {
        focused_output: Option<String>,
    },
    RegionPostSelect {
        rect: kaze_capture::screenshot_geometry::LogicalRect,
        confirm: kaze_capture::ConfirmAction,
        focused_output: Option<String>,
        show_cursor: bool,
    },
}

pub(super) type EyedropperOutputMap = Vec<(String, u64, u32, u32)>;

pub(super) enum ScreenCapturePayload {
    Eyedropper {
        frames: Vec<kaze_capture::screenshot_image::FrozenScreenshot>,
        out_map: EyedropperOutputMap,
        reopen_color_picker: bool,
    },
    Region {
        frozen: Option<kaze_capture::ScreencopyImage>,
        desktop: kaze_capture::screenshot_geometry::LogicalRect,
        confirm: bool,
        remember: bool,
        last_region: Option<kaze_capture::screenshot_geometry::LogicalRect>,
    },
    Annotate {
        captured: Option<kaze_capture::ScreencopyImage>,
    },
    RegionPostSelect {
        rect: kaze_capture::screenshot_geometry::LogicalRect,
        confirm: kaze_capture::ConfirmAction,
        image: Option<kaze_capture::ScreencopyImage>,
    },
}

pub(super) enum ScreenCaptureDispatch {
    Immediate(ScreenCapturePayload),
    SpawnWorker {
        generation: u64,
        request: ScreenCaptureRequest,
        cancel: Arc<std::sync::atomic::AtomicBool>,
    },
    TimedOut(CaptureSpawnFallback),
}

pub(super) struct CaptureWorkerSlot {
    counter: Arc<std::sync::atomic::AtomicUsize>,
}

impl Drop for CaptureWorkerSlot {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

enum ScreenCaptureStage {
    Idle,
    WaitingHide {
        generation: u64,
        ready_at: Instant,
        request: ScreenCaptureRequest,
    },
    InFlight {
        generation: u64,
        deadline: Instant,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        fallback: CaptureSpawnFallback,
    },
}

pub(super) struct ScreenCaptureCoordinator {
    generation: u64,
    stage: ScreenCaptureStage,
    active_workers: Arc<std::sync::atomic::AtomicUsize>,
}

impl ScreenCaptureCoordinator {
    pub(super) fn new() -> Self {
        Self {
            generation: 0,
            stage: ScreenCaptureStage::Idle,
            active_workers: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    pub(super) fn schedule(
        &mut self,
        request: ScreenCaptureRequest,
        hide_delay: Duration,
        now: Instant,
    ) -> u64 {
        if let ScreenCaptureStage::InFlight { ref cancel, .. } = self.stage {
            cancel.store(true, Ordering::Release);
        }
        self.generation = self.generation.wrapping_add(1).max(1);
        let generation = self.generation;
        self.stage = ScreenCaptureStage::WaitingHide {
            generation,
            ready_at: now + hide_delay,
            request,
        };
        generation
    }

    pub(super) fn cancel(&mut self) -> bool {
        let was_active = !matches!(self.stage, ScreenCaptureStage::Idle);
        if let ScreenCaptureStage::InFlight { ref cancel, .. } = self.stage {
            cancel.store(true, Ordering::Release);
        }
        if was_active {
            self.generation = self.generation.wrapping_add(1).max(1);
            self.stage = ScreenCaptureStage::Idle;
        }
        was_active
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        match &self.stage {
            ScreenCaptureStage::Idle => None,
            ScreenCaptureStage::WaitingHide { ready_at, .. } => Some(*ready_at),
            ScreenCaptureStage::InFlight { deadline, .. } => Some(*deadline),
        }
    }

    pub(super) fn take_due(&mut self, now: Instant) -> Option<ScreenCaptureDispatch> {
        match &self.stage {
            ScreenCaptureStage::Idle => None,
            ScreenCaptureStage::WaitingHide { ready_at, .. } if now < *ready_at => None,
            ScreenCaptureStage::InFlight { deadline, .. } if now < *deadline => None,
            ScreenCaptureStage::WaitingHide { .. } => {
                let prev = std::mem::replace(&mut self.stage, ScreenCaptureStage::Idle);
                let ScreenCaptureStage::WaitingHide {
                    generation,
                    request,
                    ..
                } = prev
                else {
                    return None;
                };
                match request {
                    ScreenCaptureRequest::Region {
                        freeze: false,
                        confirm,
                        remember,
                        last_region,
                        desktop,
                        ..
                    } => Some(ScreenCaptureDispatch::Immediate(
                        ScreenCapturePayload::Region {
                            frozen: None,
                            desktop,
                            confirm,
                            remember,
                            last_region,
                        },
                    )),
                    request => {
                        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                        let fallback = capture_spawn_fallback_hint(&request);
                        self.stage = ScreenCaptureStage::InFlight {
                            generation,
                            deadline: now + SCREEN_CAPTURE_WORKER_HARD_TIMEOUT,
                            cancel: Arc::clone(&cancel),
                            fallback,
                        };
                        Some(ScreenCaptureDispatch::SpawnWorker {
                            generation,
                            request,
                            cancel,
                        })
                    }
                }
            }
            ScreenCaptureStage::InFlight { .. } => {
                let prev = std::mem::replace(&mut self.stage, ScreenCaptureStage::Idle);
                let ScreenCaptureStage::InFlight {
                    cancel, fallback, ..
                } = prev
                else {
                    return None;
                };
                cancel.store(true, Ordering::Release);
                self.generation = self.generation.wrapping_add(1).max(1);
                Some(ScreenCaptureDispatch::TimedOut(fallback))
            }
        }
    }

    pub(super) fn accept_result(&mut self, generation: u64) -> bool {
        if matches!(
            self.stage,
            ScreenCaptureStage::InFlight {
                generation: active_gen,
                ..
            } if active_gen == generation
        ) {
            self.stage = ScreenCaptureStage::Idle;
            true
        } else {
            false
        }
    }

    pub(super) fn try_acquire_worker_slot(&self) -> Option<CaptureWorkerSlot> {
        let mut current = self.active_workers.load(Ordering::Acquire);
        loop {
            if current >= MAX_CONCURRENT_CAPTURE_WORKERS {
                return None;
            }
            match self.active_workers.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Some(CaptureWorkerSlot {
                        counter: Arc::clone(&self.active_workers),
                    });
                }
                Err(actual) => current = actual,
            }
        }
    }

    #[cfg(test)]
    pub(super) fn is_active(&self) -> bool {
        !matches!(self.stage, ScreenCaptureStage::Idle)
    }

    #[cfg(test)]
    pub(super) fn active_worker_count(&self) -> usize {
        self.active_workers.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PinButton {
    Copy,
    Save,
    Ocr,
    Close,
}

#[derive(Clone)]
pub(super) struct PinOverlayState {
    pub(super) texture: kaze_render::core::Texture,
    pub(super) orig_w: u32,
    pub(super) orig_h: u32,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) scale: f32,
    pub(super) opacity: f32,
    pub(super) show_border: bool,
    pub(super) hovered: bool,
    pub(super) hover_btn: Option<PinButton>,
    pub(super) drag_grab: Option<(f32, f32)>,
    pub(super) pending_drag_pos: Option<Point>,
}

impl ShellGuiState {
    pub(super) fn output_rect_for_name(
        &self,
        output_name: Option<&str>,
        fallback_w: u32,
        fallback_h: u32,
    ) -> (i32, i32, u32, u32) {
        if let Some(name) = output_name.filter(|n| !n.is_empty()) {
            if let Some((_, rect)) = self.all_output_rects.iter().find(|(n, _)| n == name) {
                return (rect.x, rect.y, rect.width.max(1), rect.height.max(1));
            }
        }
        if let Some((_, rect)) = self.all_output_rects.first() {
            return (rect.x, rect.y, rect.width.max(1), rect.height.max(1));
        }
        (0, 0, fallback_w.max(1), fallback_h.max(1))
    }

    pub(super) fn render_eyedropper_scene(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Scene {
        let mut scene = Scene::new(monitor_w, monitor_h);
        if let Some((ref overlay, ref map, _)) = self.eyedropper_overlay {
            let entry = output_name
                .filter(|n| !n.is_empty())
                .and_then(|n| map.iter().find(|(out, _, _, _)| out == n))
                .or_else(|| map.first());
            if let Some((_, raw_id, w, h)) = entry {
                let oid = kaze_wayland::core_wl::wayland_connection::OutputId(*raw_id);
                if let Some(img) = overlay.paint_output(oid, (*w as i32, *h as i32), 1.0) {
                    if let Some(tex) =
                        kaze_render::core::Texture::new(img.width(), img.height(), img.into_raw())
                    {
                        scene.push(kaze_render::RenderCommand::Image {
                            rect: kaze_render::Rect::new(
                                0.0,
                                0.0,
                                monitor_w as f32,
                                monitor_h as f32,
                            ),
                            texture: tex,
                        });
                    }
                }
            }
        }
        scene
    }

    pub(super) fn render_region_capture_scene(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Scene {
        use kaze_capture::{ConfirmAction, RegionOverlayAction};
        use kaze_render::core::styles::{
            FillStyle, ImageFitMode, ImageStyle, Mat3, Radii, RectStyle,
        };
        use kaze_render::scene::graph::{
            PaintScene, TextAlign, TextBaselineMode, TextPayload, TextWrap,
        };

        let Some(ref region) = self.region_overlay else {
            return Scene::new(monitor_w, monitor_h);
        };
        let (ox, oy, ow, oh) = self.output_rect_for_name(output_name, monitor_w, monitor_h);
        let out_rect = kaze_capture::screenshot_geometry::LogicalRect {
            x: ox,
            y: oy,
            width: ow as i32,
            height: oh as i32,
        };
        let layout = region.overlay.layout_for_output(out_rect);
        let mw = monitor_w.max(1) as f32;
        let mh = monitor_h.max(1) as f32;
        let sx = mw / ow.max(1) as f32;
        let sy = mh / oh.max(1) as f32;
        let mut ops = Vec::with_capacity(32);

        if let Some(ref backdrop) = region.backdrop {
            ops.push(kaze_render::PaintOp::Image {
                rect: kaze_render::Rect::new(0.0, 0.0, mw, mh),
                texture: backdrop.clone(),
                style: ImageStyle {
                    fit_mode: ImageFitMode::Stretch,
                    opacity: 1.0,
                    ..ImageStyle::default()
                },
                transform: Mat3::identity(),
            });
        }

        let scrim = ColorF::rgba(0.0, 0.0, 0.0, 120.0 / 255.0);
        let push_scrim = |ops: &mut Vec<kaze_render::PaintOp>, x: f32, y: f32, w: f32, h: f32| {
            if w > 0.0 && h > 0.0 {
                ops.push(kaze_render::PaintOp::Rect {
                    rect: kaze_render::Rect::new(x, y, w, h),
                    style: RectStyle {
                        fill: FillStyle::Solid(scrim),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
        };

        if let Some(sel) = layout.local_selection {
            let sel_x = (sel.x as f32 * sx).clamp(0.0, mw);
            let sel_y = (sel.y as f32 * sy).clamp(0.0, mh);
            let sel_r = ((sel.x + sel.width) as f32 * sx).clamp(sel_x, mw);
            let sel_b = ((sel.y + sel.height) as f32 * sy).clamp(sel_y, mh);
            let sel_w = (sel_r - sel_x).max(0.0);
            let sel_h = (sel_b - sel_y).max(0.0);

            push_scrim(&mut ops, 0.0, 0.0, mw, sel_y);
            push_scrim(&mut ops, 0.0, sel_b, mw, (mh - sel_b).max(0.0));
            push_scrim(&mut ops, 0.0, sel_y, sel_x, sel_h);
            push_scrim(&mut ops, sel_r, sel_y, (mw - sel_r).max(0.0), sel_h);

            if sel_w > 0.0 && sel_h > 0.0 {
                ops.push(kaze_render::PaintOp::Rect {
                    rect: kaze_render::Rect::new(sel_x, sel_y, sel_w, sel_h),
                    style: RectStyle {
                        fill: FillStyle::None,
                        border_color: ColorF::rgba(1.0, 1.0, 1.0, 240.0 / 255.0),
                        border_width: 2.0,
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }

            if region.overlay.confirming() {
                let handle = 8.0_f32;
                let half = handle * 0.5;
                let points = [
                    (sel_x, sel_y),
                    (sel_x + sel_w * 0.5, sel_y),
                    (sel_r, sel_y),
                    (sel_x, sel_y + sel_h * 0.5),
                    (sel_r, sel_y + sel_h * 0.5),
                    (sel_x, sel_b),
                    (sel_x + sel_w * 0.5, sel_b),
                    (sel_r, sel_b),
                ];
                for (hx, hy) in points {
                    ops.push(kaze_render::PaintOp::Rect {
                        rect: kaze_render::Rect::new(hx - half, hy - half, handle, handle),
                        style: RectStyle {
                            fill: FillStyle::Solid(ColorF::white()),
                            border_color: ColorF::rgba(0.0, 0.0, 0.0, 0.35),
                            border_width: 1.0,
                            radii: Radii::uniform(2.0),
                            ..RectStyle::default()
                        },
                        transform: Mat3::identity(),
                    });
                }
            }
        } else {
            push_scrim(&mut ops, 0.0, 0.0, mw, mh);
        }

        if let Some((badge, label)) = &layout.dimension_badge {
            let bx = badge.x as f32 * sx;
            let by = badge.y as f32 * sy;
            let bw = (badge.width as f32 * sx).max(68.0);
            let bh = (badge.height as f32 * sy).max(24.0);
            let badge_rect = kaze_render::Rect::new(bx.min((mw - bw).max(0.0)), by, bw, bh);
            let display = label.replace('X', " x ");
            ops.push(kaze_render::PaintOp::Rect {
                rect: badge_rect,
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(
                        20.0 / 255.0,
                        22.0 / 255.0,
                        28.0 / 255.0,
                        228.0 / 255.0,
                    )),
                    border_color: ColorF::rgba(1.0, 1.0, 1.0, 0.16),
                    border_width: 1.0,
                    radii: Radii::uniform(6.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
            ops.push(kaze_render::PaintOp::Text {
                rect: badge_rect,
                payload: TextPayload {
                    text: display,
                    font_family: String::new(),
                    font_size: 13.0,
                    font_weight: 700,
                    italic: false,
                    color: ColorF::rgba(245.0 / 255.0, 247.0 / 255.0, 250.0 / 255.0, 1.0),
                    align: TextAlign::Center,
                    wrap: TextWrap::None,
                    max_lines: 1,
                    ellipsis: false,
                    baseline_mode: TextBaselineMode::CapCentered,
                    single_pua_ink_center: false,
                },
                transform: Mat3::identity(),
            });
        }

        if let Some(bounds) = layout.action_bar_bounds() {
            let bar_rect = kaze_render::Rect::new(
                bounds.x as f32 * sx,
                bounds.y as f32 * sy,
                bounds.width as f32 * sx,
                bounds.height as f32 * sy,
            );
            ops.push(kaze_render::PaintOp::Rect {
                rect: bar_rect,
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(
                        24.0 / 255.0,
                        26.0 / 255.0,
                        32.0 / 255.0,
                        238.0 / 255.0,
                    )),
                    border_color: ColorF::rgba(1.0, 1.0, 1.0, 0.14),
                    border_width: 1.0,
                    radii: Radii::uniform(10.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
            for hit in &layout.action_hits {
                let text = match hit.action {
                    RegionOverlayAction::Confirm(ConfirmAction::ForceClipboard) => "Copy",
                    RegionOverlayAction::Confirm(ConfirmAction::ForceSave) => "Save",
                    RegionOverlayAction::Confirm(ConfirmAction::Annotate) => "Annotate",
                    RegionOverlayAction::Confirm(ConfirmAction::Pin) => "Pin",
                    RegionOverlayAction::Confirm(ConfirmAction::Ocr) => "OCR",
                    RegionOverlayAction::Confirm(ConfirmAction::Qr) => "QR",
                    RegionOverlayAction::Confirm(ConfirmAction::Default) => "Confirm",
                    RegionOverlayAction::Cancel => "Cancel",
                };
                let is_hovered = region.hovered_action == Some(hit.action);
                let fill = match (hit.action, is_hovered) {
                    (RegionOverlayAction::Confirm(ConfirmAction::Default), false) => ColorF::rgba(
                        self.style.primary.r,
                        self.style.primary.g,
                        self.style.primary.b,
                        1.0,
                    ),
                    (RegionOverlayAction::Confirm(ConfirmAction::Default), true) => ColorF::rgba(
                        (self.style.primary.r + 0.1).min(1.0),
                        (self.style.primary.g + 0.1).min(1.0),
                        (self.style.primary.b + 0.1).min(1.0),
                        1.0,
                    ),
                    (_, true) => ColorF::rgba(72.0 / 255.0, 78.0 / 255.0, 92.0 / 255.0, 1.0),
                    (_, false) => ColorF::rgba(46.0 / 255.0, 50.0 / 255.0, 60.0 / 255.0, 1.0),
                };
                let fg = if matches!(
                    hit.action,
                    RegionOverlayAction::Confirm(ConfirmAction::Default)
                ) {
                    ColorF::rgba(
                        self.style.on_primary.r,
                        self.style.on_primary.g,
                        self.style.on_primary.b,
                        1.0,
                    )
                } else {
                    ColorF::rgba(242.0 / 255.0, 244.0 / 255.0, 248.0 / 255.0, 1.0)
                };
                let pill_rect = kaze_render::Rect::new(
                    hit.rect.x as f32 * sx,
                    hit.rect.y as f32 * sy,
                    hit.rect.width as f32 * sx,
                    hit.rect.height as f32 * sy,
                );
                ops.push(kaze_render::PaintOp::Rect {
                    rect: pill_rect,
                    style: RectStyle {
                        fill: FillStyle::Solid(fill),
                        radii: Radii::uniform(6.0),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
                ops.push(kaze_render::PaintOp::Text {
                    rect: pill_rect,
                    payload: TextPayload {
                        text: text.to_owned(),
                        font_family: String::new(),
                        font_size: 12.0,
                        font_weight: 700,
                        italic: false,
                        color: fg,
                        align: TextAlign::Center,
                        wrap: TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: Mat3::identity(),
                });
            }
        }

        Scene::from_paint_scene(PaintScene {
            width: monitor_w,
            height: monitor_h,
            scale: 1.0,
            ops,
        })
    }

    pub(super) fn open_pin_overlay(
        &mut self,
        cropped: kaze_capture::ScreencopyImage,
        rect: kaze_capture::screenshot_geometry::LogicalRect,
    ) {
        let (orig_w, orig_h) = cropped.dimensions();
        let Some(texture) = kaze_render::core::Texture::new(orig_w, orig_h, cropped.into_raw())
        else {
            return;
        };
        let (ox, oy, ow, oh) = self.output_rect_for_name(
            self.focused_output.as_deref(),
            self.monitor_w,
            self.monitor_h,
        );
        let init_w = (rect.width.max(48) as u32).min(ow.saturating_sub(32).max(48));
        let scale = (init_w as f32 / orig_w.max(1) as f32).clamp(0.25, 2.0);
        let draw_w = ((orig_w as f32 * scale).round() as i32).max(48);
        let draw_h = ((orig_h as f32 * scale).round() as i32).max(48);
        let x = (rect.x - ox).clamp(8, (ow as i32 - draw_w - 8).max(8));
        let y = (rect.y - oy).clamp(8, (oh as i32 - draw_h - 8).max(8));
        self.pin_overlay = Some(PinOverlayState {
            texture,
            orig_w,
            orig_h,
            x,
            y,
            scale,
            opacity: 1.0,
            show_border: true,
            hovered: false,
            hover_btn: None,
            drag_grab: None,
            pending_drag_pos: None,
        });
        self.mark_dirty("kaze-pin");
    }

    pub(super) fn close_pin_overlay(&mut self) {
        if self.pin_overlay.take().is_some() {
            self.pin_trim_pending = true;
            self.mark_dirty("kaze-pin");
        }
    }

    pub(super) fn pin_surface_size(
        pin: &PinOverlayState,
        monitor_w: u32,
        monitor_h: u32,
    ) -> (u32, u32) {
        let max_w = monitor_w.saturating_sub(32).max(80);
        let max_h = monitor_h.saturating_sub(32).max(80);
        let w = ((pin.orig_w as f32 * pin.scale).round() as u32).clamp(64, max_w);
        let h = ((pin.orig_h as f32 * pin.scale).round() as u32).clamp(48, max_h);
        (w, h)
    }

    pub(super) fn pin_toolbar_buttons(w: u32) -> Vec<(PinButton, kaze_render::Rect, &'static str)> {
        let btn_h = 24.0;
        let pad = 8.0;
        let gap = 6.0;
        let wf = w as f32;
        let mut out = Vec::with_capacity(4);
        let close_w = 24.0;
        let close_x = (wf - pad - close_w).max(4.0);
        out.push((
            PinButton::Close,
            kaze_render::Rect::new(close_x, pad, close_w, btn_h),
            "X",
        ));
        let mut cursor_x = close_x;
        for (kind, label, bw) in [
            (PinButton::Copy, "COPY", 46.0),
            (PinButton::Save, "SAVE", 46.0),
            (PinButton::Ocr, "OCR", 38.0),
        ] {
            let next_x = cursor_x - gap - bw;
            if next_x >= pad {
                out.push((kind, kaze_render::Rect::new(next_x, pad, bw, btn_h), label));
                cursor_x = next_x;
            } else {
                break;
            }
        }
        out
    }

    pub(super) fn render_pin_surface(
        &self,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Option<(SurfaceSpec, Scene)> {
        let pin = self.pin_overlay.as_ref()?;
        let (w, h) = Self::pin_surface_size(pin, monitor_w, monitor_h);
        let border_c = ColorF::rgba(
            self.style.primary.r,
            self.style.primary.g,
            self.style.primary.b,
            0.9 * pin.opacity,
        );
        let radius = if pin.show_border { 10.0 } else { 0.0 };
        let mut ops = Vec::with_capacity(14);
        ops.push(kaze_render::PaintOp::Image {
            rect: kaze_render::Rect::new(0.0, 0.0, w as f32, h as f32),
            texture: pin.texture.clone(),
            style: kaze_render::core::styles::ImageStyle {
                fit_mode: kaze_render::core::styles::ImageFitMode::Stretch,
                opacity: pin.opacity.clamp(0.2, 1.0),
                radius,
                ..kaze_render::core::styles::ImageStyle::default()
            },
            transform: kaze_render::core::styles::Mat3::identity(),
        });
        if pin.show_border {
            ops.push(kaze_render::PaintOp::Rect {
                rect: kaze_render::Rect::new(0.0, 0.0, w as f32, h as f32),
                style: kaze_render::core::styles::RectStyle {
                    fill: kaze_render::core::styles::FillStyle::Solid(ColorF::transparent()),
                    border_color: border_c,
                    border_width: 1.5,
                    radii: kaze_render::core::styles::Radii::uniform(10.0),
                    ..kaze_render::core::styles::RectStyle::default()
                },
                transform: kaze_render::core::styles::Mat3::identity(),
            });
        }
        if pin.hovered {
            let buttons = Self::pin_toolbar_buttons(w);
            let bg_idle = ColorF::rgba(
                self.style.surface_variant.r,
                self.style.surface_variant.g,
                self.style.surface_variant.b,
                0.92,
            );
            let bg_hot = ColorF::rgba(
                self.style.primary.r,
                self.style.primary.g,
                self.style.primary.b,
                0.95,
            );
            let fg_idle =
                ColorF::rgba(self.style.text.r, self.style.text.g, self.style.text.b, 1.0);
            let fg_hot = ColorF::rgba(
                self.style.on_primary.r,
                self.style.on_primary.g,
                self.style.on_primary.b,
                1.0,
            );
            for (btn_kind, btn_rect, label) in buttons {
                let hot = pin.hover_btn == Some(btn_kind);
                ops.push(kaze_render::PaintOp::Rect {
                    rect: btn_rect,
                    style: kaze_render::core::styles::RectStyle {
                        fill: kaze_render::core::styles::FillStyle::Solid(if hot {
                            bg_hot
                        } else {
                            bg_idle
                        }),
                        border_color: border_c,
                        border_width: 1.0,
                        radii: kaze_render::core::styles::Radii::uniform(6.0),
                        ..kaze_render::core::styles::RectStyle::default()
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
                ops.push(kaze_render::PaintOp::Text {
                    rect: btn_rect,
                    payload: kaze_render::scene::graph::TextPayload {
                        text: label.to_owned(),
                        font_family: String::new(),
                        font_size: 11.0,
                        font_weight: 800,
                        italic: false,
                        color: if hot { fg_hot } else { fg_idle },
                        align: kaze_render::scene::graph::TextAlign::Center,
                        wrap: kaze_render::scene::graph::TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: kaze_render::scene::graph::TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
            }
            if w >= 110 && h >= 72 {
                let scale_pct = (pin.scale * 100.0).round() as u32;
                let badge_text = if pin.opacity >= 0.995 {
                    format!("{scale_pct}%")
                } else {
                    let op_pct = (pin.opacity * 100.0).round() as u32;
                    format!("{scale_pct}% | {op_pct}%")
                };
                let badge_w = ((badge_text.len() as f32 * 7.0) + 14.0)
                    .clamp(44.0, (w as f32 - 16.0).max(44.0));
                let badge_h = 20.0;
                let badge_rect = kaze_render::Rect::new(
                    8.0,
                    (h as f32 - 8.0 - badge_h).max(4.0),
                    badge_w,
                    badge_h,
                );
                ops.push(kaze_render::PaintOp::Rect {
                    rect: badge_rect,
                    style: kaze_render::core::styles::RectStyle {
                        fill: kaze_render::core::styles::FillStyle::Solid(bg_idle),
                        border_color: border_c,
                        border_width: 1.0,
                        radii: kaze_render::core::styles::Radii::uniform(6.0),
                        ..kaze_render::core::styles::RectStyle::default()
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
                ops.push(kaze_render::PaintOp::Text {
                    rect: badge_rect,
                    payload: kaze_render::scene::graph::TextPayload {
                        text: badge_text,
                        font_family: String::new(),
                        font_size: 10.5,
                        font_weight: 700,
                        italic: false,
                        color: fg_idle,
                        align: kaze_render::scene::graph::TextAlign::Center,
                        wrap: kaze_render::scene::graph::TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: kaze_render::scene::graph::TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
            }
        }
        let paint = kaze_render::scene::graph::PaintScene {
            width: w,
            height: h,
            scale: 1.0,
            ops,
        };
        Some((
            SurfaceSpec {
                id: "kaze-pin".to_owned(),
                namespace: "kaze-pin".to_owned(),
                role: LayerRole::Top,
                anchor: Anchor::TOP | Anchor::LEFT,
                width: w,
                height: h,
                exclusive_zone: -1,
                margins: (pin.y, 0, 0, pin.x),
                keyboard_mode: KeyboardMode::OnDemand,
                input_rect: None,
            },
            Scene::from_paint_scene(paint),
        ))
    }

    pub(super) fn pin_screenshot_dir(&self) -> PathBuf {
        let configured = self.settings.config.shell.screenshot.directory.trim();
        if !configured.is_empty() {
            if let Some(rest) = configured.strip_prefix("~/") {
                if let Some(home) = std::env::var_os("HOME") {
                    return PathBuf::from(home).join(rest);
                }
            }
            return PathBuf::from(configured);
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Pictures/Screenshots");
        }
        PathBuf::from("/tmp")
    }

    pub(super) fn spawn_pin_copy_job(&self, pin: &PinOverlayState) {
        if cfg!(test) {
            return;
        }
        let w = pin.texture.width;
        let h = pin.texture.height;
        let pixels = Arc::clone(&pin.texture.pixels);
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-pin-copy".to_owned())
            .spawn(move || {
                if let Some(img) = kaze_capture::ScreencopyImage::from_raw(w, h, (*pixels).clone())
                {
                    let mut png = Vec::new();
                    if kaze_capture::screenshot_image::encode(
                        &img,
                        kaze_capture::screenshot_image::ScreenshotFormat::Png,
                        90,
                        &mut png,
                    )
                    .is_ok()
                    {
                        let _ = tx.send(CaptureJobResult::PinPngCopied(png));
                        if let Some(wake) = wakeup {
                            wake();
                        }
                    }
                }
            });
    }

    pub(super) fn spawn_pin_save_job(&self, pin: &PinOverlayState) {
        if cfg!(test) {
            return;
        }
        let w = pin.texture.width;
        let h = pin.texture.height;
        let pixels = Arc::clone(&pin.texture.pixels);
        let dir = self.pin_screenshot_dir();
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-pin-save".to_owned())
            .spawn(move || {
                let res = encode_and_save_pin_png(w, h, &pixels, &dir);
                let _ = tx.send(CaptureJobResult::PinSaved(res));
                if let Some(wake) = wakeup {
                    wake();
                }
            });
    }

    pub(super) fn spawn_pin_ocr_job(&self, pin: &PinOverlayState) {
        if let Some(img) = kaze_capture::ScreencopyImage::from_raw(
            pin.texture.width,
            pin.texture.height,
            (*pin.texture.pixels).clone(),
        ) {
            self.spawn_capture_extract_job(img, true);
        }
    }

    pub(super) fn spawn_capture_extract_job(
        &self,
        cropped: kaze_capture::ScreencopyImage,
        is_ocr: bool,
    ) {
        if cfg!(test) {
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let thread_name = if is_ocr {
            "kaze-capture-ocr"
        } else {
            "kaze-capture-qr"
        };
        let _ = std::thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let mut png = Vec::new();
                if kaze_capture::screenshot_image::encode(
                    &cropped,
                    kaze_capture::screenshot_image::ScreenshotFormat::Png,
                    90,
                    &mut png,
                )
                .is_err()
                {
                    let err = (
                        "Capture failed".to_owned(),
                        "Could not encode selected region as PNG.".to_owned(),
                    );
                    let _ = tx.send(if is_ocr {
                        CaptureJobResult::OcrDone(Err(err))
                    } else {
                        CaptureJobResult::QrDone(Err(err))
                    });
                    if let Some(wake) = wakeup {
                        wake();
                    }
                    return;
                }
                let result = run_capture_tool_with_png(is_ocr, &png);
                let _ = tx.send(if is_ocr {
                    CaptureJobResult::OcrDone(result)
                } else {
                    CaptureJobResult::QrDone(result)
                });
                if let Some(wake) = wakeup {
                    wake();
                }
            });
    }

    pub(super) fn apply_pending_pin_drag(&mut self, monitor_w: u32, monitor_h: u32) {
        let Some(pin) = self.pin_overlay.as_mut() else {
            return;
        };
        let Some(pos) = pin.pending_drag_pos.take() else {
            return;
        };
        let Some((gx, gy)) = pin.drag_grab else {
            return;
        };
        let dx = (pos.x - gx).round() as i32;
        let dy = (pos.y - gy).round() as i32;
        if dx == 0 && dy == 0 {
            return;
        }
        let (w, h) = Self::pin_surface_size(pin, monitor_w, monitor_h);
        let min_x = -(w as i32) + 48;
        let max_x = (monitor_w as i32 - 48).max(0);
        let min_y = -(h as i32) + 48;
        let max_y = (monitor_h as i32 - 48).max(0);
        pin.x = (pin.x + dx).clamp(min_x, max_x);
        pin.y = (pin.y + dy).clamp(min_y, max_y);
        self.mark_dirty("kaze-pin");
    }

    pub(super) fn handle_pin_input(&mut self, event: &InputEvent) -> bool {
        let Some(pin_snapshot) = self.pin_overlay.as_ref() else {
            return false;
        };
        let (w, _) = Self::pin_surface_size(pin_snapshot, self.monitor_w, self.monitor_h);
        let buttons = Self::pin_toolbar_buttons(w);
        let hit_button = |p: Point| -> Option<PinButton> {
            buttons.iter().find_map(|(kind, r, _)| {
                (p.x >= r.x && p.x <= r.x + r.width && p.y >= r.y && p.y <= r.y + r.height)
                    .then_some(*kind)
            })
        };
        match event {
            InputEvent::Move(pos) => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    let prev_hover = pin.hovered;
                    let prev_btn = pin.hover_btn;
                    pin.hovered = true;
                    pin.hover_btn = hit_button(*pos);
                    if pin.drag_grab.is_some() {
                        pin.pending_drag_pos = Some(*pos);
                    }
                    return prev_hover != pin.hovered
                        || prev_btn != pin.hover_btn
                        || pin.drag_grab.is_some();
                }
                false
            }
            InputEvent::Leave => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    let changed = pin.hovered || pin.drag_grab.is_some() || pin.hover_btn.is_some();
                    pin.hovered = false;
                    pin.hover_btn = None;
                    pin.drag_grab = None;
                    pin.pending_drag_pos = None;
                    return changed;
                }
                false
            }
            InputEvent::Press { position, button } => {
                if *button == 3 || *button == 0x111 {
                    self.close_pin_overlay();
                    return true;
                }
                if *button == 1 || *button == 0x110 {
                    if let Some(clicked) = hit_button(*position) {
                        match clicked {
                            PinButton::Close => self.close_pin_overlay(),
                            PinButton::Copy => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_copy_job(pin);
                                }
                            }
                            PinButton::Save => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_save_job(pin);
                                }
                            }
                            PinButton::Ocr => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_ocr_job(pin);
                                }
                            }
                        }
                        return true;
                    }
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.drag_grab = Some((position.x, position.y));
                        pin.pending_drag_pos = None;
                        return true;
                    }
                }
                false
            }
            InputEvent::Release { button, .. } => {
                if *button == 1 || *button == 0x110 {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        let was = pin.drag_grab.is_some();
                        pin.drag_grab = None;
                        pin.pending_drag_pos = None;
                        return was;
                    }
                }
                false
            }
            InputEvent::Scroll { dy, .. } => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    if self.current_modifiers.shift {
                        let step = if *dy < 0.0 { 0.08 } else { -0.08 };
                        pin.opacity = (pin.opacity + step).clamp(0.20, 1.0);
                    } else {
                        let factor = if *dy < 0.0 { 1.1 } else { 1.0 / 1.1 };
                        pin.scale = (pin.scale * factor).clamp(0.25, 4.0);
                    }
                    return true;
                }
                false
            }
            InputEvent::KeyPress { key, .. } => match key.as_str() {
                "Escape" | "q" | "Q" => {
                    self.close_pin_overlay();
                    true
                }
                "c" | "C" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_copy_job(pin);
                    }
                    true
                }
                "s" | "S" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_save_job(pin);
                    }
                    true
                }
                "o" | "O" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_ocr_job(pin);
                    }
                    true
                }
                "b" | "B" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.show_border = !pin.show_border;
                        return true;
                    }
                    false
                }
                "0" | "1" | "KP_0" | "KP_1" => {
                    let mw = self.monitor_w;
                    let mh = self.monitor_h;
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = 1.0;
                        pin.opacity = 1.0;
                        let (rw, rh) = Self::pin_surface_size(pin, mw, mh);
                        let min_x = -(rw as i32) + 48;
                        let max_x = (mw as i32 - 48).max(0);
                        let min_y = -(rh as i32) + 48;
                        let max_y = (mh as i32 - 48).max(0);
                        pin.x = pin.x.clamp(min_x, max_x);
                        pin.y = pin.y.clamp(min_y, max_y);
                        return true;
                    }
                    false
                }
                "plus" | "equal" | "KP_Add" | "+" | "=" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = (pin.scale * 1.1).clamp(0.25, 4.0);
                        return true;
                    }
                    false
                }
                "minus" | "KP_Subtract" | "-" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = (pin.scale / 1.1).clamp(0.25, 4.0);
                        return true;
                    }
                    false
                }
                "bracketleft" | "[" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.opacity = (pin.opacity - 0.1).clamp(0.20, 1.0);
                        return true;
                    }
                    false
                }
                "bracketright" | "]" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.opacity = (pin.opacity + 0.1).clamp(0.20, 1.0);
                        return true;
                    }
                    false
                }
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn handle_eyedropper_input(
        &mut self,
        output_name: Option<&str>,
        event: &InputEvent,
    ) -> bool {
        use kaze_capture::annotation_document::AnnotationPoint;
        use kaze_capture::ColorPickerOutcome as ScreenOutcome;

        let out_info = self.eyedropper_overlay.as_ref().and_then(|(_, map, _)| {
            output_name
                .filter(|n| !n.is_empty())
                .and_then(|n| map.iter().find(|(out, _, _, _)| out == n).cloned())
                .or_else(|| map.first().cloned())
        });
        if let (Some((ref mut overlay, _, reopen)), Some((_, raw_id, w, h))) =
            (self.eyedropper_overlay.as_mut(), out_info)
        {
            let oid = kaze_wayland::core_wl::wayland_connection::OutputId(raw_id);
            let logical = (w as i32, h as i32);
            let outcome = match event {
                InputEvent::Move(pos) => {
                    if overlay.handle_pointer_motion(
                        oid,
                        AnnotationPoint::new(f64::from(pos.x), f64::from(pos.y)),
                        logical,
                    ) {
                        self.mark_panel_dirty();
                        return true;
                    }
                    None
                }
                InputEvent::Scroll { dy, .. } => {
                    if overlay.handle_scroll(*dy) {
                        self.mark_panel_dirty();
                        return true;
                    }
                    None
                }
                InputEvent::Press { position, button } => overlay.handle_pointer_press(
                    oid,
                    AnnotationPoint::new(f64::from(position.x), f64::from(position.y)),
                    logical,
                    *button == 3 || *button == 0x111,
                ),
                InputEvent::KeyPress { key, modifiers } => {
                    let res = overlay.handle_key(key, modifiers.shift);
                    if res.is_none() {
                        self.mark_panel_dirty();
                        return true;
                    }
                    res
                }
                _ => None,
            };
            if let Some(outcome) = outcome {
                let active_format = overlay.format();
                let should_reopen = *reopen;
                self.eyedropper_overlay = None;
                match outcome {
                    ScreenOutcome::Picked(picked) => {
                        let copied = picked.format(active_format);
                        let col = ColorF::rgba(
                            f32::from(picked.r) / 255.0,
                            f32::from(picked.g) / 255.0,
                            f32::from(picked.b) / 255.0,
                            1.0,
                        );
                        self.color_picker_state.apply_eyedropper_sample(col, true);
                        self.pending_clipboard_ops
                            .push(PendingClipboardOp::CopyText(copied.clone()));
                        spawn_detached_wl_copy_text(copied.clone());
                        if !self.clipboard_paused {
                            self.push_clipboard_text_entry(copied.clone());
                        }
                        self.push_transient_notification(
                            9965,
                            "Color Picker".to_owned(),
                            "Color copied".to_owned(),
                            copied,
                            Duration::from_secs(3),
                        );
                        if should_reopen {
                            self.open_panel_and_sync(PanelId::Custom("color-picker".into()));
                        } else {
                            self.close_panel_and_sync();
                        }
                    }
                    ScreenOutcome::Cancelled => {
                        if should_reopen {
                            self.open_panel_and_sync(PanelId::Custom("color-picker".into()));
                        } else {
                            self.close_panel_and_sync();
                        }
                    }
                }
                self.mark_panel_dirty();
                return true;
            }
        }
        false
    }

    pub(super) fn handle_region_capture_input(
        &mut self,
        output_name: Option<&str>,
        event: &InputEvent,
        from_touch: bool,
    ) -> bool {
        use kaze_capture::annotation_document::AnnotationPoint as CapPoint;
        use kaze_capture::screenshot_geometry::LogicalRect as CapRect;
        use kaze_capture::screenshot_region_gesture::DragMode;

        let (ox, oy, ow, oh) =
            self.output_rect_for_name(output_name, self.monitor_w, self.monitor_h);
        let (handled_outcome, key_changed) = if let Some(ref mut region) = self.region_overlay {
            let owner_for_button = |button| {
                if from_touch {
                    RegionDragOwner::Touch
                } else {
                    RegionDragOwner::Mouse(match button {
                        1 => 0x110,
                        2 => 0x112,
                        3 => 0x111,
                        button => button,
                    })
                }
            };
            let dragging = region.overlay.drag_mode() != DragMode::None;
            if dragging {
                let foreign_pointer = match event {
                    InputEvent::Press { button, .. } | InputEvent::Release { button, .. } => {
                        region.drag_owner != Some(owner_for_button(*button))
                    }
                    InputEvent::Move(_) => {
                        (region.drag_owner == Some(RegionDragOwner::Touch)) != from_touch
                    }
                    _ => false,
                };
                if foreign_pointer {
                    return false;
                }
            }
            let overlay = &mut region.overlay;
            let out_rect = CapRect {
                x: ox,
                y: oy,
                width: ow as i32,
                height: oh as i32,
            };
            let oid = kaze_wayland::core_wl::wayland_connection::OutputId(1);
            match event {
                InputEvent::Press { position, button } => {
                    let right = *button == 3 || *button == 0x111;
                    region.hovered_action = None;
                    let outcome = if right
                        && !overlay.confirming()
                        && overlay.drag_mode() == DragMode::None
                    {
                        overlay.cancel()
                    } else {
                        overlay.press_in_output(
                            oid,
                            out_rect,
                            CapPoint::new(f64::from(position.x), f64::from(position.y)),
                            right,
                            false,
                            false,
                        )
                    };
                    if !dragging && overlay.drag_mode() != DragMode::None {
                        region.drag_owner = Some(owner_for_button(*button));
                    }
                    (outcome, false)
                }
                InputEvent::Move(position) => {
                    let pt = CapPoint::new(f64::from(position.x), f64::from(position.y));
                    if overlay.drag_mode() != DragMode::None {
                        let prev = overlay.selection();
                        overlay.motion_in_output(out_rect, pt);
                        if overlay.selection() != prev {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        return false;
                    }
                    if overlay.confirming() {
                        let next_hover = overlay.hit_test_action(out_rect, pt);
                        if next_hover != region.hovered_action {
                            region.hovered_action = next_hover;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    return false;
                }
                InputEvent::Release { .. } => {
                    region.drag_owner = None;
                    (overlay.release(), false)
                }
                InputEvent::KeyPress { key, modifiers } => {
                    let result = overlay.handle_key_with_modifiers(
                        key,
                        modifiers.control,
                        modifiers.shift,
                        false,
                    );
                    if overlay.drag_mode() == DragMode::None {
                        region.drag_owner = None;
                    }
                    result
                }
                _ => (None, false),
            }
        } else {
            (None, false)
        };
        if let Some(outcome) = handled_outcome {
            let frozen = self
                .region_overlay
                .take()
                .and_then(|region| region.backdrop);
            let geom_tx = self.pending_region_geom_tx.take();
            self.close_panel_and_sync();
            self.pending_region_geom_tx = geom_tx;
            self.finish_region_outcome(outcome, frozen);
            self.dirty = true;
            self.mark_panel_dirty();
            return true;
        }
        if key_changed || matches!(event, InputEvent::Press { .. } | InputEvent::Release { .. }) {
            self.dirty = true;
            self.mark_panel_dirty();
            return true;
        }
        false
    }
}

pub(super) fn wait_child_bounded(child: &mut std::process::Child, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

pub(super) fn spawn_detached_wl_copy_text(text: String) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-copy".to_owned())
        .spawn(move || {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

pub(super) fn spawn_detached_wl_copy_bytes(mime: &'static str, bytes: Vec<u8>) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-copy-bytes".to_owned())
        .spawn(move || {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .args(["--type", mime])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&bytes);
                }
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

pub(super) fn spawn_detached_wl_copy_png(png: Vec<u8>) {
    spawn_detached_wl_copy_bytes("image/png", png);
}

pub(super) fn save_png_atomic_unique(
    png: &[u8],
    dir: &Path,
    prefix: &str,
    suffix: &str,
) -> Result<String, String> {
    static SAVE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    fs::create_dir_all(dir).map_err(|e| format!("Could not create directory: {e}"))?;
    let stamp = format_local_time("%Y%m%d-%H%M%S");
    let pid = std::process::id();
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut candidate = dir.join(format!("{prefix}-{stamp}{suffix}"));
    if candidate.exists() {
        candidate = dir.join(format!("{prefix}-{stamp}-{seq}{suffix}"));
        let mut extra = 1u32;
        while candidate.exists() {
            candidate = dir.join(format!("{prefix}-{stamp}-{seq}-{extra}{suffix}"));
            extra = extra.saturating_add(1);
        }
    }
    let tmp = dir.join(format!(".{prefix}-{stamp}-{pid}-{seq}.tmp"));
    fs::write(&tmp, png).map_err(|e| format!("Write failed: {e}"))?;
    if let Err(err) = fs::rename(&tmp, &candidate) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Rename failed: {err}"));
    }
    Ok(candidate.to_string_lossy().into_owned())
}

pub(super) fn encode_and_save_pin_png(
    w: u32,
    h: u32,
    pixels: &[u8],
    dir: &Path,
) -> Result<String, String> {
    let img = kaze_capture::ScreencopyImage::from_raw(w, h, pixels.to_vec())
        .ok_or_else(|| "Invalid pinned image buffer".to_owned())?;
    let mut png = Vec::new();
    kaze_capture::screenshot_image::encode(
        &img,
        kaze_capture::screenshot_image::ScreenshotFormat::Png,
        90,
        &mut png,
    )
    .map_err(|e| format!("PNG encode failed: {e}"))?;
    save_png_atomic_unique(&png, dir, "pin", ".png")
}

pub(super) fn run_capture_tool_with_png(
    is_ocr: bool,
    png: &[u8],
) -> Result<String, (String, String)> {
    use std::io::{Read, Write};

    let (bin, args): (&str, &[&str]) = if is_ocr {
        ("tesseract", &["stdin", "stdout"])
    } else {
        ("zbarimg", &["--quiet", "--raw", "-"])
    };
    let mut child = match std::process::Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(if is_ocr {
                (
                    "OCR unavailable".to_owned(),
                    "Install tesseract and language data to extract text.".to_owned(),
                )
            } else {
                (
                    "QR decoder unavailable".to_owned(),
                    "Install zbar (zbarimg) to decode QR codes.".to_owned(),
                )
            });
        }
        Err(err) => {
            return Err(("Capture tool failed".to_owned(), err.to_string()));
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(png);
    }
    let stdout_handle = child.stdout.take().map(|stdout| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = stdout.take(1024 * 1024).read_to_end(&mut out);
            out
        })
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };
    let bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let Some(status) = status else {
        return Err((
            "Capture tool timed out".to_owned(),
            format!("{bin} did not finish within 15s."),
        ));
    };
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    if !status.success() || text.is_empty() {
        return Err(if is_ocr {
            (
                "No text detected".to_owned(),
                "Tesseract could not extract text from selection.".to_owned(),
            )
        } else {
            (
                "No QR code found".to_owned(),
                "No readable QR or barcode in selected region.".to_owned(),
            )
        });
    }
    Ok(text)
}

impl ShellGuiState {
    pub(super) fn cancel_pending_screen_capture(&mut self) {
        if self.screen_capture.cancel() {
            self.pending_region_geom_tx = None;
        }
        self.pending_region_post_capture = None;
    }

    pub(super) fn desktop_capture_rect(
        &self,
        monitor_w: u32,
        monitor_h: u32,
    ) -> kaze_capture::screenshot_geometry::LogicalRect {
        if self.all_output_rects.is_empty() {
            return kaze_capture::screenshot_geometry::LogicalRect {
                x: 0,
                y: 0,
                width: monitor_w as i32,
                height: monitor_h as i32,
            };
        }
        let min_x = self
            .all_output_rects
            .iter()
            .map(|(_, r)| r.x)
            .min()
            .unwrap_or(0);
        let min_y = self
            .all_output_rects
            .iter()
            .map(|(_, r)| r.y)
            .min()
            .unwrap_or(0);
        let max_x = self
            .all_output_rects
            .iter()
            .map(|(_, r)| r.x + r.width as i32)
            .max()
            .unwrap_or(monitor_w as i32);
        let max_y = self
            .all_output_rects
            .iter()
            .map(|(_, r)| r.y + r.height as i32)
            .max()
            .unwrap_or(monitor_h as i32);
        kaze_capture::screenshot_geometry::LogicalRect {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(1),
            height: (max_y - min_y).max(1),
        }
    }

    pub(super) fn schedule_screen_capture(
        &mut self,
        request: ScreenCaptureRequest,
        hide_delay: Duration,
        now: Instant,
    ) -> Option<u64> {
        if self.locked {
            self.cancel_pending_screen_capture();
            self.pending_region_geom_tx = None;
            return None;
        }
        let preserve_geom_tx = matches!(request, ScreenCaptureRequest::Region { .. });
        let saved_geom_tx = if preserve_geom_tx {
            self.pending_region_geom_tx.take()
        } else {
            self.pending_region_geom_tx = None;
            None
        };
        if self.panel_manager.active().is_some() {
            self.close_panel_and_sync();
        }
        if self.active_tray_menu.is_some() {
            self.close_tray_menu();
        }
        self.clear_tooltip();
        self.rendered_panel = None;
        self.last_panel_spec = None;
        self.last_panel_scene = None;
        self.last_panel_hits.clear();
        self.panel_blur_rect = None;
        self.motion.clear_transient_surfaces_for_capture();
        self.pending_region_geom_tx = saved_geom_tx;
        let generation = self.screen_capture.schedule(request, hide_delay, now);
        self.dirty = true;
        self.mark_panel_dirty();
        self.mark_tray_dirty();
        Some(generation)
    }

    pub(super) fn apply_screen_capture_result(
        &mut self,
        generation: u64,
        payload: ScreenCapturePayload,
    ) {
        if self.locked {
            self.cancel_pending_screen_capture();
            return;
        }
        if !self.screen_capture.accept_result(generation) {
            return;
        }
        self.apply_screen_capture_payload(payload);
    }

    pub(super) fn apply_screen_capture_payload(&mut self, payload: ScreenCapturePayload) {
        if self.locked {
            self.pending_region_geom_tx = None;
            return;
        }
        match payload {
            ScreenCapturePayload::Eyedropper {
                frames,
                out_map,
                reopen_color_picker,
            } => {
                if !frames.is_empty() {
                    let overlay = kaze_capture::ColorPickerOverlay::new(frames, None);
                    self.eyedropper_overlay = Some((overlay, out_map, reopen_color_picker));
                    self.open_panel_and_sync(PanelId::Custom("eyedropper".to_owned()));
                    self.dirty = true;
                    self.mark_panel_dirty();
                } else if reopen_color_picker {
                    self.open_panel_and_sync(PanelId::Custom("color-picker".to_owned()));
                    self.dirty = true;
                    self.mark_panel_dirty();
                }
            }
            ScreenCapturePayload::Region {
                frozen,
                desktop,
                confirm,
                remember,
                last_region,
            } => {
                let overlay = kaze_capture::ScreenshotRegionOverlay::new(
                    desktop,
                    remember.then_some(last_region).flatten(),
                    confirm,
                    false,
                );
                let backdrop = frozen.and_then(|img| {
                    let (w, h) = img.dimensions();
                    kaze_render::core::Texture::new(w, h, img.into_raw())
                });
                self.region_overlay = Some(RegionOverlayState {
                    drag_owner: None,
                    overlay,
                    backdrop,
                    hovered_action: None,
                });
                self.open_panel_and_sync(PanelId::Custom("region-capture".to_owned()));
                self.dirty = true;
                self.mark_panel_dirty();
            }
            ScreenCapturePayload::Annotate { captured } => {
                self.open_annotation_overlay(captured);
            }
            ScreenCapturePayload::RegionPostSelect {
                rect,
                confirm,
                image,
            } => {
                if let Some(cropped) = image {
                    self.finish_region_with_cropped(rect, confirm, cropped);
                } else {
                    self.pending_screenshot = Some(format!(
                        "region {},{} {}x{}",
                        rect.x,
                        rect.y,
                        rect.width.max(1),
                        rect.height.max(1)
                    ));
                }
                self.dirty = true;
                self.mark_panel_dirty();
            }
        }
    }

    pub(super) fn dispatch_due_screen_capture(
        &mut self,
        compositor_kind: kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind,
        now: Instant,
    ) {
        if self.locked {
            self.cancel_pending_screen_capture();
            return;
        }
        let Some(dispatch) = self.screen_capture.take_due(now) else {
            return;
        };
        match dispatch {
            ScreenCaptureDispatch::Immediate(payload) => {
                self.apply_screen_capture_payload(payload);
            }
            ScreenCaptureDispatch::TimedOut(fallback) => {
                if !matches!(fallback, CaptureSpawnFallback::OpenUnfrozenRegion { .. }) {
                    self.pending_region_geom_tx = None;
                }
                self.apply_capture_spawn_fallback(fallback);
            }
            ScreenCaptureDispatch::SpawnWorker {
                generation,
                request,
                cancel,
            } => {
                let Some(slot) = self.screen_capture.try_acquire_worker_slot() else {
                    self.recover_failed_capture_spawn(request);
                    return;
                };
                let tx = self.capture_job_tx.clone();
                let wakeup = self.wallpaper_scan_wakeup.clone();
                let spawn_slot = slot;
                let fallback_kind = capture_spawn_fallback_hint(&request);
                let spawned = std::thread::Builder::new()
                    .name("kaze-capture-worker".to_owned())
                    .spawn(move || {
                        let _slot = spawn_slot;
                        let payload = run_screen_capture_worker(
                            request,
                            compositor_kind,
                            &cancel,
                            SCREEN_CAPTURE_GRIM_TIMEOUT,
                        );
                        if !cancel.load(Ordering::Acquire) {
                            let _ = tx.send(CaptureJobResult::ScreenCaptureReady {
                                generation,
                                payload,
                            });
                            if let Some(wake) = wakeup {
                                wake();
                            }
                        }
                    });
                if spawned.is_err() {
                    self.screen_capture.cancel();
                    self.apply_capture_spawn_fallback(fallback_kind);
                }
            }
        }
    }

    fn recover_failed_capture_spawn(&mut self, request: ScreenCaptureRequest) {
        let hint = capture_spawn_fallback_hint(&request);
        self.screen_capture.cancel();
        self.apply_capture_spawn_fallback(hint);
    }

    fn apply_capture_spawn_fallback(&mut self, hint: CaptureSpawnFallback) {
        match hint {
            CaptureSpawnFallback::ReopenColorPicker => {
                self.open_panel_and_sync(PanelId::Custom("color-picker".to_owned()));
                self.dirty = true;
                self.mark_panel_dirty();
            }
            CaptureSpawnFallback::OpenEmptyAnnotate => {
                self.open_annotation_overlay(None);
            }
            CaptureSpawnFallback::OpenUnfrozenRegion {
                desktop,
                confirm,
                remember,
                last_region,
            } => {
                self.apply_screen_capture_payload(ScreenCapturePayload::Region {
                    frozen: None,
                    desktop,
                    confirm,
                    remember,
                    last_region,
                });
            }
            CaptureSpawnFallback::PendingRegionFallback(rect) => {
                self.pending_screenshot = Some(format!(
                    "region {},{} {}x{}",
                    rect.x,
                    rect.y,
                    rect.width.max(1),
                    rect.height.max(1)
                ));
                self.dirty = true;
                self.mark_panel_dirty();
            }
            CaptureSpawnFallback::None => {}
        }
    }
}

pub(super) enum CaptureSpawnFallback {
    None,
    ReopenColorPicker,
    OpenEmptyAnnotate,
    OpenUnfrozenRegion {
        desktop: kaze_capture::screenshot_geometry::LogicalRect,
        confirm: bool,
        remember: bool,
        last_region: Option<kaze_capture::screenshot_geometry::LogicalRect>,
    },
    PendingRegionFallback(kaze_capture::screenshot_geometry::LogicalRect),
}

fn capture_spawn_fallback_hint(request: &ScreenCaptureRequest) -> CaptureSpawnFallback {
    match request {
        ScreenCaptureRequest::Eyedropper {
            reopen_color_picker: true,
            ..
        } => CaptureSpawnFallback::ReopenColorPicker,
        ScreenCaptureRequest::Eyedropper {
            reopen_color_picker: false,
            ..
        } => CaptureSpawnFallback::None,
        ScreenCaptureRequest::Annotate { .. } => CaptureSpawnFallback::OpenEmptyAnnotate,
        ScreenCaptureRequest::Region {
            desktop,
            confirm,
            remember,
            last_region,
            ..
        } => CaptureSpawnFallback::OpenUnfrozenRegion {
            desktop: *desktop,
            confirm: *confirm,
            remember: *remember,
            last_region: *last_region,
        },
        ScreenCaptureRequest::RegionPostSelect { rect, .. } => {
            CaptureSpawnFallback::PendingRegionFallback(*rect)
        }
    }
}

pub(super) fn capture_image_via_command_bounded(
    program: &str,
    args: &[&str],
    timeout: Duration,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<kaze_capture::ScreencopyImage> {
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    let output =
        crate::live_features::command_output_bounded_cancellable(&mut cmd, timeout, Some(cancel))
            .ok()?;
    if cancel.load(Ordering::Acquire) || !output.status.success() {
        return None;
    }
    let tex = kaze_render::codecs::image_codec::decode_image(&output.stdout).ok()?;
    kaze_capture::ScreencopyImage::from_raw(tex.width, tex.height, tex.pixels.to_vec())
}

fn capture_output_via_grim_bounded(
    timeout: Duration,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<kaze_capture::ScreencopyImage> {
    capture_image_via_command_bounded("grim", &["-t", "png", "-"], timeout, cancel)
}

pub(super) fn grim_region_args(
    rect: kaze_capture::screenshot_geometry::LogicalRect,
    show_cursor: bool,
) -> Vec<String> {
    let mut args = Vec::with_capacity(6);
    if show_cursor {
        args.push("-c".to_owned());
    }
    args.push("-g".to_owned());
    args.push(format!(
        "{},{} {}x{}",
        rect.x,
        rect.y,
        rect.width.max(1),
        rect.height.max(1)
    ));
    args.push("-t".to_owned());
    args.push("png".to_owned());
    args.push("-".to_owned());
    args
}

fn capture_region_via_grim_bounded(
    rect: kaze_capture::screenshot_geometry::LogicalRect,
    show_cursor: bool,
    timeout: Duration,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<kaze_capture::ScreencopyImage> {
    let owned = grim_region_args(rect, show_cursor);
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    capture_image_via_command_bounded("grim", &refs, timeout, cancel)
}

fn capture_wayland_outputs_for_eyedropper(
    compositor_kind: kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind,
    total_budget: Duration,
    per_output_timeout: Duration,
    cancel: &std::sync::atomic::AtomicBool,
) -> (
    Vec<kaze_capture::screenshot_image::FrozenScreenshot>,
    EyedropperOutputMap,
) {
    use kaze_capture::screenshot_capture::{CaptureBackend, ProtocolBackend};
    use kaze_capture::wayland_capture::WaylandCaptureConnection;
    use kaze_wayland::core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection};
    use kaze_wayland::shell_wl::state::ShellWayland;

    let mut frames = Vec::new();
    let mut out_map = Vec::new();
    if cancel.load(Ordering::Acquire) {
        return (frames, out_map);
    }
    let batch_deadline = Instant::now() + total_budget;
    let mut core = WaylandConnection::new(ConnectionPurpose::Primary);
    if core.connect().is_err() {
        return (frames, out_map);
    }
    let _ = core.roundtrip();
    let Some(mut shell) = ShellWayland::new(&core, compositor_kind) else {
        return (frames, out_map);
    };
    shell.synchronize(&mut core);
    let _ = core.roundtrip();
    let _ = shell.dispatch_pending();
    let Ok(conn) = WaylandCaptureConnection::new(&core, &shell.state) else {
        return (frames, out_map);
    };
    let mut backend = ProtocolBackend { connection: conn };
    if !backend.available() {
        return (frames, out_map);
    }
    for out in core.outputs() {
        if cancel.load(Ordering::Acquire) {
            return (Vec::new(), Vec::new());
        }
        let now = Instant::now();
        if now >= batch_deadline {
            break;
        }
        let deadline = (now + per_output_timeout).min(batch_deadline);
        if let Ok(img) = backend.output_frame(out.id, None, false, deadline) {
            out_map.push((
                out.connector_name.clone(),
                out.id.0,
                out.width.max(1) as u32,
                out.height.max(1) as u32,
            ));
            frames.push(kaze_capture::screenshot_image::FrozenScreenshot {
                output: out.id,
                image: kaze_capture::screenshot_image::ScreenshotImage {
                    image: img,
                    alternative: None,
                    cursor_visible: false,
                    cursor_status: kaze_capture::screenshot_image::CursorToggleStatus::NotCaptured,
                },
            });
        }
    }
    (frames, out_map)
}

fn capture_wayland_single_output(
    compositor_kind: kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind,
    focused_output: Option<&str>,
    timeout: Duration,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<kaze_capture::ScreencopyImage> {
    use kaze_capture::screenshot_capture::{CaptureBackend, ProtocolBackend};
    use kaze_capture::wayland_capture::WaylandCaptureConnection;
    use kaze_wayland::core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection};
    use kaze_wayland::shell_wl::state::ShellWayland;

    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let mut core = WaylandConnection::new(ConnectionPurpose::Primary);
    core.connect().ok()?;
    let _ = core.roundtrip();
    let mut shell = ShellWayland::new(&core, compositor_kind)?;
    shell.synchronize(&mut core);
    let _ = core.roundtrip();
    let _ = shell.dispatch_pending();
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let conn = WaylandCaptureConnection::new(&core, &shell.state).ok()?;
    let mut backend = ProtocolBackend { connection: conn };
    if !backend.available() {
        return None;
    }
    let outputs = core.outputs();
    let chosen = focused_output
        .and_then(|name| {
            outputs
                .iter()
                .find(|out| out.connector_name == name || out.description == name)
        })
        .or_else(|| outputs.first())?;
    let deadline = Instant::now() + timeout;
    backend.output_frame(chosen.id, None, false, deadline).ok()
}

fn run_screen_capture_worker(
    request: ScreenCaptureRequest,
    compositor_kind: kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind,
    cancel: &std::sync::atomic::AtomicBool,
    grim_timeout: Duration,
) -> ScreenCapturePayload {
    match request {
        ScreenCaptureRequest::Eyedropper {
            reopen_color_picker,
            monitor_w,
            monitor_h,
        } => {
            let (mut frames, mut out_map) = capture_wayland_outputs_for_eyedropper(
                compositor_kind,
                SCREEN_CAPTURE_TOTAL_TIMEOUT,
                SCREEN_CAPTURE_OUTPUT_TIMEOUT,
                cancel,
            );
            if frames.is_empty() && !cancel.load(Ordering::Acquire) {
                if let Some(img) = capture_output_via_grim_bounded(grim_timeout, cancel) {
                    let oid = kaze_wayland::core_wl::wayland_connection::OutputId(1);
                    out_map.push((String::new(), 1, monitor_w, monitor_h));
                    frames.push(kaze_capture::screenshot_image::FrozenScreenshot {
                        output: oid,
                        image: kaze_capture::screenshot_image::ScreenshotImage {
                            image: img,
                            alternative: None,
                            cursor_visible: false,
                            cursor_status:
                                kaze_capture::screenshot_image::CursorToggleStatus::NotCaptured,
                        },
                    });
                }
            }
            ScreenCapturePayload::Eyedropper {
                frames,
                out_map,
                reopen_color_picker,
            }
        }
        ScreenCaptureRequest::Region {
            freeze,
            confirm,
            remember,
            last_region,
            desktop,
            focused_output,
        } => {
            let frozen = if freeze && !cancel.load(Ordering::Acquire) {
                capture_wayland_single_output(
                    compositor_kind,
                    focused_output.as_deref(),
                    SCREEN_CAPTURE_OUTPUT_TIMEOUT,
                    cancel,
                )
                .or_else(|| capture_output_via_grim_bounded(grim_timeout, cancel))
            } else {
                None
            };
            ScreenCapturePayload::Region {
                frozen,
                desktop,
                confirm,
                remember,
                last_region,
            }
        }
        ScreenCaptureRequest::Annotate { focused_output } => {
            let captured = if !cancel.load(Ordering::Acquire) {
                capture_wayland_single_output(
                    compositor_kind,
                    focused_output.as_deref(),
                    SCREEN_CAPTURE_OUTPUT_TIMEOUT,
                    cancel,
                )
                .or_else(|| capture_output_via_grim_bounded(grim_timeout, cancel))
            } else {
                None
            };
            ScreenCapturePayload::Annotate { captured }
        }
        ScreenCaptureRequest::RegionPostSelect {
            rect,
            confirm,
            focused_output,
            show_cursor,
        } => {
            let image = if !cancel.load(Ordering::Acquire) {
                crate::live_features::capture_wayland_image_cancellable(
                    focused_output.as_deref(),
                    Some(rect),
                    show_cursor,
                    Some(cancel),
                )
                .ok()
                .or_else(|| {
                    capture_region_via_grim_bounded(rect, show_cursor, grim_timeout, cancel)
                })
            } else {
                None
            };
            ScreenCapturePayload::RegionPostSelect {
                rect,
                confirm,
                image,
            }
        }
    }
}
