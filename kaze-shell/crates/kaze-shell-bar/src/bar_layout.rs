use std::collections::BTreeMap;

use kaze_config::config_types::{BarConfig, WidgetConfig};
use kaze_ui::paint::DrawCommand;
use kaze_ui::palette::Palette;
use kaze_ui::{DrawList, Point, Rect, ThemeStyle};

#[cfg(test)]
use crate::parity_bar::paint_configured_bar_scene;
use crate::parity_bar::{
    paint_configured_bar_scene_cached, BarMotion, BarPaintResources, ParityBarCache, ParityBarHit,
};
use crate::widget::{BarEvent, BarSnapshot, BarWidget, WidgetSubItem, WidgetSubItemKind};
use crate::widget_action::{WidgetActionBindings, WidgetActionInputs};
use crate::widget_gesture::{dead_zone_gesture_defaults, Gesture, GestureMask};

#[derive(Clone, Copy)]
enum Lane {
    Start,
    Center,
    End,
}

pub struct ConfiguredBar {
    pub config: BarConfig,
    pub widget_configs: BTreeMap<String, WidgetConfig>,
    pub width: u32,
    pub height: u32,
    pub start: Vec<Box<dyn BarWidget>>,
    pub center: Vec<Box<dyn BarWidget>>,
    pub end: Vec<Box<dyn BarWidget>>,
    pub dead_zone_bindings: WidgetActionBindings,
    parity_hits_for_draw_list: bool,
    hits: Vec<ParityBarHit>,
    hovered: Option<(usize, Option<String>)>,
    motion: BarMotion,
    layout_cache: Option<ParityBarCache>,
    layout_rebuilds: u64,
}

impl ConfiguredBar {
    pub fn new(
        config: BarConfig,
        width: u32,
        height: u32,
        start: Vec<Box<dyn BarWidget>>,
        center: Vec<Box<dyn BarWidget>>,
        end: Vec<Box<dyn BarWidget>>,
    ) -> Self {
        let dead_zone_bindings = WidgetActionBindings::resolve(WidgetActionInputs {
            widget_type: "dead_zone",
            builtin_defaults: dead_zone_gesture_defaults(),
            widget_defaults: &[],
            bar_actions: Some(&config.dead_zone.actions),
            widget_actions: None,
            reserved: GestureMask::EMPTY,
            ..WidgetActionInputs::default()
        });
        Self {
            config,
            widget_configs: BTreeMap::new(),
            width: width.max(1),
            height: height.max(1),
            start,
            center,
            end,
            dead_zone_bindings,
            parity_hits_for_draw_list: false,
            hits: Vec::new(),
            hovered: None,
            motion: BarMotion::default(),
            layout_cache: None,
            layout_rebuilds: 0,
        }
    }

    pub fn from_config(
        config: BarConfig,
        width: u32,
        height: u32,
        start: Vec<Box<dyn BarWidget>>,
        center: Vec<Box<dyn BarWidget>>,
        end: Vec<Box<dyn BarWidget>>,
    ) -> Self {
        Self::new(config, width, height, start, center, end)
    }

    pub fn with_widget_configs(mut self, widget_configs: BTreeMap<String, WidgetConfig>) -> Self {
        self.widget_configs = widget_configs;
        self.parity_hits_for_draw_list = true;
        self
    }

    fn vertical(&self) -> bool {
        matches!(self.config.position.as_str(), "left" | "right")
    }

    pub fn set_hover(&mut self, x: f32, y: f32) -> bool {
        let next = self
            .hits
            .iter()
            .rev()
            .find(|hit| contains(hit.rect, x, y))
            .map(|hit| (hit.widget, hit.sub_item.clone()));
        if next != self.hovered {
            self.hovered = next;
            true
        } else {
            false
        }
    }

    pub fn active_tooltip(&self) -> Option<(&str, f32, f32)> {
        let (widget, sub) = self.hovered.as_ref()?;
        self.hits
            .iter()
            .find(|hit| hit.widget == *widget && hit.sub_item == *sub)
            .and_then(|hit| {
                hit.tooltip
                    .as_deref()
                    .map(|text| (text, hit.rect.x, hit.rect.y))
            })
    }

