mod control_center;
mod launcher;

pub use self::control_center::{
    render_control_center, slider_fraction_for_x, AudioDevice, AudioMenuTarget, AudioStream,
    BluetoothDevice, BluetoothDeviceState, BluetoothPairingKind, BluetoothPairingPrompt,
    ControlCenterRenderConfig, ControlCenterRenderState, DashboardProcess, HomeShortcutConfig,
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
        let boosted_weight = match weight {
            0..=550 => 600,
            551..=650 => 700,
            _ => 800,
        };
        Label {
            family: &self.style.font_family,
            size: self.px(size),
            weight: boosted_weight,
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
    let radius = theme.radius(Style::RADIUS_XL);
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
}
