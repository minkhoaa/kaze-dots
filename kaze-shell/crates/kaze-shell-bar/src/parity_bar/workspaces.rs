use kaze_config::color_spec::{ColorRole, ColorSpec};
use kaze_config::config_types::WidgetConfig;
use kaze_render::core::styles::ColorF;
use kaze_render::PaintOp;
use kaze_ui::kit_layout::{Palette, Rect, Style};

use super::renderer::{
    color, glyph_op, pill, render_rect, Axes, BarMotion, BarPaintResources, BarText, Icon, Settings,
};
use crate::widget::{BarSnapshot, WidgetSubItem, WidgetSubItemKind};

const FOCUS_DOT_RATIO: f32 = 0.28;
const FOCUS_ICON_RATIO: f32 = 0.75;
const LABEL_PADDING_RATIO: f32 = 0.6;
const BAR_HOVER_ALPHA: f32 = 0.1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Regular,
    Minimal,
    FocusHint,
    Dots,
    Icons,
}

struct Slot<'a> {
    item: &'a WidgetSubItem,
    workspace_id: i32,
    active: bool,
    start: f32,
    len: f32,
    cross_len: f32,
    dot: bool,
    fill: ColorSpec,
    inactive_fill: ColorSpec,
    alpha: f32,
    inactive_alpha: f32,
    morph: f32,
    text: Option<BarText>,
    icon: Option<Icon>,
    text_color: ColorF,
    tooltip: Option<String>,
}

pub(super) struct Layout<'a> {
    mode: Mode,
    slots: Vec<Slot<'a>>,
    separator: Option<BarText>,
    gap: f32,
    indicator: f32,
    icon_gap: f32,
    hover_color: bool,
    hover_overlay: bool,
    radius: Option<f32>,
    size: (f32, f32),
    active_color: ColorSpec,
    motion: BarMotion,
}