    pub fn dispatch_gesture(&self, x: f32, y: f32, gesture: Gesture) -> Option<BarEvent> {
        let hit = self.hits.iter().rev().find(|hit| contains(hit.rect, x, y));
        self.dispatch_hit(hit, x, y, gesture)
    }

    pub fn dispatch_hit(
        &self,
        hit: Option<&ParityBarHit>,
        x: f32,
        y: f32,
        gesture: Gesture,
    ) -> Option<BarEvent> {
        if let Some(hit) = hit {
            let widgets = self.widgets();
            let widget = widgets.get(hit.widget)?;
            let cx = hit.rect.x + hit.rect.width * 0.5;
            let cy = hit.rect.y + hit.rect.height * 0.5;
            if let Some(id) = &hit.sub_item {
                if let Some(event) = widget.on_sub_item_gesture(id, gesture, cx, cy) {
                    return Some(event);
                }
            }
            return widget
                .bindings()
                .find(gesture)
                .map(|action| BarEvent::WidgetAction {
                    widget_name: widget.config_name().to_owned(),
                    action: action.clone(),
                    anchor_x: cx,
                    anchor_y: cy,
                });
        }
        if !self.config.dead_zone.click_through {
            if let Some(action) = self.dead_zone_bindings.find(gesture) {
                return Some(BarEvent::DeadZoneAction {
                    action: action.clone(),
                    anchor_x: x,
                    anchor_y: y,
                });
            }
        }
        None
    }

    fn widgets(&self) -> Vec<&dyn BarWidget> {
        self.start
            .iter()
            .chain(&self.center)
            .chain(&self.end)
            .map(Box::as_ref)
            .collect()
    }

