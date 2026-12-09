use kaze_config::config_types::BarConfig;
use kaze_config::widget_config::WidgetConfig;

use crate::widget::{
    resolve_common_options, BarEvent, BarSnapshot, BarWidget, CommonWidgetOptions, WidgetSubItem,
    WidgetSubItemKind, WidgetView,
};
use crate::widget_action::WidgetActionBindings;
use crate::widget_gesture::Gesture;

#[derive(Clone, Debug, PartialEq)]
pub struct TrayWidgetConfig {
    pub hide_passive: bool,
    pub drawer: bool,
    pub drawer_columns: usize,
    pub drawer_item_size: f32,
    pub icon_override_blacklist: Vec<String>,
    pub hidden: Vec<String>,
    pub pinned: Vec<String>,
}

impl Default for TrayWidgetConfig {
    fn default() -> Self {
        Self {
            hide_passive: false,
            drawer: false,
            drawer_columns: 3,
            drawer_item_size: 24.0,
            icon_override_blacklist: Vec::new(),
            hidden: Vec::new(),
            pinned: Vec::new(),
        }
    }
}

impl TrayWidgetConfig {
    pub fn is_icon_override_blacklisted(&self, id: &str, title: &str) -> bool {
        self.icon_override_blacklist.iter().any(|pattern| {
            let pat = pattern.trim();
            if pat.is_empty() {
                return false;
            }
            let pat_lower = pat.to_ascii_lowercase();
            id.to_ascii_lowercase().contains(&pat_lower)
                || title.to_ascii_lowercase().contains(&pat_lower)
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrayDrawerLayout {
    pub columns: usize,
    pub rows: usize,
    pub item_size: f32,
    pub cell_size: f32,
    pub spacing: f32,
    pub padding: f32,
    pub width: f32,
    pub height: f32,
    pub cell_rects: Vec<(f32, f32, f32, f32)>,
}

pub fn resolve_tray_config(config: Option<&WidgetConfig>) -> TrayWidgetConfig {
    let Some(cfg) = config else {
        return TrayWidgetConfig::default();
    };
    let string_list = |key: &str| -> Vec<String> {
        cfg.find_setting(key)
            .and_then(|v| v.as_strings())
            .map(<[String]>::to_vec)
            .unwrap_or_default()
    };
    let drawer_columns = cfg
        .find_setting("drawer_columns")
        .and_then(|v| v.as_i64())
        .unwrap_or(3)
        .clamp(1, 5) as usize;
    let raw_item_size = cfg.get_double("drawer_item_size", 24.0);
    let drawer_item_size = if raw_item_size.is_finite() {
        raw_item_size.clamp(8.0, 64.0) as f32
    } else {
        24.0
    };
    TrayWidgetConfig {
        hide_passive: cfg.get_bool("hide_passive", false),
        drawer: cfg.get_bool("drawer", false),
        drawer_columns,
        drawer_item_size,
        icon_override_blacklist: string_list("icon_override_blacklist"),
        hidden: string_list("hidden"),
        pinned: string_list("pinned"),
    }
}

pub fn compute_tray_drawer_layout(
    config: &TrayWidgetConfig,
    item_count: usize,
) -> TrayDrawerLayout {
    let columns = config.drawer_columns.clamp(1, 5);
    let item_size = if config.drawer_item_size.is_finite() {
        config.drawer_item_size.clamp(8.0, 64.0)
    } else {
        24.0
    };
    let cell_size = (item_size + 12.0).max(16.0);
    let spacing = 6.0_f32;
    let padding = 8.0_f32;
    let rows = if item_count == 0 {
        0
    } else {
        item_count.div_ceil(columns)
    };
    let actual_cols = if item_count == 0 {
        0
    } else {
        item_count.min(columns)
    };
    let width = if actual_cols == 0 {
        padding * 2.0
    } else {
        padding * 2.0 + actual_cols as f32 * cell_size + (actual_cols - 1) as f32 * spacing
    };
    let height = if rows == 0 {
        padding * 2.0
    } else {
        padding * 2.0 + rows as f32 * cell_size + (rows - 1) as f32 * spacing
    };
    let mut cell_rects = Vec::with_capacity(item_count);
    for idx in 0..item_count {
        let col = idx % columns;
        let row = idx / columns;
        let x = padding + col as f32 * (cell_size + spacing);
        let y = padding + row as f32 * (cell_size + spacing);
        cell_rects.push((x, y, cell_size, cell_size));
    }
    TrayDrawerLayout {
        columns,
        rows,
        item_size,
        cell_size,
        spacing,
        padding,
        width,
        height,
        cell_rects,
    }
}

struct RichWidget {
    name: String,
    kind: String,
    options: CommonWidgetOptions,
    bindings: WidgetActionBindings,
    config: Option<WidgetConfig>,
    tray: TrayWidgetConfig,
}

impl BarWidget for RichWidget {
    fn config_name(&self) -> &str {
        &self.name
    }

    fn widget_type(&self) -> &str {
        &self.kind
    }

    fn options(&self) -> &CommonWidgetOptions {
        &self.options
    }

    fn bindings(&self) -> &WidgetActionBindings {
        &self.bindings
    }

    fn view(&self, snapshot: &BarSnapshot) -> WidgetView {
        match self.kind.as_str() {
            "media" => media_view(self, snapshot),
            "audio-visualizer" | "audio_visualizer" => audio_visualizer_view(snapshot),
            "tray" => tray_view(self, snapshot),
            "plugin" | "plugin_widget" => plugin_view(self, snapshot),
            _ => WidgetView::default(),
        }
    }

    fn on_sub_item_gesture(
        &self,
        sub_item_id: &str,
        gesture: Gesture,
        x: f32,
        y: f32,
    ) -> Option<BarEvent> {
        if self.kind != "tray" {
            return None;
        }
        match gesture {
            Gesture::Left => Some(BarEvent::TrayActivate(sub_item_id.to_owned())),
            Gesture::Right => Some(BarEvent::TrayContextMenu {
                id: sub_item_id.to_owned(),
                x,
                y,
            }),
            _ => None,
        }
    }
}

fn media_view(widget: &RichWidget, snapshot: &BarSnapshot) -> WidgetView {
    let config = widget.config.as_ref();
    let title_scroll = config.map_or("none", |c| c.get_string("title_scroll", "none"));
    let display_mode = config.map_or("icon_and_text", |c| {
        let display = c.get_string("display", "");
        if display.is_empty() {
            c.get_string("display_mode", "icon_and_text")
        } else {
            display
        }
    });
    let text = match (
        snapshot.media_artist.is_empty(),
        snapshot.media_title.is_empty(),
    ) {
        (false, false) => format!("{} - {}", snapshot.media_artist, snapshot.media_title),
        (false, true) => snapshot.media_artist.clone(),
        (true, _) => snapshot.media_title.clone(),
    };
    let label = if title_scroll == "none" {
        text.chars().take(48).collect()
    } else {
        text.clone()
    };
    WidgetView {
        visible: snapshot.media_has_player,
        icon: (display_mode != "text_only").then(|| {
            if snapshot.media_playing {
                "media-play"
            } else {
                "media-pause"
            }
            .into()
        }),
        label: (display_mode != "icon_only").then_some(label),
        tooltip: text,
        active: snapshot.media_playing,
        ..WidgetView::default()
    }
}

fn audio_visualizer_view(snapshot: &BarSnapshot) -> WidgetView {
    WidgetView {
        visible: !snapshot.audio_spectrum.is_empty(),
        sub_items: snapshot
            .audio_spectrum
            .iter()
            .enumerate()
            .map(|(index, level)| WidgetSubItem {
                id: index.to_string(),
                icon: None,
                label: String::new(),
                tooltip: String::new(),
                kind: WidgetSubItemKind::SpectrumBar {
                    level: if level.is_finite() {
                        level.clamp(0.0, 1.0)
                    } else {
                        0.0
                    },
                },
            })
            .collect(),
        ..WidgetView::default()
    }
}

fn tray_view(widget: &RichWidget, snapshot: &BarSnapshot) -> WidgetView {
    let tray = &widget.tray;
    let sub_items: Vec<WidgetSubItem> = snapshot
        .tray_items
        .iter()
        .filter(|item| {
            if item.id == "__tray_drawer__" {
                return true;
            }
            if tray.hide_passive
                && !item.attention
                && snapshot.passive_tray_ids.iter().any(|p| {
                    p.eq_ignore_ascii_case(&item.id) || p.eq_ignore_ascii_case(&item.title)
                })
            {
                return false;
            }
            !tray
                .hidden
                .iter()
                .any(|h| h.eq_ignore_ascii_case(&item.id) || h.eq_ignore_ascii_case(&item.title))
        })
        .map(|item| {
            let blacklisted = tray.is_icon_override_blacklisted(&item.id, &item.title);
            let icon = if blacklisted {
                if item.icon_name.is_empty() {
                    Some(format!("tray-pixmap:{}", item.id))
                } else {
                    Some(item.icon_name.clone())
                }
            } else {
                Some(
                    if item.icon_name.is_empty() {
                        "apps"
                    } else {
                        &item.icon_name
                    }
                    .to_owned(),
                )
            };
            WidgetSubItem {
                id: item.id.clone(),
                icon,
                label: item.title.clone(),
                tooltip: item.tooltip.clone(),
                kind: WidgetSubItemKind::Tray {
                    id: item.id.clone(),
                    has_menu: item.has_menu,
                    attention: item.attention,
                    prefer_native_icon: blacklisted,
                },
            }
        })
        .collect();
    WidgetView {
        visible: !sub_items.is_empty(),
        wants_hover_highlight: false,
        sub_items,
        ..WidgetView::default()
    }
}

fn plugin_view(widget: &RichWidget, snapshot: &BarSnapshot) -> WidgetView {
    let Some(output) = snapshot.plugin_outputs.get(&widget.name) else {
        return WidgetView::default();
    };
    WidgetView {
        visible: output.visible,
        icon: (!output.icon.is_empty()).then(|| output.icon.clone()),
        label: (!output.label.is_empty()).then(|| output.label.clone()),
        tooltip: output.tooltip.clone(),
        active: output.active,
        ..WidgetView::default()
    }
}

pub fn create_rich_widget(
    name: &str,
    widget_type: &str,
    bar: &BarConfig,
    config: Option<&WidgetConfig>,
) -> Option<Box<dyn BarWidget>> {
    if !matches!(
        widget_type,
        "media" | "audio-visualizer" | "audio_visualizer" | "tray" | "plugin" | "plugin_widget"
    ) {
        return None;
    }
    let options = resolve_common_options(bar, config);
    let bindings = WidgetActionBindings::for_widget(widget_type, config, &bar.actions);
    let tray = if widget_type == "tray" {
        resolve_tray_config(config)
    } else {
        TrayWidgetConfig::default()
    };
    Some(Box::new(RichWidget {
        name: name.to_owned(),
        kind: widget_type.to_owned(),
        options,
        bindings,
        config: config.cloned(),
        tray,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widget(kind: &str) -> Box<dyn BarWidget> {
        create_rich_widget("entry", kind, &BarConfig::default(), None)
            .unwrap_or_else(|| unreachable!())
    }

    #[test]
    fn media_visibility_and_text() {
        let media = widget("media");
        assert!(!media.view(&BarSnapshot::default()).visible);
        let state = BarSnapshot {
            media_has_player: true,
            media_artist: "Artist".into(),
            media_title: "Title".into(),
            ..BarSnapshot::default()
        };
        assert_eq!(media.view(&state).tooltip, "Artist - Title");
    }

    #[test]
    fn spectrum_and_tray_gestures() {
        let visualizer = widget("audio-visualizer");
        let state = BarSnapshot {
            audio_spectrum: vec![0.2, 0.8],
            ..BarSnapshot::default()
        };
        assert_eq!(visualizer.view(&state).sub_items.len(), 2);
        let tray = widget("tray");
        let state = BarSnapshot {
            tray_items: vec![Default::default()],
            ..BarSnapshot::default()
        };
        let id = &state.tray_items[0].id;
        assert_eq!(
            tray.on_sub_item_gesture(id, Gesture::Left, 1.0, 2.0),
            Some(BarEvent::TrayActivate(id.clone()))
        );
        assert_eq!(
            tray.on_sub_item_gesture(id, Gesture::Right, 1.0, 2.0),
            Some(BarEvent::TrayContextMenu {
                id: id.clone(),
                x: 1.0,
                y: 2.0
            })
        );
    }

    #[test]
    fn plugin_reads_named_output() {
        let plugin = widget("plugin");
        let mut outputs = std::collections::BTreeMap::new();
        outputs.insert(
            "entry".into(),
            crate::widget::PluginWidgetSnapshot {
                label: "Ready".into(),
                visible: true,
                ..Default::default()
            },
        );
        let view = plugin.view(&BarSnapshot {
            plugin_outputs: outputs,
            ..Default::default()
        });
        assert!(view.visible);
        assert_eq!(view.label.as_deref(), Some("Ready"));
    }

    #[test]
    fn tray_config_wires_hide_passive_blacklist_and_drawer_grid() {
        use crate::widget::TrayItemSnapshot;
        use kaze_config::widget_setting_value::WidgetSettingValue;

        let mut cfg = WidgetConfig::default();
        cfg.settings
            .insert("hide_passive".into(), WidgetSettingValue::Bool(true));
        cfg.settings
            .insert("drawer_columns".into(), WidgetSettingValue::Integer(4));
        cfg.settings
            .insert("drawer_item_size".into(), WidgetSettingValue::Float(32.0));
        cfg.settings.insert(
            "icon_override_blacklist".into(),
            WidgetSettingValue::Strings(vec!["discord".into()]),
        );

        let tray_cfg = resolve_tray_config(Some(&cfg));
        assert!(tray_cfg.hide_passive);
        assert_eq!(tray_cfg.drawer_columns, 4);
        assert_eq!(tray_cfg.drawer_item_size, 32.0);
        assert!(tray_cfg.is_icon_override_blacklisted("discord-tray", "Discord"));
        assert!(!tray_cfg.is_icon_override_blacklisted("nm-applet", "Network"));

        let grid = compute_tray_drawer_layout(&tray_cfg, 6);
        assert_eq!(grid.columns, 4);
        assert_eq!(grid.rows, 2);
        assert_eq!(grid.item_size, 32.0);
        assert_eq!(grid.cell_rects.len(), 6);

        let tray = create_rich_widget("tray", "tray", &BarConfig::default(), Some(&cfg))
            .unwrap_or_else(|| unreachable!());
        let snap = BarSnapshot {
            tray_items: vec![
                TrayItemSnapshot {
                    id: "passive-app".into(),
                    title: "Passive".into(),
                    icon_name: "bell".into(),
                    ..Default::default()
                },
                TrayItemSnapshot {
                    id: "discord".into(),
                    title: "Discord".into(),
                    icon_name: String::new(),
                    ..Default::default()
                },
            ],
            passive_tray_ids: vec!["passive-app".into()],
            ..Default::default()
        };
        let view = tray.view(&snap);
        assert_eq!(view.sub_items.len(), 1);
        assert_eq!(view.sub_items[0].id, "discord");
        assert_eq!(
            view.sub_items[0].icon.as_deref(),
            Some("tray-pixmap:discord")
        );
        assert!(matches!(
            view.sub_items[0].kind,
            WidgetSubItemKind::Tray {
                prefer_native_icon: true,
                ..
            }
        ));
    }

    #[test]
    fn media_title_scroll_preserves_full_label() {
        use kaze_config::widget_setting_value::WidgetSettingValue;

        let mut cfg = WidgetConfig::default();
        cfg.settings.insert(
            "title_scroll".into(),
            WidgetSettingValue::String("always".into()),
        );
        let media = create_rich_widget("media", "media", &BarConfig::default(), Some(&cfg))
            .unwrap_or_else(|| unreachable!());
        let long_title = "Very Long Track Title That Exceeds Forty Eight Characters Easily";
        let view = media.view(&BarSnapshot {
            media_has_player: true,
            media_title: long_title.into(),
            ..Default::default()
        });
        assert_eq!(view.label.as_deref(), Some(long_title));
    }

    #[test]
    fn tray_drawer_and_audio_spectrum_sanitize_non_finite_values() {
        use kaze_config::widget_setting_value::WidgetSettingValue;

        let mut cfg = WidgetConfig::default();
        cfg.settings.insert(
            "drawer_item_size".into(),
            WidgetSettingValue::Float(f64::NAN),
        );
        let resolved = resolve_tray_config(Some(&cfg));
        assert_eq!(resolved.drawer_item_size, 24.0);

        let direct = TrayWidgetConfig {
            drawer_item_size: f32::NAN,
            ..TrayWidgetConfig::default()
        };
        let layout = compute_tray_drawer_layout(&direct, 2);
        assert_eq!(layout.item_size, 24.0);
        assert!(layout.width.is_finite() && layout.height.is_finite());
        assert!(layout
            .cell_rects
            .iter()
            .all(|(x, y, w, h)| x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()));

        let visualizer = widget("audio-visualizer");
        let view = visualizer.view(&BarSnapshot {
            audio_spectrum: vec![f32::NAN, f32::INFINITY, 0.5],
            ..BarSnapshot::default()
        });
        let levels: Vec<f32> = view
            .sub_items
            .iter()
            .map(|item| match item.kind {
                WidgetSubItemKind::SpectrumBar { level } => level,
                _ => panic!("expected spectrum bar"),
            })
            .collect();
        assert_eq!(levels, vec![0.0, 0.0, 0.5]);
    }
}
