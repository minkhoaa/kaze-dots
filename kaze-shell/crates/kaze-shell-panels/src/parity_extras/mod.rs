#![deny(clippy::unwrap_used)]

mod clipboard;
mod keybinds;
mod osd_toast_cal_switcher;
mod overview;
mod theme_hub;
mod vm_hub;
mod wallpaper;

pub use clipboard::{
    render_clipboard_measured, render_clipboard_parity, ClipboardEntry, ClipboardFilter,
    ClipboardMetrics, ClipboardPane, ClipboardState,
};
pub use keybinds::{
    keybinds_content_extent, keybinds_filtered_indices, keybinds_groups, render_keybinds_parity,
    KeybindItem, KeybindsState,
};
pub use osd_toast_cal_switcher::{
    render_calendar_measured, render_calendar_parity, render_osd_parity,
    render_osd_parity_configured, render_switcher_parity, render_toast_parity, CalendarEvent,
    CalendarState, LockKey, OsdConfig, OsdKind, OsdState, PrivacyDevice, SwitcherItem,
    SwitcherMode, SwitcherState, ToastAction, ToastState, ToastUrgency,
};
pub use overview::{
    render_overview_parity, OverviewState, OverviewWindowCard, OverviewWorkspaceCard,
};
pub use theme_hub::{
    render_theme_hub_parity, theme_hub_filtered_palette_indices, theme_hub_filtered_preset_indices,
    ThemeHubPalette, ThemeHubPreset, ThemeHubState, ThemeHubTab,
};
pub use vm_hub::{
    render_vm_hub_parity, vm_hub_drawer_height, vm_hub_instances_extent, VmHubDistro, VmHubItem,
    VmHubLayout, VmHubSnapshotItem, VmHubState, VmHubTab, VmSizePreset, DEFAULT_VM_DISTROS,
};
pub use wallpaper::{render_wallpaper_parity, WallpaperState, WallpaperTile};

use kaze_render::core::styles::{ColorF, Radii, RectCutout, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_render::{with_exact_text, PaintScene, Scene};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, ControlTheme, Label, TextInput,
    TextInputStyle,
};
use kaze_ui::kit_layout::{
    ColorSpec, OverlayScrollbar, PopupChrome, RuntimeStyle, ScrollState, ScrollbarGeometry, Style,
    UiPaintBuilder,
};
use kaze_ui::{Axis, ColorRole, HitRegion, Palette, Point, Rect, Size};

pub type ParitySurface = (Scene, Vec<HitRegion>);

#[derive(Clone, Debug)]
pub struct ExtraStyle {
    pub runtime: RuntimeStyle,
    pub font_family: String,
    pub ui_scale: f32,
    pub font_scale: f32,
    pub buffer_scale: f32,
    pub panel_opacity: f32,
    pub card_opacity: f32,
    pub shadow: ShadowStyle,
}

impl Default for ExtraStyle {
    fn default() -> Self {
        Self {
            runtime: RuntimeStyle::default(),
            font_family: String::new(),
            ui_scale: 1.0,
            font_scale: 1.0,
            buffer_scale: 1.0,
            panel_opacity: 1.0,
            card_opacity: 1.0,
            shadow: ShadowStyle::default(),
        }
    }
}

pub fn vertical_scrollbar_geometry(
    viewport: Rect,
    content_extent: f32,
    offset: f32,
    rtl: bool,
    scale: f32,
    expanded: bool,
    reduced_motion: bool,
) -> Option<ScrollbarGeometry> {
    let mut bar = OverlayScrollbar::default();
    bar.set_hovered(expanded, reduced_motion);
    if !reduced_motion {
        let _ = bar.tick(Style::ANIM_NORMAL as f32);
    }
    bar.track_and_thumb_rects(viewport, content_extent, offset, Axis::Vertical, rtl, scale)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Interaction<'a> {
    pub hovered: Option<&'a str>,
    pub pressed: Option<&'a str>,
    pub focused: Option<&'a str>,
}

impl Interaction<'_> {
    fn control(self, id: &str) -> ControlState {
        ControlState {
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id),
            focused: self.focused == Some(id),
            ..ControlState::default()
        }
    }
}

