use super::common::{center, centered, rect, tokens::*, unit, ControlCanvas};
use crate::{
    geometry::{Axis, Rect, Size},
    palette::ColorRole,
};
use kaze_render::core::styles::{
    ColorF, FillStyle, Gradient4, GradientStop, ImageFitMode, ImageStyle, Radii, RectStyle,
    RingStyle, SpinnerStyle,
};
use kaze_render::core::Texture;
use kaze_render::scene::graph::{TextAlign, TextBaselineMode, TextPayload, TextWrap};
use kaze_render::text::exact::{ExactTextEngine, MeasuredText, TextSpec};
use std::{f32::consts::TAU, ops::Range};

#[derive(Clone, Debug)]
pub struct Label<'a> {
    pub text: &'a str,
    pub family: &'a str,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub color: Option<ColorF>,
    pub align: TextAlign,
    pub wrap: TextWrap,
    pub max_lines: u32,
    pub ellipsis: bool,
    pub baseline: TextBaselineMode,
    pub single_pua_ink_center: bool,
}

impl<'a> Label<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            family: "",
            size: FONT_BODY,
            weight: 600,
            italic: false,
            color: None,
            align: TextAlign::Start,
            wrap: TextWrap::None,
            max_lines: 0,
            ellipsis: false,
            baseline: TextBaselineMode::CapCentered,
            single_pua_ink_center: true,
        }
    }

    pub fn multiline(mut self, wrap: TextWrap, max_lines: u32, ellipsis: bool) -> Self {
        self.wrap = wrap;
        self.max_lines = max_lines;
        self.ellipsis = ellipsis;
        self.baseline = TextBaselineMode::Multiline;
        self
    }

    pub fn spec(&self, scale: f32, max_width: Option<f32>) -> TextSpec {
        TextSpec {
            text: self.text.to_owned(),
            font_family: self.family.to_owned(),
            font_size: self.size,
            font_weight: self.weight,
            italic: self.italic,
            scale,
            max_width,
            max_lines: self.max_lines,
            wrap: self.wrap != TextWrap::None,
            word_wrap: self.wrap == TextWrap::Word,
            ellipsis: self.ellipsis,
            single_pua_ink_center: self.single_pua_ink_center
                && self.baseline != TextBaselineMode::Multiline,
        }
    }

    pub(super) fn canvas_spec(&self, canvas: &ControlCanvas<'_>, width: Option<f32>) -> TextSpec {
        let mut spec = self.spec(canvas.text_scale, width);
        spec.font_size = canvas.theme.font_px(spec.font_size);
        if spec.font_family.is_empty() && !canvas.font_family.is_empty() {
            spec.font_family.clone_from(&canvas.font_family);
        }
        spec
    }
    pub fn metrics(&self, canvas: &mut ControlCanvas<'_>, width: Option<f32>) -> MeasuredText {
        let mut spec = self.canvas_spec(canvas, width);
        fit_text(canvas.text_engine, &mut spec);
        canvas.text_engine.measure_text(&spec)
    }

    pub fn measure(&self, canvas: &mut ControlCanvas<'_>, width: Option<f32>) -> Size {
        let m = self.metrics(canvas, width);
        let pua = m.is_single_pua && m.ink_height > 0.0;
        Size {
            width: measured_width(&m),
            height: if pua {
                m.logical_height.max(m.ink_height)
            } else if m.line_count == 0 {
                m.height.max(m.ink_height)
            } else {
                m.height
            }
            .round(),
        }
    }

    pub fn draw(&self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let mut spec = self.canvas_spec(canvas, Some(bounds.width));
        let prefit = spec.ellipsis || spec.max_lines > 0;
        fit_text(canvas.text_engine, &mut spec);
        canvas.text(
            bounds,
            TextPayload {
                text: spec.text,
                font_family: spec.font_family,
                font_size: spec.font_size,
                font_weight: spec.font_weight,
                italic: spec.italic,
                color: self
                    .color
                    .unwrap_or_else(|| canvas.color(ColorRole::OnSurface)),
                align: self.align,
                wrap: self.wrap,
                max_lines: self.max_lines,
                ellipsis: if prefit { false } else { self.ellipsis },
                baseline_mode: self.baseline,
                single_pua_ink_center: spec.single_pua_ink_center,
            },
        );
    }
}

fn measured_width(metrics: &MeasuredText) -> f32 {
    if metrics.line_count == 0 || (metrics.is_single_pua && metrics.ink_height > 0.0) {
        metrics.width.max(metrics.ink_width)
    } else {
        metrics.width
    }
    .ceil()
}