    pub fn draw_list(&mut self, snapshot: &BarSnapshot, style: &ThemeStyle) -> DrawList {
        let palette = Palette::from_theme_style(style);
        let mut list = DrawList::new();
        let mut hits = Vec::new();
        let vertical = self.vertical();
        let (cross, main) = if vertical {
            (self.width as f32, self.height as f32)
        } else {
            (self.height as f32, self.width as f32)
        };
        let outer = Rect {
            x: 0.0,
            y: 0.0,
            width: self.width as f32,
            height: self.height as f32,
        };
        list.push(DrawCommand::FillRect {
            rect: outer,
            color: Palette::with_alpha(palette.surface, unit_f32(self.config.background_opacity)),
            radius: self.config.radius as f32,
        });
        if self.config.border_width.is_finite() && self.config.border_width > 0.0 {
            list.push(DrawCommand::StrokeRect {
                rect: outer,
                color: palette.outline_variant,
                width: self.config.border_width,
                radius: self.config.radius as f32,
            });
        }
        let widgets = self.widgets();
        let mut records = Vec::new();
        for lane in [Lane::Start, Lane::Center, Lane::End] {
            let indices: Vec<usize> = match lane {
                Lane::Start => (0..self.start.len()).collect(),
                Lane::Center => (self.start.len()..self.start.len() + self.center.len()).collect(),
                Lane::End => (self.start.len() + self.center.len()..widgets.len()).collect(),
            };
            let mut lengths = Vec::new();
            let mut visible_flags = Vec::new();
            let mut total = 0.0;
            for index in &indices {
                let view = widgets[*index].view(snapshot);
                let sub_length = if view.sub_items.is_empty() {
                    0.0
                } else {
                    let item_step = match view.sub_items.first().map(|s| &s.kind) {
                        Some(WidgetSubItemKind::SpectrumBar { .. }) => 6.0,
                        Some(WidgetSubItemKind::Task { .. }) => 96.0,
                        Some(WidgetSubItemKind::Workspace { .. }) => 28.0,
                        Some(WidgetSubItemKind::Tray { .. }) => 24.0,
                        Some(WidgetSubItemKind::ProgressBar { .. }) => 48.0,
                        Some(WidgetSubItemKind::LockKey { .. }) => 38.0,
                        None => 24.0,
                    };
                    (view.sub_items.len() as f32 * item_step + 8.0).max(24.0)
                };
                let content_length = (view
                    .label
                    .as_ref()
                    .map_or(0.0, |s| s.chars().count() as f32 * 7.0)
                    + if view.icon.is_some() { 30.0 } else { 16.0 })
                .max(sub_length);
                let length = if !view.visible {
                    0.0
                } else if view.expands_in_lane {
                    1.0
                } else {
                    view.min_length
                        .filter(|v| v.is_finite())
                        .map(|v| v.max(0.0))
                        .unwrap_or_else(|| content_length.max(24.0))
                };
                visible_flags.push(view.visible && length > 0.0);
                lengths.push(length);
                total += length;
            }
            let visible_indices: Vec<usize> = indices
                .iter()
                .enumerate()
                .filter(|(offset, _)| visible_flags[*offset])
                .map(|(_, index)| *index)
                .collect();
            let gaps = visible_indices
                .windows(2)
                .map(|pair| {
                    if widgets[pair[0]].view(snapshot).no_gap_around_me
                        || widgets[pair[1]].view(snapshot).no_gap_around_me
                    {
                        0.0
                    } else {
                        self.config.widget_spacing.max(0) as f32
                    }
                })
                .sum::<f32>();
            let available = (main - 2.0 * self.config.padding as f32 - gaps).max(0.0);
            let expand_count = indices
                .iter()
                .filter(|i| {
                    let view = widgets[**i].view(snapshot);
                    view.visible && view.expands_in_lane
                })
                .count();
            let unit = if expand_count == 0 {
                0.0
            } else {
                (available - total + expand_count as f32).max(0.0) / expand_count as f32
            };
            let used = total - expand_count as f32 + unit * expand_count as f32 + gaps;
            let mut cursor = match lane {
                Lane::Start => self.config.padding as f32,
                Lane::Center => (main - used) * 0.5,
                Lane::End => main - self.config.padding as f32 - used,
            };
            for (offset, index) in indices.iter().enumerate() {
                let widget = widgets[*index];
                let view = widget.view(snapshot);
                let len = if view.expands_in_lane {
                    unit
                } else {
                    lengths[offset]
                };
                if view.visible && len > 0.0 {
                    records.push((*index, cursor, len, view));
                    let next_visible = indices[offset + 1..]
                        .iter()
                        .enumerate()
                        .find(|(rel, _)| visible_flags[offset + 1 + rel])
                        .map(|(_, idx)| *idx);
                    let gap = next_visible.map_or(0.0, |next| {
                        if widget.view(snapshot).no_gap_around_me
                            || widgets[next].view(snapshot).no_gap_around_me
                        {
                            0.0
                        } else {
                            self.config.widget_spacing.max(0) as f32
                        }
                    });
                    cursor += len + gap;
                }
            }
        }
        let mut painted_groups = std::collections::BTreeSet::new();
        for (index, start, length, view) in records.clone() {
            let rect = along_rect(vertical, cross, start, length);
            let capsule = &widgets[index].options().capsule;
            let group = capsule_group_for(widgets[index], &self.config);
            if let Some(group_id) = group.as_deref() {
                if let Some(group_config) = self
                    .config
                    .widget_capsule_groups
                    .iter()
                    .find(|entry| entry.id == group_id && entry.enabled)
                {
                    let position = records
                        .iter()
                        .position(|record| record.0 == index && record.1 == start)
                        .unwrap_or(0);
                    let lane_start = if index < self.start.len() {
                        0
                    } else if index < self.start.len() + self.center.len() {
                        self.start.len()
                    } else {
                        self.start.len() + self.center.len()
                    };
                    let lane_end = if index < self.start.len() {
                        self.start.len()
                    } else if index < self.start.len() + self.center.len() {
                        self.start.len() + self.center.len()
                    } else {
                        widgets.len()
                    };
                    let mut first = position;
                    let mut last = position;
                    while first > 0 {
                        let previous = &records[first - 1];
                        let current = &records[first];
                        if previous.0 < lane_start
                            || previous.0 + 1 != current.0
                            || capsule_group_for(widgets[previous.0], &self.config).as_deref()
                                != Some(group_id)
                        {
                            break;
                        }
                        first -= 1;
                    }
                    while last + 1 < records.len() {
                        let current = &records[last];
                        let next = &records[last + 1];
                        if next.0 >= lane_end
                            || current.0 + 1 != next.0
                            || capsule_group_for(widgets[next.0], &self.config).as_deref()
                                != Some(group_id)
                        {
                            break;
                        }
                        last += 1;
                    }
                    if painted_groups.insert((group_id.to_owned(), first)) {
                        let group_start = records[first].1;
                        let group_end = records[last].1 + records[last].2;
                        let group_padding = if group_config.padding.is_finite() {
                            group_config.padding.max(0.0)
                        } else {
                            0.0
                        };
                        let group_rect = along_rect(
                            vertical,
                            cross,
                            group_start - group_padding,
                            group_end - group_start + group_padding * 2.0,
                        );
                        let fill = Palette::with_alpha(
                            palette.surface_container,
                            unit_f32(group_config.opacity),
                        );
                        let group_radius = group_config
                            .radius
                            .filter(|r| r.is_finite())
                            .map(|r| r.max(0.0))
                            .unwrap_or(style.radius);
                        list.push_pill(
                            group_rect,
                            group_radius,
                            fill,
                            Some(palette.outline_variant),
                        );
                    }
                }
            }
            if group.is_none() && capsule.enabled {
                let fill =
                    Palette::with_alpha(palette.surface_container, unit_f32(capsule.opacity));
                let capsule_radius = capsule
                    .radius
                    .filter(|r| r.is_finite())
                    .map(|r| r.max(0.0))
                    .unwrap_or(style.radius);
                list.push_pill(rect, capsule_radius, fill, Some(palette.outline_variant));
            }
            let highlighted = self.config.hover_highlight
                && view.wants_hover_highlight
                && self
                    .hovered
                    .as_ref()
                    .is_some_and(|(w, sub)| *w == index && sub.is_none());
            if highlighted {
                list.push_pill(rect, style.radius, palette.hover, None);
            }
            let icon_only = view.icon.is_some()
                && view.label.as_deref().is_none_or(str::is_empty)
                && view.sub_items.is_empty();
            let mut content_x = if icon_only {
                rect.x + (rect.width - 16.0).max(0.0) * 0.5
            } else {
                rect.x + 6.0
            };
            let content_y = rect.y + rect.height * 0.5;
            if let Some(icon) = &view.icon {
                let icon_rect = Rect {
                    x: content_x,
                    y: content_y - 8.0,
                    width: 16.0,
                    height: 16.0,
                };
                list.push(DrawCommand::Icon {
                    rect: icon_rect,
                    name: icon.clone(),
                    color: if view.urgent {
                        palette.error
                    } else if view.active {
                        palette.primary
                    } else {
                        palette.on_surface_variant
                    },
                });
                content_x += 20.0;
            }
            if let Some(label) = &view.label {
                if !label.is_empty() {
                    list.push(DrawCommand::Text {
                        origin: Point {
                            x: content_x,
                            y: rect.y + (rect.height - 12.0 * 1.25).max(0.0) * 0.5,
                        },
                        text: label.clone(),
                        color: if view.urgent {
                            palette.error
                        } else {
                            palette.on_surface
                        },
                        size: 12.0,
                    });
                }
            }
            if !self.parity_hits_for_draw_list && !view.click_through {
                hits.push(ParityBarHit {
                    rect,
                    widget: index,
                    sub_item: None,
                    tooltip: (widgets[index].options().show_tooltip && !view.tooltip.is_empty())
                        .then_some(view.tooltip.clone()),
                });
            }
            if !view.sub_items.is_empty() {
                Self::draw_subitems(
                    (!self.parity_hits_for_draw_list).then_some(&mut hits),
                    &mut list,
                    &palette,
                    index,
                    rect,
                    &view.sub_items,
                    vertical,
                );
            }
        }
        if self.parity_hits_for_draw_list {
            let _ = self.scene(snapshot, style);
        } else {
            self.hits = hits;
        }
        list
    }

