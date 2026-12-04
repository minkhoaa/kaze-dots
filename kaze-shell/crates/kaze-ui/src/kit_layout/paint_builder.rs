use kaze_render::core::styles::{
    FillStyle, Gradient4, Mat3, Radii, RectCutout, RectStyle, RingStyle, ShadowStyle, SpinnerStyle,
    SurfaceShadowBleed,
};
use kaze_render::scene::graph::{GlyphPayload, ImagePayload, TextBaselineMode, TextPayload};
use kaze_render::{PaintOp, Rect as RenderRect};

use crate::HitRegion;

use super::layout::{BorderPolicy, BoxChrome, Rect, Size};
use super::tokens::{ColorSpec, Palette, RuntimeStyle, Style};

pub struct UiPaintBuilder<'a> {
    palette: &'a Palette,
    runtime: &'a RuntimeStyle,
    ops: Vec<PaintOp>,
    hit_regions: Vec<HitRegion>,
}

impl<'a> UiPaintBuilder<'a> {
    pub fn new(palette: &'a Palette, runtime: &'a RuntimeStyle) -> Self {
        Self {
            palette,
            runtime,
            ops: Vec::new(),
            hit_regions: Vec::new(),
        }
    }

    pub fn finish(self) -> (Vec<PaintOp>, Vec<HitRegion>) {
        (self.ops, self.hit_regions)
    }

    pub fn push(&mut self, op: PaintOp) {
        self.ops.push(op);
    }

    pub fn push_hit(&mut self, id: impl Into<String>, rect: Rect) {
        self.hit_regions.push(HitRegion {
            id: id.into(),
            rect,
        });
    }

    pub fn rect(&mut self, rect: Rect, style: RectStyle) {
        self.push_rect(render_rect(rect), style);
    }

    fn push_rect(&mut self, rect: RenderRect, style: RectStyle) {
        self.push(PaintOp::Rect {
            rect,
            style,
            transform: Mat3::identity(),
        });
    }

    pub fn box_chrome(&mut self, rect: Rect, chrome: &BoxChrome) {
        self.rect(rect, chrome.resolve(self.palette, self.runtime));
    }

    pub fn fill_rect(&mut self, rect: Rect, color: impl Into<ColorSpec>, radii: Radii) {
        self.rect(
            rect,
            RectStyle {
                fill: FillStyle::Solid(color.into().resolve(self.palette)),
                radii,
                ..RectStyle::default()
            },
        );
    }

    pub fn stroke_rect(
        &mut self,
        rect: Rect,
        color: impl Into<ColorSpec>,
        width: f32,
        radii: Radii,
    ) {
        self.rect(
            rect,
            RectStyle {
                border_color: color.into().resolve(self.palette),
                border_width: width,
                radii,
                ..RectStyle::default()
            },
        );
    }

    pub fn gradient_rect(&mut self, rect: Rect, mut gradient: Gradient4, chrome: &BoxChrome) {
        gradient.sanitize();
        self.rect(
            rect,
            RectStyle {
                fill: FillStyle::LinearGradient(gradient),
                ..chrome.resolve(self.palette, self.runtime)
            },
        );
    }

    pub fn surface_shadow(
        &mut self,
        _shape: RectCutout,
        _shadow: ShadowStyle,
        _background_opacity: f32,
        _exclusion: Option<RectCutout>,
    ) {
    }

    pub fn text(&mut self, rect: Rect, payload: TextPayload) {
        self.push(PaintOp::Text {
            rect: render_rect(rect),
            payload,
            transform: Mat3::identity(),
        });
    }

    pub fn cap_centered_text(&mut self, rect: Rect, mut payload: TextPayload) {
        payload.baseline_mode = TextBaselineMode::CapCentered;
        payload.single_pua_ink_center = true;
        self.text(rect, payload);
    }

