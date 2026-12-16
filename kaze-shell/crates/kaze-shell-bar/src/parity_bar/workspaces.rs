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
    occupied: bool,
    start: f32,
    len: f32,
    cross_len: f32,
    dot: bool,
    dot_size: f32,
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
    occupied_bg: bool,
    occupied_bg_color: ColorSpec,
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
        let occupied_bg = boolean("occupied_bg", false);
        let occupied_bg_color = spec("occupied_bg_color", ColorRole::SecondaryContainer);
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
            Style::FONT_SIZE_CAPTION
        };
        let separator = config
            .map(|c| c.get_string("separator", ""))
            .filter(|s| !s.is_empty())
            .map(|s| {
                settings.text_with_weight(
                    s,
                    font_size,
                    700,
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
        let visible = items.iter().enumerate().filter_map(|(index, item)| {
            let WidgetSubItemKind::Workspace {
                id,
                active,
                occupied,
                urgent,
                alerted,
            } = item.kind
            else {
                return None;
            };
            let attention = urgent || alerted;
            if hide_empty && !active && !occupied && !attention {
                return None;
            }
            let monitor = snapshot
                .workspaces
                .iter()
                .find(|w| w.id == id)
                .map_or("", |w| w.monitor.as_str());
            if boolean("only_monitor", false) && monitor != snapshot.monitor_name {
                return None;
            }
            if !monitor.is_empty() {
                let selected = monitors.filter(|list| !list.is_empty()).map_or_else(
                    || snapshot.monitor_name.is_empty() || monitor == snapshot.monitor_name,
                    |list| list.iter().any(|name| name == "*" || name == monitor),
                );
                if !selected {
                    return None;
                }
            }
            Some((index, item, id, active, occupied, attention, monitor))
        });
        let liquid_ws = motion.prev_workspace.is_some_and(|prev| {
            (motion.workspace_progress - 1.0).abs() > 0.001
                && visible.clone().any(|(_, _, id, ..)| id == prev)
                && visible
                    .clone()
                    .find(|(_, _, _, active, ..)| *active)
                    .is_some_and(|(_, _, id, ..)| id != prev)
        });
        let ws_p = motion.workspace_progress.clamp(0.0, 1.0);
        let mut cursor = 0.0;
        let mut slots = Vec::with_capacity(items.len());
        for (index, item, id, active, occupied, attention, monitor) in visible {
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
                .then(|| settings.text_with_weight(&label, font_size, 700, text_color));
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
            let slot_dot_size = if occupied_bg && mode == Mode::FocusHint {
                let occ_dot = (base * 0.44)
                    .round()
                    .max(6.0)
                    .min((indicator - 4.0).max(dot_size));
                let empty_dot = (base * 0.34).round().max(5.0).min(occ_dot);
                if occupied || active || attention {
                    occ_dot
                } else {
                    empty_dot
                }
            } else {
                dot_size
            };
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
            let inactive_len = if mode == Mode::Dots {
                dot_size
            } else if mode == Mode::FocusHint {
                if occupied_bg {
                    (base * 0.88).round().max(slot_dot_size + 4.0)
                } else {
                    dot_size
                }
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
                    slot_dot_size + (indicator - slot_dot_size) * morph
                } else {
                    indicator
                };
                (l, c)
            } else if dot {
                (inactive_len, if occupied_bg { indicator } else { dot_size })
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
                occupied,
                start: cursor,
                len,
                cross_len,
                dot,
                dot_size: slot_dot_size,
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
            occupied_bg,
            occupied_bg_color,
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
        let liquid_dots = liquid_glide && self.mode == Mode::Dots;
        if self.mode != Mode::Minimal {
            if self.occupied_bg {
                let occ_fill = color(palette, self.occupied_bg_color);
                let mut i = 0;
                while i < self.slots.len() {
                    if self.slots[i].occupied || self.slots[i].active {
                        let start_idx = i;
                        while i + 1 < self.slots.len()
                            && (self.slots[i + 1].occupied || self.slots[i + 1].active)
                        {
                            i += 1;
                        }
                        let bg_start = main + self.slots[start_idx].start.round();
                        let bg_end = main + self.slots[i].start.round() + self.slots[i].len;
                        let bg_rect = axes.rect(
                            bg_start,
                            middle - self.indicator * 0.5,
                            (bg_end - bg_start).max(self.indicator),
                            self.indicator,
                        );
                        let bg_radius = self.radius.unwrap_or(self.indicator * 0.5);
                        pill(ops, bg_rect, bg_radius, occ_fill, None);
                    }
                    i += 1;
                }
            }
            for slot in &self.slots {
                let is_hovered = self.hover_color && hovered == Some(slot.item.id.as_str());
                let rect = axes.rect(
                    main + slot.start.round(),
                    middle - self.indicator * 0.5,
                    slot.len,
                    self.indicator,
                );
                let draw_centered_dot = slot.dot
                    || (liquid_glide
                        && slot.morph > 0.001
                        && self.occupied_bg
                        && self.mode == Mode::FocusHint);
                let fill_rect = if draw_centered_dot {
                    let d = slot.dot_size;
                    axes.rect(
                        main + slot.start.round() + (slot.len - d) * 0.5,
                        middle - d * 0.5,
                        d,
                        d,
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
                let radius = if draw_centered_dot {
                    slot.dot_size * 0.5
                } else {
                    self.radius.unwrap_or(f32::INFINITY)
                };
                let fill = if is_hovered {
                    color(palette, ColorSpec::Role(ColorRole::Hover))
                } else if liquid_glide && (slot.morph > 0.001 || liquid_dots && slot.active) {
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
                let (pill_len, pill_cross) = if liquid_dots {
                    (curr.dot_size, curr.dot_size)
                } else {
                    (
                        (prev.len + (curr.len - prev.len) * p_unit)
                            .max(self.indicator)
                            .round(),
                        self.indicator,
                    )
                };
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
                    (min_edge + max_edge - pill_len) * 0.5
                } else {
                    (cx - pill_len * 0.5).clamp(lo, hi)
                };
                let left = if liquid_dots { left } else { left.round() };
                if left.is_finite() && pill_len.is_finite() && pill_cross.is_finite() {
                    let liquid_rect =
                        axes.rect(left, middle - pill_cross * 0.5, pill_len, pill_cross);
                    let radius = if liquid_dots {
                        pill_cross * 0.5
                    } else {
                        self.radius.unwrap_or(f32::INFINITY)
                    };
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
    fn dots_glide_keeps_one_marker_with_the_settled_dot_geometry() {
        let theme = ThemeStyle::dark_default();
        let renderer = kaze_render::SoftwareRenderer::new(1.0);
        for edge in ["top", "bottom", "left", "right"] {
            let bar = BarConfig {
                position: edge.into(),
                thickness: 40,
                ..BarConfig::default()
            };
            let vertical = matches!(edge, "left" | "right");
            let dims = if vertical { (40, 400) } else { (400, 40) };
            for scale in [1.0, 1.5] {
                let mut config = WidgetConfig::default();
                for (key, value) in [
                    ("style", WidgetSettingValue::String("dots".into())),
                    ("show_labels", WidgetSettingValue::Bool(false)),
                    (
                        "focused_color",
                        WidgetSettingValue::String("#ff00ff".into()),
                    ),
                    ("scale", WidgetSettingValue::Float(scale)),
                ] {
                    config.settings.insert(key.into(), value);
                }
                let widgets = [
                    create_shell_widget("dots", "workspaces", &bar, Some(&config))
                        .expect("workspace dots"),
                ];
                let configs = BTreeMap::from([("dots".into(), config)]);
                for count in [2, 5] {
                    let render = |active, prev, progress| {
                        let snapshot = BarSnapshot {
                            workspaces: (1..=count)
                                .map(|id| WorkspaceSnapshot {
                                    id,
                                    name: id.to_string(),
                                    active: active == id,
                                    occupied: true,
                                    ..WorkspaceSnapshot::default()
                                })
                                .collect(),
                            ..BarSnapshot::default()
                        };
                        let (scene, hits) = paint_configured_bar_scene_with_motion(
                            &bar,
                            dims,
                            &widgets,
                            &[],
                            &[],
                            &snapshot,
                            &theme,
                            None,
                            &configs,
                            BarMotion {
                                prev_workspace: prev,
                                workspace_progress: progress,
                                ..BarMotion::default()
                            },
                        );
                        let raster = renderer.render(&scene, None).expect("real Kaze bar raster");
                        let mut ink = Vec::new();
                        for y in 0..raster.height() {
                            for x in 0..raster.width() {
                                let c = raster.pixel(x, y).expect("in raster");
                                if c.red() > 220 && c.blue() > 220 && c.green() < 50 {
                                    ink.push(if vertical { (y, x) } else { (x, y) });
                                }
                            }
                        }
                        assert!(!ink.is_empty(), "workspace indicator must be painted");
                        let lo = ink.iter().map(|p| p.0).min().expect("marker left/top");
                        let hi = ink.iter().map(|p| p.0).max().expect("marker right/bottom");
                        let near = ink.iter().map(|p| p.1).min().expect("marker cross start");
                        let far = ink.iter().map(|p| p.1).max().expect("marker cross end");
                        let bounds = (lo, hi, near, far);
                        let targets: Vec<_> = hits
                            .into_iter()
                            .filter_map(|h| h.sub_item.map(|item| (item, h.rect)))
                            .collect();
                        (bounds, ink.len(), targets)
                    };
                    let (from, from_pixels, old_hits) = render(1, None, 1.0);
                    let (to, to_pixels, new_hits) = render(count, None, 1.0);
                    assert_eq!(new_hits, old_hits);
                    assert_eq!(new_hits.len(), count as usize);
                    let same_size =
                        |bounds: (u32, u32, u32, u32)| (bounds.1 - bounds.0, bounds.3 - bounds.2);
                    let center_x2 = |bounds: (u32, u32, u32, u32)| bounds.0 + bounds.1;
                    let (start, start_pixels, _) = render(count, Some(1), 0.0);
                    assert_eq!(start, from, "{edge} {scale} dots={count} first frame");
                    assert!(start_pixels.abs_diff(from_pixels) <= 8);
                    let (near_end, near_end_pixels, _) = render(count, Some(1), 0.998);
                    assert_eq!(
                        same_size(near_end),
                        same_size(to),
                        "{edge} {scale} dots={count} last frame"
                    );
                    assert!(center_x2(near_end).abs_diff(center_x2(to)) <= 2);
                    assert!(near_end_pixels.abs_diff(to_pixels) <= 8);
                    let mut centers = Vec::new();
                    for progress in [0.0005, 0.25, 0.5, 0.75, 0.95] {
                        let (moving, pixels, hits) = render(count, Some(1), progress);
                        assert_eq!(hits, new_hits);
                        assert!(moving.0 >= from.0.saturating_sub(1) && moving.1 <= to.1 + 1);
                        assert!(
                            same_size(moving).0 <= same_size(to).0 + 1
                                && same_size(moving).1 <= same_size(to).1 + 1
                        );
                        assert!(
                            pixels <= to_pixels + 8,
                            "one dot rather than a second highlight"
                        );
                        centers.push(center_x2(moving));
                    }
                    assert!(centers.windows(2).all(|pair| pair[0] <= pair[1]));
                    assert!(centers[1] < centers[3], "the marker actually travels");
                }
            }
        }
    }

    #[test]
    fn workspace_morph_requires_two_distinct_visible_slots() {
        let bar = BarConfig::default();
        let theme = ThemeStyle::dark_default();
        let workspace = |id, monitor: &str| WorkspaceSnapshot {
            id,
            monitor: monitor.into(),
            occupied: id == 1 || id == 14,
            active: id == 14,
            urgent: id == 93,
            ..WorkspaceSnapshot::default()
        };
        let mut snapshot = BarSnapshot {
            monitor_name: "B".into(),
            workspaces: vec![
                workspace(1, "A"),
                workspace(7, "B"),
                workspace(14, "B"),
                workspace(93, "B"),
            ],
            ..BarSnapshot::default()
        };
        for only_monitor in [false, true] {
            let mut ws = WidgetConfig::default();
            ws.settings.insert(
                "only_monitor".into(),
                WidgetSettingValue::Bool(only_monitor),
            );
            ws.settings
                .insert("hide_when_empty".into(), WidgetSettingValue::Bool(true));
            let widgets =
                [create_shell_widget("ws", "workspaces", &bar, Some(&ws))
                    .expect("workspace widget")];
            let configs = BTreeMap::from([("ws".into(), ws)]);
            let hits = |snapshot: &BarSnapshot, prev_workspace| {
                let motion = BarMotion {
                    prev_workspace,
                    workspace_progress: 0.25,
                    ..BarMotion::default()
                };
                paint_configured_bar_scene_with_motion(
                    &bar,
                    (1920, 42),
                    &widgets,
                    &[],
                    &[],
                    snapshot,
                    &theme,
                    None,
                    &configs,
                    motion,
                )
                .1
            };
            let idle = hits(&snapshot, None);
            assert_eq!(
                idle.iter()
                    .filter_map(|hit| hit.sub_item.as_deref())
                    .collect::<Vec<_>>(),
                ["ws:14", "ws:93"]
            );
            for prev in [1, 7, 14, 999] {
                assert_eq!(hits(&snapshot, Some(prev)), idle);
            }
            assert_ne!(hits(&snapshot, Some(93)), idle);
            snapshot.workspaces[2].active = false;
            assert_eq!(hits(&snapshot, Some(93)), hits(&snapshot, None));
            snapshot.workspaces[2].active = true;
        }
    }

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

    #[test]
    fn occupied_bg_paints_connected_occupied_runs_and_keeps_strip_length_stable() {
        let bar = BarConfig {
            position: "left".into(),
            thickness: 48,
            ..BarConfig::default()
        };
        let snapshot = BarSnapshot {
            workspaces: vec![
                WorkspaceSnapshot {
                    id: 1,
                    name: "1".into(),
                    active: true,
                    occupied: true,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 2,
                    name: "2".into(),
                    occupied: true,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 3,
                    name: "3".into(),
                    occupied: false,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 4,
                    name: "4".into(),
                    occupied: true,
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 5,
                    name: "5".into(),
                    occupied: false,
                    ..WorkspaceSnapshot::default()
                },
            ],
            ..BarSnapshot::default()
        };
        let theme = ThemeStyle::dark_default();
        let palette = kaze_ui::kit_layout::Palette::from_theme_style(&theme);
        let occ_color = super::color(
            &palette,
            kaze_config::color_spec::ColorSpec::Role(
                kaze_config::color_spec::ColorRole::SecondaryContainer,
            ),
        );
        let mut ws_cfg = WidgetConfig::default();
        ws_cfg.settings.insert(
            "style".into(),
            WidgetSettingValue::String("focus_hint".into()),
        );
        ws_cfg
            .settings
            .insert("occupied_bg".into(), WidgetSettingValue::Bool(true));
        ws_cfg
            .settings
            .insert("show_labels".into(), WidgetSettingValue::Bool(true));
        ws_cfg
            .settings
            .insert("active_pill_size".into(), WidgetSettingValue::Float(2.0));
        let widget =
            create_shell_widget("ws", "workspaces", &bar, Some(&ws_cfg)).expect("ws widget");
        let widgets = [widget];
        let configs = BTreeMap::from([("ws".into(), ws_cfg)]);
        let (scene, hits) = paint_configured_bar_scene_with_motion(
            &bar,
            (48, 600),
            &widgets,
            &[],
            &[],
            &snapshot,
            &theme,
            None,
            &configs,
            BarMotion::default(),
        );
        let ws_hits: Vec<_> = hits.iter().filter(|h| h.sub_item.is_some()).collect();
        assert_eq!(ws_hits.len(), 5);
        let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
        let occ_rects: Vec<_> = ops
            .iter()
            .filter_map(|op| match op {
                kaze_render::PaintOp::Rect { rect, style, .. }
                    if matches!(
                        style.fill,
                        kaze_render::core::styles::FillStyle::Solid(c)
                            if (c.r - occ_color.r).abs() < 0.01
                                && (c.g - occ_color.g).abs() < 0.01
                                && (c.b - occ_color.b).abs() < 0.01
                    ) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(occ_rects.len(), 2);
        assert!(occ_rects[0].height > ws_hits[0].rect.height + ws_hits[1].rect.height * 0.5);
        assert!(occ_rects[1].height >= ws_hits[3].rect.height);

        let settled_end = ws_hits[4].rect.y + ws_hits[4].rect.height;
        for progress in [0.0_f32, 0.25, 0.5, 0.75] {
            let (_, mid_hits) = paint_configured_bar_scene_with_motion(
                &bar,
                (48, 600),
                &widgets,
                &[],
                &[],
                &snapshot,
                &theme,
                None,
                &configs,
                BarMotion {
                    prev_workspace: Some(4),
                    workspace_progress: progress,
                    ..BarMotion::default()
                },
            );
            let mid_ws: Vec<_> = mid_hits.iter().filter(|h| h.sub_item.is_some()).collect();
            assert_eq!(mid_ws.len(), 5);
            let mid_end = mid_ws[4].rect.y + mid_ws[4].rect.height;
            assert!((mid_end - settled_end).abs() < 0.01);
        }
    }
}
