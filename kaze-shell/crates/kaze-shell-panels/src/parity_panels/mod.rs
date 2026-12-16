mod control_center;
mod launcher;

pub use self::control_center::{
    place_notification_reply_caret, render_control_center, render_control_center_measured,
    render_control_center_with_metrics, slider_fraction_for_x, AudioDevice, AudioMenuTarget,
    AudioStream, BluetoothDevice, BluetoothDeviceState, BluetoothPairingKind,
    BluetoothPairingPrompt, ControlCenterMetrics, ControlCenterRenderConfig,
    ControlCenterRenderState, ControlCenterScrollMetrics, DashboardProcess, HomeShortcutConfig,
    ModemInfo, MonitorDisplay, NetworkAccessPoint, NetworkPasswordPrompt, NotificationEntry,
    NotificationMeta, NotificationPeriod, PeripheralBattery, ScreenTimeApp, SidebarMode,
    SystemDisk, VpnConnection, WeatherForecastRow,
};
pub use self::launcher::{
    launcher_layout_metrics, render_launcher, LauncherContextMenu, LauncherLayout,
    LauncherLayoutMetrics, LauncherProviderOverviewItem, LauncherRenderConfig, LauncherRenderState,
    SearchPosition,
};

use kaze_render::core::styles::{ColorF, Radii, RectCutout, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_render::{with_exact_text, PaintOp, PaintScene, Scene};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, ControlTheme, Label, Segment, Segmented,
};
use kaze_ui::kit_layout::{
    ColorSpec, OverlayScrollbar, PopupChrome, RuntimeStyle, ScrollState, ScrollbarGeometry, Style,
    UiPaintBuilder,
};
use kaze_ui::{Axis, ColorRole, HitRegion, Palette, Rect, Size};

#[derive(Clone, Debug)]
pub struct PanelRenderStyle {
    pub runtime: RuntimeStyle,
    pub font_family: String,
    pub content_scale: f32,
    pub font_scale: f32,
    pub buffer_scale: f32,
    pub background_opacity: f32,
    pub card_opacity: f32,
    pub shadow: ShadowStyle,
    pub reduced_motion: bool,
}

impl Default for PanelRenderStyle {
    fn default() -> Self {
        Self {
            runtime: RuntimeStyle::default(),
            font_family: String::new(),
            content_scale: 1.0,
            font_scale: 1.0,
            buffer_scale: 1.0,
            background_opacity: 1.0,
            card_opacity: 1.0,
            shadow: ShadowStyle::default(),
            reduced_motion: false,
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
    let mut scrollbar = OverlayScrollbar::default();
    scrollbar.set_hovered(expanded, reduced_motion);
    if !reduced_motion {
        let _ = scrollbar.tick(Style::ANIM_NORMAL as f32);
    }
    scrollbar.track_and_thumb_rects(viewport, content_extent, offset, Axis::Vertical, rtl, scale)
}

impl PanelRenderStyle {
    fn popup(&self, width: f32, height: f32, shadow_enabled: bool) -> PopupChrome {
        PopupChrome::new(
            Size {
                width: width * self.scale(),
                height: height * self.scale(),
            },
            self.shadow,
            shadow_enabled,
            &self.runtime,
        )
    }

    fn scale(&self) -> f32 {
        if self.content_scale.is_finite() && self.content_scale > 0.0 {
            self.content_scale
        } else {
            1.0
        }
    }

    fn theme(&self) -> ControlTheme {
        ControlTheme {
            button_borders: self.runtime.button_borders,
            card_borders: self.runtime.card_borders,
            input_borders: self.runtime.input_borders,
            popup_borders: self.runtime.popup_borders,
            corner_radius_scale: self.runtime.corner_radius_scale(),
            content_scale: self.scale(),
            font_scale: if self.font_scale.is_finite() && self.font_scale > 0.0 {
                self.font_scale
            } else {
                1.0
            },
        }
    }

    pub(super) fn is_tonal_expressive(&self) -> bool {
        self.runtime.corner_radius_scale() > 1.0
            && !self.runtime.card_borders
            && !self.runtime.button_borders
            && !self.runtime.popup_borders
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum SurfaceLevel {
    #[default]
    Panel,
    Card,
    CardHigh,
    Secondary,
}

#[derive(Clone, Copy, Debug)]
struct StyledButton<'a> {
    id: &'a str,
    label: &'a str,
    leading: Option<&'a str>,
    variant: ButtonVariant,
    state: ControlState,
    surface: SurfaceLevel,
    font_size: Option<f32>,
    glyph_size: Option<f32>,
    padding_x: Option<f32>,
    radii: Option<Radii>,
    pill: bool,
}

impl<'a> StyledButton<'a> {
    fn new(id: &'a str, label: &'a str, variant: ButtonVariant) -> Self {
        Self {
            id,
            label,
            leading: None,
            variant,
            state: ControlState::default(),
            surface: SurfaceLevel::Panel,
            font_size: None,
            glyph_size: None,
            padding_x: None,
            radii: None,
            pill: true,
        }
    }
}

struct SegmentControl<'a> {
    id: &'a str,
    bounds: Rect,
    labels: &'a [&'a str],
    selected: usize,
    compact: bool,
    on_card: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PanelInteraction<'a> {
    pub hovered: Option<&'a str>,
    pub pressed: Option<&'a str>,
    pub focused: Option<&'a str>,
}

impl PanelInteraction<'_> {
    fn state(self, id: &str) -> ControlState {
        ControlState {
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id),
            focused: self.focused == Some(id),
            ..ControlState::default()
        }
    }
}

#[derive(Clone, Copy)]
struct Painter<'a> {
    style: &'a PanelRenderStyle,
    interaction: PanelInteraction<'a>,
}

impl<'a> Painter<'a> {
    fn px(self, token: f32) -> f32 {
        token * self.style.scale()
    }

    fn tonal_expressive(self) -> bool {
        self.style.is_tonal_expressive()
    }

    fn panel_radius(self, canvas: &ControlCanvas<'_>) -> f32 {
        if self.tonal_expressive() {
            canvas.theme.radius(19.35).min(self.px(28.0))
        } else {
            canvas.theme.radius(Style::RADIUS_XL)
        }
    }

    fn card_radius(self, canvas: &ControlCanvas<'_>) -> f32 {
        if self.tonal_expressive() {
            canvas.theme.radius(12.5).min(self.px(20.0))
        } else {
            canvas.theme.radius(Style::RADIUS_XL)
        }
    }

    fn row_radius(self, canvas: &ControlCanvas<'_>) -> f32 {
        if self.tonal_expressive() {
            canvas.theme.radius(11.0).min(self.px(16.0))
        } else {
            canvas.theme.radius(Style::RADIUS_MD)
        }
    }

    fn tonal_fill(
        self,
        canvas: &ControlCanvas<'_>,
        parent: ColorRole,
        preferred: ColorRole,
        fallback: ColorRole,
    ) -> ColorF {
        let base = canvas.color(parent);
        let pref = canvas.color(preferred);
        if color_delta(base, pref) >= 0.018 {
            pref
        } else {
            canvas.color(fallback)
        }
    }

