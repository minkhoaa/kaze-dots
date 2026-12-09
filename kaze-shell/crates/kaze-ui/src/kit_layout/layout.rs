use kaze_render::core::styles::{ColorF, CornerShapes, FillStyle, Radii, RectInsets, RectStyle};

pub use crate::geometry::{Alignment, Axis, EdgeInsets, Point, Rect, Size};

pub use super::scroll::{OverlayScrollbar, ScrollState, ScrollView, ScrollbarGeometry};
use super::tokens::{ColorRole, ColorSpec, Palette, RuntimeStyle, Style};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutConstraints {
    pub min: Size,
    pub max: Size,
}

impl Default for LayoutConstraints {
    fn default() -> Self {
        Self::loose(Size {
            width: f32::INFINITY,
            height: f32::INFINITY,
        })
    }
}

impl LayoutConstraints {
    pub const fn new(min: Size, max: Size) -> Self {
        Self { min, max }
    }

    pub const fn loose(max: Size) -> Self {
        Self::new(
            Size {
                width: 0.0,
                height: 0.0,
            },
            max,
        )
    }

    pub const fn exact(size: Size) -> Self {
        Self::new(size, size)
    }

    pub fn with_exact_width(mut self, width: f32) -> Self {
        let width = width.max(0.0);
        self.min.width = width;
        self.max.width = width;
        self
    }

    pub fn with_exact_height(mut self, height: f32) -> Self {
        let height = height.max(0.0);
        self.min.height = height;
        self.max.height = height;
        self
    }

    pub fn exact_width(self) -> Option<f32> {
        (self.max.width.is_finite() && self.min.width == self.max.width)
            .then_some(self.max.width.max(0.0))
    }

    pub fn exact_height(self) -> Option<f32> {
        (self.max.height.is_finite() && self.min.height == self.max.height)
            .then_some(self.max.height.max(0.0))
    }