    fn draw_subitems(
        mut hits: Option<&mut Vec<ParityBarHit>>,
        list: &mut DrawList,
        palette: &Palette,
        widget: usize,
        rect: Rect,
        items: &[WidgetSubItem],
        vertical: bool,
    ) {
        let stride = if vertical {
            rect.height / items.len() as f32
        } else {
            rect.width / items.len() as f32
        };
        for (n, item) in items.iter().enumerate() {
            let subrect = if vertical {
                Rect {
                    x: rect.x,
                    y: rect.y + n as f32 * stride,
                    width: rect.width,
                    height: stride,
                }
            } else {
                Rect {
                    x: rect.x + n as f32 * stride,
                    y: rect.y,
                    width: stride,
                    height: rect.height,
                }
            };
            match &item.kind {
                WidgetSubItemKind::Workspace {
                    active,
                    occupied,
                    urgent,
                    alerted,
                    ..
                } => {
                    draw_pill_item(
                        list,
                        palette,
                        subrect,
                        &item.label,
                        *active,
                        *urgent || *alerted,
                        !*occupied,
                    );
                }
                WidgetSubItemKind::Task { active, urgent, .. } => {
                    draw_pill_item(list, palette, subrect, &item.label, *active, *urgent, false);
                }
                WidgetSubItemKind::Tray { attention, .. } => {
                    if let Some(icon) = &item.icon {
                        list.push(DrawCommand::Icon {
                            rect: Rect {
                                x: subrect.x + (subrect.width - 16.0) * 0.5,
                                y: subrect.y + (subrect.height - 16.0) * 0.5,
                                width: 16.0,
                                height: 16.0,
                            },
                            name: icon.clone(),
                            color: palette.on_surface,
                        });
                    }
                    if *attention {
                        list.push(DrawCommand::FillRect {
                            rect: Rect {
                                x: subrect.x + subrect.width - 5.0,
                                y: subrect.y + 2.0,
                                width: 4.0,
                                height: 4.0,
                            },
                            color: palette.error,
                            radius: 2.0,
                        });
                    }
                }
                WidgetSubItemKind::SpectrumBar { level } => {
                    let extent = (if vertical {
                        subrect.width
                    } else {
                        subrect.height
                    }) * unit_f32(*level);
                    let bar = if vertical {
                        Rect {
                            x: subrect.x,
                            y: subrect.y + (subrect.height - extent) * 0.5,
                            width: extent.max(1.0),
                            height: (subrect.height * 0.55).max(1.0),
                        }
                    } else {
                        Rect {
                            x: subrect.x + (subrect.width - 2.0) * 0.5,
                            y: subrect.y + subrect.height - extent,
                            width: 2.0,
                            height: extent.max(1.0),
                        }
                    };
                    list.push(DrawCommand::FillRect {
                        rect: bar,
                        color: palette.primary,
                        radius: 1.0,
                    });
                }
                WidgetSubItemKind::ProgressBar { fraction, muted } => {
                    let track_h = 4.0_f32.min(subrect.height);
                    let track = Rect {
                        x: subrect.x,
                        y: subrect.y + (subrect.height - track_h) * 0.5,
                        width: subrect.width,
                        height: track_h,
                    };
                    list.push(DrawCommand::FillRect {
                        rect: track,
                        color: palette.surface_container_highest,
                        radius: track_h * 0.5,
                    });
                    let fill_w = (track.width * unit_f32(*fraction)).max(0.0);
                    if fill_w > 0.5 {
                        list.push(DrawCommand::FillRect {
                            rect: Rect {
                                width: fill_w,
                                ..track
                            },
                            color: if *muted {
                                palette.on_surface_variant
                            } else {
                                palette.primary
                            },
                            radius: track_h * 0.5,
                        });
                    }
                }
                WidgetSubItemKind::LockKey { active } => {
                    draw_pill_item(
                        list,
                        palette,
                        subrect,
                        &item.label,
                        *active,
                        false,
                        !*active,
                    );
                }
            }
            if let Some(hits) = hits.as_deref_mut() {
                hits.push(ParityBarHit {
                    rect: subrect,
                    widget,
                    sub_item: Some(item.id.clone()),
                    tooltip: (!item.tooltip.is_empty()).then_some(item.tooltip.clone()),
                });
            }
        }
    }

