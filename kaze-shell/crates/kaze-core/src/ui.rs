//! Display-independent Material 3 paint and hit-target helpers.

use crate::{
    AppState, Color, CornerRadii, FontWeight, HitTarget, IconKind, PaintCmd, PaletteColors, Rect,
    SurfaceSpec, TextAlign,
};

pub const SHADOW_PAD: f32 = 14.0;

pub fn shadow_margin(offset: i32) -> i32 {
    offset.saturating_sub(SHADOW_PAD as i32).max(0)
}

#[derive(Debug, Clone, Copy)]
pub struct ShapeScale {
    pub panel: f32,
    pub card: f32,
    pub tile: f32,
    pub segmented: f32,
}

#[derive(Clone, Copy)]
pub struct M3Theme<'a> {
    pub colors: &'a PaletteColors,
    pub opacity: f32,
    pub shapes: ShapeScale,
    pub high_contrast: bool,
}

impl<'a> M3Theme<'a> {
    pub fn from_state(state: &'a AppState) -> Self {
        Self {
            colors: state.palette.for_mode(state.theme_mode),
            opacity: state
                .layout_preset
                .overlay_bg_opacity(state.config.bar.background_opacity),
            shapes: ShapeScale {
                panel: 24.0,
                card: 16.0,
                tile: 16.0,
                segmented: 16.0,
            },
            high_contrast: state.config.accessibility.high_contrast,
        }
    }
}

pub fn panel_shell(
    cmds: &mut Vec<PaintCmd>,
    rect: Rect,
    radii: CornerRadii,
    theme: M3Theme<'_>,
    elevated: bool,
) {
    let colors = theme.colors;
    if elevated {
        let shadow = colors.shadow_color();
        for (blur_radius, offset_y, opacity) in [(12.0, 1.0, 0.08), (7.0, 4.0, 0.14)] {
            cmds.push(PaintCmd::Shadow {
                rect,
                radii,
                blur_radius,
                offset_y,
                color: shadow.with_opacity(opacity),
            });
        }
    }
    let fill = colors
        .surface_container_low_color()
        .with_opacity(theme.opacity);
    let light = colors.on_surface_color();
    let rim = if theme.high_contrast {
        light
    } else {
        colors
            .outline_variant_color()
            .with_opacity(0.38)
            .blend_over(light, 0.08)
    };
    cmds.push(PaintCmd::GradientRect {
        rect,
        radii,
        start: (rect.x, rect.y),
        end: (rect.x, rect.y + rect.h),
        stops: vec![
            (0.0, fill.lerp(Color { a: fill.a, ..light }, 0.065)),
            (1.0, fill),
        ],
        stroke: Some(rim),
        stroke_width: if theme.high_contrast { 2.0 } else { 1.0 },
    });
}

/// Upgrade a fixed-size overlay without moving its existing logical input coordinates.
pub fn frame_surface(spec: &mut SurfaceSpec, theme: M3Theme<'_>) {
    // Large interactive panels use the direct SHM background path rather than shading every pixel twice.
    let ink = theme.colors.on_surface_color();
    spec.corner_radius = spec.corner_radius.max(theme.shapes.panel);
    spec.background = theme
        .colors
        .surface_container_low_color()
        .with_opacity(theme.opacity);
    spec.border_color = if theme.high_contrast {
        ink
    } else {
        theme
            .colors
            .outline_variant_color()
            .with_opacity(0.46)
            .blend_over(ink, 0.08)
    };
    spec.border_width = if theme.high_contrast { 2.0 } else { 1.0 };
}

#[derive(Clone, Copy)]
pub enum TonalLevel {
    Low,
    Container,
    High,
    Highest,
}

fn rounded(cmds: &mut Vec<PaintCmd>, rect: Rect, radius: f32, fill: Color) {
    cmds.push(PaintCmd::RoundedRect {
        rect,
        radius,
        fill: Some(fill),
        stroke: None,
        stroke_width: 0.0,
    });
}

pub fn state_layer(rect: Rect, radius: f32, color: Color, hover: f32) -> PaintCmd {
    PaintCmd::RoundedRect {
        rect,
        radius,
        fill: Some(color.with_opacity(0.08 * hover)),
        stroke: None,
        stroke_width: 0.0,
    }
}