impl<'a> Layout<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn measure(
        items: &'a [WidgetSubItem],
        config: Option<&WidgetConfig>,
        snapshot: &BarSnapshot,
        axes: Axes,
        settings: &Settings<'_>,
        resources: &BarPaintResources<'_>,
        radius: Option<f32>,
        hover_overlay: bool,
        motion: BarMotion,
    ) -> Self {
        let mode = match config.map_or("regular", |c| c.get_string("style", "regular")) {
            "minimal" | "labels" => Mode::Minimal,
            "focus_hint" => Mode::FocusHint,
            "dots" => Mode::Dots,
            "icons" => Mode::Icons,
            _ => Mode::Regular,
        };
        let boolean = |key, default| config.map_or(default, |c| c.get_bool(key, default));
        let number = |key, default| config.map_or(default, |c| c.get_double(key, default)) as f32;
        let spec = |key, role| {
            let fallback = ColorSpec::Role(role);
            config.map_or(fallback, |c| {
                c.get_color_spec(key, fallback).unwrap_or(fallback)
            })
        };
        let monitors = config
            .and_then(|c| c.find_setting("monitors"))
            .and_then(|v| v.as_strings());
        let hide_empty = boolean("hide_when_empty", !boolean("show_empty", true));
        let labels = boolean("show_labels", mode != Mode::Dots && mode != Mode::Icons);
        let occupied_only = boolean("labels_only_when_occupied", false);
        let show_icons = boolean("show_icons", true);
        let focused_only = boolean("focused_output_only", false);
        let use_id = config.is_none_or(|c| c.get_string("label_source", "id") != "name");
        let max_chars = number("max_label_chars", 1.0).max(0.0) as usize;
        let active_ratio = number("active_pill_size", 2.2).clamp(0.25, 8.0);
        let inactive_ratio = number("inactive_pill_size", 1.0).clamp(0.25, 8.0);
        let scale = settings.scale;
        let pill_scale = number("pill_scale", 1.0).clamp(0.1, 1.0);
        let base = (Style::BASE_GLYPH_SIZE * scale * pill_scale)
            .round()
            .max(1.0);
        let dot_size = (Style::SPACE_XS * scale).max((base * FOCUS_DOT_RATIO).round());
        let icon_size = Style::BASE_GLYPH_SIZE * FOCUS_ICON_RATIO * scale * pill_scale;
        let icon_gap = Style::SPACE_XS * scale;
        let padding = if mode == Mode::Minimal {
            icon_gap * 2.0
        } else {
            base * LABEL_PADDING_RATIO
        };
        let font_size = if mode == Mode::Minimal {
            Style::FONT_SIZE_BODY
        } else {
            Style::FONT_SIZE_MINI
        };
        let separator = config
            .map(|c| c.get_string("separator", ""))
            .filter(|s| !s.is_empty())
            .map(|s| {
                settings.text(
                    s,
                    font_size,
                    color(
                        resources.palette,
                        spec("separator_color", ColorRole::OnSurface),
                    ),
                )
            });
        let gap = separator
            .as_ref()
            .map_or(icon_gap, |text| 2.0 * icon_gap + axes.main(text.size));
        let mut indicator = if mode == Mode::Minimal {
            font_size * settings.font_scale
        } else {
            base
        };
        let active_color = spec("focused_color", ColorRole::Primary);
        let active_ws_id = items.iter().find_map(|item| match item.kind {
            WidgetSubItemKind::Workspace {
                id, active: true, ..
            } => Some(id),
            _ => None,
        });
        let liquid_ws = motion.prev_workspace.is_some_and(|prev| {
            Some(prev) != active_ws_id && (motion.workspace_progress - 1.0).abs() > 0.001
        });
        let ws_p = motion.workspace_progress.clamp(0.0, 1.0);
        let mut cursor = 0.0;
        let mut slots = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let WidgetSubItemKind::Workspace {
                id,
                active,
                occupied,
                urgent,
                alerted,
            } = item.kind
            else {
                continue;
            };
            let attention = urgent || alerted;
            if hide_empty && !active && !occupied && !attention {
                continue;
            }
            let monitor = snapshot
                .workspaces
                .iter()
                .find(|w| w.id == id)
                .map_or("", |w| w.monitor.as_str());
            if !monitor.is_empty() {
                let selected = monitors.filter(|list| !list.is_empty()).map_or_else(
                    || snapshot.monitor_name.is_empty() || monitor == snapshot.monitor_name,
                    |list| list.iter().any(|name| name == "*" || name == monitor),
                );
                if !selected {
                    continue;
                }
            }
            let label = if use_id && id > 0 {
                id.to_string()
            } else if !item.label.is_empty() {
                item.label.clone()
            } else if use_id {
                (index + 1).to_string()
            } else {
                id.to_string()
            };
            let label = if max_chars != 0 && !label.bytes().all(|b| b.is_ascii_digit()) {
                label.chars().take(max_chars).collect()
            } else {
                label
            };
            let show_label = labels
                && match mode {
                    Mode::FocusHint => active,
                    _ => !occupied_only || active || occupied,
                };
            let (inactive_fill, inactive_alpha) = if attention {
                (spec("urgent_color", ColorRole::Error), 1.0)
            } else if occupied {
                (spec("occupied_color", ColorRole::Secondary), 1.0)
            } else {
                (
                    spec("empty_color", ColorRole::Secondary),
                    Style::DISABLED_ALPHA,
                )
            };
            let (fill, alpha) = if active
                && (!focused_only || monitor.is_empty() || monitor == snapshot.monitor_name)
            {
                (active_color, 1.0)
            } else if attention && !active {
                (spec("urgent_color", ColorRole::Error), 1.0)
            } else if occupied || active {
                (spec("occupied_color", ColorRole::Secondary), 1.0)
            } else {
                (
                    spec("empty_color", ColorRole::Secondary),
                    Style::DISABLED_ALPHA,
                )
            };
            let text_color = if mode == Mode::Minimal && attention {
                color(resources.palette, spec("urgent_color", ColorRole::Error))
            } else if mode == Mode::Minimal {
                color(resources.palette, fill).multiply_alpha(alpha)
            } else {
                readable(
                    resources.palette,
                    if attention {
                        spec("urgent_color", ColorRole::Error)
                    } else {
                        fill
                    },
                )
            };
            let text = (show_label && !label.is_empty())
                .then(|| settings.text(&label, font_size, text_color));
            let show_icon =
                show_icons && (mode == Mode::Icons || mode == Mode::FocusHint && active);
            let icon_name = show_icon
                .then(|| {
                    item.icon.as_deref().or(if active {
                        Some(snapshot.active_window_class.as_str())
                    } else {
                        None
                    })
                })
                .flatten()
                .filter(|name| !name.is_empty());
            let icon = icon_name.and_then(|name| Icon::resolve(name, icon_size, resources));
            let morph = if liquid_ws {
                if active {
                    ws_p
                } else if motion.prev_workspace == Some(id) {
                    1.0 - ws_p
                } else {
                    0.0
                }
            } else if active {
                1.0
            } else {
                0.0
            };
            let dot = mode == Mode::Dots || (mode == Mode::FocusHint && !active && morph < 0.01);
            let text_main = text.as_ref().map_or(0.0, |text| {
                if axes.vertical {
                    text.size.1
                } else {
                    text.extent
                }
            });
            let icon_extra = icon_name.map_or(0.0, |_| icon_size + icon_gap);
            let active_len = {
                let min = if mode == Mode::Minimal {
                    base
                } else {
                    base * active_ratio
                };
                if text.is_some() || icon_name.is_some() {
                    min.max(text_main + padding + icon_extra)
                } else {
                    min
                }
            };
            let inactive_len = if mode == Mode::Dots || mode == Mode::FocusHint {
                dot_size
            } else if mode == Mode::Minimal {
                active_len
            } else {
                let min = base * inactive_ratio;
                if text.is_some() || icon_name.is_some() {
                    min.max(text_main + padding + icon_extra)
                } else {
                    min
                }
            };
            let (len, cross_len) = if liquid_ws && mode != Mode::Minimal && mode != Mode::Dots {
                let extra_total = (active_len - inactive_len).max(0.0);
                let l = if active {
                    inactive_len + extra_total * ws_p
                } else if motion.prev_workspace == Some(id) {
                    inactive_len + extra_total * (1.0 - ws_p)
                } else {
                    inactive_len
                };
                let c = if mode == Mode::FocusHint {
                    dot_size + (indicator - dot_size) * morph
                } else {
                    indicator
                };
                (l, c)
            } else if dot {
                (dot_size, dot_size)
            } else {
                let len = if active { active_len } else { inactive_len };
                (len, indicator)
            };
            if mode == Mode::Minimal {
                indicator = indicator.max(text.as_ref().map_or(0.0, |text| text.size.1));
            }
            if !slots.is_empty() {
                cursor += gap;
            }
            slots.push(Slot {
                item,
                workspace_id: id,
                active,
                start: cursor,
                len,
                cross_len,
                dot,
                fill,
                inactive_fill,
                alpha,
                inactive_alpha,
                morph,
                text,
                icon,
                text_color,
                tooltip: (!item.tooltip.is_empty() && !(show_label && item.tooltip == label))
                    .then(|| item.tooltip.clone()),
            });
            cursor += len;
        }
        if mode == Mode::Minimal {
            indicator = (indicator + icon_gap).round();
        }
        let cross = indicator.max(separator.as_ref().map_or(0.0, |text| axes.cross(text.size)));
        Self {
            mode,
            slots,
            separator,
            gap,
            indicator,
            icon_gap,
            hover_color: boolean("change_color_on_hover", hover_overlay),
            hover_overlay,
            radius,
            size: axes.xy(cursor, cross),
            active_color,
            motion,
        }
    }

    pub(super) fn size(&self) -> (f32, f32) {
        self.size
    }

    pub(super) fn paint(
        &self,
        ops: &mut Vec<PaintOp>,
        axes: Axes,
        origin: Rect,
        palette: &Palette,
        hovered: Option<&str>,
        foreground: ColorF,
    ) -> Vec<(Rect, &WidgetSubItem, Option<String>)> {
        let (main, cross) = axes.position(origin);
        let middle = cross + axes.cross(self.size) * 0.5;
        let prev_slot = self
            .motion
            .prev_workspace
            .and_then(|id| self.slots.iter().find(|slot| slot.workspace_id == id));
        let active_slot = self.slots.iter().find(|slot| slot.active);
        let liquid_glide = self.mode != Mode::Minimal
            && (self.motion.workspace_progress - 1.0).abs() > 0.001
            && prev_slot.is_some()
            && active_slot.is_some()
            && prev_slot.map(|s| s.workspace_id) != active_slot.map(|s| s.workspace_id);
        if self.mode != Mode::Minimal {
            for slot in &self.slots {
                let is_hovered = self.hover_color && hovered == Some(slot.item.id.as_str());
                let rect = axes.rect(
                    main + slot.start.round(),
                    middle - self.indicator * 0.5,
                    slot.len,
                    self.indicator,
                );
                let fill_rect = if slot.dot {
                    axes.rect(
                        main + slot.start.round(),
                        middle - slot.len * 0.5,
                        slot.len,
                        slot.len,
                    )
                } else if liquid_glide {
                    axes.rect(
                        main + slot.start.round(),
                        middle - slot.cross_len * 0.5,
                        slot.len.round(),
                        slot.cross_len,
                    )
                } else {
                    rect
                };
                let radius = if slot.dot {
                    slot.len * 0.5
                } else {
                    self.radius.unwrap_or(f32::INFINITY)
                };
                let fill = if is_hovered {
                    color(palette, ColorSpec::Role(ColorRole::Hover))
                } else if liquid_glide && slot.morph > 0.001 {
                    color(palette, slot.inactive_fill).multiply_alpha(slot.inactive_alpha)
                } else {
                    color(palette, slot.fill).multiply_alpha(slot.alpha)
                };
                pill(ops, fill_rect, radius, fill, None);
            }
        }
        if liquid_glide {
            if let (Some(prev), Some(curr)) = (prev_slot, active_slot) {
                let p_unit = if self.motion.workspace_progress.is_finite() {
                    self.motion.workspace_progress.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let c0 = main + prev.start.round() + prev.len * 0.5;
                let c1 = main + curr.start.round() + curr.len * 0.5;
                let cx = c0 + (c1 - c0) * p_unit;
                let pill_len = (prev.len + (curr.len - prev.len) * p_unit)
                    .max(self.indicator)
                    .round();
                let pill_cross = self.indicator;
                let min_edge = main;
                let max_edge = main + axes.main(self.size);
                let lo = min_edge;
                let hi = max_edge - pill_len;
                let left = if !cx.is_finite()
                    || !pill_len.is_finite()
                    || !lo.is_finite()
                    || !hi.is_finite()
                    || lo > hi
                {
                    ((min_edge + max_edge - pill_len) * 0.5).round()
                } else {
                    (cx - pill_len * 0.5).clamp(lo, hi).round()
                };
                if left.is_finite() && pill_len.is_finite() && pill_cross.is_finite() {
                    let liquid_rect =
                        axes.rect(left, middle - pill_cross * 0.5, pill_len, pill_cross);
                    let radius = self.radius.unwrap_or(f32::INFINITY);
                    let primary = color(palette, self.active_color);
                    pill(ops, liquid_rect, radius, primary, None);
                }
            }
        }
        let mut hits = Vec::with_capacity(self.slots.len());
        for (index, slot) in self.slots.iter().enumerate() {
            let is_hovered = self.hover_color && hovered == Some(slot.item.id.as_str());
            let rect = axes.rect(
                main + slot.start.round(),
                middle - self.indicator * 0.5,
                slot.len,
                self.indicator,
            );
            let radius = if slot.dot {
                slot.len * 0.5
            } else {
                self.radius.unwrap_or(f32::INFINITY)
            };
            if index > 0 {
                if let Some(separator) = &self.separator {
                    let bound =
                        axes.centered(main + slot.start - self.gap * 0.5, middle, separator.size);
                    separator.paint(ops, bound, None);
                }
            }
            let gap = if slot.text.is_some() && slot.icon.is_some() {
                self.icon_gap
            } else {
                0.0
            };
            let text_len = slot.text.as_ref().map_or(0.0, |text| axes.main(text.size));
            let icon_len = slot.icon.as_ref().map_or(0.0, |icon| icon.size());
            let mut cursor =
                main + slot.start.round() + (slot.len - text_len - gap - icon_len) * 0.5;
            if slot.text.is_some() || slot.icon.is_some() {
                ops.push(PaintOp::PushClip {
                    rect: render_rect(rect),
                    radius: 0.0,
                });
            }
            if let Some(text) = &slot.text {
                let override_color = is_hovered.then(|| {
                    color(
                        palette,
                        ColorSpec::Role(if self.mode == Mode::Minimal {
                            ColorRole::Hover
                        } else {
                            ColorRole::OnHover
                        }),
                    )
                });
                let bound = axes.centered(cursor + text_len * 0.5, middle, text.size);
                text.paint(ops, bound, override_color.or(Some(slot.text_color)));
                cursor += text_len + gap;
            }
            if let Some(icon) = &slot.icon {
                let bound = axes.centered(cursor + icon_len * 0.5, middle, (icon_len, icon_len));
                glyph_op(ops, icon, bound, slot.text_color);
            }
            if slot.text.is_some() || slot.icon.is_some() {
                ops.push(PaintOp::PopClip);
            }
            if self.mode == Mode::Minimal && is_hovered && self.hover_overlay {
                pill(
                    ops,
                    rect,
                    radius,
                    foreground.with_alpha(BAR_HOVER_ALPHA),
                    None,
                );
            }
            hits.push((rect, slot.item, slot.tooltip.clone()));
        }
        hits
    }
}

