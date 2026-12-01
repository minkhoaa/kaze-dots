use super::{normalized_radii, round_ex, solid_paint, FastFace, FastFamily, Renderer, RichStyle};
use crate::buffer::RasterScale;
use crate::icons::draw_optical_icon;
use kaze_core::design::{IconSize, IconTokens, TypeStyle};
use kaze_core::surface::DesignPaint;
use kaze_core::{Color, CornerRadii, FontWeight, Rect, TextAlign};
use tiny_skia::{FillRule, PathBuilder, PixmapMut, Rect as SkiaRect, Transform};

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
        let line = style.line_height.0 * self.font_scale;
        let fit = (rect.h / line).clamp(0.0, 1.0);
        (native * fit * scale.y).max(1.0)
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
        let mono = style.tabular_nums && style.size_px.0 <= 12.0;
        let fast_family = if mono {
            FastFamily::Mono
        } else if style.tabular_nums && style.size_px.0 >= 32.0 {
            FastFamily::Clock
        } else {
            FastFamily::Sans
        };
        let weight = match style.weight {
            600.. => FontWeight::Bold,
            500.. => FontWeight::Medium,
            _ => FontWeight::Regular,
        };
        let style = scale_style(style, self.font_scale, scale);
        if super::ui_text_fast(text, max_lines) {
            self.draw_fast_text(
                pixmap,
                rect,
                text,
                color,
                px_size,
                align,
                FastFace {
                    family: fast_family,
                    weight,
                },
                style.tabular_nums,
                Some(true),
                scale,
                Some(style),
            );
        } else {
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
                    mono,
                    design: Some(style),
                },
                scale,
            );
        }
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
    if fill.a != 0 {
        pixmap.fill_path(
            &outer,
            &solid_paint(fill, true),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if border_width <= 0.0 {
        return;
    }
    let shine = if specular.a != 0 {
        let left = (rect.x + radii.tl.max(border_width)).ceil();
        let right = (rect.x + rect.w - radii.tr.max(border_width)).floor();
        SkiaRect::from_xywh(left, rect.y, right - left, 1.0)
    } else {
        None
    };
    let inner = Rect::new(
        rect.x + border_width,
        rect.y + border_width,
        rect.w - border_width * 2.0,
        rect.h - border_width * 2.0,
    );
    if border.a != 0 {
        let mut ring = PathBuilder::new();
        ring.push_path(&outer);
        if let Some(inner) = round_ex(inner, radii.map(|r| (r - border_width).max(0.0)), 1.0) {
            ring.push_path(&inner);
        }
        if let Some(shine) = shine {
            ring.push_rect(shine);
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
    if let Some(shine) = shine {
        pixmap.fill_rect(
            shine,
            &solid_paint(specular, false),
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
                16
            );
            assert_eq!(
                pixmap
                    .pixel(sample_x, rect.y as u32 + 1)
                    .expect("below")
                    .alpha(),
                0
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