#[derive(Clone, Copy)]
struct Draw<'a> {
    style: &'a ExtraStyle,
    input: Interaction<'a>,
}

impl Draw<'_> {
    fn expressive(self) -> bool {
        is_expressive_tonal(self.style)
    }

    fn px(self, value: f32) -> f32 {
        value * positive(self.style.ui_scale)
    }

    fn label<'a>(
        self,
        canvas: &ControlCanvas<'_>,
        text: &'a str,
        font: f32,
        weight: u16,
        role: ColorRole,
    ) -> Label<'a>
    where
        Self: 'a,
    {
        let boosted_weight = if self.expressive() {
            match weight {
                0..=450 => 500,
                451..=600 => 600,
                _ => 700,
            }
        } else {
            match weight {
                0..=550 => 600,
                551..=650 => 700,
                _ => 800,
            }
        };
        Label {
            family: &self.style.font_family,
            size: self.px(font),
            weight: boosted_weight,
            color: Some(canvas.color(role)),
            ellipsis: true,
            ..Label::new(text)
        }
    }

    fn button(self, canvas: &mut ControlCanvas<'_>, mut button: Button<'_>, bounds: Rect) {
        button.state = self.input.control(button.id);
        if self.expressive() {
            self.draw_expressive_button(canvas, button, bounds);
            return;
        }
        let start = canvas.ops.len();
        button.draw(canvas, bounds);
        for op in &mut canvas.ops[start..] {
            if let kaze_render::PaintOp::Text { payload, .. } = op {
                payload.font_family.clone_from(&self.style.font_family);
            }
        }
    }

    fn draw_expressive_button(
        self,
        canvas: &mut ControlCanvas<'_>,
        button: Button<'_>,
        bounds: Rect,
    ) {
        use ColorRole::*;
        let state = button.state;
        let radius = button.radii.unwrap_or_else(|| {
            if bounds.height <= self.px(Style::CONTROL_HEIGHT_LG) + 1.0 {
                Radii::uniform(bounds.width.min(bounds.height) * 0.5)
            } else {
                Radii::uniform(canvas.theme.radius(Style::RADIUS_LG))
            }
        });
        let text = if button.variant == ButtonVariant::IconOnly {
            ""
        } else {
            button.label
        };
        let opacity = self.style.card_opacity.clamp(0.0, 1.0);
        let (mut fill, mut content) = match button.variant {
            ButtonVariant::Primary | ButtonVariant::TabActive => {
                let bg = canvas.color(Primary);
                let fg = canvas.color(OnPrimary);
                let bg = if state.disabled {
                    bg
                } else if state.pressed {
                    bg.lerp_srgb(fg, 0.16)
                } else if state.hovered {
                    bg.lerp_srgb(fg, 0.08)
                } else {
                    bg
                };
                (bg, fg)
            }
            ButtonVariant::Danger => {
                if !state.disabled && (state.hovered || state.pressed) {
                    let bg = canvas.color(Error);
                    let fg = canvas.color(OnError);
                    let bg = if state.pressed {
                        bg.lerp_srgb(fg, 0.12)
                    } else {
                        bg
                    };
                    (bg, fg)
                } else {
                    (canvas.color(ErrorContainer), canvas.color(OnErrorContainer))
                }
            }
            ButtonVariant::Tonal | ButtonVariant::Secondary | ButtonVariant::Outline => {
                if !state.disabled && state.pressed {
                    (
                        canvas.color(SecondaryContainer),
                        canvas.color(OnSecondaryContainer),
                    )
                } else if !state.disabled && state.hovered {
                    (
                        canvas.color(SurfaceContainerHigh).multiply_alpha(opacity),
                        canvas.color(OnSurface),
                    )
                } else {
                    (
                        canvas.color(SurfaceContainer).multiply_alpha(opacity),
                        canvas.color(OnSurface),
                    )
                }
            }
            ButtonVariant::Ghost | ButtonVariant::IconOnly | ButtonVariant::Tab => {
                if !state.disabled && state.pressed {
                    (
                        canvas.color(SecondaryContainer),
                        canvas.color(OnSecondaryContainer),
                    )
                } else if !state.disabled && state.hovered {
                    (
                        canvas.color(SurfaceContainerHigh).multiply_alpha(opacity),
                        canvas.color(OnSurface),
                    )
                } else {
                    let fg = if text.is_empty() {
                        canvas.color(OnSurfaceVariant)
                    } else {
                        canvas.color(OnSurface)
                    };
                    (ColorF::transparent(), fg)
                }
            }
        };
        if state.disabled {
            fill = fill.multiply_alpha(Style::DISABLED_ALPHA);
            content = content.multiply_alpha(Style::DISABLED_ALPHA);
        }
        let border = (state.focused && !state.disabled)
            .then(|| (canvas.color(Primary), self.px(Style::FOCUS_RING_WIDTH)));
        canvas.frame(bounds, radius, fill, border);
        canvas.hit(button.id, bounds, state);
        let font = button
            .font_size
            .unwrap_or_else(|| self.px(Style::FONT_SIZE_BODY));
        let side = button
            .glyph_size
            .unwrap_or_else(|| self.px(Style::BASE_GLYPH_SIZE))
            .round();
        let pad_x = button
            .padding_x
            .unwrap_or_else(|| {
                self.px(if text.is_empty() {
                    Style::SPACE_XS
                } else {
                    Style::SPACE_MD
                })
            })
            .min(bounds.width * 0.35);
        let row = inset(bounds, pad_x, 0.0);
        let gap = self.px(Style::SPACE_XS);
        let label = Label {
            family: &self.style.font_family,
            size: font,
            weight: if matches!(
                button.variant,
                ButtonVariant::Primary | ButtonVariant::TabActive
            ) {
                700
            } else {
                600
            },
            color: Some(content),
            ellipsis: true,
            ..Label::new(text)
        };
        canvas.clipped(bounds, 0.0, |canvas| {
            let (leading, trailing) = if canvas.rtl {
                (button.trailing, button.leading)
            } else {
                (button.leading, button.trailing)
            };
            let icon_count = usize::from(leading.is_some()) + usize::from(trailing.is_some());
            let spacing = icon_count.saturating_sub(usize::from(text.is_empty())) as f32 * gap;
            let label_w = if text.is_empty() {
                0.0
            } else {
                label
                    .measure(canvas, None)
                    .width
                    .min((row.width - side * icon_count as f32 - spacing).max(0.0))
            };
            let total_w = label_w + side * icon_count as f32 + spacing;
            let free = (row.width - total_w).max(0.0);
            let mut x = row.x
                + match button.align {
                    TextAlign::Start if canvas.rtl => free,
                    TextAlign::End if !canvas.rtl => free,
                    TextAlign::Center => free * 0.5,
                    _ => 0.0,
                };
            let glyph_y = row.y + (row.height - side) * 0.5;
            if let Some(glyph) = leading {
                canvas.glyph(rect(x, glyph_y, side, side), glyph, side, content);
                x += side
                    + if !text.is_empty() || trailing.is_some() {
                        gap
                    } else {
                        0.0
                    };
            }
            if !text.is_empty() {
                label.draw(canvas, rect(x, row.y, label_w, row.height));
                x += label_w;
            }
            if let Some(glyph) = trailing {
                if !text.is_empty() {
                    x += gap;
                }
                canvas.glyph(rect(x, glyph_y, side, side), glyph, side, content);
            }
            if let Some(badge_text) = button.badge.filter(|s| !s.is_empty()) {
                let badge_fg = canvas
                    .color(Surface)
                    .lerp_srgb(fill, unit(fill.a))
                    .with_alpha(1.0);
                let badge_label = Label {
                    family: &self.style.font_family,
                    size: self.px(Style::FONT_SIZE_CAPTION * 0.85),
                    weight: 700,
                    color: Some(badge_fg),
                    align: TextAlign::Center,
                    ..Label::new(badge_text)
                };
                let size = badge_label.measure(canvas, None);
                let bw = size.width + self.px(Style::SPACE_XS + 2.0) * 2.0;
                let bh = size.height + self.px(Style::SPACE_XS) * 2.0;
                let badge = rect(bounds.x + bounds.width - bw, bounds.y, bw, bh);
                canvas.rect(badge, bh * 0.5, content);
                badge_label.draw(canvas, badge);
            }
        });
    }

    fn icon(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        glyph: &str,
        bounds: Rect,
        variant: ButtonVariant,
        size: f32,
    ) {
        self.button(
            canvas,
            Button {
                leading: Some(glyph),
                glyph_size: Some(self.px(size)),
                padding_x: Some(self.px(Style::SPACE_XS)),
                ..Button::new(id, "", variant)
            },
            bounds,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn search_with_state(
        self,
        canvas: &mut ControlCanvas<'_>,
        bounds: Rect,
        text_input: Option<&TextInput>,
        query: &str,
        cursor: Option<usize>,
        placeholder: &str,
        autofocus: bool,
        clear_button: bool,
        now_ms: u64,
    ) {
        self.search_field(
            canvas,
            "filter",
            bounds,
            text_input,
            query,
            cursor,
            placeholder,
            autofocus,
            clear_button,
            now_ms,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn search_field(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        bounds: Rect,
        text_input: Option<&TextInput>,
        query: &str,
        cursor: Option<usize>,
        placeholder: &str,
        autofocus: bool,
        clear_button: bool,
        now_ms: u64,
    ) {
        let mut input = text_input.cloned().unwrap_or_else(|| {
            let mut ti = TextInput::new(query);
            if let Some(pos) = cursor {
                let mut at = pos.min(query.len());
                while at > 0 && !query.is_char_boundary(at) {
                    at -= 1;
                }
                ti.set_selection(at, at);
            }
            ti
        });
        if input.placeholder.is_empty() {
            input.placeholder = placeholder.to_owned();
        }
        let mut state = self.input.control(id);
        state.focused |= autofocus && self.input.focused.is_none();
        if state.focused && !input.focused() {
            input.focus(true, now_ms);
        }
        let clear_id = format!("{id}/clear");
        let clear_hovered = self.input.hovered == Some(clear_id.as_str());
        if self.expressive() {
            let fill_role = if state.focused {
                ColorRole::SurfaceContainerHighest
            } else {
                ColorRole::SurfaceContainerHigh
            };
            let border = self.style.runtime.input_borders.then(|| {
                (
                    canvas.color(if state.focused {
                        ColorRole::Primary
                    } else {
                        ColorRole::OutlineVariant
                    }),
                    self.px(if state.focused {
                        Style::FOCUS_RING_WIDTH
                    } else {
                        Style::BORDER_WIDTH
                    }),
                )
            });
            canvas.frame(
                bounds,
                Radii::uniform(bounds.height * 0.5),
                canvas
                    .color(fill_role)
                    .multiply_alpha(self.style.card_opacity),
                border,
            );
            let show_icon = bounds.width >= self.px(120.0);
            let text_bounds = if show_icon {
                let icon_pad = self.px(Style::SPACE_MD);
                let icon_size = self.px(Style::FONT_SIZE_BODY);
                let icon_x = if canvas.rtl {
                    right(bounds) - icon_pad - icon_size
                } else {
                    bounds.x + icon_pad
                };
                let icon_rect = rect(icon_x, bounds.y, icon_size, bounds.height);
                canvas.glyph(
                    icon_rect,
                    "search",
                    icon_size,
                    canvas.color(if state.focused {
                        ColorRole::Primary
                    } else {
                        ColorRole::OnSurfaceVariant
                    }),
                );
                let shift = icon_pad + icon_size - self.px(Style::SPACE_XS);
                if canvas.rtl {
                    rect(
                        bounds.x,
                        bounds.y,
                        (bounds.width - shift).max(1.0),
                        bounds.height,
                    )
                } else {
                    rect(
                        bounds.x + shift,
                        bounds.y,
                        (bounds.width - shift).max(1.0),
                        bounds.height,
                    )
                }
            } else {
                bounds
            };
            let hit_start = canvas.hits.len();
            input.draw(
                canvas,
                id,
                text_bounds,
                TextInputStyle {
                    font_family: &self.style.font_family,
                    clear_button,
                    clear_hovered,
                    frame_visible: false,
                    surface_opacity: self.style.card_opacity,
                    ..TextInputStyle::default()
                },
                state,
                now_ms,
            );
            for hit in &mut canvas.hits[hit_start..] {
                if hit.id == id {
                    hit.rect = bounds;
                    break;
                }
            }
            return;
        }
        input.draw(
            canvas,
            id,
            bounds,
            TextInputStyle {
                font_family: &self.style.font_family,
                clear_button,
                clear_hovered,
                surface_opacity: self.style.card_opacity,
                ..TextInputStyle::default()
            },
            state,
            now_ms,
        );
    }

    fn scroll(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        bounds: Rect,
        extent: f32,
        offset: f32,
        draw: impl FnOnce(&mut ControlCanvas<'_>, f32),
    ) {
        let mut scroll = ScrollState::default();
        scroll.set_extents(bounds.height, extent);
        scroll.set_offset(offset);
        canvas.clipped(bounds, 0.0, |canvas| {
            draw(canvas, scroll.offset());
            let track_id = format!("{id}:track");
            let active = self.input.hovered == Some(id)
                || self.input.pressed == Some(id)
                || self.input.hovered == Some(track_id.as_str());
            let mut bar = OverlayScrollbar::default();
            bar.set_hovered(active, true);
            if let Some(bar) = bar.track_and_thumb_rects(
                bounds,
                extent,
                scroll.offset(),
                Axis::Vertical,
                canvas.rtl,
                self.px(1.0),
            ) {
                if self.expressive() {
                    if active {
                        canvas.rect(
                            bar.track,
                            bar.radius,
                            canvas
                                .color(ColorRole::SurfaceContainerHigh)
                                .multiply_alpha(0.65),
                        );
                    }
                    canvas.rect(
                        bar.thumb,
                        bar.radius,
                        canvas
                            .color(if active {
                                ColorRole::Primary
                            } else {
                                ColorRole::OnSurfaceVariant
                            })
                            .multiply_alpha(if active { 0.72 } else { 0.42 }),
                    );
                } else {
                    canvas.rect(
                        bar.track,
                        bar.radius,
                        ColorSpec::SCROLLBAR_TRACK.resolve(canvas.palette.0),
                    );
                    canvas.rect(
                        bar.thumb,
                        bar.radius,
                        ColorSpec::SCROLLBAR_THUMB.resolve(canvas.palette.0),
                    );
                }
                canvas.hit(&track_id, bar.track_hit, self.input.control(&track_id));
                canvas.hit(id, bar.thumb_hit, self.input.control(id));
            }
        });
    }
}

fn render_surface(
    palette: &Palette,
    style: &ExtraStyle,
    size: Size,
    draw: impl FnOnce(&mut ControlCanvas<'_>),
) -> ParitySurface {
    let mut ops = Vec::new();
    let mut hits = Vec::new();
    let scale = positive(style.buffer_scale);
    let theme = ControlTheme {
        button_borders: style.runtime.button_borders,
        card_borders: style.runtime.card_borders,
        input_borders: style.runtime.input_borders,
        popup_borders: style.runtime.popup_borders,
        corner_radius_scale: style.runtime.corner_radius_scale(),
        content_scale: positive(style.ui_scale),
        font_scale: positive(style.font_scale),
    };
    with_exact_text(|engine| {
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, engine);
        canvas.text_scale = scale;
        canvas.font_family.clone_from(&style.font_family);
        canvas.rtl = style.runtime.rtl;
        draw(&mut canvas);
    });
    (
        Scene::from_paint_scene(PaintScene {
            width: size.width.ceil() as u32,
            height: size.height.ceil() as u32,
            scale,
            ops,
        }),
        hits,
    )
}

fn is_expressive_tonal(style: &ExtraStyle) -> bool {
    !style.runtime.popup_borders
        && !style.runtime.card_borders
        && !style.runtime.button_borders
        && style.runtime.corner_radius_scale() > 1.0
}

struct PopupFrame {
    radius: f32,
    opacity: f32,
    fill: ColorRole,
    border: Option<(ColorRole, f32)>,
    pill: bool,
}

fn render_popup(
    palette: &Palette,
    style: &ExtraStyle,
    width: f32,
    height: f32,
    frame: PopupFrame,
    draw: impl FnOnce(&mut ControlCanvas<'_>, Rect),
) -> ParitySurface {
    let popup = PopupChrome::new(Size { width, height }, style.shadow, true, &style.runtime);
    let (w, h) = popup.surface_size();
    let bounds = popup.content_rect();
    render_surface(
        palette,
        style,
        Size {
            width: w as f32,
            height: h as f32,
        },
        |canvas| {
            let radius = if frame.pill {
                bounds.height.min(bounds.width) * 0.5
            } else {
                canvas
                    .theme
                    .radius(frame.radius)
                    .min(bounds.height.min(bounds.width) * 0.5)
            };
            if popup.bleed().left > 0 {
                shadow(canvas, style, bounds, radius, frame.opacity);
            }
            canvas.frame(
                bounds,
                Radii::uniform(radius),
                canvas.color(frame.fill).multiply_alpha(frame.opacity),
                frame
                    .border
                    .map(|(role, width)| (canvas.color(role), width)),
            );
            canvas.clipped(bounds, radius, |canvas| draw(canvas, bounds));
        },
    )
}

fn panel_frame(style: &ExtraStyle) -> PopupFrame {
    PopupFrame {
        opacity: style.panel_opacity,
        radius: if is_expressive_tonal(style) {
            Style::RADIUS_XL + Style::SPACE_XS
        } else {
            Style::RADIUS_XL
        },
        fill: ColorRole::Surface,
        border: style.runtime.popup_borders.then_some((
            ColorRole::OutlineVariant,
            Style::BORDER_WIDTH * positive(style.ui_scale),
        )),
        pill: false,
    }
}

fn shadow(
    canvas: &mut ControlCanvas<'_>,
    style: &ExtraStyle,
    bounds: Rect,
    radius: f32,
    opacity: f32,
) {
    let mut builder = UiPaintBuilder::new(canvas.palette.0, &style.runtime);
    builder.surface_shadow(
        RectCutout {
            rect: kaze_render::Rect::new(bounds.x, bounds.y, bounds.width, bounds.height),
            radii: Radii::uniform(radius),
            ..RectCutout::default()
        },
        style.shadow,
        opacity,
        None,
    );
    canvas.ops.extend(builder.finish().0);
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width: width.max(0.0),
        height: height.max(0.0),
    }
}

fn inset(bounds: Rect, x: f32, y: f32) -> Rect {
    rect(
        bounds.x + x,
        bounds.y + y,
        bounds.width - 2.0 * x,
        bounds.height - 2.0 * y,
    )
}

fn center(bounds: Rect, width: f32, height: f32) -> Rect {
    inset(
        bounds,
        (bounds.width - width) * 0.5,
        (bounds.height - height) * 0.5,
    )
}

fn centered(label: Label<'_>) -> Label<'_> {
    Label {
        align: TextAlign::Center,
        ..label
    }
}

fn right(bounds: Rect) -> f32 {
    bounds.x + bounds.width
}
fn bottom(bounds: Rect) -> f32 {
    bounds.y + bounds.height
}
fn positive(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        1.0
    }
}
fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn color_frame(
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    radius: f32,
    role: ColorRole,
    opacity: f32,
    border: Option<(ColorF, f32)>,
) {
    canvas.frame(
        bounds,
        Radii::uniform(canvas.theme.radius(radius)),
        canvas.color(role).multiply_alpha(opacity),
        border,
    );
}

fn tonal_card_border(
    canvas: &ControlCanvas<'_>,
    role: ColorRole,
    width: f32,
) -> Option<(ColorF, f32)> {
    canvas
        .theme
        .card_borders
        .then(|| (canvas.color(role), width))
}

#[cfg(test)]
mod tests;
