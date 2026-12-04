use kaze_config::config_types::BarConfig;
use kaze_config::widget_config::WidgetConfig;

use crate::widget::{
    resolve_common_options, BarEvent, BarSnapshot, BarWidget, CommonWidgetOptions, WidgetSubItem,
    WidgetSubItemKind, WidgetView,
};
use crate::widget_action::WidgetActionBindings;
use crate::widget_gesture::Gesture;

struct RichWidget {
    name: String,
    kind: String,
    options: CommonWidgetOptions,
    bindings: WidgetActionBindings,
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
            "media" => media_view(snapshot),
            "audio-visualizer" | "audio_visualizer" => audio_visualizer_view(snapshot),
            "tray" => tray_view(snapshot),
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

fn media_view(snapshot: &BarSnapshot) -> WidgetView {
    let text = match (
        snapshot.media_artist.is_empty(),
        snapshot.media_title.is_empty(),
    ) {
        (false, false) => format!("{} - {}", snapshot.media_artist, snapshot.media_title),
        (false, true) => snapshot.media_artist.clone(),
        (true, _) => snapshot.media_title.clone(),
    };
    WidgetView {
        visible: snapshot.media_has_player,
        icon: Some(
            if snapshot.media_playing {
                "media-play"
            } else {
                "media-pause"
            }
            .into(),
        ),
        label: Some(text.chars().take(48).collect()),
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
                    level: level.clamp(0.0, 1.0),
                },
            })
            .collect(),
        ..WidgetView::default()
    }
}

fn tray_view(snapshot: &BarSnapshot) -> WidgetView {
    WidgetView {
        visible: !snapshot.tray_items.is_empty(),
        wants_hover_highlight: false,
        sub_items: snapshot
            .tray_items
            .iter()
            .map(|item| WidgetSubItem {
                id: item.id.clone(),
                icon: Some(
                    if item.icon_name.is_empty() {
                        "apps"
                    } else {
                        &item.icon_name
                    }
                    .to_owned(),
                ),
                label: item.title.clone(),
                tooltip: item.tooltip.clone(),
                kind: WidgetSubItemKind::Tray {
                    id: item.id.clone(),
                    has_menu: item.has_menu,
                    attention: item.attention,
                },
            })
            .collect(),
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
    Some(Box::new(RichWidget {
        name: name.to_owned(),
        kind: widget_type.to_owned(),
        options,
        bindings,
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
}