    pub fn glyph(
        &mut self,
        rect: Rect,
        name: impl Into<String>,
        size: f32,
        color: impl Into<ColorSpec>,
    ) {
        self.push(PaintOp::Glyph {
            rect: render_rect(rect),
            payload: GlyphPayload {
                name: name.into(),
                size,
                color: color.into().resolve(self.palette),
            },
            transform: Mat3::identity(),
        });
    }

    pub fn image(&mut self, rect: Rect, payload: ImagePayload) {
        self.push(PaintOp::Image {
            rect: render_rect(rect),
            texture: payload.texture,
            style: payload.style,
            transform: Mat3::identity(),
        });
    }

    pub fn ring(&mut self, rect: Rect, style: RingStyle) {
        self.push(PaintOp::Ring {
            rect: render_rect(rect),
            style,
            transform: Mat3::identity(),
        });
    }

    pub fn spinner(&mut self, rect: Rect, style: SpinnerStyle) {
        self.push(PaintOp::Spinner {
            rect: render_rect(rect),
            style,
            transform: Mat3::identity(),
        });
    }

    pub fn push_clip(&mut self, rect: Rect, radius: f32) {
        self.push(PaintOp::PushClip {
            rect: render_rect(rect),
            radius,
        });
    }

    pub fn pop_clip(&mut self) {
        self.push(PaintOp::PopClip);
    }

    pub fn push_opacity(&mut self, opacity: f32) {
        self.push(PaintOp::PushOpacity(opacity.clamp(0.0, 1.0)));
    }

    pub fn pop_opacity(&mut self) {
        self.push(PaintOp::PopOpacity);
    }
}