    pub fn hits(&self) -> &[ParityBarHit] {
        &self.hits
    }

    pub fn layout_rebuild_count(&self) -> u64 {
        self.layout_rebuilds
    }

    pub fn invalidate_layout_cache(&mut self) {
        self.layout_cache = None;
    }

    pub fn set_motion(&mut self, motion: BarMotion) {
        self.motion = motion;
    }

    pub fn hovered_hit_rect(&self) -> Option<Rect> {
        let (widget, sub) = self.hovered.as_ref()?;
        self.hits
            .iter()
            .find(|hit| hit.widget == *widget && hit.sub_item == *sub)
            .map(|hit| hit.rect)
    }

    pub fn hovered_tooltip(&self) -> Option<(String, Rect)> {
        let (widget, sub) = self.hovered.as_ref()?;
        let hit = self
            .hits
            .iter()
            .find(|hit| hit.widget == *widget && hit.sub_item == *sub)?;
        let text = hit
            .tooltip
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)?;
        Some((text, hit.rect))
    }

    pub fn scene(&mut self, snapshot: &BarSnapshot, style: &ThemeStyle) -> kaze_render::Scene {
        let mut palette = Palette::from_theme_style(style);
        palette.outline_variant = style.outline;
        let resources = BarPaintResources {
            palette: &palette,
            font_family: "",
            icon: None,
        };
        let (scene, hits, cache_hit) = paint_configured_bar_scene_cached(
            &mut self.layout_cache,
            &self.config,
            (self.width, self.height),
            &self.start,
            &self.center,
            &self.end,
            snapshot,
            style,
            self.hovered.as_ref(),
            &self.widget_configs,
            &resources,
            self.motion,
        );
        if !cache_hit {
            self.layout_rebuilds = self.layout_rebuilds.saturating_add(1);
        }
        self.hits = hits;
        scene
    }
}