pub fn tonal_card(
    cmds: &mut Vec<PaintCmd>,
    rect: Rect,
    radius: f32,
    level: TonalLevel,
    hover: f32,
    theme: M3Theme<'_>,
) {
    let c = theme.colors;
    let fill = match level {
        TonalLevel::Low => c.surface_container_low_color(),
        TonalLevel::Container => c.surface_container_color(),
        TonalLevel::High => c.surface_container_high_color(),
        TonalLevel::Highest => c.surface_container_highest_color(),
    };
    rounded(
        cmds,
        rect,
        radius,
        fill.blend_over(c.on_surface_color(), 0.08 * hover),
    );
}

pub fn label(
    rect: Rect,
    text: impl Into<String>,
    color: Color,
    size: f32,
    weight: FontWeight,
    align: TextAlign,
) -> PaintCmd {
    PaintCmd::UiText {
        rect,
        text: text.into(),
        color,
        size,
        weight,
        align,
        max_lines: 1,
        ellipsize: true,
        mono: false,
    }
}

#[derive(Clone, Copy)]
pub struct Control<'a> {
    pub rect: Rect,
    pub id: &'a str,
}

impl Control<'_> {
    fn hit(self, hits: &mut Vec<HitTarget>) {
        hits.push(HitTarget {
            rect: self.rect,
            id: self.id.into(),
        });
    }
}

pub fn icon(rect: Rect, kind: IconKind, color: Color, filled: bool) -> PaintCmd {
    if filled {
        PaintCmd::FilledIcon {
            rect,
            kind,
            color,
            level: None,
        }
    } else {
        PaintCmd::Icon {
            rect,
            kind,
            color,
            stroke_width: 1.5,
            level: None,
        }
    }
}

pub struct Tile<'a> {
    pub control: Control<'a>,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub icon: IconKind,
}

pub fn expressive_tile(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    tile: Tile<'_>,
    hover: f32,
    active: f32,
    theme: M3Theme<'_>,
) {
    let c = theme.colors;
    let r = tile.control.rect;
    let active = active.clamp(0.0, 1.0);
    let fg = c
        .on_surface_color()
        .lerp(c.on_primary_container_color(), active);
    let bg = c
        .surface_container_high_color()
        .lerp(c.primary_container_color(), active);
    rounded(
        cmds,
        r,
        theme.shapes.tile + 8.0 * active,
        bg.blend_over(fg, 0.08 * hover),
    );
    let badge = Rect::new(r.x + 10.0, r.y + (r.h - 32.0) * 0.5, 32.0, 32.0);
    rounded(
        cmds,
        badge,
        16.0,
        c.surface_container_highest_color()
            .lerp(c.primary_color(), active),
    );
    cmds.push(icon(
        inset(badge, 7.0),
        tile.icon,
        fg.lerp(c.on_primary_color(), active),
        active >= 0.5,
    ));
    let text_x = r.x + 50.0;
    let text_w = (r.w - 60.0).max(0.0);
    let center = r.y + r.h * 0.5;
    let y = center - if tile.subtitle.is_empty() { 10.0 } else { 18.0 };
    cmds.push(label(
        Rect::new(text_x, y, text_w, 20.0),
        tile.title,
        fg,
        14.0,
        FontWeight::Medium,
        TextAlign::Left,
    ));
    if !tile.subtitle.is_empty() {
        cmds.push(label(
            Rect::new(text_x, center + 2.0, text_w, 16.0),
            tile.subtitle,
            fg.with_opacity(0.85),
            11.0,
            FontWeight::Regular,
            TextAlign::Left,
        ));
    }
    tile.control.hit(hits);
}

pub fn slider_track(cmds: &mut Vec<PaintCmd>, r: Rect, value: f32, accent: Color, inactive: Color) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let center = r.w.min(4.0) * 0.5 + (r.w - 4.0).max(0.0) * value.clamp(0.0, 1.0);
    let split = (center - 5.0).max(0.0);
    let end = (center + 5.0).min(r.w);
    rounded(cmds, Rect::new(r.x, r.y, split, r.h), r.h * 0.5, accent);
    rounded(
        cmds,
        Rect::new(r.x + end, r.y, r.w - end, r.h),
        r.h * 0.5,
        inactive,
    );
    rounded(
        cmds,
        Rect::new(
            r.x + center - 2.0,
            r.y + 3.0,
            r.w.min(4.0),
            (r.h - 6.0).max(0.0),
        ),
        2.0,
        accent,
    );
}