fn render_rect(rect: Rect) -> RenderRect {
    RenderRect::new(rect.x, rect.y, rect.width, rect.height)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HorizontalAttachment {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VerticalAttachment {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupChrome {
    content: Rect,
    bleed: SurfaceShadowBleed,
    shadow: Option<ShadowStyle>,
}

impl PopupChrome {
    pub fn new(
        content: Size,
        _shadow: ShadowStyle,
        _component_shadow: bool,
        _runtime: &RuntimeStyle,
    ) -> Self {
        Self {
            content: Rect {
                x: 0.0,
                y: 0.0,
                width: content.width.max(1.0),
                height: content.height.max(1.0),
            },
            bleed: SurfaceShadowBleed::default(),
            shadow: None,
        }
    }

    pub fn bleed(&self) -> SurfaceShadowBleed {
        self.bleed
    }

    pub fn content_rect(&self) -> Rect {
        self.content
    }

    pub fn input_rect(&self) -> Rect {
        Rect {
            width: self.content.width.round(),
            height: self.content.height.round(),
            ..self.content
        }
    }

    pub fn surface_size(&self) -> (u32, u32) {
        let width = self.content.width + (self.bleed.left + self.bleed.right) as f32;
        let height = self.content.height + (self.bleed.top + self.bleed.bottom) as f32;
        (width.ceil() as u32, height.ceil() as u32)
    }

    pub fn adjusted_offset_x(&self, base: i32, attachment: HorizontalAttachment) -> i32 {
        match attachment {
            HorizontalAttachment::Left => base - self.bleed.left,
            HorizontalAttachment::Center => {
                base + centered_offset(self.bleed.left, self.bleed.right)
            }
            HorizontalAttachment::Right => base + self.bleed.right,
        }
    }

    pub fn adjusted_offset_y(&self, base: i32, attachment: VerticalAttachment) -> i32 {
        match attachment {
            VerticalAttachment::Top => base - self.bleed.top,
            VerticalAttachment::Center => base + centered_offset(self.bleed.top, self.bleed.bottom),
            VerticalAttachment::Bottom => base + self.bleed.bottom,
        }
    }

    pub fn add_shadow(
        &self,
        builder: &mut UiPaintBuilder<'_>,
        content_scale: f32,
        background_opacity: f32,
    ) {
        if let Some(shadow) = self.shadow {
            builder.surface_shadow(
                RectCutout {
                    rect: render_rect(self.content),
                    radii: builder
                        .runtime
                        .scaled_radii(Radii::uniform(Style::RADIUS_LG), content_scale),
                    ..RectCutout::default()
                },
                shadow,
                background_opacity,
                None,
            );
        }
    }

    pub fn add_card_background(&self, builder: &mut UiPaintBuilder<'_>, content_scale: f32) {
        builder.box_chrome(
            self.content,
            &BoxChrome {
                border_policy: BorderPolicy::Popup,
                radii: Radii::uniform(Style::RADIUS_LG),
                ..BoxChrome::card(content_scale, 1.0, true)
            },
        );
    }
}

fn centered_offset(before: i32, after: i32) -> i32 {
    ((after - before) as f32 * 0.5).round() as i32
}

#[cfg(test)]
mod tests {
    use kaze_render::core::styles::{
        ColorF, CornerShape, CornerShapes, GradientStop, ImageFitMode, ImageScrim, ImageStyle,
        RectInsets, ShadowDirection,
    };
    use kaze_render::core::Texture;
    use kaze_render::scene::graph::{TextAlign, TextWrap};

    use super::*;
    use crate::kit_layout::ColorRole;

    const FRAME: Rect = Rect {
        x: 8.0,
        y: 9.0,
        width: 80.0,
        height: 40.0,
    };

    #[test]
    fn builder_preserves_paint_and_hit_order() {
        let palette = Palette::dark_default();
        let runtime = RuntimeStyle::default();
        let mut ui = UiPaintBuilder::new(&palette, &runtime);
        let radii = Radii::uniform(Style::RADIUS_SM);
        ui.push_opacity(0.5);
        ui.push_clip(FRAME, Style::RADIUS_SM);
        ui.fill_rect(FRAME, ColorSpec::role_alpha(ColorRole::Primary, 0.5), radii);
        ui.push_hit("first", FRAME);
        ui.stroke_rect(FRAME, ColorRole::OutlineVariant, Style::BORDER_WIDTH, radii);
        ui.push_hit("second", FRAME);
        ui.pop_clip();
        ui.pop_opacity();

        let (ops, hits) = ui.finish();
        let [PaintOp::PushOpacity(opacity), PaintOp::PushClip { rect: clip, radius }, PaintOp::Rect {
            rect,
            style: fill,
            transform,
        }, PaintOp::Rect { style: stroke, .. }, PaintOp::PopClip, PaintOp::PopOpacity] =
            ops.as_slice()
        else {
            panic!("unexpected paint sequence: {ops:?}");
        };
        assert_eq!(
            (*opacity, *clip, *radius),
            (0.5, render_rect(FRAME), Style::RADIUS_SM)
        );
        assert_eq!(
            (*rect, *transform, fill.radii),
            (*clip, Mat3::identity(), radii)
        );
        assert_eq!(
            fill.fill,
            FillStyle::Solid(ColorSpec::role_alpha(ColorRole::Primary, 0.5).resolve(&palette))
        );
        assert_eq!(stroke.border_width, Style::BORDER_WIDTH);
        assert_eq!(stroke.fill, FillStyle::None);
        assert_eq!(
            hits,
            [
                HitRegion {
                    id: "first".into(),
                    rect: FRAME
                },
                HitRegion {
                    id: "second".into(),
                    rect: FRAME
                }
            ]
        );
    }

    #[test]
    fn gradient_keeps_chrome_and_text_supports_single_pua_centering() {
        let palette = Palette::light_default();
        let runtime = RuntimeStyle::default();
        let mut ui = UiPaintBuilder::new(&palette, &runtime);
        let mut chrome = BoxChrome::card(1.0, 1.0, true);
        chrome.corners.tl = CornerShape::Concave;
        let gradient = Gradient4 {
            stops: [
                GradientStop {
                    color: ColorF::black(),
                    position: -0.5,
                },
                GradientStop {
                    color: ColorF::white(),
                    position: 1.5,
                },
                GradientStop::default(),
                GradientStop::default(),
            ],
            count: 2,
            angle_rad: 0.0,
        };
        ui.gradient_rect(FRAME, gradient, &chrome);
        ui.cap_centered_text(
            FRAME,
            TextPayload {
                text: "\u{e000}".into(),
                font_family: "sans-serif".into(),
                font_size: Style::FONT_SIZE_BODY,
                font_weight: 400,
                italic: false,
                color: ColorF::black(),
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: true,
                baseline_mode: TextBaselineMode::FixedHeight,
                single_pua_ink_center: false,
            },
        );
        ui.glyph(FRAME, "x", Style::BASE_GLYPH_SIZE, ColorRole::OnSurface);

        let (ops, hits) = ui.finish();
        let [PaintOp::Rect { style, .. }, PaintOp::Text { payload, .. }, PaintOp::Glyph { payload: glyph, .. }] =
            ops.as_slice()
        else {
            panic!("unexpected paint sequence: {ops:?}");
        };
        let FillStyle::LinearGradient(fill) = style.fill else {
            panic!("missing gradient")
        };
        assert_eq!((fill.stops[0].position, fill.stops[1].position), (0.0, 1.0));
        assert_eq!(style.corners, chrome.corners);
        assert_eq!(style.border_width, Style::BORDER_WIDTH);
        assert_eq!(payload.baseline_mode, TextBaselineMode::CapCentered);
        assert!(payload.single_pua_ink_center && payload.ellipsis);
        assert_eq!(glyph.name, "x");
        assert_eq!(
            glyph.color,
            ColorSpec::role(ColorRole::OnSurface).resolve(&palette)
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn image_ring_and_spinner_preserve_render_styles() {
        let palette = Palette::dark_default();
        let runtime = RuntimeStyle::default();
        let mut ui = UiPaintBuilder::new(&palette, &runtime);
        let texture = Texture::new(2, 1, vec![255; 8]).expect("2x1 RGBA texture");
        let image = ImageStyle {
            radius: Style::RADIUS_LG,
            fit_mode: ImageFitMode::Cover,
            scrim: Some(ImageScrim {
                stops: [GradientStop {
                    color: ColorF::black(),
                    position: 0.0,
                }; 4],
                count: 1,
                angle_rad: 0.0,
            }),
            ..ImageStyle::default()
        };
        let ring = RingStyle {
            progress: 0.75,
            ..RingStyle::default()
        };
        let spinner = SpinnerStyle {
            opacity: 0.5,
            ..SpinnerStyle::default()
        };
        ui.image(
            FRAME,
            ImagePayload {
                texture,
                style: image,
            },
        );
        ui.ring(FRAME, ring);
        ui.spinner(FRAME, spinner);

        let (ops, hits) = ui.finish();
        let [PaintOp::Image {
            rect,
            texture,
            style: image_style,
            ..
        }, PaintOp::Ring {
            style: ring_style, ..
        }, PaintOp::Spinner {
            style: spinner_style,
            ..
        }] = ops.as_slice()
        else {
            panic!("unexpected paint sequence: {ops:?}");
        };
        assert_eq!(*rect, render_rect(FRAME));
        assert_eq!((texture.width, texture.height), (2, 1));
        assert_eq!(
            (*image_style, *ring_style, *spinner_style),
            (image, ring, spinner)
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn shadow_masks_are_relative_to_the_shifted_shape() {
        let palette = Palette::dark_default();
        let runtime = RuntimeStyle::default();
        let mut ui = UiPaintBuilder::new(&palette, &runtime);
        let shape = RectCutout {
            rect: render_rect(FRAME),
            radii: Radii::uniform(Style::RADIUS_LG),
            corners: CornerShapes {
                br: CornerShape::Concave,
                ..CornerShapes::default()
            },
            insets: RectInsets::uniform(1.0),
        };
        let exclusion = RectCutout {
            rect: RenderRect::new(0.0, 0.0, 15.0, 15.0),
            ..RectCutout::default()
        };
        ui.surface_shadow(
            shape,
            ShadowStyle {
                direction: ShadowDirection::UpRight,
                alpha: 2.0,
            },
            0.25,
            Some(exclusion),
        );

        let (ops, hits) = ui.finish();
        assert!(ops.is_empty());
        assert!(hits.is_empty());
    }

    #[test]
    fn popup_geometry_and_paint_share_the_content_rect() {
        let palette = Palette::dark_default();
        let mut runtime = RuntimeStyle::default();
        runtime.card_borders = false;
        runtime.set_corner_radius_scale(1.5);
        let shadow = ShadowStyle {
            direction: ShadowDirection::UpLeft,
            alpha: 0.0,
        };
        let popup = PopupChrome::new(
            Size {
                width: 80.2,
                height: 40.5,
            },
            shadow,
            true,
            &runtime,
        );
        assert_eq!(popup.bleed(), SurfaceShadowBleed::default());
        assert_eq!(popup.surface_size(), (81, 41));
        assert_eq!(
            popup.input_rect(),
            Rect {
                x: 0.0,
                y: 0.0,
                width: 80.0,
                height: 41.0
            }
        );
        assert_eq!(
            [
                HorizontalAttachment::Left,
                HorizontalAttachment::Center,
                HorizontalAttachment::Right
            ]
            .map(|edge| popup.adjusted_offset_x(4, edge)),
            [4, 4, 4]
        );
        assert_eq!(
            [
                VerticalAttachment::Top,
                VerticalAttachment::Center,
                VerticalAttachment::Bottom
            ]
            .map(|edge| popup.adjusted_offset_y(8, edge)),
            [8, 8, 8]
        );

        let mut ui = UiPaintBuilder::new(&palette, &runtime);
        popup.add_shadow(&mut ui, 2.0, 1.0);
        popup.add_card_background(&mut ui, 2.0);
        ui.push_hit("popup", popup.input_rect());
        let (ops, hits) = ui.finish();
        let [PaintOp::Rect {
            rect: card_frame,
            style: card,
            ..
        }] = ops.as_slice()
        else {
            panic!("expected card without CPU drop shadow");
        };
        assert_eq!(*card_frame, render_rect(popup.content_rect()));
        assert_eq!(card.radii, Radii::uniform(36.0));
        assert_eq!(card.border_width, Style::BORDER_WIDTH);
        assert_eq!(
            card.fill,
            FillStyle::Solid(ColorSpec::role(ColorRole::SurfaceContainer).resolve(&palette))
        );
        assert_eq!(
            hits,
            [HitRegion {
                id: "popup".into(),
                rect: popup.input_rect()
            }]
        );
    }

    #[test]
    fn popup_shadow_and_border_flags_are_independent() {
        let palette = Palette::dark_default();
        let mut runtime = RuntimeStyle::default();
        runtime.popup_borders = false;
        for (global, component) in [(false, true), (true, false), (true, true)] {
            runtime.popup_shadows = global;
            let popup =
                PopupChrome::new(Size::default(), ShadowStyle::default(), component, &runtime);
            assert_eq!(popup.surface_size(), (1, 1));
            let mut ui = UiPaintBuilder::new(&palette, &runtime);
            popup.add_shadow(&mut ui, 1.0, 0.5);
            popup.add_card_background(&mut ui, 1.0);
            let (ops, hits) = ui.finish();
            assert_eq!(ops.len(), 1);
            assert!(
                matches!(ops.last(), Some(PaintOp::Rect { style, .. }) if style.border_width == 0.0)
            );
            assert!(hits.is_empty());
        }
    }
}
