mod control_center;
mod launcher;

pub use self::control_center::{
    render_control_center, AudioStream, BluetoothDevice, BluetoothDeviceState,
    ControlCenterRenderConfig, ControlCenterRenderState, NetworkAccessPoint, NotificationEntry,
    NotificationPeriod, SidebarMode,
};
pub use self::launcher::{
    render_launcher, LauncherLayout, LauncherRenderConfig, LauncherRenderState, SearchPosition,
};

use kaze_render::core::styles::{ColorF, Radii, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_render::{with_exact_text, PaintOp, PaintScene, Scene};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ControlCanvas, ControlState, ControlTheme, Label, Segment, Segmented,
};
use kaze_ui::kit_layout::{
    ColorSpec, OverlayScrollbar, PopupChrome, RuntimeStyle, ScrollState, Style,
};
use kaze_ui::{Axis, ColorRole, HitRegion, Palette, Point, Rect, Size};

#[derive(Clone, Debug)]
pub struct PanelRenderStyle {
    pub runtime: RuntimeStyle,
    pub font_family: String,
    pub content_scale: f32,
    pub buffer_scale: f32,
    pub background_opacity: f32,
    pub card_opacity: f32,
    pub shadow: ShadowStyle,
}

impl Default for PanelRenderStyle {
    fn default() -> Self {
        Self {
            runtime: RuntimeStyle::default(),
            font_family: String::new(),
            content_scale: 1.0,
            buffer_scale: 1.0,
            background_opacity: 1.0,
            card_opacity: 1.0,
            shadow: ShadowStyle::default(),
        }
    }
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
            preset: self.runtime.preset,
            button_borders: self.runtime.button_borders,
            card_borders: self.runtime.card_borders,
            input_borders: self.runtime.input_borders,
            popup_borders: self.runtime.popup_borders,
            corner_radius_scale: self.runtime.corner_radius_scale(),
            content_scale: self.scale(),
        }
    }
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

    fn label(
        self,
        canvas: &ControlCanvas<'_>,
        text: &'a str,
        size: f32,
        weight: u16,
        role: ColorRole,
    ) -> Label<'a> {
        Label {
            family: &self.style.font_family,
            size: self.px(size),
            weight,
            color: Some(canvas.color(role)),
            ellipsis: true,
            ..Label::new(text)
        }
    }

    fn card(self, canvas: &mut ControlCanvas<'_>, bounds: Rect) {
        canvas.frame(
            bounds,
            Radii::uniform(canvas.theme.radius(Style::RADIUS_XL)),
            canvas
                .color(ColorRole::SurfaceContainer)
                .multiply_alpha(self.style.card_opacity.clamp(0.0, 1.0)),
            canvas
                .theme
                .card_borders
                .then(|| (canvas.color(ColorRole::OutlineVariant), Style::BORDER_WIDTH)),
        );
    }

    fn icon(
        self,
        canvas: &mut ControlCanvas<'_>,
        id: &str,
        glyph: &str,
        bounds: Rect,
        variant: ButtonVariant,
    ) {
        Button {
            leading: Some(glyph),
            state: self.interaction.state(id),
            glyph_size: Some(self.px(Style::BASE_GLYPH_SIZE)),
            ..Button::new(id, "", variant)
        }
        .draw(canvas, bounds);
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
            let mut scrollbar = OverlayScrollbar::default();
            scrollbar.set_hovered(self.interaction.hovered == Some(id), true);
            let x = if canvas.rtl {
                view.x
            } else {
                right(view) - self.px(Style::SCROLLBAR_WIDTH)
            };
            if let Some(bar) = scrollbar.geometry(
                &state,
                Axis::Vertical,
                Point { x, y: view.y },
                canvas.rtl,
                self.style.scale(),
            ) {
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
                canvas.hit(id, bar.thumb_hit, ControlState::default());
            }
        });
    }
}

fn render_panel(
    popup: PopupChrome,
    style: &PanelRenderStyle,
    _border_width: f32,
    palette: &Palette,
    draw: impl FnOnce(&mut ControlCanvas<'_>, Rect),
) -> (Scene, Vec<HitRegion>) {
    let bounds = popup.content_rect();
    let theme = style.theme();
    let radius = theme.panel_radius();
    let opacity = style.background_opacity.clamp(0.0, 1.0);
    let mut ops = Vec::new();
    let mut hits = Vec::new();
    let scale = if style.buffer_scale.is_finite() && style.buffer_scale > 0.0 {
        style.buffer_scale
    } else {
        1.0
    };
    with_exact_text(|text| {
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, text);
        canvas.text_scale = scale;
        canvas.rtl = style.runtime.rtl;
        let fill = canvas.color(ColorRole::Surface).multiply_alpha(opacity);
        canvas.kds_surface_frame(bounds, radius, fill, theme.popup_borders);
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
        assert!(alpha(width / 2, height - 12) > 0);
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
        assert_eq!(config.content_bounds(), rect(0.0, 0.0, 560.0, 500.0));
        assert_eq!(hit(&hits, "search").rect, rect(16.0, 16.0, 528.0, 40.0));
        assert_eq!(hit(&hits, "result:0").rect, rect(16.0, 64.0, 516.0, 32.0));
        assert_eq!(hit(&hits, "result:1").rect.y, 100.0);
        hit(&hits, "scrollbar");
        verify_inside(&hits, config.content_bounds());
        verify_scene(&scene, 560, 500);
        let (_, scrolled) = render_launcher(
            &config,
            &LauncherRenderState {
                scroll_offset: 36.0,
                ..state
            },
            &Palette::dark_default(),
        );
        assert!(!scrolled.iter().any(|hit| hit.id == "result:0"));
        assert_eq!(hit(&scrolled, "result:1").rect.y, 64.0);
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
        assert_eq!(config.content_bounds(), rect(0.0, 0.0, 510.0, 560.0));
        assert_eq!(hit(&hits, "tab:home").rect, rect(28.0, 28.0, 32.0, 32.0));
        assert_eq!(hit(&hits, "tab:media").rect.y, 64.0);
        assert_eq!(hit(&hits, "tab:audio").rect.y, 100.0);
        assert!(!hits
            .iter()
            .any(|hit| hit.id == "tab:system" || hit.id == "tab:weather"));
        let wallpaper_rect = hit(&hits, "wallpaper").rect;
        assert_eq!(wallpaper_rect.x, 88.0);
        assert_eq!(wallpaper_rect.width, 406.0);
        assert!(wallpaper_rect.height > 200.0);
        for id in [
            "settings", "power", "close", "toggle:0", "toggle:1", "toggle:2", "toggle:3",
            "toggle:4", "toggle:5",
        ] {
            hit(&hits, id);
        }
        verify_inside(&hits, config.content_bounds());
        verify_scene(&scene, 510, 560);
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
                        _ => &[],
                    };
                    for id in ids {
                        hit(&hits, id);
                    }
                }
                verify_inside(&hits, config.content_bounds());
                verify_scene(&scene, 510, 560);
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
        assert_eq!((scene.width, scene.height), (510, 560));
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
}