pub struct Slider<'a> {
    pub rect: Rect,
    pub id: Option<&'a str>,
    pub icon: IconKind,
    pub label: &'a str,
    pub accent: Color,
}

pub fn thick_slider(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    slider: Slider<'_>,
    value: f32,
    hover: f32,
    theme: M3Theme<'_>,
) {
    let r = slider.rect;
    let c = theme.colors;
    let badge = Rect::new(r.x, r.y, r.h, r.h);
    rounded(cmds, badge, r.h * 0.5, c.surface_container_high_color());
    cmds.push(icon(
        inset(badge, r.h * 0.22),
        slider.icon,
        slider.accent,
        true,
    ));
    let track = Rect::new(r.x + r.h + 8.0, r.y, (r.w - r.h - 68.0).max(0.0), r.h);
    slider_track(
        cmds,
        track,
        value,
        slider.accent,
        c.surface_container_highest_color()
            .blend_over(c.on_surface_color(), 0.08 * hover),
    );
    cmds.push(PaintCmd::TabularText {
        rect: Rect::new(r.x + r.w - 54.0, r.y, 54.0, r.h),
        text: slider.label.into(),
        color: c.on_surface_color(),
        size: 11.5,
        bold: true,
        align: TextAlign::Right,
    });
    if let Some(id) = slider.id {
        Control { rect: track, id }.hit(hits);
    }
}

pub fn expressive_switch(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    control: Control<'_>,
    on: f32,
    hover: f32,
    theme: M3Theme<'_>,
) {
    let r = control.rect;
    let on = on.clamp(0.0, 1.0);
    let c = theme.colors;
    let fg = c.on_surface_variant_color().lerp(c.on_primary_color(), on);
    let bg = c
        .surface_container_highest_color()
        .lerp(c.primary_color(), on);
    rounded(cmds, r, r.h * 0.5, bg.blend_over(fg, 0.08 * hover));
    let d = r.h * (0.62 + 0.15 * on.max(hover.clamp(0.0, 1.0)));
    let x = r.x + (r.h - d) * 0.5 + (r.w - r.h).max(0.0) * on;
    rounded(cmds, Rect::new(x, r.y + (r.h - d) * 0.5, d, d), d * 0.5, fg);
    control.hit(hits);
}

pub struct Segment<'a> {
    pub control: Control<'a>,
    pub first: bool,
    pub last: bool,
    pub active: f32,
    pub label: &'a str,
    pub icon: Option<IconKind>,
}

pub fn segmented_button(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    segment: Segment<'_>,
    hover: f32,
    theme: M3Theme<'_>,
) {
    let c = theme.colors;
    let r = segment.control.rect;
    let active = segment.active.clamp(0.0, 1.0);
    let outer = theme.shapes.segmented;
    let inner = 5.0 + (outer - 5.0) * active;
    let left = if segment.first { outer } else { inner };
    let right = if segment.last { outer } else { inner };
    let fg = c
        .on_surface_color()
        .lerp(c.on_primary_container_color(), active);
    let bg = c
        .surface_container_high_color()
        .lerp(c.primary_container_color(), active)
        .blend_over(fg, 0.08 * hover);
    cmds.push(PaintCmd::RoundedRectEx {
        rect: r,
        radii: CornerRadii {
            tl: left,
            tr: right,
            br: right,
            bl: left,
        },
        fill: Some(bg),
        stroke: None,
        stroke_width: 0.0,
    });
    let text = if let Some(kind) = segment.icon {
        cmds.push(icon(
            Rect::new(r.x + 8.0, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0),
            kind,
            fg,
            active >= 0.5,
        ));
        Rect::new(r.x + 28.0, r.y, (r.w - 34.0).max(0.0), r.h)
    } else {
        inset(r, 4.0)
    };
    cmds.push(label(
        text,
        segment.label,
        fg,
        12.0,
        FontWeight::Medium,
        TextAlign::Center,
    ));
    segment.control.hit(hits);
}