fn capsule_group_for(widget: &dyn BarWidget, config: &BarConfig) -> Option<String> {
    let configured = &widget.options().capsule.group;
    if !configured.is_empty() {
        return Some(configured.clone());
    }
    config
        .widget_capsule_groups
        .iter()
        .find(|group| {
            group
                .members
                .iter()
                .any(|member| member == widget.config_name())
        })
        .map(|group| group.id.clone())
}

fn draw_pill_item(
    list: &mut DrawList,
    palette: &Palette,
    rect: Rect,
    label: &str,
    active: bool,
    urgent: bool,
    empty: bool,
) {
    let inset_y = (rect.height - 22.0).max(0.0) * 0.5;
    let pill = Rect {
        x: rect.x + 2.0,
        y: rect.y + inset_y,
        width: (rect.width - 4.0).max(12.0),
        height: (rect.height - inset_y * 2.0).max(16.0),
    };
    let fill = if urgent {
        palette.error
    } else if active {
        palette.primary
    } else if empty {
        Palette::with_alpha(palette.on_surface, 0.06)
    } else {
        palette.surface_container_high
    };
    let border = if active || urgent {
        None
    } else {
        Some(palette.outline_variant)
    };
    list.push_pill(pill, pill.height * 0.5, fill, border);
    if !label.is_empty() {
        let text_w = label.chars().count() as f32 * 6.8;
        list.push(DrawCommand::Text {
            origin: Point {
                x: pill.x + (pill.width - text_w).max(4.0) * 0.5,
                y: pill.y + (pill.height - 11.5 * 1.25).max(0.0) * 0.5,
            },
            text: label.to_owned(),
            color: if active || urgent {
                palette.on_primary
            } else {
                palette.on_surface_variant
            },
            size: 11.5,
        });
    }
}

fn along_rect(vertical: bool, cross: f32, start: f32, length: f32) -> Rect {
    if vertical {
        Rect {
            x: (cross - 32.0) * 0.5,
            y: start,
            width: 32.0,
            height: length,
        }
    } else {
        Rect {
            x: start,
            y: (cross - 32.0) * 0.5,
            width: length,
            height: 32.0,
        }
    }
}

