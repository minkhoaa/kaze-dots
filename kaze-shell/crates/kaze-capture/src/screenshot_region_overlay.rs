use crate::{
    annotation_document::{AnnotationPoint as Point, AnnotationRect as Rect},
    annotation_raster::{
        draw_bitmap_text, fill_rect_alpha, fill_rounded_rect, measure_bitmap_text, stroke_rect,
    },
    canvas,
    screenshot_geometry::LogicalRect,
    screenshot_region_badge::place_region_badge,
    screenshot_region_gesture::{
        hit_test_selection, region_press_gesture, DragMode, OverlayCursorHint, RegionDrag,
        RegionPress, REGION_HANDLE_MARGIN,
    },
    Result, ScreencopyImage,
};
use image::{imageops, Rgba};
use kaze_wayland::core_wl::wayland_connection::OutputId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConfirmAction {
    #[default]
    Default,
    ForceClipboard,
    ForceSave,
    Annotate,
    Pin,
    Ocr,
    Qr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionOutcome {
    Selected(LogicalRect, ConfirmAction),
    Fullscreen(OutputId),
    Cancelled(Option<LogicalRect>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionOverlayAction {
    Confirm(ConfirmAction),
    Cancel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegionOverlayHit {
    pub action: RegionOverlayAction,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegionOverlayLayout {
    pub local_selection: Option<Rect>,
    pub dimension_badge: Option<(Rect, String)>,
    pub action_hits: Vec<RegionOverlayHit>,
}

impl RegionOverlayLayout {
    pub fn action_bar_bounds(&self) -> Option<Rect> {
        let first = self.action_hits.first()?.rect;
        let (mut left, mut top, mut right, mut bottom) =
            (first.x, first.y, first.right(), first.bottom());
        for hit in &self.action_hits[1..] {
            left = left.min(hit.rect.x);
            top = top.min(hit.rect.y);
            right = right.max(hit.rect.right());
            bottom = bottom.max(hit.rect.bottom());
        }
        Some(Rect {
            x: left - 8.0,
            y: top - 6.0,
            width: right - left + 16.0,
            height: bottom - top + 12.0,
        })
    }
}

pub trait RegionPresentation {
    fn update(&mut self, selection: Option<Rect>, confirming: bool, gesture: DragMode);
}

pub struct ScreenshotRegionOverlay {
    desktop: Rect,
    selection: Option<Rect>,
    drag: Option<RegionDrag>,
    drag_had_selection: bool,
    require_confirmation: bool,
    fullscreen: bool,
    active: bool,
}

impl ScreenshotRegionOverlay {
    pub fn new(
        desktop: LogicalRect,
        remembered: Option<LogicalRect>,
        require_confirmation: bool,
        fullscreen: bool,
    ) -> Self {
        Self {
            desktop: desktop.as_rect(),
            selection: remembered
                .and_then(|r| r.intersection(desktop))
                .map(LogicalRect::as_rect),
            drag: None,
            drag_had_selection: false,
            require_confirmation,
            fullscreen,
            active: desktop.width > 0 && desktop.height > 0,
        }
    }

    pub fn desktop(&self) -> Rect {
        self.desktop
    }

    pub fn selection(&self) -> Option<Rect> {
        self.selection
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn drag_mode(&self) -> DragMode {
        self.drag.map_or(DragMode::None, |d| d.mode)
    }

    pub fn present(&self, presentation: &mut impl RegionPresentation) {
        presentation.update(self.selection, self.confirming(), self.drag_mode());
    }

    pub fn confirming(&self) -> bool {
        self.active && self.drag.is_none() && self.valid_selection().is_some() && !self.fullscreen
    }

    pub fn valid_selection(&self) -> Option<LogicalRect> {
        let r = self.selection?;
        let x = r.x.floor() as i32;
        let y = r.y.floor() as i32;
        (r.width >= 2.0 && r.height >= 2.0).then_some(LogicalRect {
            x,
            y,
            width: (r.right().ceil() as i32).saturating_sub(x),
            height: (r.bottom().ceil() as i32).saturating_sub(y),
        })
    }

    pub fn global_point(&self, output_rect: LogicalRect, local: Point) -> Point {
        Point::new(
            f64::from(output_rect.x) + local.x,
            f64::from(output_rect.y) + local.y,
        )
    }

    pub fn local_selection_for_output(&self, output_rect: LogicalRect) -> Option<Rect> {
        let sel = self.selection?;
        let out = output_rect.as_rect();
        let x0 = sel.x.max(out.x);
        let y0 = sel.y.max(out.y);
        let x1 = sel.right().min(out.right());
        let y1 = sel.bottom().min(out.bottom());
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Rect {
            x: x0 - out.x,
            y: y0 - out.y,
            width: x1 - x0,
            height: y1 - y0,
        })
    }

    pub fn cursor_hint_at(
        &self,
        p: Point,
        modifier_mode: bool,
        modifier_held: bool,
    ) -> OverlayCursorHint {
        if !self.active || !p.finite() {
            return OverlayCursorHint::Default;
        }
        if self.fullscreen {
            return OverlayCursorHint::Default;
        }
        if let Some(drag) = self.drag {
            return drag.mode.cursor_hint();
        }
        if modifier_mode && !modifier_held {
            return OverlayCursorHint::Crosshair;
        }
        if let Some(sel) = self.confirming().then_some(self.selection).flatten() {
            if modifier_mode {
                return if sel.inflate(REGION_HANDLE_MARGIN).contains(p) {
                    OverlayCursorHint::Move
                } else {
                    OverlayCursorHint::Crosshair
                };
            }
            return hit_test_selection(p, sel, REGION_HANDLE_MARGIN).cursor_hint();
        }
        OverlayCursorHint::Crosshair
    }

    pub fn cursor_hint_in_output(
        &self,
        output_rect: LogicalRect,
        local: Point,
        modifier_mode: bool,
        modifier_held: bool,
    ) -> OverlayCursorHint {
        if self.hit_test_action(output_rect, local).is_some() {
            return OverlayCursorHint::Default;
        }
        let global = self.global_point(output_rect, local);
        self.cursor_hint_at(global, modifier_mode, modifier_held)
    }

    pub fn layout_for_output(&self, output_rect: LogicalRect) -> RegionOverlayLayout {
        let mut layout = RegionOverlayLayout::default();
        if output_rect.width <= 0 || output_rect.height <= 0 {
            return layout;
        }
        let local_sel = self.local_selection_for_output(output_rect);
        layout.local_selection = local_sel;
        let out_w = f64::from(output_rect.width);
        let out_h = f64::from(output_rect.height);
        if let (Some(sel), Some(valid)) = (local_sel, self.valid_selection()) {
            let label = format!("{}X{}", valid.width, valid.height);
            let (tw, th) = measure_bitmap_text(&label, 14.0);
            let badge_size = (tw + 14.0, th + 10.0);
            let pos = place_region_badge((out_w, out_h), sel, badge_size);
            layout.dimension_badge = Some((
                Rect {
                    x: pos.x,
                    y: pos.y,
                    width: badge_size.0,
                    height: badge_size.1,
                },
                label,
            ));
        }
        if self.confirming() && (local_sel.is_some() || output_rect.contains_origin_or_first()) {
            let items = [
                (
                    RegionOverlayAction::Confirm(ConfirmAction::ForceClipboard),
                    "COPY",
                ),
                (
                    RegionOverlayAction::Confirm(ConfirmAction::ForceSave),
                    "SAVE",
                ),
                (
                    RegionOverlayAction::Confirm(ConfirmAction::Annotate),
                    "ANNOTATE",
                ),
                (RegionOverlayAction::Confirm(ConfirmAction::Pin), "PIN"),
                (RegionOverlayAction::Confirm(ConfirmAction::Ocr), "OCR"),
                (RegionOverlayAction::Confirm(ConfirmAction::Qr), "QR"),
                (
                    RegionOverlayAction::Confirm(ConfirmAction::Default),
                    "CONFIRM",
                ),
                (RegionOverlayAction::Cancel, "CANCEL"),
            ];
            let btn_h = 30.0;
            let mut gap = 6.0;
            let mut pad = 8.0;
            let mut widths: Vec<f64> = items
                .iter()
                .map(|(_, text)| (measure_bitmap_text(text, 12.0).0 + 16.0).max(44.0))
                .collect();
            let avail_w = (out_w - 16.0).max(16.0);
            let raw_total: f64 = widths.iter().sum::<f64>()
                + gap * (items.len().saturating_sub(1) as f64)
                + 2.0 * pad;
            let scale = (avail_w / raw_total).clamp(0.1, 1.0);
            let loses_label = items.iter().zip(&widths).any(|((_, label), width)| {
                width * scale < measure_bitmap_text(label, 12.0).0 + 2.0
            });
            let inner_w = avail_w - 2.0 * pad;
            let mut rows = Vec::with_capacity(4);
            if loses_label {
                let readable: Vec<_> = widths.iter().map(|width| (width - 8.0).max(44.0)).collect();
                let (mut start, mut used) = (0, 0.0);
                for (index, width) in readable.iter().copied().enumerate() {
                    if index > start && used + gap + width > inner_w {
                        rows.push(start..index);
                        start = index;
                        used = width;
                    } else {
                        used += width + if index > start { gap } else { 0.0 };
                    }
                }
                rows.push(start..items.len());
                let rows_h = rows.len() as f64 * btn_h + rows.len().saturating_sub(1) as f64 * 3.0;
                if readable.iter().any(|width| *width > inner_w) || rows_h + 24.0 + 8.0 > out_h {
                    rows.clear();
                } else {
                    widths = readable;
                }
            }
            if rows.is_empty() {
                for width in &mut widths {
                    *width = (*width * scale).max(1.0);
                }
                gap *= scale;
                pad *= scale;
                rows.push(0..items.len());
            }
            let row_gap = if rows.len() > 1 { 3.0 } else { gap };
            let rows_h = rows.len() as f64 * btn_h + rows.len().saturating_sub(1) as f64 * row_gap;
            let mut y = (out_h - rows_h - 24.0).max(8.0);
            if rows.len() > 1 {
                if let Some(selection) = local_sel {
                    let badge = layout.dimension_badge.as_ref().map(|(r, _)| *r);
                    let above = badge.map_or(selection.y - REGION_HANDLE_MARGIN, |r| {
                        (selection.y - REGION_HANDLE_MARGIN).min(r.y - 6.0)
                    });
                    let below = badge.map_or(selection.bottom() + REGION_HANDLE_MARGIN, |r| {
                        (selection.bottom() + REGION_HANDLE_MARGIN).max(r.bottom() + 6.0)
                    });
                    if y < below && y + rows_h > above {
                        if below + rows_h + 8.0 <= out_h {
                            y = below;
                        } else if 8.0 + rows_h <= above {
                            y = 8.0;
                        }
                    }
                }
            }
            for row in rows {
                let total_w = widths[row.clone()].iter().sum::<f64>()
                    + gap * row.len().saturating_sub(1) as f64
                    + 2.0 * pad;
                let mut x = ((out_w - total_w) * 0.5).max(8.0) + pad;
                for index in row {
                    let width = widths[index];
                    layout.action_hits.push(RegionOverlayHit {
                        action: items[index].0,
                        rect: Rect {
                            x,
                            y,
                            width,
                            height: btn_h,
                        },
                    });
                    x += width + gap;
                }
                y += btn_h + row_gap;
            }
        }
        layout
    }

    pub fn hit_test_action(
        &self,
        output_rect: LogicalRect,
        local: Point,
    ) -> Option<RegionOverlayAction> {
        if !local.finite() || !self.confirming() {
            return None;
        }
        let layout = self.layout_for_output(output_rect);
        layout
            .action_hits
            .into_iter()
            .find(|hit| hit.rect.contains(local))
            .map(|hit| hit.action)
    }

    pub fn press(
        &mut self,
        p: Point,
        output: OutputId,
        right_button: bool,
        modifier_mode: bool,
        modifier_held: bool,
    ) -> Option<RegionOutcome> {
        if !self.active || !p.finite() || self.drag.is_some() {
            return None;
        }
        if self.fullscreen {
            if right_button {
                return self.cancel();
            }
            self.active = false;
            return Some(RegionOutcome::Fullscreen(output));
        }
        let p = Point::new(
            p.x.clamp(self.desktop.x, self.desktop.right()),
            p.y.clamp(self.desktop.y, self.desktop.bottom()),
        );
        let mode = region_press_gesture(RegionPress {
            selection: self.confirming().then_some(self.selection).flatten(),
            modifier_mode,
            modifier_held,
            right_button,
            point: p,
            margin: REGION_HANDLE_MARGIN,
        });
        if mode != DragMode::None {
            self.drag_had_selection = self.selection.is_some();
            self.drag = Some(RegionDrag {
                mode,
                start: p,
                original: self.selection.unwrap_or_default(),
            });
            self.motion(p);
        }
        None
    }

    pub fn press_in_output(
        &mut self,
        output: OutputId,
        output_rect: LogicalRect,
        local: Point,
        right_button: bool,
        modifier_mode: bool,
        modifier_held: bool,
    ) -> Option<RegionOutcome> {
        if !self.active || !local.finite() {
            return None;
        }
        if !right_button {
            if let Some(action) = self.hit_test_action(output_rect, local) {
                return match action {
                    RegionOverlayAction::Confirm(confirm) => self.confirm(confirm),
                    RegionOverlayAction::Cancel => self.cancel(),
                };
            }
        }
        let global = self.global_point(output_rect, local);
        self.press(global, output, right_button, modifier_mode, modifier_held)
    }

    pub fn motion(&mut self, p: Point) {
        if let Some(drag) = self.drag.filter(|_| p.finite()) {
            self.selection = Some(drag.update(p, self.desktop));
        }
    }

    pub fn motion_in_output(&mut self, output_rect: LogicalRect, local: Point) {
        if local.finite() {
            let global = self.global_point(output_rect, local);
            self.motion(global);
        }
    }

    pub fn cancel_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.selection = self.drag_had_selection.then_some(drag.original);
        true
    }

    pub fn release(&mut self) -> Option<RegionOutcome> {
        self.drag.take()?;
        if self.require_confirmation {
            None
        } else {
            self.confirm(ConfirmAction::Default)
        }
    }

    pub fn select_all(&mut self) -> Option<RegionOutcome> {
        if !self.active || self.fullscreen {
            return None;
        }
        self.drag = None;
        self.selection = Some(self.desktop);
        if self.require_confirmation {
            None
        } else {
            self.confirm(ConfirmAction::Default)
        }
    }

    pub fn confirm(&mut self, action: ConfirmAction) -> Option<RegionOutcome> {
        if !self.confirming() {
            return None;
        }
        let r = self.valid_selection()?;
        self.active = false;
        Some(RegionOutcome::Selected(r, action))
    }

    pub fn cancel(&mut self) -> Option<RegionOutcome> {
        if !self.active {
            return None;
        }
        self.drag = None;
        self.active = false;
        Some(RegionOutcome::Cancelled(self.valid_selection()))
    }

    pub fn nudge_selection(&mut self, dx: f64, dy: f64) -> bool {
        if !self.confirming() || !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let Some(sel) = self.selection else {
            return false;
        };
        let max_x = (self.desktop.right() - sel.width).max(self.desktop.x);
        let max_y = (self.desktop.bottom() - sel.height).max(self.desktop.y);
        let next = Rect {
            x: (sel.x + dx).clamp(self.desktop.x, max_x),
            y: (sel.y + dy).clamp(self.desktop.y, max_y),
            width: sel.width,
            height: sel.height,
        };
        if (next.x - sel.x).abs() < 1e-6 && (next.y - sel.y).abs() < 1e-6 {
            return false;
        }
        self.selection = Some(next);
        true
    }

    pub fn resize_selection(&mut self, dw: f64, dh: f64) -> bool {
        if !self.confirming() || !dw.is_finite() || !dh.is_finite() {
            return false;
        }
        let Some(sel) = self.selection else {
            return false;
        };
        let max_w = (self.desktop.right() - sel.x).max(2.0);
        let max_h = (self.desktop.bottom() - sel.y).max(2.0);
        let next = Rect {
            x: sel.x,
            y: sel.y,
            width: (sel.width + dw).clamp(2.0, max_w),
            height: (sel.height + dh).clamp(2.0, max_h),
        };
        if (next.width - sel.width).abs() < 1e-6 && (next.height - sel.height).abs() < 1e-6 {
            return false;
        }
        self.selection = Some(next);
        true
    }

    pub fn clear_selection(&mut self) -> bool {
        if !self.confirming() {
            return false;
        }
        self.selection = None;
        true
    }

    pub fn handle_key_with_modifiers(
        &mut self,
        key_name: &str,
        ctrl: bool,
        shift: bool,
        space_modifier_held: bool,
    ) -> (Option<RegionOutcome>, bool) {
        if !self.active {
            return (None, false);
        }
        if ctrl && key_name.eq_ignore_ascii_case("a") {
            let prev = self.selection;
            let out = self.select_all();
            let changed = out.is_some() || self.selection != prev;
            return (out, changed);
        }
        if self.confirming() {
            let arrow_dir = match key_name {
                "Left" | "ArrowLeft" => Some((-1.0, 0.0)),
                "Right" | "ArrowRight" => Some((1.0, 0.0)),
                "Up" | "ArrowUp" => Some((0.0, -1.0)),
                "Down" | "ArrowDown" => Some((0.0, 1.0)),
                _ => None,
            };
            if let Some((dx, dy)) = arrow_dir {
                let step = if shift { 10.0 } else { 1.0 };
                let changed = if ctrl {
                    self.resize_selection(dx * step, dy * step)
                } else {
                    self.nudge_selection(dx * step, dy * step)
                };
                return (None, changed);
            }
            if matches!(key_name, "BackSpace" | "Backspace" | "Delete") {
                return (None, self.clear_selection());
            }
        }
        let outcome = match key_name {
            "Escape" => self.cancel(),
            "Return" | "KP_Enter" | "Enter" => self.confirm(ConfirmAction::Default),
            "space" | " " if !space_modifier_held => self.confirm(ConfirmAction::Default),
            "c" | "C" if self.confirming() => self.confirm(ConfirmAction::ForceClipboard),
            "s" | "S" if self.confirming() => self.confirm(ConfirmAction::ForceSave),
            "a" | "A" if !ctrl && self.confirming() => self.confirm(ConfirmAction::Annotate),
            "p" | "P" if self.confirming() => self.confirm(ConfirmAction::Pin),
            "t" | "T" | "o" | "O" if self.confirming() => self.confirm(ConfirmAction::Ocr),
            "q" | "Q" if self.confirming() => self.confirm(ConfirmAction::Qr),
            _ => None,
        };
        let changed = outcome.is_some();
        (outcome, changed)
    }

    pub fn handle_key(
        &mut self,
        key_name: &str,
        ctrl: bool,
        space_modifier_held: bool,
    ) -> Option<RegionOutcome> {
        self.handle_key_with_modifiers(key_name, ctrl, false, space_modifier_held)
            .0
    }

    pub fn paint_output(
        &self,
        output_rect: LogicalRect,
        scale: f64,
        frozen: Option<&ScreencopyImage>,
        hovered_output: bool,
        hovered_action: Option<RegionOverlayAction>,
    ) -> Result<(ScreencopyImage, RegionOverlayLayout)> {
        if output_rect.width <= 0 || output_rect.height <= 0 || !scale.is_finite() || scale <= 0.0 {
            return Err(crate::CaptureError::Geometry);
        }
        let scale = scale.clamp(0.1, 16.0);
        let buf_w = (f64::from(output_rect.width) * scale).round().max(1.0) as u32;
        let buf_h = (f64::from(output_rect.height) * scale).round().max(1.0) as u32;
        if u64::from(buf_w) * u64::from(buf_h) > 128 * 1024 * 1024 {
            return Err(crate::CaptureError::Geometry);
        }
        let mut image = match frozen {
            Some(bg) if bg.width() == buf_w && bg.height() == buf_h => bg.clone(),
            Some(bg) if bg.width() > 0 && bg.height() > 0 => {
                imageops::resize(bg, buf_w, buf_h, imageops::FilterType::Triangle)
            }
            _ => canvas(buf_w, buf_h)?,
        };
        let layout = self.layout_for_output(output_rect);
        let scrim = Rgba([0, 0, 0, 140]);
        let fw = f64::from(buf_w);
        let fh = f64::from(buf_h);

        if self.fullscreen {
            let dim = if hovered_output {
                Rgba([0, 0, 0, 48])
            } else {
                scrim
            };
            fill_rect_alpha(
                &mut image,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: fw,
                    height: fh,
                },
                dim,
            );
            if hovered_output {
                stroke_rect(
                    &mut image,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: fw,
                        height: fh,
                    },
                    (3.0 * scale).max(1.0),
                    Rgba([130, 190, 255, 255]),
                );
            }
            return Ok((image, layout));
        }

        if let Some(sel) = layout.local_selection {
            let sx = (sel.x * scale).clamp(0.0, fw);
            let sy = (sel.y * scale).clamp(0.0, fh);
            let sr = (sel.right() * scale).clamp(sx, fw);
            let sb = (sel.bottom() * scale).clamp(sy, fh);
            let s_rect = Rect {
                x: sx,
                y: sy,
                width: (sr - sx).max(0.0),
                height: (sb - sy).max(0.0),
            };
            fill_rect_alpha(
                &mut image,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: fw,
                    height: sy,
                },
                scrim,
            );
            fill_rect_alpha(
                &mut image,
                Rect {
                    x: 0.0,
                    y: sb,
                    width: fw,
                    height: (fh - sb).max(0.0),
                },
                scrim,
            );
            fill_rect_alpha(
                &mut image,
                Rect {
                    x: 0.0,
                    y: sy,
                    width: sx,
                    height: s_rect.height,
                },
                scrim,
            );
            fill_rect_alpha(
                &mut image,
                Rect {
                    x: sr,
                    y: sy,
                    width: (fw - sr).max(0.0),
                    height: s_rect.height,
                },
                scrim,
            );
            stroke_rect(
                &mut image,
                s_rect,
                (2.0 * scale).max(1.0),
                Rgba([255, 255, 255, 240]),
            );
            if self.confirming() {
                let handle = (8.0 * scale).max(4.0);
                let half = handle * 0.5;
                let points = [
                    (sx, sy),
                    (sx + s_rect.width * 0.5, sy),
                    (sr, sy),
                    (sx, sy + s_rect.height * 0.5),
                    (sr, sy + s_rect.height * 0.5),
                    (sx, sb),
                    (sx + s_rect.width * 0.5, sb),
                    (sr, sb),
                ];
                for (hx, hy) in points {
                    fill_rect_alpha(
                        &mut image,
                        Rect {
                            x: hx - half,
                            y: hy - half,
                            width: handle,
                            height: handle,
                        },
                        Rgba([255, 255, 255, 255]),
                    );
                }
            }
        } else {
            fill_rect_alpha(
                &mut image,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: fw,
                    height: fh,
                },
                scrim,
            );
        }

        if let Some((badge, label)) = &layout.dimension_badge {
            let scaled_badge = Rect {
                x: badge.x * scale,
                y: badge.y * scale,
                width: badge.width * scale,
                height: badge.height * scale,
            };
            fill_rounded_rect(
                &mut image,
                scaled_badge,
                6.0 * scale,
                Rgba([20, 22, 28, 220]),
            );
            draw_bitmap_text(
                &mut image,
                label,
                scaled_badge.x + 7.0 * scale,
                scaled_badge.y + 5.0 * scale,
                14.0 * scale,
                Rgba([245, 247, 250, 255]),
            );
        }

        if let Some(bounds) = layout.action_bar_bounds() {
            let bar = Rect {
                x: bounds.x * scale,
                y: bounds.y * scale,
                width: bounds.width * scale,
                height: bounds.height * scale,
            };
            fill_rounded_rect(&mut image, bar, 10.0 * scale, Rgba([24, 26, 32, 235]));
            for hit in &layout.action_hits {
                let text = match hit.action {
                    RegionOverlayAction::Confirm(ConfirmAction::ForceClipboard) => "COPY",
                    RegionOverlayAction::Confirm(ConfirmAction::ForceSave) => "SAVE",
                    RegionOverlayAction::Confirm(ConfirmAction::Annotate) => "ANNOTATE",
                    RegionOverlayAction::Confirm(ConfirmAction::Pin) => "PIN",
                    RegionOverlayAction::Confirm(ConfirmAction::Ocr) => "OCR",
                    RegionOverlayAction::Confirm(ConfirmAction::Qr) => "QR",
                    RegionOverlayAction::Confirm(ConfirmAction::Default) => "CONFIRM",
                    RegionOverlayAction::Cancel => "CANCEL",
                };
                let is_hovered = hovered_action == Some(hit.action);
                let fill = match (hit.action, is_hovered) {
                    (RegionOverlayAction::Confirm(ConfirmAction::Default), false) => {
                        Rgba([95, 165, 255, 255])
                    }
                    (RegionOverlayAction::Confirm(ConfirmAction::Default), true) => {
                        Rgba([130, 185, 255, 255])
                    }
                    (_, true) => Rgba([72, 78, 92, 255]),
                    (_, false) => Rgba([46, 50, 60, 255]),
                };
                let fg = if matches!(
                    hit.action,
                    RegionOverlayAction::Confirm(ConfirmAction::Default)
                ) {
                    Rgba([16, 20, 28, 255])
                } else {
                    Rgba([242, 244, 248, 255])
                };
                let pill = Rect {
                    x: hit.rect.x * scale,
                    y: hit.rect.y * scale,
                    width: hit.rect.width * scale,
                    height: hit.rect.height * scale,
                };
                fill_rounded_rect(&mut image, pill, 6.0 * scale, fill);
                let (tw, th) = measure_bitmap_text(text, 12.0 * scale);
                draw_bitmap_text(
                    &mut image,
                    text,
                    pill.x + (pill.width - tw) * 0.5,
                    pill.y + (pill.height - th) * 0.5,
                    12.0 * scale,
                    fg,
                );
            }
        }

        Ok((image, layout))
    }
}

trait LogicalRectExt {
    fn contains_origin_or_first(self) -> bool;
}

impl LogicalRectExt for LogicalRect {
    fn contains_origin_or_first(self) -> bool {
        self.x <= 0 && self.right() > 0 && self.y <= 0 && self.bottom() > 0
    }
}