fn fit_text(engine: &mut ExactTextEngine, spec: &mut TextSpec) {
    let want_ellipsis = spec.ellipsis;
    if !want_ellipsis && spec.max_lines == 0 {
        return;
    }
    spec.ellipsis = false;
    let width = spec.max_width.unwrap_or(f32::INFINITY);
    let limit = match (spec.wrap, spec.max_lines) {
        (false, 0) => 1,
        (true, 0) => 500,
        (_, n) => n as usize,
    };
    let fits = |e: &mut ExactTextEngine, s: &TextSpec| {
        let measured = e.measure_text(s);
        measured.line_count <= limit && measured_width(&measured) <= width.ceil()
    };
    if fits(engine, spec) {
        return;
    }
    let text = std::mem::take(&mut spec.text);
    let stops: Vec<_> = text
        .char_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect();
    let mut best = String::new();
    let mut lo = 0;
    let mut hi = stops.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        spec.text = text[..stops[mid]].trim_end().to_owned();
        if want_ellipsis {
            spec.text.push('\u{2026}');
        }
        if fits(engine, spec) {
            best.clone_from(&spec.text);
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    spec.text = best;
}

#[derive(Clone, Debug)]
pub struct FillLabel<'a> {
    pub label: Label<'a>,
    pub fill: ColorF,
    pub ranges: &'a [Range<usize>],
    pub completed: usize,
    pub progress: f32,
}

