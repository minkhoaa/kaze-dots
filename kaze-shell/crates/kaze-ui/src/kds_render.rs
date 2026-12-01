use super::{normalized_radii, round_ex, solid_paint, Renderer, RichStyle};
use crate::buffer::RasterScale;
use crate::icons::draw_optical_icon;
use kaze_core::design::{IconSize, IconTokens, TypeStyle};
use kaze_core::surface::DesignPaint;
use kaze_core::{Color, CornerRadii, FontWeight, Rect, TextAlign};
use tiny_skia::{
    FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, PixmapMut, Point,
    Rect as SkiaRect, SpreadMode, Transform,
};

impl Renderer {
    pub(super) fn draw_design(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        design: &DesignPaint,
        scale: RasterScale,
    ) {
        match design {
            DesignPaint::Frame {
                rect,
                radii,
                fill,
                border,
                border_pixels,
                specular,
            } => draw_frame(
                pixmap,
                snap_rect(scale.map_rect(*rect)),
                radii.map(|radius| radius * scale.nominal),
                *fill,
                *border,
                f32::from(*border_pixels),
                *specular,
            ),
            DesignPaint::Hairline {
                rect,
                vertical,
                color,
            } => {
                let mapped = scale.map_rect(*rect);
                let rect = if *vertical {
                    Rect::new(mapped.x.floor(), mapped.y.round(), 1.0, mapped.h.round())
                } else {
                    Rect::new(mapped.x.round(), mapped.y.floor(), mapped.w.round(), 1.0)
                };
                fill_pixels(pixmap, rect, *color);
            }
            DesignPaint::Icon {
                rect,
                kind,
                color,
                filled,
                level,
            } => {
                let size = match rect.w.min(rect.h) {
                    s if s <= 12.0 => IconSize::Px12,
                    s if s <= 14.0 => IconSize::Px14,
                    s if s <= 16.0 => IconSize::Px16,
                    s if s <= 18.0 => IconSize::Px18,
                    s if s <= 20.0 => IconSize::Px20,
                    _ => IconSize::Px24,
                };
                let style = IconTokens.style(size);
                draw_optical_icon(
                    pixmap,
                    *kind,
                    scale.map_rect(*rect),
                    *color,
                    *filled,
                    *level,
                    style.ink.0 / style.slot.0,
                );
            }
            DesignPaint::Text {
                rect,
                text,
                color,
                style,
                align,
                max_lines,
            } => self.draw_design_text(
                pixmap, *rect, text, *color, *style, *align, *max_lines, scale,
            ),
            DesignPaint::Input(input) => {
                let font_size = self.design_font_size(input.rect, input.style, scale);
                let style = scale_style(input.style, self.font_scale, scale);
                let caret = self.rich_text_engine().draw_text_input(
                    pixmap,
                    input.rect,
                    &input.text,
                    &input.preedit,
                    input.cursor_byte,
                    input.selection,
                    &input.placeholder,
                    input.password,
                    input.color,
                    input.preedit_color,
                    input.selection_color,
                    input.placeholder_color,
                    font_size,
                    scale,
                    Some((style, input.focused)),
                );
                if input.focused && !input.password {
                    self.design_caret = Some(caret);
                }
            }
        }
    }