fn readable(palette: &Palette, fill: ColorSpec) -> ColorF {
    let role = match fill {
        ColorSpec::Role(role) => match role {
            ColorRole::Primary => ColorRole::OnPrimary,
            ColorRole::PrimaryContainer => ColorRole::OnPrimaryContainer,
            ColorRole::Secondary => ColorRole::OnSecondary,
            ColorRole::SecondaryContainer => ColorRole::OnSecondaryContainer,
            ColorRole::Tertiary => ColorRole::OnTertiary,
            ColorRole::TertiaryContainer => ColorRole::OnTertiaryContainer,
            ColorRole::Error => ColorRole::OnError,
            ColorRole::ErrorContainer => ColorRole::OnErrorContainer,
            _ => ColorRole::OnSurface,
        },
        ColorSpec::Fixed(_) => {
            let ColorF { r, g, b, .. } = color(palette, fill);
            return if 0.2126 * r + 0.7152 * g + 0.0722 * b >= 0.5 {
                ColorF::black()
            } else {
                ColorF::white()
            };
        }
    };
    color(palette, ColorSpec::Role(role))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use kaze_config::config_types::{BarConfig, WidgetConfig};
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_ui::ThemeStyle;

    use crate::parity_bar::{paint_configured_bar_scene_with_motion, BarMotion};
    use crate::widget::{BarSnapshot, WorkspaceSnapshot};
    use crate::widgets_shell::create_shell_widget;

    #[test]
    fn liquid_glide_does_not_panic_when_pill_exceeds_strip_width() {
        let bar = BarConfig {
            thickness: 38,
            ..BarConfig::default()
        };
        let snapshot = BarSnapshot {
            workspaces: vec![
                WorkspaceSnapshot {
                    id: 1,
                    occupied: true,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 2,
                    active: true,
                    occupied: true,
                    ..WorkspaceSnapshot::default()
                },
            ],
            ..BarSnapshot::default()
        };
        let theme = ThemeStyle::dark_default();

        for (style_name, active_pill) in [("dots", None), ("focus_hint", Some(0.25))] {
            let mut ws_cfg = WidgetConfig::default();
            ws_cfg.settings.insert(
                "style".into(),
                WidgetSettingValue::String(style_name.into()),
            );
            ws_cfg
                .settings
                .insert("scale".into(), WidgetSettingValue::Float(1.5));
            ws_cfg
                .settings
                .insert("show_labels".into(), WidgetSettingValue::Bool(false));
            if let Some(size) = active_pill {
                ws_cfg
                    .settings
                    .insert("active_pill_size".into(), WidgetSettingValue::Float(size));
            }
            let widget = create_shell_widget("workspaces", "workspaces", &bar, Some(&ws_cfg))
                .expect("workspace widget");
            let widgets = [widget];
            let configs = BTreeMap::from([("workspaces".into(), ws_cfg)]);
            for progress in [0.5_f32, f32::INFINITY, f32::NAN] {
                let motion = BarMotion {
                    prev_workspace: Some(1),
                    workspace_progress: progress,
                    ..BarMotion::default()
                };
                let (scene, hits) = paint_configured_bar_scene_with_motion(
                    &bar,
                    (400, 38),
                    &widgets,
                    &[],
                    &[],
                    &snapshot,
                    &theme,
                    None,
                    &configs,
                    motion,
                );
                assert!(!hits.is_empty());
                assert!(scene.paint_scene.is_some());
            }
        }
    }

    #[test]
    fn regular_vertical_workspaces_keep_constant_strip_length_across_transition() {
        let bar = BarConfig {
            position: "left".into(),
            thickness: 42,
            ..BarConfig::default()
        };
        let snapshot = BarSnapshot {
            workspaces: (1..=5)
                .map(|id| WorkspaceSnapshot {
                    id,
                    name: id.to_string(),
                    active: id == 3,
                    occupied: id == 1 || id == 3,
                    ..WorkspaceSnapshot::default()
                })
                .collect(),
            ..BarSnapshot::default()
        };
        let theme = ThemeStyle::dark_default();
        for active_pill_size in [1.0_f64, 1.6_f64] {
            let mut ws_cfg = WidgetConfig::default();
            ws_cfg
                .settings
                .insert("style".into(), WidgetSettingValue::String("regular".into()));
            ws_cfg
                .settings
                .insert("show_labels".into(), WidgetSettingValue::Bool(true));
            ws_cfg.settings.insert(
                "active_pill_size".into(),
                WidgetSettingValue::Float(active_pill_size),
            );
            let widget = create_shell_widget("ws", "workspaces", &bar, Some(&ws_cfg))
                .expect("workspace widget");
            let widgets = [widget];
            let configs = BTreeMap::from([("ws".into(), ws_cfg)]);
            let measure = |progress: f32| {
                let motion = BarMotion {
                    prev_workspace: (progress < 1.0).then_some(1),
                    workspace_progress: progress,
                    ..BarMotion::default()
                };
                let (_, hits) = paint_configured_bar_scene_with_motion(
                    &bar,
                    (42, 600),
                    &widgets,
                    &[],
                    &[],
                    &snapshot,
                    &theme,
                    None,
                    &configs,
                    motion,
                );
                hits.into_iter()
                    .filter(|h| h.sub_item.is_some())
                    .map(|h| (h.rect.y, h.rect.height))
                    .collect::<Vec<_>>()
            };
            let settled = measure(1.0);
            assert_eq!(settled.len(), 5);
            let settled_end = settled[4].0 + settled[4].1;
            for progress in [0.0_f32, 0.25, 0.5, 0.75] {
                let mid = measure(progress);
                assert_eq!(mid.len(), 5);
                let mid_end = mid[4].0 + mid[4].1;
                assert!(
                    (mid_end - settled_end).abs() < 0.001,
                    "workspace strip collapsed/expanded for active_pill_size={active_pill_size} at p={progress}: {mid_end} vs {settled_end}"
                );
                if (active_pill_size - 1.0).abs() < 0.001 {
                    assert_eq!(mid, settled);
                }
            }
        }
    }
}