    fn label(
        self,
        canvas: &ControlCanvas<'_>,
        text: &'a str,
        size: f32,
        weight: u16,
        role: ColorRole,
    ) -> Label<'a> {
        let resolved_weight = if self.tonal_expressive() {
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
            size: self.px(size),
            weight: resolved_weight,
            color: Some(canvas.color(role)),
            ellipsis: true,
            ..Label::new(text)
        }
    }

    fn card_surface(
        self,
        canvas: &mut ControlCanvas<'_>,
        bounds: Rect,
        role: ColorRole,
        radius: f32,
    ) {
        canvas.frame(
            bounds,
            Radii::uniform(radius),
            canvas
                .color(role)
                .multiply_alpha(self.style.card_opacity.clamp(0.0, 1.0)),
            canvas
                .theme
                .card_borders
                .then(|| (canvas.color(ColorRole::OutlineVariant), Style::BORDER_WIDTH)),
        );
    }

    fn card(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        self.card_surface(
            canvas,
            bounds,
            ColorRole::SurfaceContainer,
            self.card_radius(canvas),
        );
    }

    fn nested_row(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        if self.tonal_expressive() {
            let fill = self
                .tonal_fill(
                    canvas,
                    ColorRole::SurfaceContainer,
                    ColorRole::SurfaceContainerHigh,
                    ColorRole::SurfaceContainerHighest,
                )
                .multiply_alpha(self.style.card_opacity.clamp(0.0, 1.0));
            canvas.rect(bounds, self.row_radius(canvas), fill);
        } else {
            canvas.rect(
                bounds,
                canvas.theme.radius(Style::RADIUS_MD),
                canvas.color(ColorRole::Surface),
            );
        }
    }

    fn pill_input_frame(
        self,
        canvas: &mut ControlCanvas<'_>,
        bounds: Rect,
        surface: SurfaceLevel,
        focused: bool,
        hovered: bool,
    ) {
        let fill = match surface {
            SurfaceLevel::Panel => {
                if focused || hovered {
                    self.tonal_fill(
                        canvas,
                        ColorRole::SurfaceContainer,
                        ColorRole::SurfaceContainerHigh,
                        ColorRole::SurfaceContainerHighest,
                    )
                } else {
                    canvas.color(ColorRole::SurfaceContainer)
                }
            }
            SurfaceLevel::Card | SurfaceLevel::CardHigh | SurfaceLevel::Secondary => {
                if focused {
                    canvas.color(ColorRole::SurfaceContainerHighest)
                } else {
                    self.tonal_fill(
                        canvas,
                        ColorRole::SurfaceContainer,
                        ColorRole::SurfaceContainerHigh,
                        ColorRole::SurfaceContainerHighest,
                    )
                }
            }
        };
        let border = (focused && canvas.theme.input_borders).then(|| {
            (
                canvas.color(ColorRole::Primary),
                self.px(Style::FOCUS_RING_WIDTH),
            )
        });
        canvas.frame(
            bounds,
            Radii::uniform(pill_radius(bounds)),
            fill.multiply_alpha(self.style.card_opacity.clamp(0.0, 1.0)),
            border,
        );
    }

    fn draw_button(self, canvas: &mut ControlCanvas<'_>, button: StyledButton<'_>, bounds: Rect) {
        if !self.tonal_expressive() {
            Button {
                leading: button.leading,
                state: button.state,
                font_size: button.font_size,
                glyph_size: button.glyph_size,
                padding_x: button.padding_x,
                radii: button.radii,
                ..Button::new(button.id, button.label, button.variant)
            }
            .draw(canvas, bounds);
            return;
        }
        let state = button.state;
        let radius = if button.pill {
            Radii::uniform(pill_radius(bounds))
        } else {
            button
                .radii
                .unwrap_or_else(|| Radii::uniform(self.row_radius(canvas)))
        };
        let opacity = self.style.card_opacity.clamp(0.0, 1.0);
        let (base_fill, hover_fill, hover_fg) = match button.surface {
            SurfaceLevel::Panel => (
                canvas.color(ColorRole::SurfaceContainer),
                self.tonal_fill(
                    canvas,
                    ColorRole::SurfaceContainer,
                    ColorRole::SurfaceContainerHigh,
                    ColorRole::SurfaceContainerHighest,
                ),
                canvas.color(ColorRole::OnSurface),
            ),
            SurfaceLevel::Card => {
                let base = self.tonal_fill(
                    canvas,
                    ColorRole::SurfaceContainer,
                    ColorRole::SurfaceContainerHigh,
                    ColorRole::SurfaceContainerHighest,
                );
                let highest = canvas.color(ColorRole::SurfaceContainerHighest);
                let (hover, fg) = if color_delta(base, highest) >= 0.018 {
                    (highest, canvas.color(ColorRole::OnSurface))
                } else {
                    (
                        canvas.color(ColorRole::SecondaryContainer),
                        canvas.color(ColorRole::OnSecondaryContainer),
                    )
                };
                (base, hover, fg)
            }
            SurfaceLevel::CardHigh => (
                canvas.color(ColorRole::SurfaceContainerHighest),
                canvas.color(ColorRole::SecondaryContainer),
                canvas.color(ColorRole::OnSecondaryContainer),
            ),
            SurfaceLevel::Secondary => (
                canvas.color(ColorRole::Surface).multiply_alpha(0.22),
                canvas.color(ColorRole::Primary).multiply_alpha(0.18),
                canvas.color(ColorRole::OnSecondaryContainer),
            ),
        };
        let (mut fill, mut content) = match button.variant {
            ButtonVariant::Primary | ButtonVariant::TabActive => {
                let bg = canvas.color(ColorRole::Primary);
                let fg = canvas.color(ColorRole::OnPrimary);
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
                    let bg = canvas.color(ColorRole::Error);
                    let fg = canvas.color(ColorRole::OnError);
                    let bg = if state.pressed {
                        bg.lerp_srgb(fg, 0.12)
                    } else {
                        bg
                    };
                    (bg, fg)
                } else {
                    (
                        canvas.color(ColorRole::ErrorContainer),
                        canvas.color(ColorRole::OnErrorContainer),
                    )
                }
            }
            ButtonVariant::Tonal | ButtonVariant::Secondary | ButtonVariant::Outline => {
                if !state.disabled && state.pressed {
                    (
                        canvas.color(ColorRole::SecondaryContainer),
                        canvas.color(ColorRole::OnSecondaryContainer),
                    )
                } else if !state.disabled && state.hovered {
                    (hover_fill.multiply_alpha(opacity), hover_fg)
                } else {
                    let fg = if button.surface == SurfaceLevel::Secondary {
                        canvas.color(ColorRole::OnSecondaryContainer)
                    } else {
                        canvas.color(ColorRole::OnSurface)
                    };
                    (base_fill.multiply_alpha(opacity), fg)
                }
            }
            ButtonVariant::Ghost | ButtonVariant::IconOnly | ButtonVariant::Tab => {
                if !state.disabled && state.pressed {
                    (
                        canvas.color(ColorRole::SecondaryContainer),
                        canvas.color(ColorRole::OnSecondaryContainer),
                    )
                } else if !state.disabled && state.hovered {
                    (hover_fill.multiply_alpha(opacity), hover_fg)
                } else {
                    let fg = if button.surface == SurfaceLevel::Secondary {
                        canvas.color(ColorRole::OnSecondaryContainer)
                    } else if button.label.is_empty() {
                        canvas.color(ColorRole::OnSurfaceVariant)
                    } else {
                        canvas.color(ColorRole::OnSurface)
                    };
                    (ColorF::transparent(), fg)
                }
            }
        };
        if state.disabled {
            fill = fill.multiply_alpha(Style::DISABLED_ALPHA);
            content = content.multiply_alpha(Style::DISABLED_ALPHA);
        }
        let border = (state.focused && !state.disabled).then(|| {
            (
                canvas.color(ColorRole::Primary),
                self.px(Style::FOCUS_RING_WIDTH),
            )
        });
        canvas.frame(bounds, radius, fill, border);
        canvas.hit(button.id, bounds, state);
        let text = if button.variant == ButtonVariant::IconOnly {
            ""
        } else {
            button.label
        };
        let font = button
            .font_size
            .unwrap_or_else(|| self.px(Style::FONT_SIZE_BODY));
        let glyph_size = button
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
            align: TextAlign::Center,
            ..Label::new(text)
        };
        canvas.clipped(bounds, 0.0, |canvas| {
            match (button.leading, text.is_empty()) {
                (Some(glyph), true) => {
                    canvas.glyph(bounds, glyph, glyph_size, content);
                }
                (None, false) => {
                    label.draw(canvas, row);
                }
                (Some(glyph), false) => {
                    let avail_text = (row.width - glyph_size - gap).max(0.0);
                    if avail_text < self.px(8.0) {
                        canvas.glyph(bounds, glyph, glyph_size, content);
                    } else {
                        let label_w = label.measure(canvas, None).width.min(avail_text);
                        let total_w = glyph_size + gap + label_w;
                        let start_x = row.x + ((row.width - total_w) * 0.5).max(0.0);
                        let glyph_y = row.y + (row.height - glyph_size) * 0.5;
                        if canvas.rtl {
                            label.draw(canvas, rect(start_x, row.y, label_w, row.height));
                            canvas.glyph(
                                rect(start_x + label_w + gap, glyph_y, glyph_size, glyph_size),
                                glyph,
                                glyph_size,
                                content,
                            );
                        } else {
                            canvas.glyph(
                                rect(start_x, glyph_y, glyph_size, glyph_size),
                                glyph,
                                glyph_size,
                                content,
                            );
                            label.draw(
                                canvas,
                                rect(start_x + glyph_size + gap, row.y, label_w, row.height),
                            );
                        }
                    }
                }
                (None, true) => {}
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
    ) {
        self.icon_on(canvas, id, glyph, bounds, variant, SurfaceLevel::Panel);
    }

    fn card_icon(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        glyph: &str,
        bounds: Rect,
        variant: ButtonVariant,
    ) {
        self.icon_on(canvas, id, glyph, bounds, variant, SurfaceLevel::Card);
    }

    fn icon_on(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        glyph: &str,
        bounds: Rect,
        variant: ButtonVariant,
        surface: SurfaceLevel,
    ) {
        let mut button = StyledButton::new(id, "", variant);
        button.leading = Some(glyph);
        button.state = self.interaction.state(id);
        button.glyph_size = Some(self.px(Style::BASE_GLYPH_SIZE));
        button.surface = surface;
        self.draw_button(canvas, button, bounds);
    }

    fn segments(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        bounds: Rect,
        labels: &[&str],
        selected: usize,
        compact: bool,
    ) {
        self.draw_segments(
            canvas,
            SegmentControl {
                id,
                bounds,
                labels,
                selected,
                compact,
                on_card: false,
            },
        );
    }

    fn segments_on_card(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        bounds: Rect,
        labels: &[&str],
        selected: usize,
        compact: bool,
    ) {
        self.draw_segments(
            canvas,
            SegmentControl {
                id,
                bounds,
                labels,
                selected,
                compact,
                on_card: true,
            },
        );
    }

    fn draw_segments(self, canvas: &mut ControlCanvas<'_>, seg_bar: SegmentControl<'_>) {
        let SegmentControl {
            id,
            bounds,
            labels,
            selected,
            compact,
            on_card,
        } = seg_bar;
        if self.tonal_expressive() {
            if labels.is_empty() {
                return;
            }
            let track_role = if on_card {
                ColorRole::SurfaceContainerLow
            } else {
                ColorRole::SurfaceContainer
            };
            let track_r = pill_radius(bounds);
            canvas.rect(
                bounds,
                track_r,
                canvas
                    .color(track_role)
                    .multiply_alpha(self.style.card_opacity.clamp(0.0, 1.0)),
            );
            let pad = self
                .px(3.0)
                .min(bounds.height * 0.2)
                .min(bounds.width * 0.15);
            let inner = inset(bounds, pad, pad);
            let count = labels.len();
            let gap = self
                .px(2.0)
                .min((inner.width / count as f32) * 0.2)
                .max(0.0);
            let seg_w =
                ((inner.width - gap * count.saturating_sub(1) as f32) / count as f32).max(0.0);
            let font_size = if compact {
                Style::FONT_SIZE_CAPTION
            } else {
                Style::FONT_SIZE_BODY
            };
            canvas.clipped(bounds, track_r, |canvas| {
                for (index, &text) in labels.iter().enumerate() {
                    let slot = if canvas.rtl { count - 1 - index } else { index };
                    let sx = inner.x + slot as f32 * (seg_w + gap);
                    let sw = seg_w.min((right(inner) - sx).max(0.0));
                    let seg = rect(sx, inner.y, sw, inner.height);
                    let seg_id = format!("{id}:{index}");
                    let state = self.interaction.state(&seg_id);
                    let active = index == selected;
                    let seg_r = pill_radius(seg);
                    let role = if active {
                        canvas.rect(seg, seg_r, canvas.color(ColorRole::Primary));
                        ColorRole::OnPrimary
                    } else if state.pressed {
                        canvas.rect(seg, seg_r, canvas.color(ColorRole::SecondaryContainer));
                        ColorRole::OnSecondaryContainer
                    } else if state.hovered {
                        let hover_bg = self.tonal_fill(
                            canvas,
                            track_role,
                            ColorRole::SurfaceContainerHigh,
                            ColorRole::SurfaceContainerHighest,
                        );
                        canvas.rect(seg, seg_r, hover_bg);
                        ColorRole::OnSurface
                    } else {
                        ColorRole::OnSurfaceVariant
                    };
                    if state.focused && !active {
                        canvas.border(
                            seg,
                            seg_r,
                            canvas.color(ColorRole::Primary),
                            self.px(Style::FOCUS_RING_WIDTH),
                        );
                    }
                    if seg.width > 0.0 && seg.height > 0.0 {
                        canvas.hit(&seg_id, seg, state);
                    }
                    centered_label(self.label(
                        canvas,
                        text,
                        font_size,
                        if active { 700 } else { 600 },
                        role,
                    ))
                    .draw(
                        canvas,
                        inset(seg, self.px(Style::SPACE_XS).min(seg.width * 0.25), 0.0),
                    );
                }
            });
            return;
        }
        let items: Vec<_> = labels
            .iter()
            .enumerate()
            .map(|(index, &label)| Segment {
                state: self.interaction.state(&format!("{id}:{index}")),
                ..Segment::new(label)
            })
            .collect();
        let mut segments = Segmented::new(&items);
        segments.equal_widths = true;
        segments.compact = compact;
        segments.surface_opacity = self.style.card_opacity;
        if selected < items.len() {
            segments.select(selected);
        }
        let start = canvas.ops.len();
        let hit_start = canvas.hits.len();
        segments.draw(canvas, id, bounds);
        for hit in &mut canvas.hits[hit_start..] {
            if let Some((parent, index)) = hit.id.rsplit_once('/') {
                hit.id = format!("{parent}:{index}");
            }
        }
        if !self.style.font_family.is_empty() {
            for op in &mut canvas.ops[start..] {
                if let PaintOp::Text { payload, .. } = op {
                    payload.font_family.clone_from(&self.style.font_family);
                }
            }
        }
    }

    fn scroll(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        view: Rect,
        extent: f32,
        offset: f32,
        draw: impl FnOnce(&mut ControlCanvas<'_>, f32),
    ) {
        let mut state = ScrollState::default();
        state.set_extents(view.height, extent);
        state.set_offset(offset);
        canvas.clipped(view, 0.0, |canvas| {
            draw(canvas, state.offset());
            let track_id = format!("{id}:track");
            let active = self.interaction.hovered == Some(id)
                || self.interaction.pressed == Some(id)
                || self.interaction.hovered == Some(track_id.as_str());
            let mut scrollbar = OverlayScrollbar::default();
            scrollbar.set_hovered(active, self.style.reduced_motion);
            if !self.style.reduced_motion {
                let _ = scrollbar.tick(Style::ANIM_NORMAL as f32);
            }
            if let Some(bar) = scrollbar.track_and_thumb_rects(
                view,
                extent,
                state.offset(),
                Axis::Vertical,
                canvas.rtl,
                self.style.scale(),
            ) {
                let (track_color, thumb_color) = if self.tonal_expressive() {
                    (
                        canvas
                            .color(ColorRole::SurfaceContainerHigh)
                            .multiply_alpha(if active { 0.65 } else { 0.32 }),
                        canvas
                            .color(if active {
                                ColorRole::Primary
                            } else {
                                ColorRole::OnSurfaceVariant
                            })
                            .multiply_alpha(if active { 0.72 } else { 0.42 }),
                    )
                } else {
                    (
                        ColorSpec::SCROLLBAR_TRACK.resolve(canvas.palette.0),
                        ColorSpec::SCROLLBAR_THUMB.resolve(canvas.palette.0),
                    )
                };
                let bar_r = bar.radius * canvas.theme.corner_radius_scale.clamp(0.0, 1.0);
                canvas.rect(bar.track, bar_r, track_color);
                canvas.rect(bar.thumb, bar_r, thumb_color);
                let clamp_to_view = |r: Rect| {
                    let x0 = r.x.max(view.x);
                    let x1 = right(r).min(right(view));
                    let y0 = r.y.max(view.y);
                    let y1 = bottom(r).min(bottom(view));
                    rect(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
                };
                canvas.hit(
                    &track_id,
                    clamp_to_view(bar.track_hit),
                    ControlState::default(),
                );
                canvas.hit(id, clamp_to_view(bar.thumb_hit), self.interaction.state(id));
            }
        });
    }
}

fn render_panel(
    popup: PopupChrome,
    style: &PanelRenderStyle,
    border_width: f32,
    palette: &Palette,
    draw: impl FnOnce(&mut ControlCanvas<'_>, Rect),
) -> (Scene, Vec<HitRegion>) {
    let bounds = popup.content_rect();
    let bleed = popup.bleed();
    let theme = style.theme();
    let radius = if style.is_tonal_expressive() {
        theme.radius(19.35).min(style.scale() * 28.0)
    } else {
        theme.radius(Style::RADIUS_XL)
    };
    let opacity = style.background_opacity.clamp(0.0, 1.0);
    let mut builder = UiPaintBuilder::new(palette, &style.runtime);
    if bleed.left > 0 {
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
    }
    let (mut ops, mut hits) = builder.finish();
    let scale = if style.buffer_scale.is_finite() && style.buffer_scale > 0.0 {
        style.buffer_scale
    } else {
        1.0
    };
    with_exact_text(|text| {
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, text);
        canvas.text_scale = scale;
        canvas.font_family.clone_from(&style.font_family);
        canvas.rtl = style.runtime.rtl;
        canvas.frame(
            bounds,
            Radii::uniform(radius),
            canvas.color(ColorRole::Surface).multiply_alpha(opacity),
            theme
                .popup_borders
                .then(|| (canvas.color(ColorRole::OutlineVariant), border_width)),
        );
        canvas.clipped(bounds, radius, |canvas| draw(canvas, bounds));
    });
    let (width, height) = popup.surface_size();
    (
        Scene::from_paint_scene(PaintScene {
            width,
            height,
            scale,
            ops,
        }),
        hits,
    )
}

fn pill_radius(bounds: Rect) -> f32 {
    bounds.height.min(bounds.width) * 0.5
}

fn color_delta(a: ColorF, b: ColorF) -> f32 {
    (a.r - b.r)
        .abs()
        .max((a.g - b.g).abs())
        .max((a.b - b.b).abs())
}

fn clip_hits_to_rect(hits: &mut Vec<HitRegion>, start: usize, clip: Rect) {
    let mut write = start;
    for read in start..hits.len() {
        let mut hit = hits[read].clone();
        let x0 = hit.rect.x.max(clip.x);
        let y0 = hit.rect.y.max(clip.y);
        let x1 = right(hit.rect).min(right(clip));
        let y1 = bottom(hit.rect).min(bottom(clip));
        let w = x1 - x0;
        let h = y1 - y0;
        if w > 0.5 && h > 0.5 {
            hit.rect = rect(x0, y0, w, h);
            hits[write] = hit;
            write += 1;
        }
    }
    hits.truncate(write);
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width: width.max(0.0),
        height: height.max(0.0),
    }
}

fn right(bounds: Rect) -> f32 {
    bounds.x + bounds.width
}

fn bottom(bounds: Rect) -> f32 {
    bounds.y + bounds.height
}

fn inset(bounds: Rect, x: f32, y: f32) -> Rect {
    rect(
        bounds.x + x,
        bounds.y + y,
        bounds.width - 2.0 * x,
        bounds.height - 2.0 * y,
    )
}

fn centered(bounds: Rect, width: f32, height: f32) -> Rect {
    rect(
        bounds.x + ((bounds.width - width) * 0.5).floor(),
        bounds.y + ((bounds.height - height) * 0.5).floor(),
        width,
        height,
    )
}

fn foreground(
    canvas: &ControlCanvas<'_>,
    selected: bool,
    hovered: bool,
) -> (Option<ColorF>, ColorRole) {
    match (selected, hovered) {
        (true, _) => (Some(canvas.color(ColorRole::Primary)), ColorRole::OnPrimary),
        (_, true) => (Some(canvas.color(ColorRole::Hover)), ColorRole::OnHover),
        _ => (None, ColorRole::OnSurface),
    }
}

fn centered_label(label: Label<'_>) -> Label<'_> {
    Label {
        align: TextAlign::Center,
        ..label
    }
}

#[cfg(test)]
mod tests {
    use kaze_launcher::launcher_provider::LauncherResult;
    use kaze_render::render_paint_scene;

    use crate::control_center::{ControlCenter, ControlCenterTab};

    use super::{control_center::TABS, *};

    fn hit<'a>(hits: &'a [HitRegion], id: &str) -> &'a HitRegion {
        hits.iter()
            .find(|hit| hit.id == id)
            .unwrap_or_else(|| panic!("missing hit {id}"))
    }

    fn verify_scene(scene: &Scene, width: u32, height: u32) {
        assert_eq!((scene.width, scene.height), (width, height));
        let Some(paint) = scene.paint_scene.as_ref() else {
            panic!("missing paint scene")
        };
        let raster = render_paint_scene(paint);
        let Ok(raster) = raster else {
            panic!("raster failed: {raster:?}")
        };
        assert_eq!((raster.width(), raster.height()), (width, height));
        let alpha = |x: u32, y: u32| raster.data()[((y * width + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(width / 2, height / 2), 255);
        assert!(alpha(width / 2, height - 15) > 0);
    }

    fn verify_inside(hits: &[HitRegion], bounds: Rect) {
        for hit in hits {
            assert!(hit.rect.x >= bounds.x && hit.rect.y >= bounds.y, "{hit:?}");
            assert!(
                right(hit.rect) <= right(bounds) && bottom(hit.rect) <= bottom(bounds),
                "{hit:?}"
            );
        }
    }

    #[test]
    fn compact_launcher_geometry_and_scroll() {
        let config = LauncherRenderConfig::default();
        let items: Vec<_> = (0..24)
            .map(|i| LauncherResult {
                title: format!("Application {i}"),
                subtitle: "Hidden in compact mode".to_owned(),
                ..LauncherResult::default()
            })
            .collect();
        let state = LauncherRenderState {
            results: &items,
            ..LauncherRenderState::default()
        };
        let (scene, hits) = render_launcher(&config, &state, &Palette::dark_default());
        assert_eq!(config.content_bounds(), rect(14.0, 14.0, 560.0, 500.0));
        assert_eq!(hit(&hits, "search").rect, rect(28.0, 28.0, 532.0, 38.0));
        assert_eq!(hit(&hits, "result:0").rect, rect(28.0, 74.0, 521.0, 32.0));
        assert_eq!(hit(&hits, "result:1").rect.y, 110.0);
        hit(&hits, "scrollbar");
        verify_inside(&hits, config.content_bounds());
        verify_scene(&scene, 588, 530);
        let (_, scrolled) = render_launcher(
            &config,
            &LauncherRenderState {
                scroll_offset: 38.0,
                ..state
            },
            &Palette::dark_default(),
        );
        assert!(!scrolled.iter().any(|hit| hit.id == "result:0"));
        assert_eq!(hit(&scrolled, "result:1").rect.y, 74.0);
    }

    #[test]
    fn launcher_grid_docked_search_and_actions() {
        let config = LauncherRenderConfig {
            layout: LauncherLayout::Grid,
            ..LauncherRenderConfig::browser()
        };
        let items = vec![
            LauncherResult {
                title: "Application".to_owned(),
                ..LauncherResult::default()
            };
            12
        ];
        let (_, hits) = render_launcher(
            &config,
            &LauncherRenderState {
                query: "test",
                results: &items,
                ..LauncherRenderState::default()
            },
            &Palette::dark_default(),
        );
        for id in [
            "seg:0",
            "seg:1",
            "seg:2",
            "mode",
            "sort",
            "settings",
            "search",
            "search:clear",
            "power",
        ] {
            hit(&hits, id);
        }
        let first = hit(&hits, "result:0").rect;
        assert_eq!(hit(&hits, "result:4").rect.y, first.y);
        assert_eq!(hit(&hits, "result:5").rect.x, first.x);
        assert!(hit(&hits, "result:5").rect.y > first.y);
        assert!(hit(&hits, "search").rect.y > hit(&hits, "result:5").rect.y);
        verify_inside(&hits, config.content_bounds());
    }

    #[test]
    fn control_center_home_tabs_and_actions() {
        let config = ControlCenterRenderConfig {
            hidden_tabs: vec![ControlCenterTab::Home, ControlCenterTab::System],
            ..ControlCenterRenderConfig::default()
        };
        let state = ControlCenterRenderState {
            unavailable_tabs: &[ControlCenterTab::Weather],
            ..ControlCenterRenderState::default()
        };
        let (scene, hits) = render_control_center(&config, &state, &Palette::dark_default());
        assert_eq!(config.content_bounds(), rect(14.0, 14.0, 510.0, 520.0));
        assert_eq!(hit(&hits, "tab:home").rect, rect(40.0, 40.0, 32.0, 32.0));
        assert_eq!(hit(&hits, "tab:media").rect.y, 76.0);
        assert_eq!(hit(&hits, "tab:audio").rect.y, 112.0);
        assert!(!hits
            .iter()
            .any(|hit| hit.id == "tab:system" || hit.id == "tab:weather"));
        assert_eq!(hit(&hits, "wallpaper").rect, rect(98.0, 72.0, 412.0, 189.0));
        for id in [
            "settings",
            "power",
            "close",
            "timer-preset:5",
            "timer-preset:15",
            "timer-preset:25",
            "timer-preset:45",
            "timer-dnd-toggle",
            "toggle:0",
            "toggle:1",
            "toggle:2",
            "toggle:3",
            "toggle:4",
            "toggle:5",
        ] {
            hit(&hits, id);
        }
        verify_inside(&hits, config.content_bounds());
        verify_scene(&scene, 538, 550);
    }

    #[test]
    fn control_center_subtabs_render_empty_and_populated() {
        let palette = Palette::dark_default();
        let config = ControlCenterRenderConfig::default();
        for tab in TABS
            .into_iter()
            .filter(|tab| *tab != ControlCenterTab::Home)
        {
            for populated in [false, true] {
                let state = ControlCenterRenderState {
                    model: ControlCenter {
                        active_tab: tab,
                        bluetooth: populated,
                        battery_percent: populated.then_some(42),
                        power_profile_name: if populated {
                            "balanced".into()
                        } else {
                            String::new()
                        },
                        ..ControlCenter::default()
                    },
                    output_device: populated.then_some("Speakers"),
                    input_device: populated.then_some("Microphone"),
                    audio_streams: if populated {
                        &[AudioStream {
                            id: "one",
                            title: "App",
                            volume: 0.4,
                            muted: false,
                        }]
                    } else {
                        &[]
                    },
                    network_available: populated,
                    access_points: if populated {
                        &[NetworkAccessPoint {
                            id: "one",
                            ssid: "Network",
                            signal: 80,
                            secure: true,
                            saved: true,
                            connected: true,
                        }]
                    } else {
                        &[]
                    },
                    bluetooth_devices: if populated {
                        &[BluetoothDevice {
                            id: "one",
                            title: "Headphones",
                            glyph: "headphones",
                            state: BluetoothDeviceState::Connected,
                            battery: Some(80),
                        }]
                    } else {
                        &[]
                    },
                    notifications: if populated {
                        &[NotificationEntry {
                            id: "one",
                            title: "Title",
                            body: "Summary",
                            glyph: "bell",
                            period: NotificationPeriod::Today,
                        }]
                    } else {
                        &[]
                    },
                    ..ControlCenterRenderState::default()
                };
                let (scene, hits) = render_control_center(&config, &state, &palette);
                hit(&hits, "close");
                hit(&hits, &format!("tab:{}", tab.id()));
                if populated {
                    let ids: &[&str] = match tab {
                        ControlCenterTab::Audio => &[
                            "slider:volume",
                            "slider:mic",
                            "slider:app:one",
                            "audio-mute",
                            "mic-mute",
                        ],
                        ControlCenterTab::Network => &["ap:one", "wifi"],
                        ControlCenterTab::Bluetooth => {
                            &["device:one", "bluetooth", "bluetooth-scan"]
                        }
                        ControlCenterTab::Power => &["profile:0", "profile:1", "profile:2"],
                        ControlCenterTab::Notifications => {
                            &["notification:one", "dnd", "clear-notifications"]
                        }
                        ControlCenterTab::Capture => &[
                            "cap-record:full",
                            "cap-display:menu",
                            "cap-shot:region",
                            "cap-shot:color",
                        ],
                        _ => &[],
                    };
                    for id in ids {
                        hit(&hits, id);
                    }
                }
                verify_inside(&hits, config.content_bounds());
                verify_scene(&scene, 538, 550);
            }
        }
    }

    #[test]
    fn constrained_control_center_keeps_shortcuts_and_audio_controls_usable() {
        let palette = Palette::dark_default();
        for (width, height, scale, sidebar) in [
            (320.0, 240.0, 1.0, SidebarMode::Full),
            (340.0, 520.0, 1.25, SidebarMode::Compact),
            (400.0, 520.0, 1.5, SidebarMode::Full),
            (510.0, 520.0, 1.0, SidebarMode::Compact),
        ] {
            let config = ControlCenterRenderConfig {
                width,
                height,
                sidebar,
                style: PanelRenderStyle {
                    content_scale: scale,
                    ..PanelRenderStyle::default()
                },
                ..ControlCenterRenderConfig::default()
            };
            let mut state = ControlCenterRenderState {
                output_device: Some("Speakers"),
                input_device: Some("Mic"),
                ..ControlCenterRenderState::default()
            };
            let (scene, hits) = render_control_center(&config, &state, &palette);
            verify_inside(&hits, config.content_bounds());
            let ops = &scene.paint_scene.as_ref().expect("home scene").ops;
            for index in 0..6 {
                let tile = hit(&hits, &format!("toggle:{index}")).rect;
                let inside = |x: f32, y: f32, w: f32, h: f32| {
                    x >= tile.x && y >= tile.y && x + w <= right(tile) && y + h <= bottom(tile)
                };
                assert!(ops.iter().any(|op| matches!(op, PaintOp::Glyph { rect, .. }
                    if inside(rect.x, rect.y, rect.width, rect.height))));
                if height == 520.0 {
                    assert!(ops.iter().any(|op| matches!(op, PaintOp::Text { rect, .. }
                        if inside(rect.x, rect.y, rect.width, rect.height))));
                }
            }
            state.model.active_tab = ControlCenterTab::Audio;
            state.model.volume = 0.65;
            state.model.mic_volume = 0.42;
            let (scene, hits) = render_control_center(&config, &state, &palette);
            verify_inside(&hits, config.content_bounds());
            let ops = &scene.paint_scene.as_ref().expect("audio scene").ops;
            for (slider, mute, value) in [
                ("slider:volume", "audio-mute", "65%"),
                ("slider:mic", "mic-mute", "42%"),
            ] {
                let track = hit(&hits, slider).rect;
                let button = hit(&hits, mute).rect;
                assert!(track.width >= 18.0 * scale && right(track) <= button.x);
                assert!(ops
                    .iter()
                    .any(|op| matches!(op, PaintOp::Text { rect, payload, .. }
                    if payload.text == value && (rect.y + rect.height <= button.y ||
                        (rect.x >= right(track) && rect.x + rect.width <= button.x)))));
            }
        }
    }

    #[test]
    fn sidebar_modes_and_disabled_shadow() {
        let palette = Palette::dark_default();
        let state = ControlCenterRenderState::default();
        let config = ControlCenterRenderConfig {
            sidebar: SidebarMode::None,
            shadow_enabled: false,
            ..ControlCenterRenderConfig::default()
        };
        let (scene, hits) = render_control_center(&config, &state, &palette);
        assert_eq!((scene.width, scene.height), (510, 520));
        assert!(!hits.iter().any(|hit| hit.id == "tab:home"));
        assert_eq!(hit(&hits, "wallpaper").rect.x, Style::PANEL_PADDING);
        let full = ControlCenterRenderConfig {
            sidebar: SidebarMode::Full,
            ..config
        };
        let (_, hits) = render_control_center(&full, &state, &palette);
        assert!(hit(&hits, "tab:home").rect.width > Style::CONTROL_HEIGHT_SM);
        verify_inside(&hits, full.content_bounds());
    }

    #[test]
    fn control_center_parity_tabs_render_new_controls() {
        let palette = Palette::dark_default();
        let model = ControlCenter {
            active_tab: ControlCenterTab::Audio,
            ..ControlCenter::default()
        };
        let output_devices = [AudioDevice {
            id: "sink-0",
            name: "Speakers",
            is_default: true,
        }];
        let input_devices = [AudioDevice {
            id: "src-0",
            name: "Mic",
            is_default: true,
        }];
        let streams = [AudioStream {
            id: "app-0",
            title: "Firefox",
            volume: 0.75,
            muted: false,
        }];
        let state = ControlCenterRenderState {
            model: model.clone(),
            output_devices: &output_devices,
            input_devices: &input_devices,
            audio_device_menu: Some(AudioMenuTarget::Stream("app-0")),
            volume_overdrive: true,
            audio_streams: &streams,
            audio_effects_profiles: &["Music"],
            audio_effects_input_profiles: &["Voice"],
            ..ControlCenterRenderState::default()
        };
        let config = ControlCenterRenderConfig {
            height: 620.0,
            sidebar_section_mode: Some(SidebarMode::Full),
            sidebar_order: vec![ControlCenterTab::Audio, ControlCenterTab::Network],
            shortcuts: vec![HomeShortcutConfig {
                id: "custom:1".into(),
                label: "Shader".into(),
                glyph: "palette".into(),
                active: true,
                forced: false,
                subtitle: String::new(),
            }],
            calendar_show_week_numbers: true,
            ..ControlCenterRenderConfig::default()
        };
        let (scene, hits) = render_control_center(&config, &state, &palette);
        hit(&hits, "audio-route:app-0:sink-0");
        verify_scene(&scene, 538, 650);
        let state_no_menu = ControlCenterRenderState {
            audio_device_menu: None,
            ..state
        };
        let (_, hits_no_menu) = render_control_center(&config, &state_no_menu, &palette);
        hit(&hits_no_menu, "audio-device:app:app-0");
        hit(&hits_no_menu, "effects:output:Music");
        hit(&hits_no_menu, "effects:input:Voice");

        let net_model = ControlCenter {
            active_tab: ControlCenterTab::Network,
            ..ControlCenter::default()
        };
        let aps = [NetworkAccessPoint {
            id: "ap-1",
            ssid: "Office",
            signal: 80,
            secure: true,
            saved: true,
            connected: true,
        }];
        let vpns = [VpnConnection {
            id: "vpn-1",
            name: "WorkVPN",
            active: false,
            kind: "wireguard",
        }];
        let modems = [ModemInfo {
            id: "m0",
            name: "WWAN",
            operator: "Carrier",
            signal: 70,
            enabled: true,
            connected: true,
        }];
        let prompt = NetworkPasswordPrompt {
            id: "ap-1",
            title: "Office",
            subtitle: "802.1X",
            is_enterprise: true,
            username: "alice",
            ..NetworkPasswordPrompt::default()
        };
        let net_state = ControlCenterRenderState {
            model: net_model,
            network_available: true,
            access_points: &aps,
            vpns: &vpns,
            modems: &modems,
            network_password_prompt: Some(prompt),
            ..ControlCenterRenderState::default()
        };
        let (net_scene, net_hits) = render_control_center(&config, &net_state, &palette);
        hit(&net_hits, "network-password-submit");
        hit(&net_hits, "network-password-reveal");
        hit(&net_hits, "wifi-scan");
        verify_scene(&net_scene, 538, 650);
        let net_list_state = ControlCenterRenderState {
            network_password_prompt: None,
            ..net_state
        };
        let (_, net_list_hits) = render_control_center(&config, &net_list_state, &palette);
        hit(&net_list_hits, "vpn:vpn-1");
        hit(&net_list_hits, "modem:m0");
        hit(&net_list_hits, "ap-forget:ap-1");

        let bt_model = ControlCenter {
            active_tab: ControlCenterTab::Bluetooth,
            bluetooth: true,
            ..ControlCenter::default()
        };
        let bt_devs = [BluetoothDevice {
            id: "bt-1",
            title: "Headphones",
            glyph: "bluetooth",
            state: BluetoothDeviceState::Paired,
            battery: Some(90),
        }];
        let pairing = BluetoothPairingPrompt {
            id: "bt-1",
            device_name: "Headphones",
            kind: BluetoothPairingKind::ConfirmPin,
            pin: "424242",
            ..BluetoothPairingPrompt::default()
        };
        let bt_state = ControlCenterRenderState {
            model: bt_model,
            bluetooth_adapter_present: Some(true),
            bluetooth_scanning: true,
            bluetooth_scan_remaining_secs: Some(7),
            bluetooth_devices: &bt_devs,
            bluetooth_pairing: Some(pairing),
            ..ControlCenterRenderState::default()
        };
        let (_, bt_hits) = render_control_center(&config, &bt_state, &palette);
        hit(&bt_hits, "bluetooth-pair-accept");
        hit(&bt_hits, "bluetooth-pair-reject");
        let bt_list_state = ControlCenterRenderState {
            bluetooth_pairing: None,
            ..bt_state
        };
        let (_, bt_list_hits) = render_control_center(&config, &bt_list_state, &palette);
        hit(&bt_list_hits, "bluetooth-trust:bt-1");
        hit(&bt_list_hits, "bluetooth-forget:bt-1");

        let media_model = ControlCenter {
            active_tab: ControlCenterTab::Media,
            media_title: "Track".into(),
            ..ControlCenter::default()
        };
        let spectrum = [0.2, 0.7, 0.4, 0.9, 0.5];
        let media_state = ControlCenterRenderState {
            model: media_model,
            media_position_us: 65_000_000,
            media_length_us: 185_000_000,
            media_spectrum: &spectrum,
            ..ControlCenterRenderState::default()
        };
        let (_, media_hits) = render_control_center(&config, &media_state, &palette);
        hit(&media_hits, "slider:media-seek");

        let mon_model = ControlCenter {
            active_tab: ControlCenterTab::Monitor,
            ..ControlCenter::default()
        };
        let monitors = [
            MonitorDisplay {
                id: "DP-1",
                label: "Main",
                brightness: 0.5,
                controllable: true,
            },
            MonitorDisplay {
                id: "HDMI-1",
                label: "External",
                brightness: 0.5,
                controllable: false,
            },
        ];
        let subs = ["2560x1440 @ 1.0x", "1920x1080"];
        let reasons = ["", "No DDC-CI support"];
        let mon_state = ControlCenterRenderState {
            model: mon_model,
            monitors: &monitors,
            monitor_subtitles: &subs,
            monitor_disabled_reasons: &reasons,
            minimum_brightness: 0.1,
            ..ControlCenterRenderState::default()
        };
        let (_, mon_hits) = render_control_center(&config, &mon_state, &palette);
        hit(&mon_hits, "slider:monitor:0");
        assert!(!mon_hits.iter().any(|h| h.id == "slider:monitor:1"));

        let notif_model = ControlCenter {
            active_tab: ControlCenterTab::Notifications,
            ..ControlCenter::default()
        };
        let notifs = [
            NotificationEntry {
                id: "n1",
                title: "Build finished",
                body: "All checks passed",
                glyph: "bell",
                period: NotificationPeriod::Today,
            },
            NotificationEntry {
                id: "n2",
                title: "Clippy clean",
                body: "Zero warnings",
                glyph: "bell",
                period: NotificationPeriod::Today,
            },
        ];
        let meta = [
            NotificationMeta {
                id: "n1",
                app_name: "Cargo",
                timestamp_text: "2m ago",
                icon: None,
                actions: &[("open", "Open")],
                expanded: true,
            },
            NotificationMeta {
                id: "n2",
                app_name: "Cargo",
                timestamp_text: "1m ago",
                icon: None,
                actions: &[],
                expanded: false,
            },
        ];
        let notif_state = ControlCenterRenderState {
            model: notif_model,
            notifications: &notifs,
            notification_meta: &meta,
            notifications_grouped: true,
            ..ControlCenterRenderState::default()
        };
        let (_, notif_hits) = render_control_center(&config, &notif_state, &palette);
        hit(&notif_hits, "notification-expand:n1");
        hit(&notif_hits, "notification-delete:n1");
        hit(&notif_hits, "notification-action:n1:open");
        hit(&notif_hits, "notification-group:Cargo");
        hit(&notif_hits, "notification-group-mute:Cargo");
        hit(&notif_hits, "notification-group-clear:Cargo");

        let pwr_model = ControlCenter {
            active_tab: ControlCenterTab::Power,
            ..ControlCenter::default()
        };
        let periph = [PeripheralBattery {
            id: "mouse",
            name: "Mouse",
            percent: 65,
            charging: false,
            glyph: "mouse",
        }];
        let pwr_state = ControlCenterRenderState {
            model: pwr_model,
            power_profiles: &["power-saver", "balanced", "performance"],
            battery_health_percent: Some(93),
            battery_cycles: Some(120),
            charge_threshold_supported: true,
            charge_threshold_enabled: true,
            charge_threshold_percent: Some(80),
            peripheral_batteries: &periph,
            performance_inhibited: "High temperature",
            ..ControlCenterRenderState::default()
        };
        let (_, pwr_hits) = render_control_center(&config, &pwr_state, &palette);
        hit(&pwr_hits, "charge-threshold");

        for tab in [
            ControlCenterTab::System,
            ControlCenterTab::Weather,
            ControlCenterTab::Calendar,
            ControlCenterTab::ScreenTime,
        ] {
            let m = ControlCenter {
                active_tab: tab,
                ..ControlCenter::default()
            };
            let s = ControlCenterRenderState {
                model: m,
                cpu_history: &[0.1, 0.4, 0.6],
                ram_history: &[0.3, 0.5],
                gpu_percent: Some(0.35),
                gpu_history: &[0.2, 0.35],
                load_avg: "1.2 1.0 0.8",
                net_rx_rate: "120 KB/s",
                net_tx_rate: "40 KB/s",
                disks: &[SystemDisk {
                    mount: "/",
                    used_percent: 42.0,
                    detail: "42G / 100G",
                }],
                weather_location: "Tokyo",
                weather_feels_like: "19C",
                weather_humidity: "55%",
                weather_wind: "10 km/h",
                weather_daily: &[WeatherForecastRow {
                    label: "Mon",
                    glyph: "weather-sunny",
                    temp: "22C",
                    detail: "Clear",
                }],
                calendar_year: 2026,
                calendar_month: 5,
                calendar_today: Some(5),
                calendar_event_days: &[5, 12],
                calendar_events: &["10:00 Standup"],
                screen_time_total: "2h 15m",
                screen_time_bars: &[("M", 0.5), ("T", 0.8)],
                screen_time_apps: &[ScreenTimeApp {
                    app_id: "code",
                    name: "Code",
                    duration_text: "1h 10m",
                    fraction: 0.7,
                }],
                ..ControlCenterRenderState::default()
            };
            let (tab_scene, tab_hits) = render_control_center(&config, &s, &palette);
            verify_scene(&tab_scene, 538, 650);
            if tab == ControlCenterTab::Calendar {
                hit(&tab_hits, "cc-cal-today");
                hit(&tab_hits, "cc-cal-day:5");
            }
            if tab == ControlCenterTab::Weather {
                hit(&tab_hits, "weather-forecast-mode:0");
                hit(&tab_hits, "weather-forecast-mode:1");
            }
            if tab == ControlCenterTab::ScreenTime {
                hit(&tab_hits, "screen-time-range:0");
                hit(&tab_hits, "screen-time-range:1");
            }
        }
    }

    #[test]
    fn launcher_context_menu_providers_and_metrics() {
        let palette = Palette::dark_default();
        let config = LauncherRenderConfig {
            compact: false,
            layout: LauncherLayout::Rich,
            ..LauncherRenderConfig::default()
        };
        let results = [LauncherResult {
            id: "app-1".into(),
            title: "Terminal".into(),
            subtitle: "Shell".into(),
            provider_id: "app".into(),
            pinned: true,
            ..LauncherResult::default()
        }];
        let providers = [LauncherProviderOverviewItem {
            id: "windows",
            title: "Windows",
            prefix: "/win",
            description: "Switch open windows",
            glyph: "window-maximize",
        }];
        let actions = [("new-window", "New Window")];
        let state = LauncherRenderState {
            results: &results,
            ignore_mouse: true,
            providers_overview: &providers,
            context_menu: Some(LauncherContextMenu {
                index: 0,
                title: "Terminal",
                pinned: true,
                actions: &actions,
                can_move_up: false,
                can_move_down: true,
                anchor_rect: None,
            }),
            ..LauncherRenderState::default()
        };
        let (scene, hits) = render_launcher(&config, &state, &palette);
        verify_scene(&scene, 588, 530);
        let paint_ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
        assert!(paint_ops.iter().any(|op| {
            matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "^1")
        }));
        hit(&hits, "ctx:launch");
        hit(&hits, "ctx:pin");
        hit(&hits, "ctx:move-down");
        hit(&hits, "ctx:action:new-window");
        hit(&hits, "result:0");
        let prov_state = LauncherRenderState {
            section: 2,
            context_menu: None,
            ..state
        };
        let (_, prov_hits) = render_launcher(&config, &prov_state, &palette);
        hit(&prov_hits, "provider:windows");
        let metrics = launcher_layout_metrics(&config, 0, 12);
        assert!(metrics.visible_rows >= 1);
        assert!(metrics.content_extent > 0.0);
    }

    fn caelestia_style() -> PanelRenderStyle {
        let mut runtime = RuntimeStyle::default();
        runtime.set_corner_radius_scale(1.45);
        runtime.button_borders = false;
        runtime.card_borders = false;
        runtime.input_borders = false;
        runtime.popup_borders = false;
        PanelRenderStyle {
            runtime,
            font_family: "Google Sans Flex".into(),
            ..PanelRenderStyle::default()
        }
    }

    fn sharp_style() -> PanelRenderStyle {
        let mut runtime = RuntimeStyle::default();
        runtime.set_corner_radius_scale(0.0);
        PanelRenderStyle {
            runtime,
            ..PanelRenderStyle::default()
        }
    }

    fn solid_color_eq(fill: &kaze_render::core::styles::FillStyle, expected: ColorF) -> bool {
        match fill {
            kaze_render::core::styles::FillStyle::Solid(c) => {
                (c.r - expected.r).abs() < 0.005
                    && (c.g - expected.g).abs() < 0.005
                    && (c.b - expected.b).abs() < 0.005
                    && (c.a - expected.a).abs() < 0.005
            }
            _ => false,
        }
    }

    fn role_color(palette: &Palette, role: ColorRole) -> ColorF {
        let c = palette.color(role);
        ColorF::rgba(c.r, c.g, c.b, c.a)
    }

    #[test]
    fn caelestia_launcher_bottom_pill_search_selection_and_metrics() {
        let style = caelestia_style();
        assert!(style.is_tonal_expressive());
        for (palette, rtl) in [
            (Palette::dark_default(), false),
            (Palette::light_default(), false),
            (Palette::dark_default(), true),
        ] {
            let mut st = style.clone();
            st.runtime.rtl = rtl;
            let config = LauncherRenderConfig {
                compact: true,
                search_position: SearchPosition::Bottom,
                layout: LauncherLayout::Simple,
                style: st.clone(),
                ..LauncherRenderConfig::default()
            };
            let items: Vec<_> = (0..12)
                .map(|i| LauncherResult {
                    id: format!("app-{i}"),
                    title: format!("Application {i}"),
                    subtitle: "Utility".into(),
                    pinned: i == 0,
                    ..LauncherResult::default()
                })
                .collect();
            let state = LauncherRenderState {
                query: "app",
                results: &items,
                selected: Some(0),
                search_focused: true,
                ..LauncherRenderState::default()
            };
            let (scene, hits) = render_launcher(&config, &state, &palette);
            verify_inside(&hits, config.content_bounds());
            verify_scene(&scene, 588, 530);

            let search_hit = hit(&hits, "search").rect;
            let r0 = hit(&hits, "result:0").rect;
            let r1 = hit(&hits, "result:1").rect;
            assert!(search_hit.y > r0.y);
            assert!(search_hit.height >= Style::CONTROL_HEIGHT_LG - 0.1);
            let metrics = launcher_layout_metrics(&config, 0, items.len());
            assert!((metrics.row_height - r0.height).abs() < 0.01);
            assert!((metrics.stride - (r1.y - r0.y)).abs() < 0.01);
            assert!((metrics.list_viewport.y - r0.y).abs() < 0.01);

            let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
            assert!(ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { rect, style, .. }
                        if (rect.width - 560.0).abs() < 0.5
                            && (style.radii.tl - 28.0).abs() < 0.5
                            && style.border_width == 0.0
                )
            }));
            assert!(ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { rect, style, .. }
                        if (rect.y - search_hit.y).abs() < 0.5
                            && (rect.height - search_hit.height).abs() < 0.5
                            && style.radii.tl >= search_hit.height * 0.49
                            && style.border_width == 0.0
                )
            }));
            assert!(ops.iter().any(|op| {
                matches!(op, PaintOp::Glyph { payload, .. } if payload.name == "search")
            }));
            let sec_container = role_color(&palette, ColorRole::SecondaryContainer);
            let primary = role_color(&palette, ColorRole::Primary);
            assert!(ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { rect, style, .. }
                        if (rect.y - r0.y).abs() < 0.5
                            && solid_color_eq(&style.fill, sec_container)
                            && style.radii.tl >= 15.5
                )
            }));
            assert!(ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { rect, style, .. }
                        if rect.width <= 4.5
                            && rect.height >= 14.0
                            && solid_color_eq(&style.fill, primary)
                )
            }));
            let (_, glide_hits) = render_launcher(
                &config,
                &LauncherRenderState {
                    selection_glide: Some(0.5),
                    ..state
                },
                &palette,
            );
            verify_inside(&glide_hits, config.content_bounds());

            let browser = LauncherRenderConfig {
                style: st.clone(),
                ..LauncherRenderConfig::browser()
            };
            let providers = [LauncherProviderOverviewItem {
                id: "clip",
                title: "Clipboard",
                prefix: "/clip",
                description: "History",
                glyph: "clipboard",
            }];
            let actions = [("open", "Open")];
            let browser_state = LauncherRenderState {
                query: "term",
                results: &items,
                selected: Some(0),
                providers_overview: &providers,
                context_menu: Some(LauncherContextMenu {
                    index: 0,
                    title: "Application 0",
                    pinned: true,
                    actions: &actions,
                    can_move_up: false,
                    can_move_down: true,
                    anchor_rect: None,
                }),
                ..LauncherRenderState::default()
            };
            let (b_scene, b_hits) = render_launcher(&browser, &browser_state, &palette);
            verify_inside(&b_hits, browser.content_bounds());
            verify_scene(&b_scene, 588, 530);
            let b_ops = &b_scene.paint_scene.as_ref().expect("browser paint").ops;
            let surface_high = role_color(&palette, ColorRole::SurfaceContainerHigh);
            assert!(b_ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { style, .. }
                        if solid_color_eq(&style.fill, surface_high)
                            && style.border_width == 0.0
                            && style.radii.tl >= 16.0
                )
            }));
            for id in [
                "seg:0",
                "seg:1",
                "seg:2",
                "power",
                "search:clear",
                "ctx:launch",
                "ctx:pin",
            ] {
                hit(&b_hits, id);
            }
            let grid = LauncherRenderConfig {
                layout: LauncherLayout::Grid,
                style: st,
                ..LauncherRenderConfig::browser()
            };
            let (g_scene, g_hits) = render_launcher(
                &grid,
                &LauncherRenderState {
                    context_menu: None,
                    ..browser_state
                },
                &palette,
            );
            verify_inside(&g_hits, grid.content_bounds());
            verify_scene(&g_scene, 588, 530);
        }
    }

    #[test]
    fn caelestia_control_center_dashboard_tonal_hierarchy_and_pills() {
        let style = caelestia_style();
        for (palette, sidebar) in [
            (Palette::dark_default(), SidebarMode::Compact),
            (Palette::light_default(), SidebarMode::Compact),
            (Palette::dark_default(), SidebarMode::Full),
        ] {
            let config = ControlCenterRenderConfig {
                sidebar,
                username: "khoa".into(),
                host: "kaze".into(),
                uptime: "up 2h".into(),
                style: style.clone(),
                ..ControlCenterRenderConfig::default()
            };
            let model = ControlCenter {
                wifi: true,
                bluetooth: false,
                media_playing: true,
                media_title: "Night Drive".into(),
                weather_temp: "24C".into(),
                weather_desc: "Clear".into(),
                ..ControlCenter::default()
            };
            let state = ControlCenterRenderState {
                model,
                time_text: "09:42",
                ..ControlCenterRenderState::default()
            };
            let (scene, hits) = render_control_center(&config, &state, &palette);
            verify_inside(&hits, config.content_bounds());
            verify_scene(&scene, 538, 550);

            let ops = &scene.paint_scene.as_ref().expect("cc paint").ops;
            assert!(ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { rect, style, .. }
                        if (rect.width - 510.0).abs() < 0.5
                            && style.radii.tl > 24.0
                            && style.border_width == 0.0
                )
            }));
            let home_tab = hit(&hits, "tab:home").rect;
            let primary = role_color(&palette, ColorRole::Primary);
            assert!(ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { rect, style, .. }
                        if (rect.x - home_tab.x).abs() < 0.5
                            && (rect.y - home_tab.y).abs() < 0.5
                            && solid_color_eq(&style.fill, primary)
                            && (style.radii.tl - home_tab.height * 0.5).abs() < 0.5
                )
            }));
            let wifi_tile = hit(&hits, "toggle:0").rect;
            let bt_tile = hit(&hits, "toggle:1").rect;
            let wifi_r = ops.iter().find_map(|op| match op {
                PaintOp::Rect { rect, style, .. }
                    if (rect.x - wifi_tile.x).abs() < 0.5
                        && (rect.y - wifi_tile.y).abs() < 0.5
                        && solid_color_eq(&style.fill, primary) =>
                {
                    Some(style.radii.tl)
                }
                _ => None,
            });
            let surface_container = role_color(&palette, ColorRole::SurfaceContainer);
            let bt_r = ops.iter().find_map(|op| match op {
                PaintOp::Rect { rect, style, .. }
                    if (rect.x - bt_tile.x).abs() < 0.5
                        && (rect.y - bt_tile.y).abs() < 0.5
                        && solid_color_eq(&style.fill, surface_container) =>
                {
                    Some(style.radii.tl)
                }
                _ => None,
            });
            let Some(wifi_r) = wifi_r else {
                panic!("missing active toggle:0 rect")
            };
            let Some(bt_r) = bt_r else {
                panic!("missing inactive toggle:1 rect")
            };
            assert!(wifi_r > bt_r, "active {wifi_r} should exceed idle {bt_r}");
            assert!(wifi_r >= (wifi_tile.height * 0.42).min(24.0));
            let preset_btn = hit(&hits, "timer-preset:25").rect;
            let card_bg = role_color(&palette, ColorRole::SurfaceContainer);
            assert!(ops.iter().any(|op| {
                matches!(
                    op,
                    PaintOp::Rect { rect, style, .. }
                        if (rect.x - preset_btn.x).abs() < 0.5
                            && (rect.y - preset_btn.y).abs() < 0.5
                            && style.radii.tl >= preset_btn.height * 0.49
                            && style.border_width == 0.0
                            && matches!(
                                style.fill,
                                kaze_render::core::styles::FillStyle::Solid(c)
                                    if color_delta(c, card_bg) >= 0.018
                            )
                )
            }));
        }
    }

    #[test]
    fn notification_actions_fit_their_hits_and_resolve_reply_icons() {
        use crate::parity_extras::{render_toast_parity, ExtraStyle, ToastAction, ToastState};

        let palette = Palette::dark_default();
        let actions = [
            ("reply", "Reply"),
            ("read", "Mark as read"),
            ("archive", "Archive"),
        ];
        let check = |(scene, hits): (Scene, Vec<HitRegion>),
                     prefix: &str,
                     send: &str,
                     full: bool| {
            let ops = &scene.paint_scene.as_ref().expect("notifications scene").ops;
            let contains = |area: Rect, r: &kaze_render::Rect| {
                r.x >= area.x - 0.01
                    && r.y >= area.y - 0.01
                    && r.x + r.width <= right(area) + 0.01
                    && r.y + r.height <= bottom(area) + 0.01
            };
            for (key, label) in actions {
                let area = hit(&hits, &format!("{prefix}{key}")).rect;
                assert!(area.width >= 24.0);
                assert!(ops.iter().any(|op| matches!(op, PaintOp::Text { rect, payload, .. }
                    if contains(area, rect) && !payload.text.is_empty() && (!full || payload.text == label))));
            }
            let send = hit(&hits, send).rect;
            assert!(ops
                .iter()
                .any(|op| matches!(op, PaintOp::Glyph { rect, payload, .. }
                if contains(send, rect) && kaze_render::has_icon_glyph(&payload.name))));
        };
        for (width, sidebar) in [(525.0, SidebarMode::None), (340.0, SidebarMode::Compact)] {
            let config = ControlCenterRenderConfig {
                width,
                sidebar,
                ..Default::default()
            };
            let state = ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::Notifications,
                    ..Default::default()
                },
                notifications: &[NotificationEntry {
                    id: "17",
                    title: "Message",
                    ..Default::default()
                }],
                notification_meta: &[NotificationMeta {
                    id: "17",
                    actions: &actions,
                    ..Default::default()
                }],
                replying_notification_id: Some(17),
                ..Default::default()
            };
            check(
                render_control_center(&config, &state, &palette),
                "notification-action:17:",
                "notification-reply-send:17",
                width == 525.0,
            );
        }
        for width in [340.0, 280.0] {
            let toast = ToastState {
                width,
                actions: &actions.map(|(key, label)| ToastAction { key, label }),
                reply_active: true,
                ..Default::default()
            };
            check(
                render_toast_parity(&palette, &ExtraStyle::default(), &toast),
                "action:",
                "reply-send",
                true,
            );
        }
    }

    #[test]
    fn caelestia_notifications_drawer_pills_groups_and_actions() {
        let palette = Palette::dark_default();
        let style = caelestia_style();
        let config = ControlCenterRenderConfig {
            sidebar: SidebarMode::None,
            height: 620.0,
            style,
            ..ControlCenterRenderConfig::default()
        };
        let empty_state = ControlCenterRenderState {
            model: ControlCenter {
                active_tab: ControlCenterTab::Notifications,
                ..ControlCenter::default()
            },
            ..ControlCenterRenderState::default()
        };
        let (empty_scene, empty_hits) = render_control_center(&config, &empty_state, &palette);
        verify_inside(&empty_hits, config.content_bounds());
        verify_scene(&empty_scene, 538, 650);
        let empty_ops = &empty_scene.paint_scene.as_ref().expect("empty notif").ops;
        assert!(empty_ops
            .iter()
            .any(|op| { matches!(op, PaintOp::Glyph { payload, .. } if payload.name == "bell") }));

        let notifs = [
            NotificationEntry {
                id: "10",
                title: "Build Complete",
                body: "Workspace checks succeeded.",
                glyph: "bell",
                period: NotificationPeriod::Today,
            },
            NotificationEntry {
                id: "11",
                title: "Tests Passed",
                body: "All parity checks clean.",
                glyph: "bell",
                period: NotificationPeriod::Today,
            },
        ];
        let meta = [
            NotificationMeta {
                id: "10",
                app_name: "Cargo",
                timestamp_text: "now",
                icon: None,
                actions: &[("open", "Open"), ("reply", "Reply")],
                expanded: false,
            },
            NotificationMeta {
                id: "11",
                app_name: "Cargo",
                timestamp_text: "1m",
                icon: None,
                actions: &[],
                expanded: false,
            },
        ];
        let state = ControlCenterRenderState {
            model: ControlCenter {
                active_tab: ControlCenterTab::Notifications,
                notification_count: 2,
                ..ControlCenter::default()
            },
            notifications: &notifs,
            notification_meta: &meta,
            notifications_grouped: true,
            replying_notification_id: Some(10),
            ..ControlCenterRenderState::default()
        };
        let (scene, hits) = render_control_center(&config, &state, &palette);
        verify_inside(&hits, config.content_bounds());
        verify_scene(&scene, 538, 650);

        let filter0 = hit(&hits, "notification-filter:0").rect;
        let ops = &scene.paint_scene.as_ref().expect("notif paint").ops;
        let primary = role_color(&palette, ColorRole::Primary);
        let surface_highest = role_color(&palette, ColorRole::SurfaceContainerHighest);
        let sec_container = role_color(&palette, ColorRole::SecondaryContainer);
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.x - filter0.x).abs() < 0.5
                        && (rect.y - filter0.y).abs() < 0.5
                        && solid_color_eq(&style.fill, primary)
                        && style.radii.tl >= filter0.height * 0.49
            )
        }));
        assert!(!ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, .. }
                    if rect.y >= filter0.y - 4.0
                        && rect.y <= bottom(filter0) + 4.0
                        && (rect.width - 1.0).abs() < 0.1
                        && rect.height >= 20.0
            )
        }));
        let action_btn = hit(&hits, "notification-action:10:open").rect;
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.x - action_btn.x).abs() < 0.5
                        && (rect.y - action_btn.y).abs() < 0.5
                        && solid_color_eq(&style.fill, surface_highest)
                        && style.radii.tl >= action_btn.height * 0.49
            )
        }));
        assert!(ops
            .iter()
            .any(|op| { matches!(op, PaintOp::Text { payload, .. } if payload.text == "2") }));
        assert!(ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { style, .. }
                    if solid_color_eq(&style.fill, sec_container) && style.radii.tl >= 10.0
            )
        }));
        for id in [
            "notification-group:Cargo",
            "notification-group-mute:Cargo",
            "notification-group-clear:Cargo",
            "notification-reply-input",
            "notification-reply-send:10",
            "notification-reply-cancel:10",
            "dnd",
            "clear-notifications",
        ] {
            hit(&hits, id);
        }
    }

    #[test]
    fn caelestia_subtabs_tonal_visibility_and_sharp_preset_isolation() {
        let palette = Palette::dark_default();
        let config = ControlCenterRenderConfig {
            height: 620.0,
            style: caelestia_style(),
            ..ControlCenterRenderConfig::default()
        };
        let surface_container = role_color(&palette, ColorRole::SurfaceContainer);
        let surface_high = role_color(&palette, ColorRole::SurfaceContainerHigh);
        let surface_low = role_color(&palette, ColorRole::SurfaceContainerLow);
        let sec_container = role_color(&palette, ColorRole::SecondaryContainer);

        let aps = [
            NetworkAccessPoint {
                id: "ap-conn",
                ssid: "Home5G",
                signal: 90,
                secure: true,
                saved: true,
                connected: true,
            },
            NetworkAccessPoint {
                id: "ap-idle",
                ssid: "Guest",
                signal: 60,
                secure: false,
                saved: false,
                connected: false,
            },
        ];
        let (net_scene, net_hits) = render_control_center(
            &config,
            &ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::Network,
                    wifi: true,
                    ..ControlCenter::default()
                },
                network_available: true,
                access_points: &aps,
                ..ControlCenterRenderState::default()
            },
            &palette,
        );
        verify_inside(&net_hits, config.content_bounds());
        verify_scene(&net_scene, 538, 650);
        let net_ops = &net_scene.paint_scene.as_ref().expect("net paint").ops;
        let conn_row = hit(&net_hits, "ap:ap-conn").rect;
        let idle_row = hit(&net_hits, "ap:ap-idle").rect;
        assert!(net_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.y - conn_row.y).abs() < 0.5
                        && solid_color_eq(&style.fill, sec_container)
            )
        }));
        assert!(net_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.y - idle_row.y).abs() < 0.5
                        && solid_color_eq(&style.fill, surface_container)
            )
        }));

        let (cap_scene, cap_hits) = render_control_center(
            &config,
            &ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::Capture,
                    ..ControlCenter::default()
                },
                ..ControlCenterRenderState::default()
            },
            &palette,
        );
        verify_inside(&cap_hits, config.content_bounds());
        verify_scene(&cap_scene, 538, 650);
        let cap_btn = hit(&cap_hits, "cap-record:full").rect;
        let cap_ops = &cap_scene.paint_scene.as_ref().expect("cap paint").ops;
        assert!(cap_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.x - cap_btn.x).abs() < 0.5
                        && (rect.y - cap_btn.y).abs() < 0.5
                        && solid_color_eq(&style.fill, surface_high)
                        && style.radii.tl >= cap_btn.height * 0.49
            )
        }));

        let (pwr_scene, pwr_hits) = render_control_center(
            &config,
            &ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::Power,
                    battery_percent: Some(72),
                    power_profile_name: "balanced".into(),
                    ..ControlCenter::default()
                },
                power_profiles: &["Power Saver", "Balanced", "Performance"],
                ..ControlCenterRenderState::default()
            },
            &palette,
        );
        verify_inside(&pwr_hits, config.content_bounds());
        verify_scene(&pwr_scene, 538, 650);
        let pwr_ops = &pwr_scene.paint_scene.as_ref().expect("pwr paint").ops;
        assert!(pwr_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { style, .. } if solid_color_eq(&style.fill, surface_low)
            )
        }));

        let (cal_scene, cal_hits) = render_control_center(
            &config,
            &ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::Calendar,
                    ..ControlCenter::default()
                },
                calendar_year: 2026,
                calendar_month: 5,
                calendar_today: Some(5),
                ..ControlCenterRenderState::default()
            },
            &palette,
        );
        verify_inside(&cal_hits, config.content_bounds());
        verify_scene(&cal_scene, 538, 650);
        let cal_ops = &cal_scene.paint_scene.as_ref().expect("cal paint").ops;
        assert!(cal_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.width - 28.0).abs() < 0.5
                        && (rect.height - 28.0).abs() < 0.5
                        && solid_color_eq(&style.fill, sec_container)
                        && (style.radii.tl - 14.0).abs() < 0.5
            )
        }));

        let sharp = sharp_style();
        assert!(!sharp.is_tonal_expressive());
        let sharp_cfg = ControlCenterRenderConfig {
            style: sharp,
            ..ControlCenterRenderConfig::default()
        };
        let (sharp_scene, sharp_hits) =
            render_control_center(&sharp_cfg, &ControlCenterRenderState::default(), &palette);
        verify_inside(&sharp_hits, sharp_cfg.content_bounds());
        verify_scene(&sharp_scene, 538, 550);
        let sharp_ops = &sharp_scene.paint_scene.as_ref().expect("sharp paint").ops;
        assert!(sharp_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.width - 510.0).abs() < 0.5
                        && style.radii.tl == 0.0
                        && style.border_width > 0.0
            )
        }));
    }

    fn caelestia_palette(dark: bool) -> Palette {
        use kaze_theme::color::RgbaColor;
        if dark {
            Palette {
                primary: RgbaColor::rgb_hex(0xd0bcff),
                on_primary: RgbaColor::rgb_hex(0x381e72),
                primary_container: RgbaColor::rgb_hex(0x4f378b),
                on_primary_container: RgbaColor::rgb_hex(0xeaddff),
                secondary: RgbaColor::rgb_hex(0xccc2dc),
                on_secondary: RgbaColor::rgb_hex(0x332d41),
                secondary_container: RgbaColor::rgb_hex(0x4a4458),
                on_secondary_container: RgbaColor::rgb_hex(0xe8def8),
                tertiary: RgbaColor::rgb_hex(0xefb8c8),
                on_tertiary: RgbaColor::rgb_hex(0x492532),
                error: RgbaColor::rgb_hex(0xf2b8b5),
                on_error: RgbaColor::rgb_hex(0x601410),
                error_container: RgbaColor::rgb_hex(0x8c1d18),
                on_error_container: RgbaColor::rgb_hex(0xf9dedc),
                surface: RgbaColor::rgb_hex(0x141218),
                on_surface: RgbaColor::rgb_hex(0xe6e0e9),
                on_surface_variant: RgbaColor::rgb_hex(0xcac4d0),
                surface_container_low: RgbaColor::rgb_hex(0x1d1b20),
                surface_container: RgbaColor::rgb_hex(0x211f26),
                surface_container_high: RgbaColor::rgb_hex(0x2b2930),
                surface_container_highest: RgbaColor::rgb_hex(0x36343b),
                outline_variant: RgbaColor::rgb_hex(0x49454f),
                ..Palette::dark_default()
            }
        } else {
            Palette {
                primary: RgbaColor::rgb_hex(0x6750a4),
                on_primary: RgbaColor::rgb_hex(0xffffff),
                primary_container: RgbaColor::rgb_hex(0xeaddff),
                on_primary_container: RgbaColor::rgb_hex(0x21005d),
                secondary: RgbaColor::rgb_hex(0x625b71),
                on_secondary: RgbaColor::rgb_hex(0xffffff),
                secondary_container: RgbaColor::rgb_hex(0xe8def8),
                on_secondary_container: RgbaColor::rgb_hex(0x1d192b),
                tertiary: RgbaColor::rgb_hex(0x7d5260),
                on_tertiary: RgbaColor::rgb_hex(0xffffff),
                error: RgbaColor::rgb_hex(0xb3261e),
                on_error: RgbaColor::rgb_hex(0xffffff),
                error_container: RgbaColor::rgb_hex(0xf9dedc),
                on_error_container: RgbaColor::rgb_hex(0x410e0b),
                surface: RgbaColor::rgb_hex(0xfef7ff),
                on_surface: RgbaColor::rgb_hex(0x1d1b20),
                on_surface_variant: RgbaColor::rgb_hex(0x49454f),
                surface_container_low: RgbaColor::rgb_hex(0xf7f2fa),
                surface_container: RgbaColor::rgb_hex(0xf3edf7),
                surface_container_high: RgbaColor::rgb_hex(0xece6f0),
                surface_container_highest: RgbaColor::rgb_hex(0xe6e0e9),
                outline_variant: RgbaColor::rgb_hex(0xcac4d0),
                ..Palette::light_default()
            }
        }
    }

    #[test]
    fn caelestia_borderless_inputs_rtl_narrow_scales_and_semantic_contrast() {
        let style = caelestia_style();
        let dark = caelestia_palette(true);
        let light_caelestia = caelestia_palette(false);
        let light_default = Palette::light_default();

        let items = [LauncherResult {
            id: "app-0".into(),
            title: "Terminal".into(),
            subtitle: "Shell".into(),
            badge: "Term".into(),
            pinned: true,
            ..LauncherResult::default()
        }];
        let search_cfg = LauncherRenderConfig {
            compact: true,
            search_position: SearchPosition::Bottom,
            style: style.clone(),
            ..LauncherRenderConfig::default()
        };
        let (l_scene, l_hits) = render_launcher(
            &search_cfg,
            &LauncherRenderState {
                query: "term",
                results: &items,
                selected: Some(0),
                search_focused: true,
                ..LauncherRenderState::default()
            },
            &dark,
        );
        let search_rect = hit(&l_hits, "search").rect;
        let l_ops = &l_scene.paint_scene.as_ref().expect("paint").ops;
        assert!(l_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, style, .. }
                    if (rect.y - search_rect.y).abs() < 0.5
                        && (rect.height - search_rect.height).abs() < 0.5
                        && style.border_width == 0.0
                        && style.radii.tl >= search_rect.height * 0.49
            )
        }));

        let (empty_l_scene, empty_l_hits) = render_launcher(
            &search_cfg,
            &LauncherRenderState {
                query: "nonexistent",
                results: &[],
                selected: None,
                search_focused: true,
                ..LauncherRenderState::default()
            },
            &dark,
        );
        verify_inside(&empty_l_hits, search_cfg.content_bounds());
        let empty_l_ops = &empty_l_scene.paint_scene.as_ref().expect("empty").ops;
        assert!(empty_l_ops
            .iter()
            .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "No results")));

        let mut rtl_style = style.clone();
        rtl_style.runtime.rtl = true;
        let rtl_cfg = LauncherRenderConfig {
            compact: true,
            search_position: SearchPosition::Bottom,
            style: rtl_style.clone(),
            ..LauncherRenderConfig::default()
        };
        let (rtl_scene, rtl_hits) = render_launcher(
            &rtl_cfg,
            &LauncherRenderState {
                query: "t",
                results: &items,
                selected: Some(0),
                ..LauncherRenderState::default()
            },
            &dark,
        );
        verify_inside(&rtl_hits, rtl_cfg.content_bounds());
        let r0 = hit(&rtl_hits, "result:0").rect;
        let pin_drag = hit(&rtl_hits, "pinned-drag:0").rect;
        assert!(
            pin_drag.x + pin_drag.width * 0.5 < r0.x + r0.width * 0.5,
            "rtl pinned-drag should be on left side: drag={pin_drag:?} row={r0:?}"
        );
        let rtl_ops = &rtl_scene.paint_scene.as_ref().expect("rtl ops").ops;
        assert!(rtl_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Text { payload, transform, .. }
                    if payload.text == "^1" && transform.m[2] < r0.x + r0.width * 0.5
            )
        }));

        let providers: Vec<_> = (0..12)
            .map(|i| LauncherProviderOverviewItem {
                id: if i == 0 { "clip" } else { "win" },
                title: "Clipboard",
                prefix: "/clip",
                description: "History",
                glyph: "clipboard",
            })
            .collect();
        let rtl_browser = LauncherRenderConfig {
            style: rtl_style.clone(),
            ..LauncherRenderConfig::browser()
        };
        let (rb_scene, rb_hits) = render_launcher(
            &rtl_browser,
            &LauncherRenderState {
                query: "t",
                results: &items,
                section: 2,
                selected: Some(0),
                providers_overview: &providers,
                ..LauncherRenderState::default()
            },
            &dark,
        );
        verify_inside(&rb_hits, rtl_browser.content_bounds());
        let pwr_rect = hit(&rb_hits, "power").rect;
        let rb_bounds = rtl_browser.content_bounds();
        assert!(
            pwr_rect.x + pwr_rect.width * 0.5 < rb_bounds.x + rb_bounds.width * 0.5,
            "rtl browser power button should sit on left side: {pwr_rect:?}"
        );
        let rb_ops = &rb_scene.paint_scene.as_ref().expect("rb").ops;
        assert!(rb_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Text { payload, transform, .. }
                    if payload.text == "/clip"
                        && transform.m[2] < rb_bounds.x + rb_bounds.width * 0.5
            )
        }));

        let narrow_launcher = LauncherRenderConfig {
            width: 280.0,
            height: 240.0,
            style: PanelRenderStyle {
                content_scale: 1.5,
                ..style.clone()
            },
            ..LauncherRenderConfig::browser()
        };
        let (_, nl_hits) = render_launcher(
            &narrow_launcher,
            &LauncherRenderState {
                query: "test",
                results: &items,
                ..LauncherRenderState::default()
            },
            &dark,
        );
        verify_inside(&nl_hits, narrow_launcher.content_bounds());

        let notifs = [
            NotificationEntry {
                id: "10",
                title: "Long Notification Title Example",
                body: "Detailed notification body.",
                glyph: "bell",
                period: NotificationPeriod::Today,
            },
            NotificationEntry {
                id: "11",
                title: "Second Notification",
                body: "Another body.",
                glyph: "bell",
                period: NotificationPeriod::Today,
            },
        ];
        let meta = [
            NotificationMeta {
                id: "10",
                app_name: "Visual Studio Code Insiders Development Build Very Long Name",
                timestamp_text: "12m ago",
                icon: None,
                actions: &[("open", "Open"), ("reply", "Reply")],
                expanded: false,
            },
            NotificationMeta {
                id: "11",
                app_name: "Visual Studio Code Insiders Development Build Very Long Name",
                timestamp_text: "15m ago",
                icon: None,
                actions: &[],
                expanded: false,
            },
        ];
        let aps = [NetworkAccessPoint {
            id: "ap-1",
            ssid: "VeryLongOfficeNetworkSSID",
            signal: 90,
            secure: true,
            saved: true,
            connected: true,
        }];
        let bts = [BluetoothDevice {
            id: "bt-1",
            title: "LongBluetoothHeadphonesName",
            glyph: "headphones",
            state: BluetoothDeviceState::Connected,
            battery: Some(80),
        }];

        for (scale, width, height, rtl) in [
            (1.0, 320.0, 240.0, false),
            (0.75, 510.0, 520.0, false),
            (1.5, 320.0, 240.0, false),
            (1.0, 510.0, 520.0, true),
        ] {
            let mut st_style = style.clone();
            st_style.content_scale = scale;
            st_style.runtime.rtl = rtl;
            let cfg = ControlCenterRenderConfig {
                width,
                height,
                sidebar: SidebarMode::Full,
                username: "khoa".into(),
                host: "kaze".into(),
                uptime: "up 3h".into(),
                style: st_style,
                ..ControlCenterRenderConfig::default()
            };
            let bounds = cfg.content_bounds();
            for tab in TABS {
                let st = ControlCenterRenderState {
                    model: ControlCenter {
                        active_tab: tab,
                        wifi: true,
                        bluetooth: true,
                        battery_percent: Some(50),
                        power_profile_name: "balanced".into(),
                        media_playing: true,
                        media_title: "Long Track Title".into(),
                        weather_temp: "22C".into(),
                        weather_desc: "Clear".into(),
                        notification_count: 2,
                        ..ControlCenter::default()
                    },
                    time_text: "10:25",
                    network_available: true,
                    access_points: &aps,
                    bluetooth_devices: &bts,
                    notifications: &notifs,
                    notification_meta: &meta,
                    notifications_grouped: true,
                    replying_notification_id: Some(10),
                    calendar_year: 2026,
                    calendar_month: 5,
                    calendar_today: Some(5),
                    calendar_selected_day: Some(6),
                    ..ControlCenterRenderState::default()
                };
                let (sc, hs) = render_control_center(&cfg, &st, &dark);
                verify_inside(&hs, bounds);
                if tab == ControlCenterTab::Home {
                    let ops = &sc.paint_scene.as_ref().expect("home").ops;
                    let t0 = hit(&hs, "toggle:0").rect;
                    let t1 = hit(&hs, "toggle:1").rect;
                    let primary = role_color(&dark, ColorRole::Primary);
                    let sc_col = role_color(&dark, ColorRole::SurfaceContainer);
                    let r0 = ops.iter().find_map(|op| match op {
                        PaintOp::Rect { rect, style, .. }
                            if (rect.x - t0.x).abs() < 0.5
                                && (rect.y - t0.y).abs() < 0.5
                                && solid_color_eq(&style.fill, primary) =>
                        {
                            Some(style.radii.tl)
                        }
                        _ => None,
                    });
                    let r1 = ops.iter().find_map(|op| match op {
                        PaintOp::Rect { rect, style, .. }
                            if (rect.x - t1.x).abs() < 0.5
                                && (rect.y - t1.y).abs() < 0.5
                                && solid_color_eq(&style.fill, sc_col) =>
                        {
                            Some(style.radii.tl)
                        }
                        _ => None,
                    });
                    if let (Some(a), Some(b)) = (r0, r1) {
                        assert!(a >= b, "active {a} should be >= idle {b}");
                        assert!(b <= t1.width.min(t1.height) * 0.5 + 0.1);
                    }
                    if let (Some(s), Some(tab_home)) = (
                        hs.iter().find(|h| h.id == "settings"),
                        hs.iter().find(|h| h.id == "tab:home"),
                    ) {
                        if rtl {
                            assert!(right(s.rect) <= tab_home.rect.x + 0.1);
                        } else {
                            assert!(s.rect.x >= right(tab_home.rect) - 0.1);
                        }
                    }
                }
                if tab == ControlCenterTab::Calendar {
                    let ops = &sc.paint_scene.as_ref().expect("cal").ops;
                    if let Some(d5) = hs.iter().find(|h| h.id == "cc-cal-day:5") {
                        let sec = role_color(&dark, ColorRole::SecondaryContainer);
                        if let Some(bw) = ops.iter().find_map(|op| match op {
                            PaintOp::Rect { rect, style, .. }
                                if solid_color_eq(&style.fill, sec)
                                    && (rect.x + rect.width * 0.5
                                        - (d5.rect.x + d5.rect.width * 0.5))
                                        .abs()
                                        < 2.0 =>
                            {
                                Some(rect.width)
                            }
                            _ => None,
                        }) {
                            assert!(bw <= d5.rect.width + 0.1);
                        }
                    }
                }
            }
        }

        let cap_cfg = ControlCenterRenderConfig {
            style: style.clone(),
            ..ControlCenterRenderConfig::default()
        };
        let (cap_scene, _) = render_control_center(
            &cap_cfg,
            &ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::Capture,
                    ..ControlCenter::default()
                },
                recording_active: true,
                recording_label: "REC 00:12",
                ..ControlCenterRenderState::default()
            },
            &dark,
        );
        let cap_ops = &cap_scene.paint_scene.as_ref().expect("cap").ops;
        let expected_on_err = role_color(&dark, ColorRole::OnError);
        assert!(cap_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Text { payload, .. }
                    if payload.text == "REC 00:12"
                        && color_delta(payload.color, expected_on_err) < 0.02
            )
        }));

        for light_pal in [&light_default, &light_caelestia] {
            let (light_cc, light_hits) =
                render_control_center(&cap_cfg, &ControlCenterRenderState::default(), light_pal);
            verify_inside(&light_hits, cap_cfg.content_bounds());
            verify_scene(&light_cc, 538, 550);
            let preset_rect = hit(&light_hits, "timer-preset:25").rect;
            let lcc_ops = &light_cc.paint_scene.as_ref().expect("light").ops;
            let card_bg = role_color(light_pal, ColorRole::SurfaceContainer);
            let preset_fill = lcc_ops.iter().find_map(|op| match op {
                PaintOp::Rect { rect, style, .. }
                    if (rect.x - preset_rect.x).abs() < 0.5
                        && (rect.y - preset_rect.y).abs() < 0.5 =>
                {
                    match style.fill {
                        kaze_render::core::styles::FillStyle::Solid(c) => Some(c),
                        _ => None,
                    }
                }
                _ => None,
            });
            let Some(pf) = preset_fill else {
                panic!("missing timer-preset:25 rect")
            };
            assert!(
                color_delta(pf, card_bg) >= 0.02,
                "light timer preset must be clearly visible on card: {pf:?} vs {card_bg:?}"
            );
        }

        let (cal_scene, _) = render_control_center(
            &cap_cfg,
            &ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::Calendar,
                    ..ControlCenter::default()
                },
                calendar_year: 2026,
                calendar_month: 5,
                calendar_today: Some(5),
                ..ControlCenterRenderState::default()
            },
            &dark,
        );
        let cal_ops = &cal_scene.paint_scene.as_ref().expect("cal").ops;
        let on_sec = role_color(&dark, ColorRole::OnSecondaryContainer);
        let tertiary = role_color(&dark, ColorRole::Tertiary);
        assert!(cal_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Text { payload, .. }
                    if payload.text == "5" && color_delta(payload.color, on_sec) < 0.02
            )
        }));
        assert!(cal_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Text { payload, .. }
                    if payload.text == "Sa" && color_delta(payload.color, tertiary) < 0.02
            )
        }));
    }

    #[test]
    fn dashboard_system_tab_sharp_layout_scrollbar_gutter_and_hover_alignment() {
        let pal = Palette::dark_default();
        let cfg = ControlCenterRenderConfig {
            width: 595.0,
            height: 520.0,
            sidebar: SidebarMode::Compact,
            sidebar_section_mode: Some(SidebarMode::Compact),
            shadow_enabled: false,
            border_width: 2.0,
            username: "khoa".into(),
            host: "arch".into(),
            uptime: "up 2h".into(),
            version: "kaze-shell".into(),
            compositor_label: "Hyprland".into(),
            style: sharp_style(),
            ..ControlCenterRenderConfig::default()
        };
        let cpu_hist = [12.0, 24.0, 35.0, 42.0, 30.0, 22.0];
        let ram_hist = [44.0, 45.0, 46.0, 47.0, 46.0, 48.0];
        let cores = [10.0, 35.0, 62.0, 18.0, 90.0, 25.0, 40.0, 12.0];
        let gpu_hist = [18.0, 22.0, 25.0];
        let procs = [
            DashboardProcess {
                pid: 1001,
                name: "firefox",
                cpu_percent: 18.4,
                ram_mb: 2450,
            },
            DashboardProcess {
                pid: 1002,
                name: "rust-analyzer",
                cpu_percent: 12.2,
                ram_mb: 1820,
            },
            DashboardProcess {
                pid: 1003,
                name: "kaze-shell",
                cpu_percent: 1.5,
                ram_mb: 64,
            },
            DashboardProcess {
                pid: 1004,
                name: "pipewire",
                cpu_percent: 0.8,
                ram_mb: 32,
            },
            DashboardProcess {
                pid: 1005,
                name: "foot",
                cpu_percent: 0.4,
                ram_mb: 28,
            },
        ];
        let disks = [
            SystemDisk {
                mount: "/",
                used_percent: 42.0,
                detail: "120.5 / 280.0 GB",
            },
            SystemDisk {
                mount: "/home",
                used_percent: 61.0,
                detail: "305.0 / 500.0 GB",
            },
        ];
        let health = [
            ("PipeWire", true),
            ("Network", true),
            ("Bluetooth", true),
            ("Hyprland", true),
        ];
        let make_state =
            |hovered: Option<&'static str>, scroll_offset: f32| ControlCenterRenderState {
                model: ControlCenter {
                    active_tab: ControlCenterTab::System,
                    cpu_percent: 34.0,
                    ram_percent: 48.0,
                    ..ControlCenter::default()
                },
                interaction: PanelInteraction {
                    hovered,
                    ..PanelInteraction::default()
                },
                scroll_offset,
                cpu_history: &cpu_hist,
                cpu_cores: &cores,
                ram_history: &ram_hist,
                gpu_percent: Some(25.0),
                gpu_history: &gpu_hist,
                gpu_temp_c: Some(54.0),
                gpu_vram_detail: "2.1/8.0 GB",
                cpu_temp_c: Some(58.0),
                cpu_freq_ghz: Some(3.85),
                ram_detail: "15.4/32.0 GB",
                swap_percent: Some(4.0),
                load_avg: "1.20  0.95  0.80",
                net_rx_rate: "1.4 MB/s",
                net_tx_rate: "240 KB/s",
                disks: &disks,
                top_processes: &procs,
                service_health: &health,
                ..ControlCenterRenderState::default()
            };

        let (idle_scene, idle_hits) = render_control_center(&cfg, &make_state(None, 220.0), &pal);
        let (hover_kill_scene, hover_kill_hits) =
            render_control_center(&cfg, &make_state(Some("sys-kill:1001"), 220.0), &pal);
        let (hover_ram_scene, hover_ram_hits) =
            render_control_center(&cfg, &make_state(Some("sys-sort:ram"), 220.0), &pal);
        let (hover_scroll_scene, hover_scroll_hits) =
            render_control_center(&cfg, &make_state(Some("system-scrollbar"), 220.0), &pal);

        let sb_track = hit(&hover_scroll_hits, "system-scrollbar:track").rect;
        let sort_ram = hit(&idle_hits, "sys-sort:ram").rect;
        let kill_1001 = hit(&idle_hits, "sys-kill:1001").rect;
        assert!(
            sort_ram.x + sort_ram.width <= sb_track.x,
            "sys-sort:ram ({sort_ram:?}) must not overlap hovered scrollbar ({sb_track:?})"
        );
        assert!(
            kill_1001.x + kill_1001.width <= sb_track.x,
            "sys-kill:1001 ({kill_1001:?}) must not overlap hovered scrollbar ({sb_track:?})"
        );
        assert_eq!(hit(&hover_kill_hits, "sys-kill:1001").rect, kill_1001);
        assert_eq!(hit(&hover_ram_hits, "sys-sort:ram").rect, sort_ram);

        let find_kill_glyph = |scene: &Scene| -> Rect {
            let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
            ops.iter()
                .find_map(|op| match op {
                    PaintOp::Glyph {
                        rect: r, payload, ..
                    } if payload.name == "x"
                        && r.x >= kill_1001.x - 0.5
                        && r.x + r.width <= kill_1001.x + kill_1001.width + 0.5
                        && r.y >= kill_1001.y - 0.5
                        && r.y + r.height <= kill_1001.y + kill_1001.height + 0.5 =>
                    {
                        Some(Rect {
                            x: r.x,
                            y: r.y,
                            width: r.width,
                            height: r.height,
                        })
                    }
                    _ => None,
                })
                .expect("kill glyph inside sys-kill:1001")
        };
        let idle_glyph = find_kill_glyph(&idle_scene);
        let hover_glyph = find_kill_glyph(&hover_kill_scene);
        assert_eq!(idle_glyph, hover_glyph);
        let kill_cx = kill_1001.x + kill_1001.width * 0.5;
        let glyph_cx = idle_glyph.x + idle_glyph.width * 0.5;
        assert!(
            (glyph_cx - kill_cx).abs() <= 0.5,
            "kill glyph must be centered inside 26px button: glyph={idle_glyph:?} btn={kill_1001:?}"
        );

        for scene in [
            &idle_scene,
            &hover_kill_scene,
            &hover_ram_scene,
            &hover_scroll_scene,
        ] {
            let ops = &scene.paint_scene.as_ref().expect("scene").ops;
            for op in ops {
                if let PaintOp::Rect { style, .. } = op {
                    assert!(
                        style.radii.tl == 0.0
                            && style.radii.tr == 0.0
                            && style.radii.br == 0.0
                            && style.radii.bl == 0.0,
                        "sharp omarchy-rail Dashboard rect had non-zero radii: {:?}",
                        style.radii
                    );
                }
            }
        }
    }
}
