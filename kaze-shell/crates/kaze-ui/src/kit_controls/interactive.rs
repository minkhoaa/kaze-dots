use super::common::{
    center, centered, child_id, ease_out_cubic, inset, rect, tokens::*, unit, ControlCanvas,
    ControlPalette, ControlState, ControlTheme,
};
use super::display::{Label, Separator};
use crate::{
    geometry::{Axis, Point, Rect, Size},
    palette::ColorRole,
};
use kaze_render::core::styles::{ColorF, Radii};
use kaze_render::scene::graph::TextAlign;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    #[default]
    Tonal,
    Ghost,
    Danger,
    IconOnly,
    Outline,
    Tab,
    TabActive,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonColors {
    pub fill: ColorF,
    pub border: ColorF,
    pub content: ColorF,
    pub border_width: f32,
}

impl ButtonVariant {
    pub fn colors(
        self,
        palette: ControlPalette<'_>,
        theme: ControlTheme,
        state: ControlState,
        border: Option<bool>,
    ) -> ButtonColors {
        use ColorRole::*;
        let c = |role| palette.color(role);
        let clear = ColorF::transparent();
        let (base_fill, base_outline, base_content) = match self {
            Self::Primary | Self::TabActive => (c(Primary), clear, c(OnPrimary)),
            Self::Secondary => (c(Secondary), c(OutlineVariant), c(OnSecondary)),
            Self::Tonal => (c(SurfaceContainer), c(OutlineVariant), c(OnSurface)),
            Self::Outline => (c(Surface), c(OutlineVariant), c(OnSurface)),
            Self::Danger => (c(Error), c(OutlineVariant), c(OnError)),
            Self::Ghost | Self::IconOnly | Self::Tab => (clear, clear, c(OnSurface)),
        };
        let draw_border = border.unwrap_or(matches!(
            self,
            Self::Tonal | Self::Secondary | Self::Danger | Self::Outline
        ));
        let border_width = if draw_border && theme.button_borders {
            BORDER
        } else {
            0.0
        };
        let outlined = if draw_border {
            c(OutlineVariant)
        } else {
            base_outline
        };
        let (fill, border, content) = if state.disabled {
            let dim_content = matches!(
                self,
                Self::Ghost | Self::IconOnly | Self::Tonal | Self::Outline
            );
            (
                base_fill.multiply_alpha(DISABLED_ALPHA),
                outlined.multiply_alpha(DISABLED_OUTLINE_ALPHA),
                base_content.multiply_alpha(if dim_content { DISABLED_ALPHA } else { 1.0 }),
            )
        } else if state.pressed {
            match self {
                Self::Ghost | Self::IconOnly | Self::Tab => {
                    (c(SurfaceContainer), clear, c(OnSurface))
                }
                Self::Danger => (c(Error), c(Error), c(OnError)),
                _ => (c(Primary), c(Primary), c(OnPrimary)),
            }
        } else if state.focused && matches!(self, Self::Ghost | Self::Tab) {
            (c(Secondary), clear, c(OnSecondary))
        } else if self == Self::TabActive {
            (base_fill, outlined, base_content)
        } else if state.selected || state.active {
            if self == Self::Tab {
                (c(Hover), clear, c(OnHover))
            } else {
                (c(Primary), c(Primary), c(OnPrimary))
            }
        } else if state.hovered || state.focused {
            (c(Hover), clear, c(OnHover))
        } else {
            (base_fill, outlined, base_content)
        };
        ButtonColors {
            fill,
            border,
            content,
            border_width,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Button<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub leading: Option<&'a str>,
    pub trailing: Option<&'a str>,
    pub badge: Option<&'a str>,
    pub variant: ButtonVariant,
    pub state: ControlState,
    pub border: Option<bool>,
    pub font_size: Option<f32>,
    pub glyph_size: Option<f32>,
    pub padding_x: Option<f32>,
    pub min_height: Option<f32>,
    pub align: TextAlign,
    pub radii: Option<Radii>,
}

impl<'a> Button<'a> {
    pub fn new(id: &'a str, label: &'a str, variant: ButtonVariant) -> Self {
        Self {
            id,
            label,
            variant,
            leading: None,
            trailing: None,
            badge: None,
            state: ControlState::default(),
            border: None,
            font_size: None,
            glyph_size: None,
            padding_x: None,
            min_height: None,
            align: TextAlign::Center,
            radii: None,
        }
    }

    pub fn can_activate(self, bounds: Rect, pointer: Option<Point>) -> bool {
        !self.state.disabled && pointer.is_none_or(|point| bounds.contains(point))
    }

    fn metrics(self, theme: ControlTheme) -> (f32, f32, f32, f32) {
        let text = self.label_text();
        (
            self.font_size.unwrap_or_else(|| theme.px(FONT_BODY)),
            self.glyph_size
                .unwrap_or_else(|| theme.px(BASE_GLYPH))
                .round(),
            self.padding_x
                .unwrap_or_else(|| theme.px(if text.is_empty() { SPACE_SM } else { SPACE_MD })),
            self.min_height
                .unwrap_or_else(|| theme.px(if text.is_empty() { HEIGHT_SM } else { HEIGHT })),
        )
    }

    fn label_text(self) -> &'a str {
        if self.variant == ButtonVariant::IconOnly {
            ""
        } else {
            self.label
        }
    }

    pub fn measure(self, canvas: &mut ControlCanvas<'_>) -> Size {
        let (font, side, pad, height) = self.metrics(canvas.theme);
        let text = self.label_text();
        let label = Label {
            size: font,
            weight: 700,
            ..Label::new(text)
        }
        .measure(canvas, None);
        let count = usize::from(!text.is_empty())
            + usize::from(self.leading.is_some())
            + usize::from(self.trailing.is_some());
        let icons = usize::from(self.leading.is_some()) + usize::from(self.trailing.is_some());
        Size {
            width: 2.0 * pad
                + label.width
                + side * icons as f32
                + canvas.theme.px(SPACE_XS) * count.saturating_sub(1) as f32,
            height: height.max(
                label.height.max(if icons > 0 { side } else { 0.0 })
                    + canvas.theme.px(SPACE_SM) * 2.0,
            ),
        }
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        let colors = self
            .variant
            .colors(canvas.palette, canvas.theme, self.state, self.border);
        let radius = self
            .radii
            .unwrap_or_else(|| Radii::uniform(canvas.theme.radius(RADIUS_MD)));
        canvas.frame(
            bounds,
            radius,
            colors.fill,
            Some((colors.border, colors.border_width)),
        );
        canvas.hit(self.id, bounds, self.state);
        let (font, side, pad, _) = self.metrics(canvas.theme);
        let text = self.label_text();
        let pad = if text.is_empty() && (self.leading.is_some() != self.trailing.is_some()) {
            ((bounds.width - side) * 0.5).max(0.0).min(pad)
        } else {
            pad.min((bounds.width * 0.35).max(0.0))
        };
        let row = inset(bounds, pad, 0.0);
        let label = Label {
            size: font,
            weight: 700,
            color: Some(colors.content),
            ellipsis: true,
            ..Label::new(text)
        };
        canvas.clipped(bounds, 0.0, |canvas| {
            draw_button_content(
                canvas,
                row,
                &label,
                self.leading,
                self.trailing,
                side,
                self.align,
            );
            if let Some(text) = self.badge.filter(|s| !s.is_empty()) {
                let badge_color = canvas
                    .color(ColorRole::Surface)
                    .lerp_srgb(colors.fill, unit(colors.fill.a))
                    .with_alpha(1.0);
                let label = Label {
                    size: canvas.theme.px(FONT_CAPTION * 0.85),
                    weight: 700,
                    color: Some(badge_color),
                    align: TextAlign::Center,
                    ..Label::new(text)
                };
                let size = label.measure(canvas, None);
                let w = size.width + canvas.theme.px(SPACE_XS + 2.0) * 2.0;
                let h = size.height + canvas.theme.px(SPACE_XS) * 2.0;
                let badge = rect(bounds.x + bounds.width - w, bounds.y, w, h);
                canvas.rect(badge, canvas.theme.radius(RADIUS_SM), colors.content);
                label.draw(canvas, badge);
            }
        });
    }
}

fn draw_button_content(
    canvas: &mut ControlCanvas<'_>,
    row: Rect,
    label: &Label<'_>,
    leading: Option<&str>,
    trailing: Option<&str>,
    side: f32,
    align: TextAlign,
) {
    let gap = canvas.theme.px(SPACE_XS);
    let (leading, trailing) = if canvas.rtl {
        (trailing, leading)
    } else {
        (leading, trailing)
    };
    let count = usize::from(leading.is_some()) + usize::from(trailing.is_some());
    let spacing = count.saturating_sub(usize::from(label.text.is_empty())) as f32 * gap;
    let label_w = if label.text.is_empty() {
        0.0
    } else {
        label
            .measure(canvas, None)
            .width
            .min((row.width - side * count as f32 - spacing).max(0.0))
    };
    let width = label_w + side * count as f32 + spacing;
    let free = (row.width - width).max(0.0);
    let mut x = row.x
        + match align {
            TextAlign::Start if canvas.rtl => free,
            TextAlign::End if !canvas.rtl => free,
            TextAlign::Center => (free * 0.5).round(),
            _ => 0.0,
        };
    let color = label
        .color
        .unwrap_or_else(|| canvas.color(ColorRole::OnSurface));
    let y = (center(row).1 - side * 0.5).round();
    if let Some(name) = leading {
        canvas.glyph(rect(x, y, side, side), name, side, color);
        x += side
            + if !label.text.is_empty() || trailing.is_some() {
                gap
            } else {
                0.0
            };
    }
    label.draw(canvas, rect(x, row.y, label_w, row.height));
    if let Some(name) = trailing {
        x += label_w + if !label.text.is_empty() { gap } else { 0.0 };
        canvas.glyph(rect(x, y, side, side), name, side, color);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToggleSize {
    Sm,
    #[default]
    Md,
    Lg,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToggleGeometry {
    pub track: Rect,
    pub thumb: Rect,
}

impl ToggleSize {
    fn dimensions(self, theme: ControlTheme) -> (f32, f32, f32) {
        let (thumb, inset, travel) = match self {
            Self::Sm => (14.0, 2.0, 12.0),
            Self::Md => (18.0, 3.0, 16.0),
            Self::Lg => (22.0, 4.0, 20.0),
        };
        (theme.px(thumb), theme.px(inset), theme.px(travel))
    }

    pub fn geometry(
        self,
        origin: Point,
        theme: ControlTheme,
        progress: f32,
        rtl: bool,
    ) -> ToggleGeometry {
        let (thumb, inset, travel) = self.dimensions(theme);
        let height = thumb + 2.0 * inset;
        let t = unit(progress);
        ToggleGeometry {
            track: rect(origin.x, origin.y, height + travel, height),
            thumb: rect(
                origin.x + inset + travel * if rtl { 1.0 - t } else { t },
                origin.y + inset,
                thumb,
                thumb,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Transition {
    target: bool,
    from: f32,
    progress: f32,
    elapsed: f32,
}

impl Transition {
    fn new(target: bool) -> Self {
        Self {
            target,
            from: f32::from(u8::from(target)),
            progress: f32::from(u8::from(target)),
            elapsed: 0.0,
        }
    }

    fn set(&mut self, target: bool) -> bool {
        if self.target == target {
            return false;
        }
        self.target = target;
        self.from = self.progress;
        self.elapsed = 0.0;
        true
    }

    fn advance(&mut self, elapsed: f32, duration: f32) {
        if !elapsed.is_finite() {
            return;
        }
        self.elapsed = (self.elapsed + elapsed.max(0.0)).min(duration);
        let target = f32::from(u8::from(self.target));
        self.progress = self.from + (target - self.from) * ease_out_cubic(self.elapsed / duration);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Toggle {
    pub size: ToggleSize,
    transition: Transition,
}

impl Toggle {
    pub fn new(size: ToggleSize, checked: bool) -> Self {
        Self {
            size,
            transition: Transition::new(checked),
        }
    }

    pub fn checked(self) -> bool {
        self.transition.target
    }

    pub fn set_checked(&mut self, checked: bool) -> bool {
        self.transition.set(checked)
    }

    pub fn activate(&mut self, state: ControlState) -> bool {
        !state.disabled && self.set_checked(!self.checked())
    }

    pub fn advance(&mut self, elapsed_ms: f32) {
        self.transition.advance(elapsed_ms, ANIM_FAST_MS);
    }

    pub fn draw(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        origin: Point,
        state: ControlState,
    ) {
        use ColorRole::*;
        let geometry =
            self.size
                .geometry(origin, canvas.theme, self.transition.progress, canvas.rtl);
        let c = canvas.palette;
        let focused = state.focused && !state.disabled;
        let role = if focused {
            Secondary
        } else if state.hovered && !state.disabled {
            Hover
        } else if self.checked() && !state.disabled {
            Primary
        } else {
            OutlineVariant
        };
        canvas.hit(id, geometry.track, state);
        canvas.opacity(
            if state.disabled { DISABLED_ALPHA } else { 1.0 },
            |canvas| {
                canvas.frame(
                    geometry.track,
                    Radii::uniform(geometry.track.height * 0.5),
                    c.color(OutlineVariant)
                        .lerp_srgb(c.color(Primary), self.transition.progress),
                    Some((c.color(role), if focused { FOCUS_RING } else { BORDER })),
                );
                canvas.rect(
                    geometry.thumb,
                    geometry.thumb.width * 0.5,
                    c.color(OnPrimary),
                );
            },
        );
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Checkbox {
    pub checked: bool,
    pub checked_fill: Option<ColorF>,
    pub checked_border: Option<ColorF>,
    pub check_color: Option<ColorF>,
}

impl Checkbox {
    pub fn activate(&mut self, state: ControlState) -> bool {
        if state.disabled {
            return false;
        }
        self.checked = !self.checked;
        true
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, id: &str, bounds: Rect, state: ControlState) {
        use ColorRole::*;
        let size = canvas.theme.px(FONT_TITLE + SPACE_XS);
        let area = centered(bounds, size, size);
        let focused = state.focused && !state.disabled;
        let fill = if self.checked {
            self.checked_fill.unwrap_or_else(|| canvas.color(Primary))
        } else {
            canvas.color(if focused { SecondaryContainer } else { Surface })
        };
        let border = if focused {
            canvas.color(Secondary)
        } else if self.checked {
            self.checked_border.unwrap_or_else(|| canvas.color(Primary))
        } else {
            canvas.color(if state.hovered && !state.disabled {
                Hover
            } else {
                OutlineVariant
            })
        };
        let width = canvas
            .theme
            .px(if focused { EMPHASIZED_BORDER } else { BORDER });
        let glyph = canvas.theme.px(FONT_BODY + SPACE_XS * 0.5);
        canvas.hit(id, bounds, state);
        canvas.opacity(
            if state.disabled { DISABLED_ALPHA } else { 1.0 },
            |canvas| {
                canvas.frame(
                    area,
                    Radii::uniform(canvas.theme.radius(RADIUS_SM)),
                    fill,
                    Some((border, width)),
                );
                if self.checked {
                    canvas.glyph(
                        centered(area, glyph.round(), glyph.round()),
                        "check",
                        glyph,
                        self.check_color.unwrap_or_else(|| canvas.color(OnPrimary)),
                    );
                }
            },
        );
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RadioButton {
    pub checked: bool,
}

impl RadioButton {
    pub fn activate(&mut self, state: ControlState) -> bool {
        if state.disabled || self.checked {
            return false;
        }
        self.checked = true;
        true
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, id: &str, bounds: Rect, state: ControlState) {
        use ColorRole::*;
        let side = canvas.theme.px(FONT_TITLE + SPACE_XS);
        let area = centered(bounds, side, side);
        let fill = canvas.color(if self.checked { Primary } else { Surface });
        let border = canvas.color(if self.checked {
            Primary
        } else if state.hovered && !state.disabled {
            Hover
        } else {
            OutlineVariant
        });
        canvas.hit(id, bounds, state);
        canvas.opacity(
            if state.disabled { DISABLED_ALPHA } else { 1.0 },
            |canvas| {
                canvas.frame(
                    area,
                    Radii::uniform(side * 0.5),
                    fill,
                    Some((border, canvas.theme.px(BORDER))),
                );
                if self.checked {
                    let pad = canvas.theme.px(SPACE_XS + BORDER);
                    let dot = inset(area, pad, pad);
                    canvas.rect(dot, dot.width * 0.5, canvas.color(OnPrimary));
                }
            },
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ValueRange {
    min: f64,
    max: f64,
    step: f64,
}

impl ValueRange {
    pub fn new(min: f64, max: f64, step: f64) -> Self {
        let min = if min.is_finite() { min } else { 0.0 };
        let max = if max.is_finite() && (max - min).is_finite() {
            max.max(min)
        } else {
            min
        };
        Self {
            min,
            max,
            step: if step.is_finite() { step.max(0.0) } else { 0.0 },
        }
    }

    pub fn min(self) -> f64 {
        self.min
    }
    pub fn max(self) -> f64 {
        self.max
    }
    pub fn step(self) -> f64 {
        self.step
    }

    pub fn snap(self, value: f64) -> f64 {
        let value = if value.is_nan() {
            self.min
        } else {
            value.clamp(self.min, self.max)
        };
        if self.step <= 0.0 {
            return value;
        }
        let steps = (value - self.min) / self.step;
        if !steps.is_finite() {
            return value;
        }
        (self.min + steps.round() * self.step).clamp(self.min, self.max)
    }

    pub fn normalized(self, value: f64) -> f32 {
        if self.max <= self.min {
            0.0
        } else {
            unit(((value - self.min) / (self.max - self.min)) as f32)
        }
    }

    fn at(self, t: f32) -> f64 {
        self.min + (self.max - self.min) * f64::from(unit(t))
    }

    fn keyboard(self, value: f64, key: SliderKey, rtl: bool) -> f64 {
        let step = self.increment();
        let direction = if rtl { -1.0 } else { 1.0 };
        match key {
            SliderKey::Left => value - step * direction,
            SliderKey::Right => value + step * direction,
            SliderKey::PageDown => value - step * 10.0,
            SliderKey::PageUp => value + step * 10.0,
            SliderKey::Home => self.min,
            SliderKey::End => self.max,
        }
    }

    fn increment(self) -> f64 {
        if self.step > 0.0 {
            self.step
        } else {
            (self.max - self.min) * 0.05
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKey {
    Left,
    Right,
    PageDown,
    PageUp,
    Home,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderMetrics {
    pub track_height: f32,
    pub thumb_size: f32,
    pub control_height: f32,
}

impl Default for SliderMetrics {
    fn default() -> Self {
        Self {
            track_height: 8.0,
            thumb_size: 18.0,
            control_height: HEIGHT,
        }
    }
}

impl SliderMetrics {
    pub const DEFAULT_WIDTH: f32 = 180.0;
    pub const HORIZONTAL_PADDING: f32 = 2.0;

    pub fn measure(self, width: Option<f32>, theme: ControlTheme) -> Size {
        Size {
            width: width.unwrap_or_else(|| theme.px(Self::DEFAULT_WIDTH)),
            height: theme.px(self
                .control_height
                .max(self.track_height)
                .max(self.thumb_size)),
        }
    }

    pub fn track(self, bounds: Rect, theme: ControlTheme) -> Rect {
        let pad = Self::HORIZONTAL_PADDING;
        let height = theme.px(self.track_height).max(BORDER);
        rect(
            bounds.x + pad,
            center(bounds).1 - height * 0.5,
            (bounds.width - 2.0 * pad).max(0.0),
            height,
        )
    }

    pub fn track_fraction_for_x(x: f32, bounds: Rect, rtl: bool) -> Option<f32> {
        let width = bounds.width - Self::HORIZONTAL_PADDING * 2.0;
        if width <= 0.0 || !width.is_finite() || !x.is_finite() {
            return None;
        }
        let t = unit((x - bounds.x - Self::HORIZONTAL_PADDING) / width);
        Some(if rtl { 1.0 - t } else { t })
    }

    fn logical_fraction(self, bounds: Rect, x: f32, rtl: bool) -> Option<f32> {
        Self::track_fraction_for_x(x, bounds, rtl)
    }

    fn thumb(self, track: Rect, cx: f32, theme: ControlTheme) -> Rect {
        let side = theme.px(self.thumb_size).max(BORDER);
        let left = track.x;
        let right = track.x + track.width - side;
        rect(
            (cx - side * 0.5).clamp(left.min(right), right.max(left)),
            center(track).1 - side * 0.5,
            side,
            side,
        )
    }

    fn paint_track(
        canvas: &mut ControlCanvas<'_>,
        track: Rect,
        start: f32,
        end: f32,
        state: ControlState,
    ) {
        use ColorRole::*;
        let opacity = if state.disabled {
            DISABLED_OUTLINE_ALPHA
        } else {
            1.0
        };
        canvas.rect(
            track,
            track.height * 0.5,
            canvas.color(OutlineVariant).multiply_alpha(opacity),
        );
        canvas.rect(
            rect(start.min(end), track.y, (end - start).abs(), track.height),
            track.height * 0.5,
            canvas.color(Primary).multiply_alpha(opacity),
        );
    }

    fn paint_thumb(self, canvas: &mut ControlCanvas<'_>, track: Rect, x: f32, state: ControlState) {
        use ColorRole::*;
        if state.disabled {
            return;
        }
        let thumb = self.thumb(track, x, canvas.theme);
        let outline = canvas.color(if state.focused && !state.pressed {
            Secondary
        } else if state.hovered && !state.pressed {
            Hover
        } else {
            OutlineVariant
        });
        canvas.frame(
            thumb,
            Radii::uniform(thumb.width * 0.5),
            canvas.color(OnPrimary),
            Some((outline, if state.focused { FOCUS_RING } else { BORDER })),
        );
    }
}

fn visual_x(track: Rect, t: f32, rtl: bool) -> f32 {
    track.x + track.width * if rtl { 1.0 - t } else { t }
}

#[derive(Clone, Copy, Debug)]
pub struct Slider {
    pub metrics: SliderMetrics,
    pub wheel_enabled: bool,
    pub overdrive_threshold: Option<f64>,
    range: ValueRange,
    value: f64,
    dragging: bool,
}

impl Slider {
    pub fn new(range: ValueRange, value: f64) -> Self {
        Self {
            range,
            value: range.snap(value),
            metrics: SliderMetrics::default(),
            wheel_enabled: false,
            overdrive_threshold: None,
            dragging: false,
        }
    }

    pub fn with_overdrive(mut self, threshold: f64) -> Self {
        if threshold.is_finite() {
            self.overdrive_threshold = Some(threshold);
        }
        self
    }

    pub fn range(self) -> ValueRange {
        self.range
    }

    pub fn fraction(self) -> f32 {
        self.range.normalized(self.value)
    }

    pub fn is_overdrive(self) -> bool {
        let threshold = self.overdrive_threshold.unwrap_or(1.0);
        self.range.max() > threshold && self.value > threshold + 0.0001
    }

    pub fn format_percent(self) -> String {
        let scaled = if self.range.max() <= 2.5 {
            self.value * 100.0
        } else {
            self.value
        };
        format!("{:.0}%", scaled.max(0.0).round())
    }

    pub fn value(self) -> f64 {
        self.value
    }
    pub fn dragging(self) -> bool {
        self.dragging
    }

    pub fn set_value(&mut self, value: f64) -> bool {
        let value = self.range.snap(value);
        let changed = self.value != value;
        self.value = value;
        changed
    }

    pub fn value_at(self, bounds: Rect, x: f32, rtl: bool) -> Option<f64> {
        self.metrics
            .logical_fraction(bounds, x, rtl)
            .map(|t| self.range.snap(self.range.at(t)))
    }

    pub fn press(&mut self, bounds: Rect, pointer: Point, rtl: bool, state: ControlState) -> bool {
        if state.disabled || !bounds.contains(pointer) {
            return false;
        }
        let Some(value) = self.value_at(bounds, pointer.x, rtl) else {
            return false;
        };
        self.dragging = true;
        self.set_value(value);
        true
    }

    pub fn motion(&mut self, bounds: Rect, x: f32, rtl: bool) -> bool {
        self.dragging
            && self
                .value_at(bounds, x, rtl)
                .is_some_and(|value| self.set_value(value))
    }

    pub fn release(&mut self) -> bool {
        std::mem::take(&mut self.dragging)
    }

    pub fn key(&mut self, key: SliderKey, rtl: bool, state: ControlState) -> bool {
        !state.disabled && self.set_value(self.range.keyboard(self.value, key, rtl))
    }

    pub fn wheel(&mut self, steps: f64, state: ControlState) -> bool {
        self.wheel_enabled
            && !state.disabled
            && steps.is_finite()
            && self.set_value(self.value + self.range.increment() * steps)
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, id: &str, bounds: Rect, state: ControlState) {
        let track = self.metrics.track(bounds, canvas.theme);
        let x = visual_x(track, self.range.normalized(self.value), canvas.rtl);
        let start = visual_x(track, 0.0, canvas.rtl);
        SliderMetrics::paint_track(canvas, track, start, x, state);
        if let Some(threshold) = self
            .overdrive_threshold
            .filter(|t| *t > self.range.min() && *t < self.range.max())
        {
            let thresh_x = visual_x(track, self.range.normalized(threshold), canvas.rtl);
            if self.value > threshold {
                let opacity = if state.disabled {
                    DISABLED_OUTLINE_ALPHA
                } else {
                    1.0
                };
                canvas.rect(
                    rect(thresh_x.min(x), track.y, (x - thresh_x).abs(), track.height),
                    track.height * 0.5,
                    canvas.color(ColorRole::Error).multiply_alpha(opacity),
                );
            }
            let marker_w = canvas
                .theme
                .px(crate::kit_layout::tokens::Style::PROGRESS_MARKER_WIDTH)
                .max(1.0);
            canvas.rect(
                rect(thresh_x - marker_w * 0.5, track.y, marker_w, track.height),
                0.0,
                canvas.color(ColorRole::OnPrimary).multiply_alpha(0.75),
            );
        }
        self.metrics.paint_thumb(
            canvas,
            track,
            x,
            ControlState {
                pressed: state.pressed || self.dragging,
                ..state
            },
        );
        canvas.hit(id, bounds, state);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RangeThumb {
    #[default]
    Low,
    High,
}

#[derive(Clone, Copy, Debug)]
pub struct RangeSlider {
    pub metrics: SliderMetrics,
    pub wheel_enabled: bool,
    range: ValueRange,
    low: f64,
    high: f64,
    active: RangeThumb,
    dragging: bool,
}

impl RangeSlider {
    pub fn new(range: ValueRange, low: f64, high: f64) -> Self {
        let (low, high) = (range.snap(low), range.snap(high));
        Self {
            metrics: SliderMetrics::default(),
            wheel_enabled: false,
            range,
            low: low.min(high),
            high: high.max(low),
            active: RangeThumb::Low,
            dragging: false,
        }
    }

    pub fn values(self) -> (f64, f64) {
        (self.low, self.high)
    }

    pub fn active_thumb(self) -> RangeThumb {
        self.active
    }

    pub fn set_active_thumb(&mut self, thumb: RangeThumb) {
        self.active = thumb;
    }

    pub fn set_thumb(&mut self, thumb: RangeThumb, value: f64) -> bool {
        let value = self.range.snap(value);
        match thumb {
            RangeThumb::Low => {
                let new = value.min(self.high);
                std::mem::replace(&mut self.low, new) != new
            }
            RangeThumb::High => {
                let new = value.max(self.low);
                std::mem::replace(&mut self.high, new) != new
            }
        }
    }

    fn nearest(self, t: f32) -> RangeThumb {
        let lo = self.range.normalized(self.low);
        let hi = self.range.normalized(self.high);
        if t < lo || (t - lo).abs() < (t - hi).abs() {
            RangeThumb::Low
        } else {
            RangeThumb::High
        }
    }

    pub fn press(&mut self, bounds: Rect, pointer: Point, rtl: bool, state: ControlState) -> bool {
        if state.disabled || !bounds.contains(pointer) {
            return false;
        }
        let Some(t) = self.metrics.logical_fraction(bounds, pointer.x, rtl) else {
            return false;
        };
        self.active = self.nearest(t);
        self.dragging = true;
        self.set_thumb(self.active, self.range.at(t));
        true
    }

    pub fn motion(&mut self, bounds: Rect, x: f32, rtl: bool) -> bool {
        self.dragging
            && self
                .metrics
                .logical_fraction(bounds, x, rtl)
                .is_some_and(|t| self.set_thumb(self.active, self.range.at(t)))
    }

    pub fn release(&mut self) -> bool {
        std::mem::take(&mut self.dragging)
    }

    pub fn key(
        &mut self,
        key: SliderKey,
        high_thumb: bool,
        rtl: bool,
        state: ControlState,
    ) -> bool {
        if state.disabled {
            return false;
        }
        self.active = if high_thumb {
            RangeThumb::High
        } else {
            RangeThumb::Low
        };
        let value = if high_thumb { self.high } else { self.low };
        self.set_thumb(self.active, self.range.keyboard(value, key, rtl))
    }

    pub fn wheel(
        &mut self,
        bounds: Rect,
        x: f32,
        steps: f64,
        rtl: bool,
        state: ControlState,
    ) -> bool {
        if state.disabled || !self.wheel_enabled || !steps.is_finite() {
            return false;
        }
        let Some(t) = self.metrics.logical_fraction(bounds, x, rtl) else {
            return false;
        };
        let thumb = self.nearest(t);
        let value = if thumb == RangeThumb::Low {
            self.low
        } else {
            self.high
        };
        self.set_thumb(thumb, value + self.range.increment() * steps)
    }

    pub fn draw(self, canvas: &mut ControlCanvas<'_>, id: &str, bounds: Rect, state: ControlState) {
        let track = self.metrics.track(bounds, canvas.theme);
        let low = visual_x(track, self.range.normalized(self.low), canvas.rtl);
        let high = visual_x(track, self.range.normalized(self.high), canvas.rtl);
        SliderMetrics::paint_track(canvas, track, low, high, state);
        let (active, other) = if self.active == RangeThumb::Low {
            (low, high)
        } else {
            (high, low)
        };
        self.metrics.paint_thumb(
            canvas,
            track,
            other,
            ControlState {
                focused: false,
                ..state
            },
        );
        self.metrics.paint_thumb(canvas, track, active, state);
        canvas.hit(id, bounds, state);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepDirection {
    Down,
    Up,
}

#[derive(Clone, Copy, Debug)]
pub struct Stepper {
    min: i64,
    max: i64,
    step: i64,
    value: i64,
    repeat: Option<(StepDirection, u64)>,
}

impl Stepper {
    pub const MIN_WIDTH: f32 = 100.0;
    pub const REPEAT_DELAY_MS: u64 = 350;
    pub const REPEAT_INTERVAL_MS: u64 = 70;

    pub fn new(min: i64, max: i64, step: i64, value: i64) -> Self {
        let max = max.max(min);
        Self {
            min,
            max,
            step: step.max(1),
            value: value.clamp(min, max),
            repeat: None,
        }
    }

    pub fn value(self) -> i64 {
        self.value
    }

    pub fn commit(&mut self, text: &str) -> bool {
        text.trim()
            .parse::<i64>()
            .ok()
            .is_some_and(|value| self.set_value(value))
    }

    fn set_value(&mut self, value: i64) -> bool {
        let value = value.clamp(self.min, self.max);
        std::mem::replace(&mut self.value, value) != value
    }

    pub fn step(&mut self, direction: StepDirection, state: ControlState) -> bool {
        if state.disabled {
            return false;
        }
        self.apply_steps(direction, 1)
    }

    fn apply_steps(&mut self, direction: StepDirection, count: u64) -> bool {
        let delta = i128::from(self.step) * i128::from(count);
        let value = match direction {
            StepDirection::Up => i128::from(self.value).saturating_add(delta),
            StepDirection::Down => i128::from(self.value).saturating_sub(delta),
        };
        self.set_value(value.clamp(i128::from(self.min), i128::from(self.max)) as i64)
    }

    pub fn press(&mut self, direction: StepDirection, state: ControlState) -> bool {
        if state.disabled {
            self.release();
            return false;
        }
        self.repeat = Some((direction, Self::REPEAT_DELAY_MS));
        self.step(direction, state)
    }

    pub fn advance(&mut self, elapsed_ms: u64, state: ControlState) -> bool {
        if state.disabled {
            self.release();
            return false;
        }
        let Some((direction, remaining)) = self.repeat else {
            return false;
        };
        if elapsed_ms < remaining {
            self.repeat = Some((direction, remaining - elapsed_ms));
            return false;
        }
        let extra = elapsed_ms - remaining;
        self.repeat = Some((
            direction,
            Self::REPEAT_INTERVAL_MS - extra % Self::REPEAT_INTERVAL_MS,
        ));
        self.apply_steps(direction, 1 + extra / Self::REPEAT_INTERVAL_MS)
    }

    pub fn release(&mut self) {
        self.repeat = None;
    }

    pub fn draw(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        bounds: Rect,
        down: ControlState,
        input: ControlState,
        up: ControlState,
    ) {
        let theme = canvas.theme;
        let font = theme.px(FONT_BODY);
        let radius = theme.radius(RADIUS_MD);
        let rule = theme.px(BORDER).max(BORDER);
        let side =
            (theme.px(FONT_BODY + SPACE_MD * 2.0)).min((bounds.width - 2.0 * rule).max(0.0) / 3.0);
        let down_id = child_id(id, "down");
        let up_id = child_id(id, "up");
        let value_id = child_id(id, "value");
        let (left_id, left_glyph, left_state, right_id, right_glyph, right_state) = if canvas.rtl {
            (&up_id, "plus", up, &down_id, "minus", down)
        } else {
            (&down_id, "minus", down, &up_id, "plus", up)
        };
        canvas.rect(bounds, radius, canvas.color(ColorRole::SurfaceContainer));
        canvas.clipped(bounds, radius, |canvas| {
            for (id, glyph, state, x) in [
                (left_id, left_glyph, left_state, bounds.x),
                (
                    right_id,
                    right_glyph,
                    right_state,
                    bounds.x + bounds.width - side,
                ),
            ] {
                Button {
                    leading: Some(glyph),
                    state,
                    glyph_size: Some(font),
                    padding_x: Some(0.0),
                    radii: Some(Radii::default()),
                    ..Button::new(id, "", ButtonVariant::Tab)
                }
                .draw(canvas, rect(x, bounds.y, side, bounds.height));
            }
            for x in [bounds.x + side, bounds.x + bounds.width - side - rule] {
                Separator {
                    thickness: rule,
                    ..Separator::new(Axis::Vertical)
                }
                .draw(canvas, rect(x, bounds.y, rule, bounds.height));
            }
            let middle = inset(bounds, side + rule, 0.0);
            if input.focused && !input.disabled {
                canvas.border(middle, 0.0, canvas.color(ColorRole::Secondary), FOCUS_RING);
            }
            let text = self.value.to_string();
            Label {
                size: font,
                weight: 700,
                align: TextAlign::Center,
                ellipsis: true,
                ..Label::new(&text)
            }
            .draw(canvas, middle);
            canvas.hit(&value_id, middle, input);
        });
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Segment<'a> {
    pub label: &'a str,
    pub glyph: Option<&'a str>,
    pub state: ControlState,
}

impl<'a> Segment<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            glyph: None,
            state: ControlState::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentKey {
    Left,
    Right,
    Home,
    End,
}

#[derive(Clone, Debug)]
pub struct Segmented<'a> {
    pub items: &'a [Segment<'a>],
    pub equal_widths: bool,
    pub compact: bool,
    pub padding: f32,
    pub disabled: bool,
    pub surface: ColorRole,
    pub surface_opacity: f32,
    selected: usize,
}

impl<'a> Segmented<'a> {
    pub fn new(items: &'a [Segment<'a>]) -> Self {
        Self {
            items,
            equal_widths: false,
            compact: false,
            padding: 0.0,
            disabled: false,
            surface: ColorRole::SurfaceContainer,
            surface_opacity: 1.0,
            selected: 0,
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.items.get(self.selected).map(|_| self.selected)
    }

    pub fn select(&mut self, index: usize) -> bool {
        if self.disabled
            || index == self.selected
            || !self
                .items
                .get(index)
                .is_some_and(|item| !item.state.disabled)
        {
            return false;
        }
        self.selected = index;
        true
    }

    pub fn key(&mut self, key: SegmentKey, rtl: bool) -> bool {
        let usable = |&i: &usize| !self.items[i].state.disabled;
        let n = self.items.len();
        let selected = self.selected.min(n);
        let next = match key {
            SegmentKey::Home => (0..n).find(usable),
            SegmentKey::End => (0..n).rev().find(usable),
            SegmentKey::Right if !rtl => (selected.saturating_add(1)..n)
                .chain(0..selected)
                .find(usable),
            SegmentKey::Left if rtl => (selected.saturating_add(1)..n)
                .chain(0..selected)
                .find(usable),
            _ => (0..selected)
                .rev()
                .chain((selected.saturating_add(1)..n).rev())
                .find(usable),
        };
        next.is_some_and(|index| self.select(index))
    }

    fn button<'b>(
        &self,
        item: Segment<'b>,
        index: usize,
        id: &'b str,
        theme: ControlTheme,
    ) -> Button<'b> {
        let font = theme.px(FONT_BODY);
        Button {
            leading: item.glyph,
            state: ControlState {
                disabled: self.disabled || item.state.disabled,
                ..item.state
            },
            font_size: Some(font),
            glyph_size: Some(font),
            padding_x: Some(theme.px(if self.compact { SPACE_SM } else { SPACE_MD })),
            min_height: Some(theme.px(if self.compact { HEIGHT_SM } else { HEIGHT })),
            ..Button::new(
                id,
                item.label,
                if index == self.selected {
                    ButtonVariant::TabActive
                } else {
                    ButtonVariant::Tab
                },
            )
        }
    }

    pub fn layout(&self, canvas: &mut ControlCanvas<'_>, bounds: Rect) -> Vec<Rect> {
        let theme = canvas.theme;
        let body = inset(bounds, self.padding, self.padding);
        let n = self.items.len();
        let rule = theme.px(BORDER).max(BORDER);
        let gap_total = rule * n.saturating_sub(1) as f32;
        let available = (body.width - gap_total).max(0.0);
        let widths: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| self.button(*item, i, "", theme).measure(canvas).width)
            .collect();
        let sum: f32 = widths.iter().sum();
        let mut x = if canvas.rtl {
            body.x + body.width
        } else {
            body.x
        };
        widths
            .into_iter()
            .map(|width| {
                let width = if self.equal_widths {
                    available / n as f32
                } else if sum > available {
                    width * available / sum
                } else {
                    width
                };
                let area = rect(
                    if canvas.rtl { x - width } else { x },
                    body.y,
                    width,
                    body.height,
                );
                x += (width + rule) * if canvas.rtl { -1.0 } else { 1.0 };
                area
            })
            .collect()
    }

    pub fn draw(&self, canvas: &mut ControlCanvas<'_>, id: &str, bounds: Rect) {
        let theme = canvas.theme;
        let radius = theme.radius(RADIUS_MD);
        let areas = self.layout(canvas, bounds);
        let rule = theme.px(BORDER).max(BORDER);
        canvas.opacity(if self.disabled { DISABLED_ALPHA } else { 1.0 }, |canvas| {
            canvas.rect(
                bounds,
                radius,
                canvas
                    .color(self.surface)
                    .multiply_alpha(unit(self.surface_opacity)),
            );
            canvas.clipped(bounds, radius, |canvas| {
                for (i, (item, area)) in self.items.iter().zip(areas).enumerate() {
                    let id = child_id(id, i);
                    let mut button = self.button(*item, i, &id, theme);
                    let left =
                        if (i == 0 && !canvas.rtl) || (i + 1 == self.items.len() && canvas.rtl) {
                            radius
                        } else {
                            0.0
                        };
                    let right =
                        if (i == 0 && canvas.rtl) || (i + 1 == self.items.len() && !canvas.rtl) {
                            radius
                        } else {
                            0.0
                        };
                    button.radii = Some(Radii {
                        tl: left,
                        tr: right,
                        br: right,
                        bl: left,
                    });
                    button.draw(canvas, area);
                    if i + 1 < self.items.len() {
                        let x = if canvas.rtl {
                            area.x - rule
                        } else {
                            area.x + area.width
                        };
                        Separator {
                            thickness: rule,
                            ..Separator::new(Axis::Vertical)
                        }
                        .draw(canvas, rect(x, area.y, rule, area.height));
                    }
                }
            });
        });
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Collapsible {
    pub header_height: f32,
    pub body_height: f32,
    pub state: ControlState,
    transition: Transition,
}

impl Collapsible {
    pub fn new(expanded: bool, body_height: f32) -> Self {
        Self {
            header_height: HEIGHT,
            body_height,
            state: ControlState::default(),
            transition: Transition::new(expanded),
        }
    }

    pub fn expanded(self) -> bool {
        self.transition.target
    }

    pub fn set_expanded(&mut self, expanded: bool) -> bool {
        self.transition.set(expanded)
    }

    pub fn activate(&mut self) -> bool {
        !self.state.disabled && self.body_height > 0.0 && self.set_expanded(!self.expanded())
    }

    pub fn advance(&mut self, elapsed_ms: f32) {
        self.transition.advance(elapsed_ms, ANIM_NORMAL_MS);
    }

    pub fn visible_height(self, theme: ControlTheme) -> f32 {
        theme.px(self.header_height) + self.body_height.max(0.0) * self.transition.progress
    }

    pub fn draw(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        origin: Point,
        width: f32,
        title: &str,
        body: impl FnOnce(&mut ControlCanvas<'_>, Rect),
    ) {
        let theme = canvas.theme;
        let radius = theme.radius(RADIUS_MD);
        let h = theme.px(self.header_height);
        let card = rect(origin.x, origin.y, width, self.visible_height(theme));
        let header = rect(card.x, card.y, card.width, h);
        let enabled = self.body_height > 0.0 && !self.state.disabled;
        let fill = canvas.color(if enabled && self.state.hovered {
            ColorRole::Hover
        } else {
            ColorRole::SurfaceContainer
        });
        canvas.rect(card, radius, canvas.color(ColorRole::SurfaceContainer));
        canvas.clipped(card, radius, |canvas| {
            if enabled && self.state.hovered {
                canvas.rect(header, 0.0, fill);
            }
            let area = inset(header, theme.px(SPACE_MD), 0.0);
            let side = theme.px(FONT_BODY);
            let (label, icon) = if self.body_height > 0.0 {
                let label_w = (area.width - side - theme.px(SPACE_XS)).max(0.0);
                let icon_x = if canvas.rtl {
                    area.x
                } else {
                    area.x + area.width - side
                };
                (
                    rect(
                        if canvas.rtl {
                            area.x + side + theme.px(SPACE_XS)
                        } else {
                            area.x
                        },
                        area.y,
                        label_w,
                        area.height,
                    ),
                    Some(rect(icon_x, area.y, side, area.height)),
                )
            } else {
                (area, None)
            };
            if let Some(icon) = icon {
                canvas.rotated_glyph(
                    icon,
                    "chevron-down",
                    side,
                    canvas.color(ColorRole::OnSurfaceVariant),
                    self.transition.progress * PI,
                );
                canvas.hit(id, header, self.state);
            }
            Label {
                size: side,
                weight: 700,
                align: if canvas.rtl {
                    TextAlign::End
                } else {
                    TextAlign::Start
                },
                ellipsis: true,
                ..Label::new(title)
            }
            .draw(canvas, label);
            let content = rect(card.x, card.y + h, card.width, self.body_height);
            canvas.clipped(
                Rect {
                    height: (card.height - h).max(0.0),
                    ..content
                },
                0.0,
                |canvas| body(canvas, content),
            );
        });
        if theme.card_borders {
            canvas.border(
                card,
                radius,
                canvas.color(ColorRole::OutlineVariant),
                BORDER,
            );
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GridTile {
    pub padding: f32,
    pub radius: f32,
    pub fill: Option<ColorF>,
}

impl GridTile {
    pub fn measure(self, natural: Size, assigned: Size) -> Size {
        Size {
            width: (natural.width + 2.0 * self.padding).max(assigned.width),
            height: (natural.height + 2.0 * self.padding).max(assigned.height),
        }
    }

    pub fn draw(
        self,
        canvas: &mut ControlCanvas<'_>,
        bounds: Rect,
        content: impl FnOnce(&mut ControlCanvas<'_>, Rect),
    ) {
        if let Some(fill) = self.fill {
            canvas.rect(bounds, self.radius, fill);
        }
        content(canvas, inset(bounds, self.padding, self.padding));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Palette;
    use kaze_render::core::styles::FillStyle;
    use kaze_render::scene::graph::PaintOp;
    use kaze_render::text::exact::ExactTextEngine;

    #[test]
    fn toggle_sizes_travel_and_rtl() {
        let theme = ControlTheme::default();
        for (size, w, h, inset, travel, thumb) in [
            (ToggleSize::Sm, 30.0, 18.0, 2.0, 12.0, 14.0),
            (ToggleSize::Md, 40.0, 24.0, 3.0, 16.0, 18.0),
            (ToggleSize::Lg, 50.0, 30.0, 4.0, 20.0, 22.0),
        ] {
            let origin = Point { x: 10.0, y: 20.0 };
            let g = size.geometry(origin, theme, 0.0, false);
            assert_eq!(g.track, rect(10.0, 20.0, w, h));
            assert_eq!(g.thumb, rect(10.0 + inset, 20.0 + inset, thumb, thumb));
            assert_eq!(
                size.geometry(origin, theme, 1.0, false).thumb.x,
                g.thumb.x + travel
            );
            assert_eq!(
                size.geometry(origin, theme, 0.0, true).thumb.x,
                g.thumb.x + travel
            );
        }
        let mut toggle = Toggle::new(ToggleSize::Md, false);
        assert!(toggle.set_checked(true));
        toggle.advance(50.0);
        assert_eq!(toggle.transition.progress, 0.875);
        toggle.advance(50.0);
        assert_eq!(toggle.transition.progress, 1.0);
    }

    #[test]
    fn slider_clamps_drags_and_emits_hit() {
        let mut slider = Slider::new(ValueRange::new(0.0, 100.0, 5.0), -100.0);
        let b = rect(10.0, 20.0, 180.0, 38.0);
        assert_eq!(slider.value(), 0.0);
        assert_eq!(slider.value_at(b, 100.0, false), Some(50.0));
        assert_eq!(slider.value_at(b, 8.0, true), Some(100.0));
        let enabled = ControlState::default();
        assert!(!slider.press(b, Point { x: 100.0, y: 19.0 }, false, enabled));
        assert!(slider.press(b, Point { x: 100.0, y: 25.0 }, false, enabled));
        assert!(slider.motion(b, 220.0, false));
        assert_eq!(slider.value(), 100.0);
        assert!(slider.release());
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut engine = ExactTextEngine::new();
        let palette = Palette::dark_default();
        let mut canvas = ControlCanvas::new(
            &mut ops,
            &mut hits,
            &palette,
            ControlTheme::default(),
            &mut engine,
        );
        slider.draw(&mut canvas, "slider", b, enabled);
        assert_eq!(canvas.hits.len(), 1);
        assert_eq!(canvas.hits[0].rect, b);
        assert!(
            matches!(&canvas.ops[0], PaintOp::Rect { rect, .. } if rect.x == 12.0 && rect.height == 8.0)
        );
        assert!(
            matches!(&canvas.ops[2], PaintOp::Rect { rect, .. } if rect.x == 170.0 && rect.width == 18.0)
        );
        slider.draw(
            &mut canvas,
            "disabled",
            b,
            ControlState {
                disabled: true,
                ..enabled
            },
        );
        assert_eq!(canvas.hits.len(), 1);
    }

    #[test]
    fn track_fraction_for_x_and_overdrive_slider() {
        let bounds = rect(10.0, 0.0, 104.0, 38.0);
        assert_eq!(
            SliderMetrics::track_fraction_for_x(12.0, bounds, false),
            Some(0.0)
        );
        assert_eq!(
            SliderMetrics::track_fraction_for_x(62.0, bounds, false),
            Some(0.5)
        );
        assert_eq!(
            SliderMetrics::track_fraction_for_x(112.0, bounds, false),
            Some(1.0)
        );
        assert_eq!(
            SliderMetrics::track_fraction_for_x(12.0, bounds, true),
            Some(1.0)
        );
        assert_eq!(
            SliderMetrics::track_fraction_for_x(112.0, bounds, true),
            Some(0.0)
        );
        assert_eq!(
            SliderMetrics::track_fraction_for_x(10.0, rect(0.0, 0.0, 4.0, 10.0), false),
            None
        );

        let mut slider = Slider::new(ValueRange::new(0.0, 1.5, 0.01), 1.25).with_overdrive(1.0);
        assert!(slider.is_overdrive());
        assert_eq!(slider.format_percent(), "125%");
        assert!((slider.fraction() - (1.25_f32 / 1.5_f32)).abs() < 0.001);
        assert!(slider.set_value(1.5));
        assert_eq!(slider.value(), 1.5);
        assert_eq!(slider.format_percent(), "150%");

        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut engine = ExactTextEngine::new();
        let palette = Palette::dark_default();
        let mut canvas = ControlCanvas::new(
            &mut ops,
            &mut hits,
            &palette,
            ControlTheme::default(),
            &mut engine,
        );
        slider.draw(&mut canvas, "vol", bounds, ControlState::default());
        assert!(canvas.ops.len() >= 5);
    }

    #[test]
    fn segmented_selection_skips_disabled_and_paints_solid_primary() {
        let items = [
            Segment::new("Apps"),
            Segment {
                state: ControlState {
                    disabled: true,
                    ..ControlState::default()
                },
                ..Segment::new("Settings")
            },
            Segment {
                state: ControlState {
                    hovered: true,
                    ..ControlState::default()
                },
                ..Segment::new("Wallpapers")
            },
        ];
        let mut segmented = Segmented::new(&items);
        segmented.equal_widths = true;
        assert_eq!(segmented.selected(), Some(0));
        assert!(!segmented.select(1));
        assert!(segmented.key(SegmentKey::Right, false));
        assert_eq!(segmented.selected(), Some(2));
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut engine = ExactTextEngine::new();
        let palette = Palette::dark_default();
        let mut canvas = ControlCanvas::new(
            &mut ops,
            &mut hits,
            &palette,
            ControlTheme::default(),
            &mut engine,
        );
        segmented.draw(&mut canvas, "scope", rect(0.0, 0.0, 362.0, 38.0));
        let primary = canvas.color(ColorRole::Primary);
        let on_primary = canvas.color(ColorRole::OnPrimary);
        assert!(canvas.ops.iter().any(|op| matches!(op, PaintOp::Rect { rect, style, .. } if rect.x == 242.0 && style.fill == FillStyle::Solid(primary))));
        assert!(canvas.ops.iter().any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "Wallpapers" && payload.color == on_primary)));
        assert_eq!(
            canvas
                .hits
                .iter()
                .map(|hit| hit.id.as_str())
                .collect::<Vec<_>>(),
            ["scope/0", "scope/2"]
        );
    }

    #[test]
    fn button_state_matches_palette() {
        use ColorRole::*;
        let palette = Palette::dark_default();
        let p = ControlPalette(&palette);
        let t = ControlTheme::default();
        let normal = ControlState::default();
        let cases = [
            (ButtonVariant::Primary, normal, Primary, OnPrimary),
            (ButtonVariant::Secondary, normal, Secondary, OnSecondary),
            (ButtonVariant::Tonal, normal, SurfaceContainer, OnSurface),
            (ButtonVariant::Danger, normal, Error, OnError),
            (
                ButtonVariant::Primary,
                ControlState {
                    hovered: true,
                    ..normal
                },
                Hover,
                OnHover,
            ),
            (
                ButtonVariant::Secondary,
                ControlState {
                    pressed: true,
                    hovered: true,
                    ..normal
                },
                Primary,
                OnPrimary,
            ),
            (
                ButtonVariant::Ghost,
                ControlState {
                    focused: true,
                    ..normal
                },
                Secondary,
                OnSecondary,
            ),
            (
                ButtonVariant::IconOnly,
                ControlState {
                    hovered: true,
                    ..normal
                },
                Hover,
                OnHover,
            ),
            (
                ButtonVariant::Danger,
                ControlState {
                    selected: true,
                    ..normal
                },
                Primary,
                OnPrimary,
            ),
        ];
        for (variant, state, fill, content) in cases {
            let colors = variant.colors(p, t, state, None);
            assert_eq!(colors.fill, p.color(fill));
            assert_eq!(colors.content, p.color(content));
        }
        let disabled = ButtonVariant::Tonal.colors(
            p,
            t,
            ControlState {
                disabled: true,
                pressed: true,
                hovered: true,
                ..normal
            },
            None,
        );
        assert_eq!(
            disabled.fill,
            p.color(SurfaceContainer).multiply_alpha(DISABLED_ALPHA)
        );
        assert_eq!(
            disabled.border,
            p.color(OutlineVariant)
                .multiply_alpha(DISABLED_OUTLINE_ALPHA)
        );
        assert_eq!(
            ButtonVariant::Tonal
                .colors(
                    p,
                    ControlTheme {
                        button_borders: false,
                        ..t
                    },
                    normal,
                    Some(true)
                )
                .border_width,
            0.0
        );
    }
}