fn unit_f32(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::TrayItemSnapshot;
    use crate::widget_action::WidgetAction;
    use crate::widget_factory::build_configured_bar;
    use crate::widgets_rich::create_rich_widget;
    use kaze_config::config_types::BarCapsuleGroupStyle;
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_render::SoftwareRenderer;

    fn media(name: &str, bar: &BarConfig) -> Box<dyn BarWidget> {
        create_rich_widget(name, "media", bar, None).unwrap_or_else(|| unreachable!())
    }

    fn style() -> ThemeStyle {
        ThemeStyle::dark_default()
    }

    #[test]
    fn lanes_dispatch_and_dead_zone() {
        let config = BarConfig::default();
        let mut bar = ConfiguredBar::new(
            config,
            400,
            40,
            vec![media("start", &BarConfig::default())],
            vec![media("center", &BarConfig::default())],
            vec![media("end", &BarConfig::default())],
        );
        let snapshot = BarSnapshot {
            media_has_player: true,
            media_title: "Now".into(),
            ..Default::default()
        };
        bar.draw_list(&snapshot, &style());
        assert!(bar.hits.len() >= 3);
        let widget = bar.dispatch_gesture(16.0, 20.0, Gesture::Left);
        assert!(matches!(
            widget,
            Some(BarEvent::WidgetAction {
                action: WidgetAction::Ipc { .. },
                ..
            })
        ));
        assert!(matches!(
            bar.dispatch_gesture(16.0, 20.0, Gesture::Middle),
            Some(BarEvent::WidgetAction { .. })
        ));
        assert!(matches!(
            bar.dispatch_gesture(16.0, 20.0, Gesture::ScrollUp),
            Some(BarEvent::WidgetAction { .. })
        ));
        assert!(matches!(
            bar.dispatch_gesture(390.0, 20.0, Gesture::Right),
            Some(BarEvent::DeadZoneAction { .. })
        ));
    }

    #[test]
    fn scene_and_draw_list_use_parity_hits_for_input() {
        let config = BarConfig {
            start_widgets: vec!["launcher".into()],
            center_widgets: vec!["volume".into()],
            end_widgets: vec!["tray".into()],
            ..BarConfig::default()
        };
        let mut volume = WidgetConfig::default();
        volume
            .settings
            .insert("scale".into(), WidgetSettingValue::Float(1.5));
        let widget_configs = BTreeMap::from([("volume".into(), volume)]);
        let mut bar = build_configured_bar(&config, &widget_configs, 400, 40);
        let snapshot = BarSnapshot {
            tray_items: vec![TrayItemSnapshot {
                id: "tray-item".into(),
                icon_name: "bell".into(),
                tooltip: "Tray details".into(),
                has_menu: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let style = style();
        let (_, hits) = paint_configured_bar_scene(
            &config,
            (400, 40),
            &bar.start,
            &bar.center,
            &bar.end,
            &snapshot,
            &style,
            None,
            &widget_configs,
        );
        assert!(!bar.draw_list(&snapshot, &style).commands.is_empty());
        assert_eq!(bar.hits, hits);
        assert!(bar.scene(&snapshot, &style).paint_scene.is_some());
        assert_eq!(bar.hits, hits);

        let tray = hits
            .iter()
            .find(|hit| hit.widget == 2 && hit.sub_item.as_deref() == Some("tray-item"))
            .expect("tray hit");
        let x = tray.rect.x + tray.rect.width * 0.5;
        let y = tray.rect.y + tray.rect.height * 0.5;
        assert!(bar.set_hover(x, y));
        assert_eq!(
            bar.active_tooltip(),
            Some(("Tray details", tray.rect.x, tray.rect.y))
        );
        assert_eq!(
            bar.dispatch_gesture(x, y, Gesture::Left),
            Some(BarEvent::TrayActivate("tray-item".into()))
        );
        assert_eq!(
            bar.dispatch_gesture(x, y, Gesture::Right),
            Some(BarEvent::TrayContextMenu {
                id: "tray-item".into(),
                x,
                y
            })
        );

        let volume = hits.iter().find(|hit| hit.widget == 1).expect("volume hit");
        let (x, y) = (volume.rect.x, volume.rect.y);
        assert!(matches!(
            bar.dispatch_gesture(x, y, Gesture::ScrollUp),
            Some(BarEvent::WidgetAction { widget_name, .. }) if widget_name == "volume"
        ));
    }

    #[test]
    fn grouped_capsule_and_scene_rasterize() {
        let config = BarConfig {
            widget_capsule_groups: vec![BarCapsuleGroupStyle {
                id: "media-group".into(),
                members: vec!["a".into(), "b".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let first = media("a", &config);
        let second = media("b", &config);
        let mut bar = ConfiguredBar::new(
            config.clone(),
            240,
            40,
            vec![first, second],
            Vec::new(),
            Vec::new(),
        );
        let snapshot = BarSnapshot {
            media_has_player: true,
            media_title: "Track".into(),
            ..Default::default()
        };
        let list = bar.draw_list(&snapshot, &style());
        assert!(
            list.commands
                .iter()
                .filter(|command| matches!(command, DrawCommand::FillRect { .. }))
                .count()
                >= 2
        );
        let scene = bar.scene(&snapshot, &style());
        assert!(SoftwareRenderer::new(1.0).render(&scene, None).is_ok());
    }

    #[test]
    fn draw_list_ignores_invisible_expanders_and_sanitizes_min_length_opacity_and_spectrum() {
        use crate::widget::{CommonWidgetOptions, WidgetView};

        struct FakeWidget {
            name: String,
            options: CommonWidgetOptions,
            bindings: WidgetActionBindings,
            view: WidgetView,
        }

        impl BarWidget for FakeWidget {
            fn config_name(&self) -> &str {
                &self.name
            }
            fn widget_type(&self) -> &str {
                "fake"
            }
            fn options(&self) -> &CommonWidgetOptions {
                &self.options
            }
            fn bindings(&self) -> &WidgetActionBindings {
                &self.bindings
            }
            fn view(&self, _snapshot: &BarSnapshot) -> WidgetView {
                self.view.clone()
            }
        }

        let mut capsule_opts = CommonWidgetOptions::default();
        capsule_opts.capsule.enabled = true;
        capsule_opts.capsule.opacity = f32::NAN;
        capsule_opts.capsule.radius = Some(f32::NAN);

        let hidden_expander = Box::new(FakeWidget {
            name: "hidden-exp".into(),
            options: CommonWidgetOptions::default(),
            bindings: WidgetActionBindings::default(),
            view: WidgetView {
                visible: false,
                expands_in_lane: true,
                ..WidgetView::default()
            },
        });
        let visible_expander = Box::new(FakeWidget {
            name: "vis-exp".into(),
            options: capsule_opts.clone(),
            bindings: WidgetActionBindings::default(),
            view: WidgetView {
                visible: true,
                expands_in_lane: true,
                label: Some("Fill".into()),
                ..WidgetView::default()
            },
        });
        let negative_len = Box::new(FakeWidget {
            name: "neg".into(),
            options: CommonWidgetOptions::default(),
            bindings: WidgetActionBindings::default(),
            view: WidgetView {
                visible: true,
                min_length: Some(-40.0),
                label: Some("Neg".into()),
                ..WidgetView::default()
            },
        });
        let nan_len_and_spectrum = Box::new(FakeWidget {
            name: "spec".into(),
            options: capsule_opts,
            bindings: WidgetActionBindings::default(),
            view: WidgetView {
                visible: true,
                min_length: Some(f32::NAN),
                sub_items: vec![WidgetSubItem {
                    id: "0".into(),
                    icon: None,
                    label: String::new(),
                    tooltip: String::new(),
                    kind: WidgetSubItemKind::SpectrumBar { level: f32::NAN },
                }],
                ..WidgetView::default()
            },
        });

        let config = BarConfig {
            padding: 10,
            widget_spacing: 4,
            background_opacity: f32::NAN,
            widget_capsule_groups: vec![BarCapsuleGroupStyle {
                id: "g".into(),
                members: vec!["spec".into()],
                opacity: f32::NAN,
                padding: f32::NAN,
                radius: Some(f32::NAN),
                ..Default::default()
            }],
            ..BarConfig::default()
        };
        let mut bar = ConfiguredBar::new(
            config,
            220,
            40,
            vec![hidden_expander, visible_expander],
            vec![negative_len, nan_len_and_spectrum],
            Vec::new(),
        );
        let list = bar.draw_list(&BarSnapshot::default(), &style());
        let exp_hit = bar
            .hits()
            .iter()
            .find(|h| h.widget == 1 && h.sub_item.is_none())
            .expect("visible expander hit");
        assert_eq!(exp_hit.rect.width, 200.0);
        assert!(bar.hits().iter().all(|h| h.widget != 2));
        for cmd in &list.commands {
            match cmd {
                DrawCommand::FillRect {
                    rect,
                    color,
                    radius,
                } => {
                    assert!(
                        rect.x.is_finite()
                            && rect.y.is_finite()
                            && rect.width.is_finite()
                            && rect.width >= 0.0
                            && rect.height.is_finite()
                            && rect.height >= 0.0
                    );
                    assert!(color.a.is_finite() && (0.0..=1.0).contains(&color.a));
                    assert!(radius.is_finite() && *radius >= 0.0);
                }
                DrawCommand::StrokeRect { rect, color, .. } => {
                    assert!(rect.width.is_finite() && rect.height.is_finite());
                    assert!(color.a.is_finite());
                }
                _ => {}
            }
        }
    }
}
