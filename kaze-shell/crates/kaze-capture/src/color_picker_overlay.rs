use crate::{
    annotation_document::{AnnotationPoint, AnnotationRect},
    annotation_raster::{draw_bitmap_text, fill_rounded_rect, measure_bitmap_text, stroke_rect},
    screenshot_image::{blend, FrozenScreenshot},
    screenshot_region_gesture::OverlayCursorHint,
    ScreencopyImage,
};
use image::{imageops, Rgba};
use kaze_wayland::core_wl::wayland_connection::OutputId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
    Oklch,
}

impl ColorFormat {
    pub fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hsl,
            Self::Hsl => Self::Oklch,
            Self::Oklch => Self::Hex,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Hex => Self::Oklch,
            Self::Rgb => Self::Hex,
            Self::Hsl => Self::Rgb,
            Self::Oklch => Self::Hsl,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
            Self::Oklch => "OKLCH",
        }
    }
}

fn srgb_to_linear(u: u8) -> f64 {
    let c = f64::from(u) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickedColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl PickedColor {
    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
    pub fn rgb(self) -> String {
        format!("rgb({}, {}, {})", self.r, self.g, self.b)
    }
    pub fn hsl(self) -> String {
        let [r, g, b] = [self.r, self.g, self.b].map(|c| f64::from(c) / 255.0);
        let hi = r.max(g).max(b);
        let lo = r.min(g).min(b);
        let d = hi - lo;
        let l = (hi + lo) / 2.0;
        let (h, s) = if d == 0.0 {
            (0.0, 0.0)
        } else {
            let h = if hi == r {
                (g - b) / d
            } else if hi == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            (
                (h * 60.0).rem_euclid(360.0),
                d / (1.0 - (2.0 * l - 1.0).abs()),
            )
        };
        format!(
            "hsl({}, {:.0}%, {:.0}%)",
            h.round() as u16 % 360,
            s * 100.0,
            l * 100.0
        )
    }
    pub fn oklch(self) -> String {
        let r = srgb_to_linear(self.r);
        let g = srgb_to_linear(self.g);
        let b = srgb_to_linear(self.b);
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let big_l = (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s).clamp(0.0, 1.0);
        let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
        let b_lab = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
        let c_raw = a.hypot(b_lab);
        let (c, h) = if c_raw < 1e-6 {
            (0.0, 0.0)
        } else {
            let deg = b_lab.atan2(a).to_degrees().rem_euclid(360.0);
            let deg = if (deg - 360.0).abs() < 0.05 { 0.0 } else { deg };
            (c_raw, deg)
        };
        format!("oklch({:.1}% {:.4} {:.1})", big_l * 100.0, c, h)
    }
    pub fn format(self, fmt: ColorFormat) -> String {
        match fmt {
            ColorFormat::Hex => self.hex(),
            ColorFormat::Rgb => self.rgb(),
            ColorFormat::Hsl => self.hsl(),
            ColorFormat::Oklch => self.oklch(),
        }
    }
    fn contrasting_fg(self) -> Rgba<u8> {
        let lum =
            0.2126 * f64::from(self.r) + 0.7152 * f64::from(self.g) + 0.0722 * f64::from(self.b);
        if lum > 140.0 {
            Rgba([16, 18, 22, 255])
        } else {
            Rgba([248, 250, 252, 255])
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerOutcome {
    Picked(PickedColor),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoupeLayout {
    pub center: AnnotationPoint,
    pub radius: f64,
    pub rim_width: f64,
    pub pill: AnnotationRect,
    pub hint_at_top: bool,
}

const ZOOM_SIZES: [u32; 6] = [9, 11, 15, 21, 27, 35];
const LOUPE_GRID_SIZE: f64 = 150.0;
const LOUPE_RIM_WIDTH: f64 = 5.0;
const GRID_MIN_CELL_SIZE: f64 = 9.5;

pub trait ColorPickerPresentation {
    fn update(
        &mut self,
        output: OutputId,
        pixel: (u32, u32),
        color: PickedColor,
        loupe: &ScreencopyImage,
    );
}

pub struct ColorPickerOverlay {
    frames: Vec<FrozenScreenshot>,
    sample: Option<(OutputId, u32, u32)>,
    zoom: usize,
    format: ColorFormat,
}

impl ColorPickerOverlay {
    pub fn new(frames: Vec<FrozenScreenshot>, initial: Option<OutputId>) -> Self {
        let frame = initial
            .and_then(|id| frames.iter().find(|f| f.output == id))
            .or_else(|| frames.first());
        let sample = frame.and_then(|f| {
            let (w, h) = f.image.with_cursor(false).dimensions();
            (w > 0 && h > 0).then_some((f.output, w / 2, h / 2))
        });
        Self {
            frames,
            sample,
            zoom: 2,
            format: ColorFormat::Hex,
        }
    }

    pub fn format(&self) -> ColorFormat {
        self.format
    }

    pub fn set_format(&mut self, format: ColorFormat) {
        self.format = format;
    }

    pub fn is_active(&self) -> bool {
        !self.frames.is_empty() && self.sample.is_some()
    }

    pub fn active_output(&self) -> Option<OutputId> {
        self.sample.map(|(id, _, _)| id)
    }

    pub fn sample_pixel(&self) -> Option<(OutputId, u32, u32)> {
        self.sample
    }

    pub fn zoom_size(&self) -> u32 {
        ZOOM_SIZES[self.zoom]
    }

    pub fn outputs(&self) -> Vec<OutputId> {
        self.frames.iter().map(|f| f.output).collect()
    }

    pub fn cursor_hint(&self) -> OverlayCursorHint {
        OverlayCursorHint::Crosshair
    }

    fn image(&self, id: OutputId) -> Option<&ScreencopyImage> {
        self.frames
            .iter()
            .find(|f| f.output == id)
            .map(|f| f.image.with_cursor(false))
    }

    pub fn aim(&mut self, output: OutputId, p: AnnotationPoint, logical: (i32, i32)) {
        if !p.finite() || logical.0 <= 0 || logical.1 <= 0 {
            return;
        }
        if let Some(im) = self
            .image(output)
            .filter(|im| im.width() > 0 && im.height() > 0)
        {
            let x = (p.x.clamp(0.0, f64::from(logical.0)) * f64::from(im.width())
                / f64::from(logical.0)) as u32;
            let y = (p.y.clamp(0.0, f64::from(logical.1)) * f64::from(im.height())
                / f64::from(logical.1)) as u32;
            self.sample = Some((output, x.min(im.width() - 1), y.min(im.height() - 1)));
        }
    }

    pub fn nudge(&mut self, dx: i32, dy: i32, fast: bool) {
        if let Some((id, x, y, im)) = self
            .sample
            .and_then(|(id, x, y)| self.image(id).map(|im| (id, x, y, im)))
        {
            let k = if fast { 10 } else { 1 };
            self.sample = Some((
                id,
                x.saturating_add_signed(dx.saturating_mul(k))
                    .min(im.width() - 1),
                y.saturating_add_signed(dy.saturating_mul(k))
                    .min(im.height() - 1),
            ));
        }
    }

    pub fn zoom(&mut self, steps: isize) {
        self.zoom = self
            .zoom
            .saturating_add_signed(steps)
            .min(ZOOM_SIZES.len() - 1);
    }

    pub fn current_color(&self) -> Option<PickedColor> {
        let (id, x, y) = self.sample?;
        let [r, g, b, _] = self.image(id)?.get_pixel_checked(x, y)?.0;
        Some(PickedColor { r, g, b })
    }

    pub fn loupe_image(&self) -> Option<ScreencopyImage> {
        let (id, x, y) = self.sample?;
        let im = self.image(id)?;
        if im.width() == 0 || im.height() == 0 {
            return None;
        }
        let size = ZOOM_SIZES[self.zoom];
        Some(ScreencopyImage::from_fn(size, size, |i, j| {
            let sx = (i64::from(x) + i64::from(i) - i64::from(size / 2))
                .clamp(0, i64::from(im.width() - 1)) as u32;
            let sy = (i64::from(y) + i64::from(j) - i64::from(size / 2))
                .clamp(0, i64::from(im.height() - 1)) as u32;
            *im.get_pixel(sx, sy)
        }))
    }

    pub fn logical_position_for_output(
        &self,
        output: OutputId,
        logical: (i32, i32),
    ) -> Option<AnnotationPoint> {
        let (id, x, y) = self.sample?;
        if id != output || logical.0 <= 0 || logical.1 <= 0 {
            return None;
        }
        let im = self.image(output)?;
        if im.width() == 0 || im.height() == 0 {
            return None;
        }
        Some(AnnotationPoint::new(
            (f64::from(x) + 0.5) * f64::from(logical.0) / f64::from(im.width()),
            (f64::from(y) + 0.5) * f64::from(logical.1) / f64::from(im.height()),
        ))
    }

    pub fn loupe_layout(&self, output: OutputId, logical: (i32, i32)) -> Option<LoupeLayout> {
        let center = self.logical_position_for_output(output, logical)?;
        let radius = LOUPE_GRID_SIZE * 0.5;
        let outer = radius + LOUPE_RIM_WIDTH;
        let out_w = f64::from(logical.0);
        let out_h = f64::from(logical.1);
        let desired_pill_w = self.current_color().map_or(172.0, |color| {
            let primary = color.format(self.format).to_ascii_uppercase();
            let secondary = match self.format {
                ColorFormat::Hex => format!("HEX | {}", color.rgb().to_ascii_uppercase()),
                _ => format!("{} | {}", self.format.label(), color.hex()),
            };
            let p_size = if self.format == ColorFormat::Oklch {
                10.5
            } else {
                12.0
            };
            let (pw, _) = measure_bitmap_text(&primary, p_size);
            let (sw, _) = measure_bitmap_text(&secondary, 9.0);
            (pw.max(sw) + 20.0).max(172.0)
        });
        let pill_w = desired_pill_w.min((out_w - 16.0).max(80.0));
        let pill_h = 36.0;
        let gap = 10.0;
        let below_y = center.y + outer + gap;
        let pill_y = if below_y + pill_h <= out_h - 8.0 {
            below_y
        } else {
            (center.y - outer - gap - pill_h).max(8.0)
        };
        let pill_x = (center.x - pill_w * 0.5).clamp(8.0, (out_w - pill_w - 8.0).max(8.0));
        let hint_zone_y = out_h - 52.0;
        let hint_at_top = center.y + outer >= hint_zone_y || pill_y + pill_h >= hint_zone_y;
        Some(LoupeLayout {
            center,
            radius,
            rim_width: LOUPE_RIM_WIDTH,
            pill: AnnotationRect {
                x: pill_x,
                y: pill_y,
                width: pill_w,
                height: pill_h,
            },
            hint_at_top,
        })
    }

    pub fn handle_pointer_motion(
        &mut self,
        output: OutputId,
        p: AnnotationPoint,
        logical: (i32, i32),
    ) -> bool {
        let prev = self.sample;
        self.aim(output, p, logical);
        self.sample != prev
    }

    pub fn handle_pointer_press(
        &mut self,
        output: OutputId,
        p: AnnotationPoint,
        logical: (i32, i32),
        right_button: bool,
    ) -> Option<ColorPickerOutcome> {
        if !self.is_active() {
            return None;
        }
        if right_button {
            self.cancel();
            return Some(ColorPickerOutcome::Cancelled);
        }
        self.aim(output, p, logical);
        self.confirm().map(ColorPickerOutcome::Picked)
    }

    pub fn handle_scroll(&mut self, dy: f32) -> bool {
        if !dy.is_finite() || dy == 0.0 {
            return false;
        }
        let prev = self.zoom;
        let step = if dy < 0.0 { -1 } else { 1 };
        self.zoom(step);
        self.zoom != prev
    }

    pub fn handle_key(&mut self, key_name: &str, shift: bool) -> Option<ColorPickerOutcome> {
        if !self.is_active() {
            return None;
        }
        match key_name {
            "Escape" => {
                self.cancel();
                Some(ColorPickerOutcome::Cancelled)
            }
            "Return" | "KP_Enter" | "Enter" | "space" | " " => {
                self.confirm().map(ColorPickerOutcome::Picked)
            }
            "Left" | "ArrowLeft" | "h" | "H" => {
                self.nudge(-1, 0, shift);
                None
            }
            "Right" | "ArrowRight" | "l" | "L" => {
                self.nudge(1, 0, shift);
                None
            }
            "Up" | "ArrowUp" | "k" | "K" => {
                self.nudge(0, -1, shift);
                None
            }
            "Down" | "ArrowDown" | "j" | "J" => {
                self.nudge(0, 1, shift);
                None
            }
            "plus" | "equal" | "KP_Add" | "+" | "=" => {
                self.zoom(-1);
                None
            }
            "minus" | "KP_Subtract" | "-" => {
                self.zoom(1);
                None
            }
            "Tab" => {
                self.format = if shift {
                    self.format.prev()
                } else {
                    self.format.next()
                };
                None
            }
            "ISO_Left_Tab" => {
                self.format = self.format.prev();
                None
            }
            "1" | "KP_1" => {
                self.format = ColorFormat::Hex;
                None
            }
            "2" | "KP_2" => {
                self.format = ColorFormat::Rgb;
                None
            }
            "3" | "KP_3" => {
                self.format = ColorFormat::Hsl;
                None
            }
            "4" | "KP_4" => {
                self.format = ColorFormat::Oklch;
                None
            }
            _ => None,
        }
    }

    pub fn present(&self, presentation: &mut impl ColorPickerPresentation) -> Option<()> {
        let (id, x, y) = self.sample?;
        let loupe = self.loupe_image()?;
        presentation.update(id, (x, y), self.current_color()?, &loupe);
        Some(())
    }

    pub fn paint_output(
        &self,
        output: OutputId,
        logical: (i32, i32),
        scale: f64,
    ) -> Option<ScreencopyImage> {
        if logical.0 <= 0 || logical.1 <= 0 || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let scale = scale.clamp(0.1, 16.0);
        let bg = self.image(output)?;
        let buf_w = (f64::from(logical.0) * scale).round().max(1.0) as u32;
        let buf_h = (f64::from(logical.1) * scale).round().max(1.0) as u32;
        if u64::from(buf_w) * u64::from(buf_h) > 128 * 1024 * 1024 {
            return None;
        }
        let mut image = if bg.width() == buf_w && bg.height() == buf_h {
            bg.clone()
        } else if bg.width() > 0 && bg.height() > 0 {
            imageops::resize(bg, buf_w, buf_h, imageops::FilterType::Triangle)
        } else {
            return None;
        };

        if let (Some(layout), Some(color), Some(loupe)) = (
            self.loupe_layout(output, logical),
            self.current_color(),
            self.loupe_image(),
        ) {
            let cx = layout.center.x * scale;
            let cy = layout.center.y * scale;
            let inner_r = layout.radius * scale;
            let mid_r = (layout.radius + 1.5) * scale;
            let outer_r = (layout.radius + layout.rim_width) * scale;
            let border_r = outer_r + (1.5 * scale).max(1.0);
            let cells = loupe.width();
            let cell_logical = LOUPE_GRID_SIZE / f64::from(cells);
            let cell_px = (LOUPE_GRID_SIZE * scale) / f64::from(cells);
            let draw_grid = cell_logical >= GRID_MIN_CELL_SIZE;
            let grid_half = (f64::from(cells) * cell_px) * 0.5;
            let gx0 = cx - grid_half;
            let gy0 = cy - grid_half;

            let min_x = ((cx - border_r - 1.0).floor() as i64).clamp(0, i64::from(buf_w)) as u32;
            let max_x = ((cx + border_r + 1.0).ceil() as i64).clamp(0, i64::from(buf_w)) as u32;
            let min_y = ((cy - border_r - 1.0).floor() as i64).clamp(0, i64::from(buf_h)) as u32;
            let max_y = ((cy + border_r + 1.0).ceil() as i64).clamp(0, i64::from(buf_h)) as u32;

            let rim_rgba = Rgba([color.r, color.g, color.b, 255]);
            let inner_ring_rgba = Rgba([28, 30, 36, 235]);
            let outer_border_rgba = Rgba([20, 22, 26, 220]);

            for py in min_y..max_y {
                let dy = f64::from(py) + 0.5 - cy;
                for px in min_x..max_x {
                    let dx = f64::from(px) + 0.5 - cx;
                    let dist = dx.hypot(dy);
                    if dist > border_r + 0.5 {
                        continue;
                    }
                    if dist <= inner_r {
                        let ix = (((f64::from(px) + 0.5 - gx0) / cell_px).floor() as i64)
                            .clamp(0, i64::from(cells - 1)) as u32;
                        let iy = (((f64::from(py) + 0.5 - gy0) / cell_px).floor() as i64)
                            .clamp(0, i64::from(cells - 1)) as u32;
                        let mut sample_px = *loupe.get_pixel(ix, iy);
                        sample_px[3] = 255;
                        if draw_grid {
                            let local_x = (f64::from(px) + 0.5 - gx0) - f64::from(ix) * cell_px;
                            let local_y = (f64::from(py) + 0.5 - gy0) - f64::from(iy) * cell_px;
                            if local_x < 1.0 || local_y < 1.0 {
                                blend(&mut sample_px, Rgba([255, 255, 255, 48]));
                            }
                        }
                        *image.get_pixel_mut(px, py) = sample_px;
                    } else if dist <= mid_r {
                        blend(image.get_pixel_mut(px, py), inner_ring_rgba);
                    } else if dist <= outer_r {
                        *image.get_pixel_mut(px, py) = rim_rgba;
                    } else {
                        let cov = (border_r + 0.5 - dist).clamp(0.0, 1.0);
                        let mut c = outer_border_rgba;
                        c[3] = (f64::from(c[3]) * cov).round() as u8;
                        blend(image.get_pixel_mut(px, py), c);
                    }
                }
            }

            let center_idx = f64::from(cells / 2);
            let center_box = AnnotationRect {
                x: gx0 + center_idx * cell_px,
                y: gy0 + center_idx * cell_px,
                width: cell_px,
                height: cell_px,
            };
            stroke_rect(
                &mut image,
                center_box,
                (2.0 * scale).max(1.0),
                color.contrasting_fg(),
            );

            let pill = AnnotationRect {
                x: layout.pill.x * scale,
                y: layout.pill.y * scale,
                width: layout.pill.width * scale,
                height: layout.pill.height * scale,
            };
            fill_rounded_rect(&mut image, pill, 10.0 * scale, rim_rgba);
            let fg = color.contrasting_fg();
            let primary = color.format(self.format).to_ascii_uppercase();
            let secondary = match self.format {
                ColorFormat::Hex => format!("HEX | {}", color.rgb().to_ascii_uppercase()),
                _ => format!("{} | {}", self.format.label(), color.hex()),
            };
            let primary_size = if self.format == ColorFormat::Oklch {
                10.5
            } else {
                12.0
            };
            let (hw, _) = measure_bitmap_text(&primary, primary_size * scale);
            draw_bitmap_text(
                &mut image,
                &primary,
                pill.x + (pill.width - hw) * 0.5,
                pill.y + 5.0 * scale,
                primary_size * scale,
                fg,
            );
            let (rw, _) = measure_bitmap_text(&secondary, 9.0 * scale);
            draw_bitmap_text(
                &mut image,
                &secondary,
                pill.x + (pill.width - rw) * 0.5,
                pill.y + 20.0 * scale,
                9.0 * scale,
                fg,
            );

            let hint = "CLICK PICK | TAB/1-4 FORMAT | SCROLL ZOOM | ARROWS NUDGE | ESC CANCEL";
            let (htw, hth) = measure_bitmap_text(hint, 10.0 * scale);
            let hpad_x = 12.0 * scale;
            let hpad_y = 7.0 * scale;
            let hint_w = (htw + 2.0 * hpad_x).min(f64::from(buf_w) - 16.0 * scale);
            let hint_h = hth + 2.0 * hpad_y;
            let hint_y = if layout.hint_at_top {
                12.0 * scale
            } else {
                (f64::from(buf_h) - hint_h - 12.0 * scale).max(12.0 * scale)
            };
            let hint_rect = AnnotationRect {
                x: ((f64::from(buf_w) - hint_w) * 0.5).max(8.0 * scale),
                y: hint_y,
                width: hint_w.max(40.0),
                height: hint_h,
            };
            fill_rounded_rect(&mut image, hint_rect, 8.0 * scale, Rgba([20, 22, 28, 220]));
            draw_bitmap_text(
                &mut image,
                hint,
                hint_rect.x + hpad_x,
                hint_rect.y + hpad_y,
                10.0 * scale,
                Rgba([235, 238, 244, 255]),
            );
        }

        Some(image)
    }

    pub fn confirm(&mut self) -> Option<PickedColor> {
        let result = self.current_color();
        self.cancel();
        result
    }

    pub fn cancel(&mut self) {
        self.sample = None;
        self.frames.clear();
    }
}