impl FillLabel<'_> {
    pub fn draw(&self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        self.label.draw(canvas, bounds);
        let progress = unit(self.progress);
        let overlay = Label {
            color: Some(self.fill),
            ..self.label.clone()
        };
        if self.ranges.is_empty() {
            canvas.clipped(
                Rect {
                    width: bounds.width * progress,
                    ..bounds
                },
                0.0,
                |canvas| overlay.draw(canvas, bounds),
            );
            return;
        }
        let rtl = canvas.rtl;
        let spec = self.label.canvas_spec(canvas, None);
        let measured = canvas.text_engine.measure_text(&spec);
        let free = (bounds.width - measured.width).max(0.0);
        let offset = match self.label.align {
            TextAlign::Start => 0.0,
            TextAlign::Center => free * 0.5,
            TextAlign::End => free,
        };
        for (i, bytes) in self
            .ranges
            .iter()
            .enumerate()
            .take(self.completed.saturating_add(1))
        {
            let a = canvas.text_engine.measure_cursor_x(&spec, bytes.start) + offset;
            let b = canvas.text_engine.measure_cursor_x(&spec, bytes.end) + offset;
            let left = a.min(b).clamp(0.0, bounds.width.max(0.0));
            let right = a.max(b).clamp(left, bounds.width.max(left));
            let width = (right - left) * if i < self.completed { 1.0 } else { progress };
            let x = if rtl || b < a { right - width } else { left };
            canvas.clipped(
                rect(bounds.x + x, bounds.y, width, bounds.height),
                0.0,
                |canvas| overlay.draw(canvas, bounds),
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Glyph<'a> {
    pub name: &'a str,
    pub size: f32,
    pub color: Option<ColorF>,
    pub rotation: f32,
    pub suppressed: bool,
}

impl<'a> Glyph<'a> {
    pub fn new(name: &'a str) -> Self {
        Self {
            name,
            size: FONT_BODY,
            color: None,
            rotation: 0.0,
            suppressed: false,
        }
    }

    pub fn measure(self) -> Size {
        let side = if self.suppressed {
            0.0
        } else {
            self.size.max(0.0).round()
        };
        Size {
            width: side,
            height: side,
        }
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        if !self.suppressed {
            canvas.rotated_glyph(
                bounds,
                self.name,
                self.size,
                self.color
                    .unwrap_or_else(|| canvas.color(ColorRole::OnSurface)),
                self.rotation,
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AppIconColorization {
    pub tint: ColorF,
    pub monochrome: bool,
}

impl AppIconColorization {
    pub fn resolve(canvas: &ControlCanvas<'_>, light: bool, tint: Option<ColorF>) -> Self {
        Self {
            tint: tint.unwrap_or_else(|| {
                canvas.color(if light {
                    ColorRole::OnSurface
                } else {
                    ColorRole::OnSurfaceVariant
                })
            }),
            monochrome: false,
        }
    }

    pub fn apply(self, style: &mut ImageStyle) {
        style.tint = self.tint;
        style.monochrome_tint = self.monochrome;
        style.alpha_mask_tint = false;
        if self.monochrome {
            style.saturation = 0.0;
        }
    }
}

#[derive(Clone, Debug)]
pub struct Image<'a> {
    pub texture: &'a Texture,
    pub style: ImageStyle,
    pub app_icon_colorization: Option<AppIconColorization>,
}

impl<'a> Image<'a> {
    pub fn new(texture: &'a Texture, fit: ImageFitMode) -> Self {
        Self {
            texture,
            style: ImageStyle {
                fit_mode: fit,
                ..ImageStyle::default()
            },
            app_icon_colorization: None,
        }
    }

    pub fn draw(&self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        let mut style = self.style;
        if let Some(colorization) = self.app_icon_colorization {
            colorization.apply(&mut style);
        }
        canvas.image(bounds, self.texture, style);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Separator {
    pub axis: Axis,
    pub thickness: f32,
    pub color: Option<ColorF>,
}

impl Separator {
    pub fn new(axis: Axis) -> Self {
        Self {
            axis,
            thickness: BORDER,
            color: None,
        }
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        let t = self.thickness.max(0.0);
        let (cx, cy) = center(bounds);
        let line = match self.axis {
            Axis::Horizontal => rect(bounds.x, (cy - t * 0.5).round(), bounds.width, t),
            Axis::Vertical => rect((cx - t * 0.5).round(), bounds.y, t, bounds.height),
        };
        let color = self
            .color
            .unwrap_or_else(|| canvas.color(ColorRole::OutlineVariant));
        let edge = color.with_alpha(0.0);
        let fill = FillStyle::LinearGradient(Gradient4 {
            stops: [
                GradientStop {
                    color: edge,
                    position: 0.0,
                },
                GradientStop {
                    color,
                    position: 0.5,
                },
                GradientStop {
                    color: edge,
                    position: 1.0,
                },
                GradientStop::default(),
            ],
            count: 3,
            angle_rad: match self.axis {
                Axis::Horizontal => 0.0,
                Axis::Vertical => TAU * 0.25,
            },
        });
        canvas.sdf_rect(
            line,
            RectStyle {
                fill,
                ..RectStyle::default()
            },
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Progress {
    Determinate(f32),
    Indeterminate { phase: f32, span: f32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProgressOrientation {
    #[default]
    Horizontal,
    Vertical,
    HorizontalCentered,
}

#[derive(Clone, Copy, Debug)]
pub struct ProgressBar {
    pub progress: Progress,
    pub orientation: ProgressOrientation,
    pub radius: Option<f32>,
    pub track: Option<ColorF>,
    pub fill: Option<ColorF>,
    pub marker: Option<f32>,
    pub marker_width: f32,
    pub marker_color: Option<ColorF>,
}

impl Default for ProgressBar {
    fn default() -> Self {
        Self {
            progress: Progress::Determinate(0.0),
            orientation: ProgressOrientation::Horizontal,
            radius: None,
            track: None,
            fill: None,
            marker: None,
            marker_width: MARKER_WIDTH,
            marker_color: None,
        }
    }
}

impl ProgressBar {
    pub fn draw(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        let radius = self
            .radius
            .unwrap_or_else(|| canvas.theme.radius(RADIUS_SM));
        let track = self
            .track
            .unwrap_or_else(|| canvas.color(ColorRole::OutlineVariant));
        let fill = self
            .fill
            .unwrap_or_else(|| canvas.color(ColorRole::Primary));
        let vertical = self.orientation == ProgressOrientation::Vertical;
        let slice = |start: f32, span: f32| {
            if vertical {
                rect(
                    bounds.x,
                    bounds.y + bounds.height * (1.0 - start - span),
                    bounds.width,
                    bounds.height * span,
                )
            } else {
                rect(
                    bounds.x + bounds.width * start,
                    bounds.y,
                    bounds.width * span,
                    bounds.height,
                )
            }
        };
        canvas.rect(bounds, radius, track);
        match self.progress {
            Progress::Determinate(value) => {
                let t = unit(value);
                if self.orientation == ProgressOrientation::HorizontalCentered {
                    canvas.rect(slice((1.0 - t) * 0.5, t), radius, fill);
                } else {
                    canvas.clipped(slice(0.0, t), 0.0, |canvas| {
                        canvas.rect(bounds, radius, fill)
                    });
                }
            }
            Progress::Indeterminate { phase, span } => {
                let span = unit(span);
                canvas.clipped(bounds, radius, |canvas| {
                    canvas.rect(slice(unit(phase) * (1.0 + span) - span, span), radius, fill)
                });
            }
        }
        if let Some(pos) = self.marker.filter(|p| *p >= 0.0) {
            let w = self.marker_width.max(BORDER);
            let overhang = w * 0.75;
            let at = slice(unit(pos), 0.0);
            let marker = if vertical {
                rect(
                    bounds.x - overhang,
                    at.y - w * 0.5,
                    bounds.width + overhang * 2.0,
                    w,
                )
            } else {
                rect(
                    at.x - w * 0.5,
                    bounds.y - overhang,
                    w,
                    bounds.height + overhang * 2.0,
                )
            };
            canvas.rect(
                marker,
                0.0,
                self.marker_color
                    .unwrap_or_else(|| canvas.color(ColorRole::OnSurfaceVariant)),
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub progress: f32,
    pub thickness: f32,
    pub track: Option<ColorF>,
    pub fill: Option<ColorF>,
}

impl Default for Ring {
    fn default() -> Self {
        Self {
            progress: 0.0,
            thickness: MARKER_WIDTH,
            track: None,
            fill: None,
        }
    }
}

impl Ring {
    pub fn draw(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        canvas.ring(
            bounds,
            RingStyle {
                progress: unit(self.progress),
                thickness: self.thickness,
                track_color: self
                    .track
                    .unwrap_or_else(|| canvas.color(ColorRole::SurfaceContainer)),
                fill_color: self
                    .fill
                    .unwrap_or_else(|| canvas.color(ColorRole::Primary)),
                opacity: 1.0,
            },
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spinner {
    pub size: f32,
    pub thickness: f32,
    pub color: Option<ColorF>,
    pub track: Option<ColorF>,
    pub elapsed_ms: f32,
    pub spinning: bool,
}

impl Default for Spinner {
    fn default() -> Self {
        Self {
            size: FONT_TITLE + SPACE_XS,
            thickness: MARKER_WIDTH,
            color: None,
            track: None,
            elapsed_ms: 0.0,
            spinning: false,
        }
    }
}

impl Spinner {
    pub const REVOLUTION_MS: f32 = 1200.0;

    pub fn advance(&mut self, elapsed_ms: f32) {
        if self.spinning && elapsed_ms.is_finite() {
            let base = if self.elapsed_ms.is_finite() {
                self.elapsed_ms.rem_euclid(Self::REVOLUTION_MS)
            } else {
                0.0
            };
            self.elapsed_ms = (base + elapsed_ms.max(0.0).rem_euclid(Self::REVOLUTION_MS))
                .rem_euclid(Self::REVOLUTION_MS);
        }
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        let size = self.size.min(bounds.width).min(bounds.height);
        let color = self
            .color
            .unwrap_or_else(|| canvas.color(ColorRole::Primary));
        let elapsed_ms = if self.elapsed_ms.is_finite() {
            self.elapsed_ms
        } else {
            0.0
        };
        canvas.spinner(
            centered(bounds, size, size),
            SpinnerStyle {
                fill_color: color,
                track_color: self.track.unwrap_or(color.multiply_alpha(0.12)),
                thickness: self.thickness,
                opacity: 1.0,
            },
            TAU * elapsed_ms.rem_euclid(Self::REVOLUTION_MS) / Self::REVOLUTION_MS,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ColorSwatchPreview<'a> {
    pub swatches: &'a [ColorF],
    pub surface: Option<ColorF>,
    pub font_size: f32,
}

impl<'a> ColorSwatchPreview<'a> {
    pub fn new(swatches: &'a [ColorF], font_size: f32) -> Self {
        Self {
            swatches,
            surface: None,
            font_size,
        }
    }

    fn metrics(self) -> (f32, f32, f32) {
        let size = self.font_size.max(1.0);
        (
            (size * 0.86).round().max(RADIUS_LG),
            (size * 0.28).round().max(SPACE_XS),
            (size * 0.14).round().max(FOCUS_RING) + FOCUS_RING,
        )
    }

    pub fn measure(self) -> Size {
        let count = self.swatches.len().min(4);
        if count == 0 {
            return Size::default();
        }
        let (disc, gap, vertical) = self.metrics();
        Size {
            width: count as f32 * disc + (count + 1) as f32 * gap,
            height: disc + 2.0 * vertical,
        }
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        let size = self.measure();
        let area = centered(bounds, size.width, size.height);
        let radius = area.height * 0.5;
        let (disc, gap, vertical) = self.metrics();
        let surface = self
            .surface
            .unwrap_or_else(|| canvas.color(ColorRole::Surface));
        canvas.frame(
            area,
            Radii::uniform(radius),
            surface,
            Some((canvas.color(ColorRole::OutlineVariant), BORDER)),
        );
        for (i, color) in self.swatches.iter().take(4).enumerate() {
            canvas.rect(
                rect(
                    area.x + gap + i as f32 * (disc + gap),
                    area.y + vertical,
                    disc,
                    disc,
                ),
                disc * 0.5,
                *color,
            );
        }
    }
}