    fn design_font_size(&self, rect: Rect, style: TypeStyle, scale: RasterScale) -> f32 {
        let native = style.size_px.0 * self.font_scale;
        let logical = if rect.h < native * 0.85 {
            rect.h
        } else {
            native
        };
        (logical * scale.y).max(1.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_design_text(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        rect: Rect,
        text: &str,
        color: Color,
        style: TypeStyle,
        align: TextAlign,
        max_lines: u8,
        scale: RasterScale,
    ) {
        let px_size = self.design_font_size(rect, style, scale);
        let clock = style.tabular_nums && (style.weight >= 700 || style.size_px.0 >= 24.0);
        let weight = match style.weight {
            600.. => FontWeight::Bold,
            500.. => FontWeight::Medium,
            _ => FontWeight::Regular,
        };
        let style = scale_style(style, self.font_scale, scale);
        self.rich_text_engine().draw(
            pixmap,
            rect,
            text,
            color,
            px_size,
            RichStyle {
                weight,
                align,
                max_lines,
                ellipsize: true,
                mono: false,
                clock,
                design: Some(style),
            },
            scale,
        );
    }
}

fn scale_style(mut style: TypeStyle, font_scale: f32, scale: RasterScale) -> TypeStyle {
    style.size_px.0 *= font_scale * scale.y;
    style.line_height.0 *= font_scale * scale.y;
    style.letter_spacing.0 *= font_scale * scale.x;
    style
}

fn snap_rect(rect: Rect) -> Rect {
    let x = rect.x.round();
    let y = rect.y.round();
    Rect::new(
        x,
        y,
        (rect.x + rect.w).round() - x,
        (rect.y + rect.h).round() - y,
    )
}

fn fill_pixels(pixmap: &mut PixmapMut<'_>, rect: Rect, color: Color) {
    if color.a != 0 {
        if let Some(rect) = SkiaRect::from_xywh(rect.x, rect.y, rect.w, rect.h) {
            pixmap.fill_rect(
                rect,
                &solid_paint(color, false),
                Transform::identity(),
                None,
            );
        }
    }
}

fn draw_frame(
    pixmap: &mut PixmapMut<'_>,
    rect: Rect,
    radii: CornerRadii,
    fill: Color,
    border: Color,
    border_width: f32,
    specular: Color,
) {
    let radii = normalized_radii(rect, radii);
    let Some(outer) = round_ex(rect, radii, 1.0) else {
        return;
    };
    let inner = inset_by_border(rect, border_width);
    paint_frame(pixmap, &outer, fill, border, border_width, || {
        round_ex(inner, radii.map(|r| (r - border_width).max(0.0)), 1.0)
    });
    specular_highlight(pixmap, rect, [radii.tl, radii.tr], border_width, specular);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_notch_frame(
    pixmap: &mut PixmapMut<'_>,
    rect: Rect,
    bottom_radius: f32,
    flare_radius: f32,
    fill: Color,
    border: Color,
    width: f32,
    specular: Color,
) {
    let rect = snap_rect(rect);
    let br = bottom_radius.min(rect.h * 0.85).min(rect.w * 0.4);
    let fr = flare_radius.min(rect.h * 0.5).min(rect.w * 0.25);
    let notch = |r: Rect, br: f32| {
        if r.w > 0.0 && r.h > 0.0 {
            super::notch_pill_path(r.x, r.y, r.w, r.h, br, fr)
        } else {
            None
        }
    };
    if let Some(outer) = notch(rect, br) {
        let inner_rect = Rect::new(
            rect.x + width,
            rect.y,
            (rect.w - width * 2.0).max(0.0),
            (rect.h - width).max(0.0),
        );
        paint_frame(pixmap, &outer, fill, border, width, || {
            notch(inner_rect, (br - width).max(0.0))
        });
        specular_highlight(pixmap, rect, [fr, fr], width, specular);
    }
}

fn inset_by_border(rect: Rect, width: f32) -> Rect {
    Rect::new(
        rect.x + width,
        rect.y + width,
        rect.w - width * 2.0,
        rect.h - width * 2.0,
    )
}

fn paint_frame(
    pixmap: &mut PixmapMut<'_>,
    outer: &Path,
    fill: Color,
    border: Color,
    width: f32,
    make_inner: impl FnOnce() -> Option<Path>,
) {
    if fill.a != 0 {
        pixmap.fill_path(
            outer,
            &solid_paint(fill, true),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if width > 0.0 && border.a != 0 {
        let mut ring = PathBuilder::new();
        ring.push_path(outer);
        if let Some(inner) = make_inner() {
            ring.push_path(&inner);
        }
        if let Some(path) = ring.finish() {
            pixmap.fill_path(
                &path,
                &solid_paint(border, true),
                FillRule::EvenOdd,
                Transform::identity(),
                None,
            );
        }
    }
}

fn specular_highlight(
    pixmap: &mut PixmapMut<'_>,
    rect: Rect,
    [left_radius, right_radius]: [f32; 2],
    border_width: f32,
    color: Color,
) {
    if color.a == 0 || border_width <= 0.0 || rect.h <= border_width * 2.0 {
        return;
    }
    let left = (rect.x + left_radius.max(border_width)).ceil();
    let right = (rect.x + rect.w - right_radius.max(border_width)).floor();
    let y = rect.y + border_width;
    let Some(strip) = SkiaRect::from_xywh(left, y, right - left, 1.0) else {
        return;
    };
    let fade = (8.0 / strip.width()).min(0.499);
    let highlight = super::to_skia_color(color);
    let clear = super::to_skia_color(color.with_opacity(0.0));
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(left, y),
        Point::from_xy(right, y),
        vec![
            GradientStop::new(0.0, clear),
            GradientStop::new(fade, highlight),
            GradientStop::new(1.0 - fade, highlight),
            GradientStop::new(1.0, clear),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        pixmap.fill_rect(
            strip,
            &Paint {
                shader,
                ..Paint::default()
            },
            Transform::identity(),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::Pixmap;

    #[test]
    fn design_size_only_fits_when_shorter_than_the_font() {
        let mut renderer = Renderer::new("Rubik");
        renderer.set_accessibility(1.25, false);
        let style = kaze_core::design::TypeTokens.style(kaze_core::design::TypeRole::BodyMd);
        let scale = RasterScale::uniform(1.25);
        let fits_size = Rect::new(0.0, 0.0, 100.0, 15.0);
        let too_short = Rect::new(0.0, 0.0, 100.0, 12.0);
        assert_eq!(renderer.design_font_size(fits_size, style, scale), 21.09375);
        assert_eq!(renderer.design_font_size(too_short, style, scale), 15.0);
    }

    #[test]
    fn design_text_uses_cosmic_text_gamma_lut_and_cap_centering() {
        use super::super::glyph_gamma_coverage;
        assert_eq!(glyph_gamma_coverage(255, 0), 0);
        assert_eq!(glyph_gamma_coverage(255, 255), 255);
        assert_eq!(glyph_gamma_coverage(0, 0), 0);
        assert_eq!(glyph_gamma_coverage(0, 255), 255);
        assert!(glyph_gamma_coverage(255, 128) > 160);
        assert!(glyph_gamma_coverage(0, 128) < 110);

        let mut renderer = Renderer::with_fonts("Rubik", "Rubik", "Rubik");
        let mut pixmap = Pixmap::new(120, 40).expect("canvas");
        let pill = Rect::new(10.0, 10.0, 100.0, 20.0);
        let micro = kaze_core::design::TypeTokens.style(kaze_core::design::TypeRole::Micro);
        renderer.draw_design_text(
            &mut pixmap.as_mut(),
            pill,
            "CRITICAL",
            Color::rgba(255, 255, 255, 255),
            micro,
            TextAlign::Center,
            1,
            RasterScale::uniform(1.0),
        );
        assert!(renderer.has_rich_text_engine());
        let (mut sum_y, mut weight) = (0.0f64, 0.0f64);
        for y in 0..40u32 {
            for x in 0..120u32 {
                let a = f64::from(pixmap.pixel(x, y).expect("px").alpha());
                if a > 0.0 {
                    sum_y += (f64::from(y) + 0.5) * a;
                    weight += a;
                }
            }
        }
        assert!(weight > 1000.0);
        let center_y = (sum_y / weight) as f32;
        assert!(
            (center_y - 20.0).abs() <= 1.5,
            "expected cap-centered pill label near y=20.0, got {center_y}"
        );
    }

    #[test]
    fn snapped_hairlines_and_focus_widths_hold_at_fractional_scales() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut pixmap = Pixmap::new(180, 140).expect("canvas");
            let rect =
                snap_rect(RasterScale::uniform(scale).map_rect(Rect::new(2.1, 3.5, 45.4, 28.7)));
            let sample_x = (rect.x + rect.w * 0.5) as u32;
            let edge = Color::rgba(120, 160, 180, 255);
            let shine = Color::rgba(255, 255, 255, 16);
            draw_frame(
                &mut pixmap.as_mut(),
                rect,
                CornerRadii::uniform(4.0),
                Color::TRANSPARENT,
                edge,
                1.0,
                shine,
            );
            assert_eq!(
                pixmap
                    .pixel(sample_x, rect.y as u32 - 1)
                    .expect("above")
                    .alpha(),
                0
            );
            assert_eq!(
                pixmap.pixel(sample_x, rect.y as u32).expect("top").alpha(),
                255
            );
            assert_eq!(
                pixmap
                    .pixel(sample_x, rect.y as u32 + 1)
                    .expect("below")
                    .alpha(),
                16
            );

            pixmap.data_mut().fill(0);
            draw_frame(
                &mut pixmap.as_mut(),
                rect,
                CornerRadii::uniform(4.0),
                Color::TRANSPARENT,
                edge,
                2.0,
                Color::TRANSPARENT,
            );
            assert_eq!(
                pixmap.pixel(sample_x, rect.y as u32).expect("top").alpha(),
                255
            );
            assert_eq!(
                pixmap
                    .pixel(sample_x, rect.y as u32 + 1)
                    .expect("second")
                    .alpha(),
                255
            );
            assert_eq!(
                pixmap
                    .pixel(sample_x, rect.y as u32 + 2)
                    .expect("third")
                    .alpha(),
                0
            );
        }
    }
}