    pub fn constrain(self, size: Size) -> Size {
        Size {
            width: size.width.min(self.max.width).max(self.min.width.max(0.0)),
            height: size
                .height
                .min(self.max.height)
                .max(self.min.height.max(0.0)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LayoutContext {
    pub style: RuntimeStyle,
    pub reduced_motion: bool,
}

pub trait LayoutNode {
    fn measure(&mut self, constraints: LayoutConstraints, ctx: &mut LayoutContext) -> Size;
    fn arrange(&mut self, rect: Rect, ctx: &mut LayoutContext);

    fn flex_grow(&self) -> f32 {
        0.0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BorderPolicy {
    #[default]
    Always,
    Card,
    Popup,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxChrome {
    pub fill: Option<ColorSpec>,
    pub border: Option<(ColorSpec, f32)>,
    pub border_policy: BorderPolicy,
    pub radii: Radii,
    pub radius_scale: Option<f32>,
    pub corners: CornerShapes,
    pub insets: RectInsets,
    pub softness: f32,
    pub hard_edges: bool,
}

impl Default for BoxChrome {
    fn default() -> Self {
        Self {
            fill: None,
            border: None,
            border_policy: BorderPolicy::Always,
            radii: Radii::default(),
            radius_scale: None,
            corners: CornerShapes::default(),
            insets: RectInsets::default(),
            softness: RectStyle::default().softness,
            hard_edges: false,
        }
    }
}

impl BoxChrome {
    pub fn flat() -> Self {
        Self {
            fill: Some(ColorRole::Surface.into()),
            softness: 0.0,
            ..Self::default()
        }
    }

    pub fn panel(show_border: bool) -> Self {
        Self {
            fill: Some(ColorRole::Surface.into()),
            border: outline(show_border),
            radii: Radii::uniform(Style::RADIUS_XL),
            radius_scale: Some(1.0),
            ..Self::default()
        }
    }

    pub fn dialog() -> Self {
        Self::panel(true)
    }

    pub fn card(scale: f32, opacity: f32, show_border: bool) -> Self {
        Self {
            fill: Some(ColorSpec::role_alpha(ColorRole::SurfaceContainer, opacity)),
            border: outline(show_border),
            border_policy: BorderPolicy::Card,
            radii: Radii::uniform(Style::RADIUS_XL),
            radius_scale: Some(scale),
            ..Self::default()
        }
    }

    pub fn resolved_border(&self, runtime: &RuntimeStyle) -> Option<(ColorSpec, f32)> {
        let enabled = match self.border_policy {
            BorderPolicy::Always => true,
            BorderPolicy::Card => runtime.card_borders,
            BorderPolicy::Popup => runtime.popup_borders,
        };
        if enabled {
            self.border
        } else {
            None
        }
    }

    pub fn resolve(&self, palette: &Palette, runtime: &RuntimeStyle) -> RectStyle {
        let (border_color, border_width) = self
            .resolved_border(runtime)
            .map_or((ColorF::transparent(), 0.0), |(spec, width)| {
                (spec.resolve(palette), width)
            });
        RectStyle {
            fill: self.fill.map_or(FillStyle::None, |spec| {
                FillStyle::Solid(spec.resolve(palette))
            }),
            border_color,
            border_width,
            radii: self
                .radius_scale
                .map_or(self.radii, |scale| runtime.scaled_radii(self.radii, scale)),
            corners: self.corners,
            insets: self.insets,
            softness: self.softness,
            hard_edges: self.hard_edges,
            ..RectStyle::default()
        }
    }
}

fn outline(enabled: bool) -> Option<(ColorSpec, f32)> {
    enabled.then_some((ColorRole::OutlineVariant.into(), Style::BORDER_WIDTH))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SizePolicy {
    #[default]
    Content,
    Fill,
    Explicit(f32),
}

impl SizePolicy {
    fn known(self, exact: Option<f32>, max: f32) -> Option<f32> {
        exact.or(match self {
            Self::Fill if max.is_finite() => Some(max),
            Self::Explicit(value) if value.is_finite() && value > 0.0 => Some(value),
            _ => None,
        })
    }
}

pub struct LayoutChild {
    pub node: Box<dyn LayoutNode>,
    pub visible: bool,
    pub participates: bool,
    pub gap_excluded: bool,
    pub grow: Option<f32>,
}

impl LayoutChild {
    pub fn new(node: impl LayoutNode + 'static) -> Self {
        Self {
            node: Box::new(node),
            visible: true,
            participates: true,
            gap_excluded: false,
            grow: None,
        }
    }
}

pub struct FlexLayout {
    pub direction: Axis,
    pub align: Alignment,
    pub justify: Alignment,
    pub gap: f32,
    pub padding: EdgeInsets,
    pub wrap: bool,
    pub mirror_in_rtl: bool,
    pub width_policy: SizePolicy,
    pub height_policy: SizePolicy,
    pub min_size: Size,
    pub max_size: Size,
    pub chrome: BoxChrome,
    pub children: Vec<LayoutChild>,
    pub rect: Rect,
}

impl Default for FlexLayout {
    fn default() -> Self {
        Self {
            direction: Axis::Horizontal,
            align: Alignment::Center,
            justify: Alignment::Start,
            gap: 0.0,
            padding: EdgeInsets::default(),
            wrap: false,
            mirror_in_rtl: true,
            width_policy: SizePolicy::Content,
            height_policy: SizePolicy::Content,
            min_size: Size::default(),
            max_size: Size::default(),
            chrome: BoxChrome::default(),
            children: Vec::new(),
            rect: Rect::default(),
        }
    }
}

fn axes(axis: Axis, x: f32, y: f32) -> (f32, f32) {
    match axis {
        Axis::Horizontal => (x, y),
        Axis::Vertical => (y, x),
    }
}

fn size_from_axes(axis: Axis, main: f32, cross: f32) -> Size {
    let (width, height) = axes(axis, main, cross);
    Size { width, height }
}

pub(super) fn size_of(rect: Rect) -> Size {
    Size {
        width: rect.width,
        height: rect.height,
    }
}

pub(super) const OVERFLOW_TOLERANCE: f32 = 0.5;

struct FlexItem {
    index: usize,
    main: f32,
    cross: f32,
    grow: f32,
    gap_excluded: bool,
}

fn eligible_gaps(items: &[FlexItem]) -> usize {
    items
        .windows(2)
        .filter(|pair| !pair[0].gap_excluded && !pair[1].gap_excluded)
        .count()
}

impl FlexLayout {
    pub fn row() -> Self {
        Self {
            gap: Style::SPACE_XS,
            ..Self::default()
        }
    }

    pub fn column() -> Self {
        Self {
            direction: Axis::Vertical,
            ..Self::default()
        }
    }

    pub fn set_card_style(&mut self, scale: f32, opacity: f32, show_border: bool) {
        self.chrome = BoxChrome::card(scale, opacity, show_border);
        self.padding = EdgeInsets::all(Style::CARD_PADDING * scale);
    }

    pub fn push(&mut self, node: impl LayoutNode + 'static) -> &mut LayoutChild {
        self.children.push(LayoutChild::new(node));
        let index = self.children.len() - 1;
        &mut self.children[index]
    }

    fn run(
        &mut self,
        constraints: LayoutConstraints,
        frame: Option<Rect>,
        ctx: &mut LayoutContext,
    ) -> Size {
        let constrain = |size: Size| {
            let size = constraints.constrain(size);
            let dimension = |value: f32, min: f32, max: f32| {
                let value = value.max(min);
                if max > 0.0 {
                    value.min(max)
                } else {
                    value
                }
            };
            Size {
                width: dimension(size.width, self.min_size.width, self.max_size.width),
                height: dimension(size.height, self.min_size.height, self.max_size.height),
            }
        };
        let w = self
            .width_policy
            .known(constraints.exact_width(), constraints.max.width);
        let h = self
            .height_policy
            .known(constraints.exact_height(), constraints.max.height);
        let target = constrain(Size {
            width: w.unwrap_or_default(),
            height: h.unwrap_or_default(),
        });
        let (main_known, cross_known) = match self.direction {
            Axis::Horizontal => (w.is_some(), h.is_some()),
            Axis::Vertical => (h.is_some(), w.is_some()),
        };
        let axis = self.direction;
        let (container_main, container_cross) = axes(axis, target.width, target.height);
        let (main_start, cross_start) = axes(axis, self.padding.left, self.padding.top);
        let (main_end, cross_end) = axes(axis, self.padding.right, self.padding.bottom);
        let inner_main = (container_main - main_start - main_end).max(0.0);
        let inner_cross = (container_cross - cross_start - cross_end).max(0.0);
        let stretch = self.align == Alignment::Stretch;
        let mut items: Vec<_> = self
            .children
            .iter()
            .enumerate()
            .filter(|(_, child)| child.visible && child.participates)
            .map(|(index, child)| FlexItem {
                index,
                main: 0.0,
                cross: 0.0,
                grow: {
                    let raw = child.grow.unwrap_or_else(|| child.node.flex_grow());
                    if raw.is_finite() {
                        raw.max(0.0)
                    } else {
                        0.0
                    }
                },
                gap_excluded: child.gap_excluded,
            })
            .collect();
        let wrapping = self.wrap && main_known && !items.is_empty();
        let total_grow: f32 = items.iter().map(|item| item.grow).sum();
        let distribute = !wrapping && main_known && total_grow.is_finite() && total_grow > 0.0;
        let mut measure_item = |item: &mut FlexItem, main: Option<f32>| {
            let child_constraints = LayoutConstraints::new(
                size_from_axes(
                    axis,
                    main.unwrap_or_default(),
                    if stretch && cross_known {
                        inner_cross
                    } else {
                        0.0
                    },
                ),
                size_from_axes(
                    axis,
                    main.unwrap_or(f32::INFINITY),
                    if cross_known {
                        inner_cross
                    } else {
                        f32::INFINITY
                    },
                ),
            );
            let measured = self.children[item.index]
                .node
                .measure(child_constraints, ctx);
            (item.main, item.cross) = axes(axis, measured.width, measured.height);
            if stretch && cross_known {
                item.cross = inner_cross;
            }
        };
        for item in &mut items {
            if !distribute || item.grow == 0.0 {
                measure_item(item, None);
            }
        }
        let base_gap = if self.gap.is_finite() {
            self.gap.max(0.0)
        } else {
            0.0
        };
        let total_gap = base_gap * eligible_gaps(&items) as f32;
        if distribute {
            let fixed: f32 = items.iter().map(|item| item.main).sum();
            let remaining = (container_main - (main_start + main_end + total_gap + fixed)).max(0.0);
            for item in &mut items {
                if item.grow > 0.0 {
                    let share = remaining * (item.grow / total_grow);
                    measure_item(item, Some(if share.is_finite() { share } else { 0.0 }));
                }
            }
        }

        let mut lines = Vec::new();
        let mut start = 0;
        let mut used = 0.0;
        let mut band: f32 = 0.0;
        for (index, item) in items.iter().enumerate() {
            let gap = if index > start && !items[index - 1].gap_excluded && !item.gap_excluded {
                base_gap
            } else {
                0.0
            };
            if wrapping && index > start && used + gap + item.main > inner_main + OVERFLOW_TOLERANCE
            {
                lines.push((start..index, band));
                start = index;
                used = item.main;
                band = item.cross;
            } else {
                used += gap + item.main;
                band = band.max(item.cross);
            }
        }
        lines.push((start..items.len(), band));
        let natural_main =
            main_start + items.iter().map(|item| item.main).sum::<f32>() + total_gap + main_end;
        let natural_cross = cross_start
            + lines.iter().map(|(_, band)| band).sum::<f32>()
            + base_gap * (lines.len() - 1) as f32
            + cross_end;
        let size = constrain(size_from_axes(
            axis,
            if main_known {
                container_main
            } else {
                natural_main
            },
            if cross_known {
                container_cross
            } else {
                natural_cross
            },
        ));
        if let Some(frame) = frame {
            self.rect = Rect {
                width: size.width,
                height: size.height,
                ..frame
            };
            let (final_main, final_cross) = axes(axis, size.width, size.height);
            let final_inner_main = (final_main - main_start - main_end).max(0.0);
            let final_inner_cross = (final_cross - cross_start - cross_end).max(0.0);
            let mirror = self.mirror_in_rtl && ctx.style.rtl;
            let mut band_start = cross_start;
            for (range, line_band) in lines {
                let line = &items[range];
                let band = if wrapping {
                    line_band
                } else {
                    final_inner_cross
                };
                let gaps = eligible_gaps(line);
                let items_main: f32 = line.iter().map(|item| item.main).sum();
                let gap = if self.justify == Alignment::SpaceBetween && gaps > 0 {
                    base_gap.max((final_inner_main - items_main) / gaps as f32)
                } else {
                    base_gap
                };
                let slack = (final_inner_main - (items_main + gap * gaps as f32)).max(0.0);
                let mut cursor = main_start + align_offset(self.justify, slack);
                for (index, item) in line.iter().enumerate() {
                    if index > 0 && !line[index - 1].gap_excluded && !item.gap_excluded {
                        cursor += gap;
                    }
                    let cross = if stretch { band } else { item.cross };
                    let cross_pos = band_start + align_offset(self.align, band - cross);
                    let (x, y) = axes(axis, cursor, cross_pos);
                    let child_size = size_from_axes(axis, item.main, cross);
                    let x = if mirror {
                        size.width - x - child_size.width
                    } else {
                        x
                    };
                    self.children[item.index].node.arrange(
                        Rect {
                            x: frame.x + x.round(),
                            y: frame.y + y.round(),
                            width: child_size.width,
                            height: child_size.height,
                        },
                        ctx,
                    );
                    cursor += item.main;
                }
                band_start += band + base_gap;
            }
        }
        size
    }
}

fn align_offset(alignment: Alignment, slack: f32) -> f32 {
    match alignment {
        Alignment::Center => (slack * 0.5).floor(),
        Alignment::End => slack,
        _ => 0.0,
    }
}

impl LayoutNode for FlexLayout {
    fn measure(&mut self, constraints: LayoutConstraints, ctx: &mut LayoutContext) -> Size {
        self.run(constraints, None, ctx)
    }

    fn arrange(&mut self, rect: Rect, ctx: &mut LayoutContext) {
        self.run(LayoutConstraints::exact(size_of(rect)), Some(rect), ctx);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Spacer {
    pub rect: Rect,
}

impl LayoutNode for Spacer {
    fn measure(&mut self, constraints: LayoutConstraints, _ctx: &mut LayoutContext) -> Size {
        constraints.constrain(Size::default())
    }

    fn arrange(&mut self, rect: Rect, _ctx: &mut LayoutContext) {
        self.rect = rect;
    }

    fn flex_grow(&self) -> f32 {
        1.0
    }
}

pub struct GridLayout {
    pub columns: usize,
    pub gap: f32,
    pub padding: EdgeInsets,
    pub stretch_items: bool,
    pub uniform_cell_size: bool,
    pub square_cells: bool,
    pub square_grid_shrink_wrap: bool,
    pub span_last_item: bool,
    pub min_cell_size: Size,
    pub width_policy: SizePolicy,
    pub height_policy: SizePolicy,
    pub children: Vec<LayoutChild>,
    pub rect: Rect,
}

impl Default for GridLayout {
    fn default() -> Self {
        Self {
            columns: 1,
            gap: 0.0,
            padding: EdgeInsets::default(),
            stretch_items: false,
            uniform_cell_size: true,
            square_cells: false,
            square_grid_shrink_wrap: true,
            span_last_item: false,
            min_cell_size: Size::default(),
            width_policy: SizePolicy::Content,
            height_policy: SizePolicy::Content,
            children: Vec::new(),
            rect: Rect::default(),
        }
    }
}

fn track_extent(tracks: &[f32], gap: f32) -> f32 {
    let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
    tracks.iter().sum::<f32>() + tracks.len().saturating_sub(1) as f32 * gap
}

impl GridLayout {
    pub fn push(&mut self, node: impl LayoutNode + 'static) -> &mut LayoutChild {
        self.children.push(LayoutChild::new(node));
        let index = self.children.len() - 1;
        &mut self.children[index]
    }

    fn run(
        &mut self,
        constraints: LayoutConstraints,
        frame: Option<Rect>,
        ctx: &mut LayoutContext,
    ) -> Size {
        let mut fixed_w = self
            .width_policy
            .known(constraints.exact_width(), constraints.max.width);
        let fixed_h = self
            .height_policy
            .known(constraints.exact_height(), constraints.max.height);
        let tight_square = self.square_cells && self.stretch_items && self.uniform_cell_size;
        if tight_square
            && self.square_grid_shrink_wrap
            && constraints.exact_height().is_some()
            && constraints.exact_width().is_none()
        {
            fixed_w = None;
        }
        let pad_w = self.padding.left + self.padding.right;
        let pad_h = self.padding.top + self.padding.bottom;
        let measured: Vec<_> = self
            .children
            .iter_mut()
            .enumerate()
            .filter(|(_, child)| child.visible && child.participates)
            .map(|(index, child)| (index, child.node.measure(LayoutConstraints::default(), ctx)))
            .collect();
        let count = measured.len();
        let size = if count == 0 {
            Size {
                width: fixed_w.unwrap_or_default().max(pad_w),
                height: fixed_h.unwrap_or_default().max(pad_h),
            }
        } else {
            let base_gap = if self.gap.is_finite() {
                self.gap.max(0.0)
            } else {
                0.0
            };
            let columns = self.columns.clamp(1, count);
            let rows = count.div_ceil(columns);
            let slot = |extent: f32, padding: f32, count: usize| {
                (extent - padding - base_gap * (count - 1) as f32).max(0.0) / count as f32
            };
            let slot_w = fixed_w.map(|w| slot(w, pad_w, columns));
            let slot_h = fixed_h.map(|h| slot(h, pad_h, rows));
            let min_w = self.min_cell_size.width.max(0.0);
            let min_h = self.min_cell_size.height.max(0.0);
            let mut widths = vec![min_w; columns];
            let mut heights = vec![min_h; rows];
            let last_col = (count - 1) % columns;
            let last_span = if self.span_last_item {
                columns - last_col
            } else {
                1
            };
            let stretch_width = slot_w.filter(|_| self.stretch_items);
            if self.uniform_cell_size {
                let max_w = measured
                    .iter()
                    .fold(min_w, |width, (_, size)| width.max(size.width));
                let max_h = measured
                    .iter()
                    .fold(min_h, |height, (_, size)| height.max(size.height));
                let uniform = |slot: Option<f32>, natural: f32| {
                    slot.map_or(natural, |slot| {
                        if self.stretch_items {
                            slot
                        } else {
                            natural.max(slot)
                        }
                    })
                };
                let (w, h) = match slot_h {
                    Some(h) if tight_square => {
                        let side = slot_w.map_or(h, |w| w.min(h));
                        (side, side)
                    }
                    _ => (uniform(slot_w, max_w), uniform(slot_h, max_h)),
                };
                widths.fill(w);
                heights.fill(h);
            } else {
                for (i, (_, size)) in measured.iter().enumerate() {
                    if last_span == 1 || i + 1 != count {
                        let col = i % columns;
                        widths[col] = widths[col].max(size.width);
                    }
                    let row = i / columns;
                    heights[row] = heights[row].max(size.height);
                }
                if let Some(width) = stretch_width {
                    widths.fill(width.max(min_w));
                } else if last_span > 1 {
                    let span = &mut widths[last_col..];
                    let extra = (measured[count - 1].1.width - track_extent(span, base_gap))
                        .max(0.0)
                        / last_span as f32;
                    for width in span {
                        *width += extra;
                    }
                }
            }
            let content_w = track_extent(&widths, base_gap);
            let content_h = track_extent(&heights, base_gap);
            if let Some(frame) = frame {
                let mut y = self.padding.top;
                if let Some(h) = fixed_h.filter(|_| tight_square) {
                    y += ((h - pad_h).max(0.0) - content_h).max(0.0) * 0.5;
                }
                let mut x = self.padding.left;
                for (i, (index, natural)) in measured.iter().enumerate() {
                    let col = i % columns;
                    let row = i / columns;
                    let span = if i + 1 == count { last_span } else { 1 };
                    let width = if self.uniform_cell_size || stretch_width.is_some() || span > 1 {
                        track_extent(&widths[col..col + span], base_gap)
                    } else {
                        natural.width
                    };
                    let height = if self.uniform_cell_size {
                        heights[row]
                    } else {
                        natural.height
                    };
                    self.children[*index].node.arrange(
                        Rect {
                            x: frame.x + x,
                            y: frame.y + y,
                            width,
                            height,
                        },
                        ctx,
                    );
                    x += widths[col] + base_gap;
                    if col + 1 == columns {
                        x = self.padding.left;
                        y += heights[row] + base_gap;
                    }
                }
            }
            let natural_w = pad_w + content_w.max(0.0);
            let natural_h = pad_h + content_h.max(0.0);
            Size {
                width: if tight_square && self.square_grid_shrink_wrap {
                    natural_w
                } else {
                    fixed_w.unwrap_or(natural_w)
                },
                height: fixed_h.unwrap_or(natural_h),
            }
        };
        let size = constraints.constrain(size);
        if let Some(frame) = frame {
            self.rect = Rect {
                width: size.width,
                height: size.height,
                ..frame
            };
        }
        size
    }
}

impl LayoutNode for GridLayout {
    fn measure(&mut self, constraints: LayoutConstraints, ctx: &mut LayoutContext) -> Size {
        self.run(constraints, None, ctx)
    }

    fn arrange(&mut self, rect: Rect, ctx: &mut LayoutContext) {
        self.run(LayoutConstraints::exact(size_of(rect)), Some(rect), ctx);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;

    #[derive(Default)]
    struct Log {
        measured: Vec<LayoutConstraints>,
        arranged: Vec<Rect>,
    }

    struct Probe {
        natural: Size,
        log: Rc<RefCell<Log>>,
    }

    impl LayoutNode for Probe {
        fn measure(&mut self, constraints: LayoutConstraints, _ctx: &mut LayoutContext) -> Size {
            self.log.borrow_mut().measured.push(constraints);
            constraints.constrain(self.natural)
        }

        fn arrange(&mut self, rect: Rect, _ctx: &mut LayoutContext) {
            self.log.borrow_mut().arranged.push(rect);
        }
    }

    fn probe(width: f32, height: f32) -> (Probe, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        (
            Probe {
                natural: Size { width, height },
                log: Rc::clone(&log),
            },
            log,
        )
    }

    #[test]
    fn flex_wrap_tolerance_and_local_rounding_in_rtl() {
        let mut flex = FlexLayout {
            wrap: true,
            gap: 2.0,
            ..FlexLayout::default()
        };
        let mut ctx = LayoutContext::default();
        ctx.style.rtl = true;
        let (a, a_log) = probe(10.25, 7.0);
        let (b, b_log) = probe(10.25, 4.0);
        let (c, c_log) = probe(10.25, 6.0);
        flex.push(a).grow = Some(1.0);
        flex.push(b);
        flex.push(c);
        let size = flex.measure(
            LayoutConstraints::default().with_exact_width(22.0),
            &mut ctx,
        );
        assert_eq!(
            size,
            Size {
                width: 22.0,
                height: 15.0
            }
        );
        assert_eq!(b_log.borrow().arranged.len(), 0);
        assert_eq!(a_log.borrow().measured[0].exact_width(), None);
        flex.arrange(
            Rect {
                x: 0.25,
                y: 0.75,
                width: size.width,
                height: size.height,
            },
            &mut ctx,
        );
        assert_eq!(
            a_log.borrow().arranged[0],
            Rect {
                x: 12.25,
                y: 0.75,
                width: 10.25,
                height: 7.0
            }
        );
        assert_eq!(
            b_log.borrow().arranged[0],
            Rect {
                x: -0.75,
                y: 1.75,
                width: 10.25,
                height: 4.0
            }
        );
        assert_eq!(c_log.borrow().arranged[0].y, 9.75);
        let beyond = flex.measure(
            LayoutConstraints::default().with_exact_width(21.99),
            &mut ctx,
        );
        assert_eq!(beyond.height, 21.0);
    }

    #[test]
    fn grow_uses_exact_share_and_no_gap_between_excluded_neighbors() {
        let mut flex = FlexLayout {
            align: Alignment::Stretch,
            ..FlexLayout::row()
        };
        let (a, a_log) = probe(20.0, 8.0);
        let (b, b_log) = probe(5.0, 8.0);
        flex.push(a);
        flex.push(Spacer::default()).gap_excluded = true;
        flex.push(b).grow = Some(2.0);
        let mut ctx = LayoutContext::default();
        let rect = Rect {
            width: 80.0,
            height: 10.0,
            ..Rect::default()
        };
        assert_eq!(
            flex.measure(LayoutConstraints::exact(size_of(rect)), &mut ctx),
            size_of(rect)
        );
        assert_eq!(a_log.borrow().measured[0].exact_width(), None);
        assert_eq!(
            b_log.borrow().measured[0],
            LayoutConstraints::exact(Size {
                width: 40.0,
                height: 10.0
            })
        );
        flex.arrange(rect, &mut ctx);
        assert_eq!(b_log.borrow().arranged[0].x, 40.0);
        assert_eq!(b_log.borrow().arranged[0].height, 10.0);
        flex.arrange(
            Rect {
                width: 10.0,
                ..rect
            },
            &mut ctx,
        );
        assert_eq!(b_log.borrow().arranged[1].width, 0.0);
    }

    #[test]
    fn vertical_rtl_space_between_and_nonparticipation() {
        let mut flex = FlexLayout {
            align: Alignment::End,
            justify: Alignment::SpaceBetween,
            padding: EdgeInsets {
                left: 3.0,
                right: 6.0,
                top: 2.0,
                bottom: 5.0,
            },
            ..FlexLayout::column()
        };
        let (a, a_log) = probe(20.0, 6.0);
        let (b, b_log) = probe(15.0, 7.0);
        let (c, c_log) = probe(90.0, 90.0);
        flex.push(a);
        flex.push(c).participates = false;
        flex.push(b);
        let mut ctx = LayoutContext::default();
        ctx.style.rtl = true;
        flex.arrange(
            Rect {
                width: 50.0,
                height: 40.0,
                ..Rect::default()
            },
            &mut ctx,
        );
        assert_eq!(
            (a_log.borrow().arranged[0].x, a_log.borrow().arranged[0].y),
            (6.0, 2.0)
        );
        assert_eq!(
            (b_log.borrow().arranged[0].x, b_log.borrow().arranged[0].y),
            (6.0, 28.0)
        );
        assert!(c_log.borrow().measured.is_empty());
    }

    #[test]
    fn square_grid_height_can_drive_intrinsic_width() {
        let mut grid = GridLayout {
            columns: 2,
            gap: 4.0,
            square_cells: true,
            stretch_items: true,
            span_last_item: true,
            ..GridLayout::default()
        };
        let (a, a_log) = probe(50.0, 50.0);
        let (b, _) = probe(1.0, 1.0);
        let (c, c_log) = probe(1.0, 1.0);
        grid.push(a);
        grid.push(b);
        grid.push(c);
        let mut ctx = LayoutContext::default();
        let size = grid.measure(
            LayoutConstraints::default().with_exact_height(84.0),
            &mut ctx,
        );
        assert_eq!(
            size,
            Size {
                width: 84.0,
                height: 84.0
            }
        );
        assert!(c_log.borrow().arranged.is_empty());
        grid.arrange(
            Rect {
                width: 64.0,
                height: 84.0,
                ..Rect::default()
            },
            &mut ctx,
        );
        assert_eq!(
            a_log.borrow().arranged[0],
            Rect {
                x: 0.0,
                y: 10.0,
                width: 30.0,
                height: 30.0
            }
        );
        assert_eq!(
            c_log.borrow().arranged[0],
            Rect {
                x: 0.0,
                y: 44.0,
                width: 64.0,
                height: 30.0
            }
        );
    }

    #[test]
    fn nonuniform_grid_expands_columns_for_final_span() {
        let mut grid = GridLayout {
            columns: 2,
            gap: 4.0,
            uniform_cell_size: false,
            span_last_item: true,
            ..GridLayout::default()
        };
        let (a, a_log) = probe(10.0, 7.0);
        let (b, b_log) = probe(20.0, 5.0);
        let (c, c_log) = probe(44.0, 6.0);
        grid.push(a);
        grid.push(b);
        grid.push(c);
        let mut ctx = LayoutContext::default();
        let size = grid.measure(LayoutConstraints::default(), &mut ctx);
        assert_eq!(
            size,
            Size {
                width: 44.0,
                height: 17.0
            }
        );
        grid.arrange(
            Rect {
                width: size.width,
                height: size.height,
                ..Rect::default()
            },
            &mut ctx,
        );
        assert_eq!(a_log.borrow().arranged[0].width, 10.0);
        assert_eq!(b_log.borrow().arranged[0].x, 19.0);
        assert_eq!(
            c_log.borrow().arranged[0],
            Rect {
                x: 0.0,
                y: 11.0,
                width: 44.0,
                height: 6.0
            }
        );
    }

    #[test]
    fn non_finite_size_policy_and_grow_are_ignored_and_grid_respects_participates() {
        let mut ctx = LayoutContext::default();
        let mut flex = FlexLayout {
            width_policy: SizePolicy::Explicit(f32::INFINITY),
            ..FlexLayout::row()
        };
        let (a, a_log) = probe(20.0, 10.0);
        let (b, b_log) = probe(30.0, 10.0);
        flex.push(a).grow = Some(f32::INFINITY);
        flex.push(b).grow = Some(f32::NAN);
        let measured = flex.measure(LayoutConstraints::default(), &mut ctx);
        assert!(measured.width.is_finite() && measured.height.is_finite());
        assert_eq!(measured.width, 54.0);
        assert!(a_log.borrow().measured[0].exact_width().is_none());
        assert!(b_log.borrow().measured[0].exact_width().is_none());

        let mut overflow_flex = FlexLayout::row();
        let (c, c_log) = probe(10.0, 10.0);
        let (d, d_log) = probe(15.0, 10.0);
        overflow_flex.push(c).grow = Some(f32::MAX);
        overflow_flex.push(d).grow = Some(f32::MAX);
        overflow_flex.arrange(
            Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 20.0,
            },
            &mut ctx,
        );
        assert_eq!(c_log.borrow().arranged[0].width, 10.0);
        assert_eq!(d_log.borrow().arranged[0].width, 15.0);

        let mut grid = GridLayout {
            columns: 2,
            gap: 4.0,
            ..GridLayout::default()
        };
        let (visible, visible_log) = probe(20.0, 10.0);
        let (excluded, excluded_log) = probe(80.0, 80.0);
        grid.push(visible);
        grid.push(excluded).participates = false;
        let size = grid.measure(LayoutConstraints::default(), &mut ctx);
        assert_eq!(
            size,
            Size {
                width: 20.0,
                height: 10.0
            }
        );
        assert!(excluded_log.borrow().measured.is_empty());
        grid.arrange(
            Rect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 10.0,
            },
            &mut ctx,
        );
        assert_eq!(visible_log.borrow().arranged.len(), 1);
        assert!(excluded_log.borrow().arranged.is_empty());

        let mut nan_gap_flex = FlexLayout {
            gap: f32::NAN,
            ..FlexLayout::row()
        };
        let (f1, f1_log) = probe(12.0, 10.0);
        let (f2, f2_log) = probe(18.0, 10.0);
        nan_gap_flex.push(f1);
        nan_gap_flex.push(f2);
        let flex_size = nan_gap_flex.measure(LayoutConstraints::default(), &mut ctx);
        assert_eq!(
            flex_size,
            Size {
                width: 30.0,
                height: 10.0
            }
        );
        nan_gap_flex.arrange(
            Rect {
                x: 0.0,
                y: 0.0,
                width: 30.0,
                height: 10.0,
            },
            &mut ctx,
        );
        assert_eq!(f1_log.borrow().arranged[0].x, 0.0);
        assert_eq!(f2_log.borrow().arranged[0].x, 12.0);

        let mut nan_gap_grid = GridLayout {
            columns: 2,
            gap: f32::NAN,
            ..GridLayout::default()
        };
        let (g1, g1_log) = probe(16.0, 10.0);
        let (g2, g2_log) = probe(16.0, 10.0);
        nan_gap_grid.push(g1);
        nan_gap_grid.push(g2);
        let grid_size = nan_gap_grid.measure(LayoutConstraints::default(), &mut ctx);
        assert_eq!(
            grid_size,
            Size {
                width: 32.0,
                height: 10.0
            }
        );
        nan_gap_grid.arrange(
            Rect {
                x: 0.0,
                y: 0.0,
                width: 32.0,
                height: 10.0,
            },
            &mut ctx,
        );
        assert_eq!(g1_log.borrow().arranged[0].x, 0.0);
        assert_eq!(g2_log.borrow().arranged[0].x, 16.0);
    }
}