pub fn badge_chip(cmds: &mut Vec<PaintCmd>, r: Rect, text: &str, fill: Color, fg: Color) {
    rounded(cmds, r, r.h * 0.5, fill);
    cmds.push(label(
        Rect::new(r.x + 4.0, r.y, (r.w - 8.0).max(0.0), r.h),
        text,
        fg,
        11.0,
        FontWeight::Medium,
        TextAlign::Center,
    ));
}

pub fn pill_button(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    control: Control<'_>,
    text: &str,
    hover: f32,
    theme: M3Theme<'_>,
) {
    filter_chip(cmds, hits, control, text, false, hover, theme);
}

pub fn filter_chip(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    control: Control<'_>,
    text: &str,
    selected: bool,
    hover: f32,
    theme: M3Theme<'_>,
) {
    let c = theme.colors;
    let (bg, fg) = if selected {
        (c.primary_container_color(), c.on_primary_container_color())
    } else {
        (c.surface_container_high_color(), c.on_surface_color())
    };
    badge_chip(
        cmds,
        control.rect,
        text,
        bg.blend_over(fg, hover * 0.08),
        fg,
    );
    control.hit(hits);
}

pub fn icon_button(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    control: Control<'_>,
    kind: IconKind,
    selected: bool,
    hover: f32,
    theme: M3Theme<'_>,
) {
    let c = theme.colors;
    let r = control.rect;
    let (fill, fg) = if selected {
        (c.primary_container_color(), c.on_primary_container_color())
    } else {
        (c.surface_container_high_color(), c.on_surface_color())
    };
    rounded(cmds, r, r.h * 0.5, fill.blend_over(fg, 0.08 * hover));
    cmds.push(icon(inset(r, r.h * 0.24), kind, fg, selected));
    control.hit(hits);
}

pub fn list_row(
    cmds: &mut Vec<PaintCmd>,
    hits: &mut Vec<HitTarget>,
    control: Control<'_>,
    text: &str,
    hover: f32,
    theme: M3Theme<'_>,
) {
    let r = control.rect;
    tonal_card(
        cmds,
        r,
        theme.shapes.card,
        TonalLevel::Container,
        hover,
        theme,
    );
    cmds.push(label(
        inset(r, 8.0),
        text,
        theme.colors.on_surface_color(),
        14.0,
        FontWeight::Regular,
        TextAlign::Left,
    ));
    control.hit(hits);
}

fn inset(r: Rect, pad: f32) -> Rect {
    Rect::new(
        r.x + pad,
        r.y + pad,
        (r.w - 2.0 * pad).max(0.0),
        (r.h - 2.0 * pad).max(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_hit_coordinates_track_the_value_not_the_badge() {
        let state = AppState::new(crate::Config::default());
        let theme = M3Theme::from_state(&state);
        let mut cmds = Vec::new();
        let mut hits = Vec::new();
        thick_slider(
            &mut cmds,
            &mut hits,
            Slider {
                rect: Rect::new(10.0, 10.0, 230.0, 30.0),
                id: Some("volume"),
                icon: IconKind::Volume,
                label: "50%",
                accent: theme.colors.primary_color(),
            },
            0.5,
            0.0,
            theme,
        );
        assert_eq!(hits[0].rect, Rect::new(48.0, 10.0, 132.0, 30.0));
        assert!(!hits[0].rect.contains(20.0, 20.0));
    }

    #[test]
    fn combined_panel_shadows_stay_below_blur_threshold() {
        let state = AppState::new(crate::Config::default());
        let mut cmds = Vec::new();
        panel_shell(
            &mut cmds,
            Rect::new(14.0, 14.0, 200.0, 40.0),
            CornerRadii::uniform(20.0),
            M3Theme::from_state(&state),
            true,
        );
        let shadow_alpha: u32 = cmds
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCmd::Shadow { color, .. } => Some(u32::from(color.a)),
                _ => None,
            })
            .sum();
        assert!((1..64).contains(&shadow_alpha));
    }
}
