use super::layout::{
    size_of, Axis, BoxChrome, LayoutConstraints, LayoutContext, LayoutNode, Point, Rect, Size,
    OVERFLOW_TOLERANCE,
};
use super::tokens::Style;

const MIN_SCROLL_ANIM_MS: f32 = 50.0;
const MAX_FLING_ANIM_MS: f32 = 900.0;
const SCROLL_ANIM_MS_PER_PX: f32 = 0.45;
const FLING_ANIM_MS_PER_PX: f32 = 0.55;
const MIN_FLING_VELOCITY: f32 = 0.12;
const FLING_DECELERATION: f32 = 0.003;
const MAX_DRAG_SAMPLE_MS: f32 = 80.0;
const STICK_TO_BOTTOM_SLOP: f32 = 1.0;

#[derive(Clone, Copy, Debug)]
struct Motion {
    from: f32,
    to: f32,
    duration: f32,
    elapsed: f32,
}

impl Motion {
    fn new(from: f32, to: f32, duration: f32) -> Self {
        Self {
            from,
            to,
            duration,
            elapsed: 0.0,
        }
    }

    fn tick(&mut self, elapsed_ms: f32) -> (f32, bool) {
        self.elapsed = (self.elapsed + elapsed_ms.max(0.0)).min(self.duration);
        let t = 1.0 - (1.0 - self.elapsed / self.duration).powi(3);
        (
            self.from + (self.to - self.from) * t,
            self.elapsed == self.duration,
        )
    }
}

#[derive(Clone, Copy, Debug)]
enum ScrollRequest {
    Offset(f32),
    Bottom,
}

#[derive(Clone, Copy, Debug)]
struct ScrollDrag {
    start_position: f32,
    start_offset: f32,
    last_position: f32,
    velocity: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ScrollState {
    viewport_extent: f32,
    content_extent: f32,
    offset: f32,
    pub stick_to_bottom: bool,
    animation: Option<Motion>,
    drag: Option<ScrollDrag>,
    pending_scroll: Option<ScrollRequest>,
    pending_reveal: Option<(f32, f32, f32)>,
}

impl ScrollState {
    pub fn viewport_extent(&self) -> f32 {
        self.viewport_extent
    }
    pub fn content_extent(&self) -> f32 {
        self.content_extent
    }
    pub fn offset(&self) -> f32 {
        self.offset
    }

    pub fn max_offset(&self) -> f32 {
        (self.content_extent - self.viewport_extent).max(0.0)
    }

    pub fn target_offset(&self) -> f32 {
        self.animation.map_or(self.offset, |motion| motion.to)
    }

    fn clamp_offset(&self, offset: f32) -> f32 {
        offset.max(0.0).min(self.max_offset())
    }

    pub fn set_offset(&mut self, offset: f32) -> bool {
        self.animation = None;
        let old = self.offset;
        self.offset = self.clamp_offset(offset);
        old != self.offset
    }

    pub fn request_offset(&mut self, offset: f32) {
        self.animation = None;
        self.pending_scroll = Some(ScrollRequest::Offset(offset));
    }

    pub fn request_bottom(&mut self) {
        self.animation = None;
        self.pending_scroll = Some(ScrollRequest::Bottom);
    }

    pub fn request_scroll_into_view(&mut self, start: f32, extent: f32, margin: f32) {
        self.pending_reveal = Some((start, extent, margin));
    }

    pub fn set_extents(&mut self, viewport: f32, content: f32) {
        let was_at_bottom = self.offset >= self.max_offset() - STICK_TO_BOTTOM_SLOP;
        self.viewport_extent = viewport.max(0.0);
        self.content_extent = content.max(0.0);
        let limit = self.max_offset();
        self.offset = self.clamp_offset(self.offset);
        if let Some(motion) = self.animation.as_mut() {
            motion.to = motion.to.min(limit);
            motion.from = motion.from.min(limit);
        }
        match self.pending_scroll.take() {
            Some(ScrollRequest::Offset(offset)) => {
                self.set_offset(offset);
            }
            Some(ScrollRequest::Bottom) => {
                self.set_offset(limit);
            }
            None if self.stick_to_bottom && was_at_bottom && self.offset < limit => {
                self.set_offset(limit);
            }
            None => {}
        }
        if let Some((start, extent, margin)) = self.pending_reveal.take() {
            self.scroll_into_view(start, extent, margin);
        }
    }

    pub fn scroll_into_view(&mut self, position: f32, extent: f32, margin: f32) -> bool {
        let viewport = self.viewport_extent;
        if viewport <= 0.0 {
            return false;
        }
        let start = (position - margin).max(0.0);
        let end = position + extent + margin;
        let desired = if end - start >= viewport || start < self.offset {
            start
        } else if end > self.offset + viewport {
            end - viewport
        } else {
            self.offset
        };
        self.set_offset(desired)
    }

    pub fn animate_to(&mut self, offset: f32, reduced_motion: bool) {
        let offset = self.clamp_offset(offset);
        let distance = (offset - self.offset).abs();
        let duration =
            (distance * SCROLL_ANIM_MS_PER_PX).clamp(MIN_SCROLL_ANIM_MS, Style::ANIM_NORMAL as f32);
        self.start_motion(offset, duration, reduced_motion);
    }

    fn start_motion(&mut self, offset: f32, duration: f32, reduced_motion: bool) {
        if reduced_motion || (offset - self.offset).abs() < OVERFLOW_TOLERANCE {
            self.set_offset(offset);
        } else {
            self.animation = Some(Motion::new(self.offset, offset, duration));
        }
    }

    pub fn scroll_by(&mut self, delta: f32, reduced_motion: bool) {
        if delta != 0.0 {
            self.animate_to(self.target_offset() + delta, reduced_motion);
        }
    }

    pub fn scroll_pixels(&mut self, delta: f32) -> bool {
        delta.is_finite() && delta != 0.0 && self.set_offset(self.offset + delta)
    }

    pub fn scroll_axis_wheel(
        &mut self,
        detents: f32,
        pixels: f32,
        continuous: bool,
        reduced_motion: bool,
    ) -> bool {
        self.wheel(detents, pixels, continuous, reduced_motion)
    }

    pub fn wheel(&mut self, detents: f32, pixels: f32, finger: bool, reduced_motion: bool) -> bool {
        self.wheel_with_min_step(
            detents,
            pixels,
            finger,
            reduced_motion,
            Style::SCROLL_WHEEL_STEP,
        )
    }

    fn wheel_with_min_step(
        &mut self,
        detents: f32,
        pixels: f32,
        finger: bool,
        reduced_motion: bool,
        min_step: f32,
    ) -> bool {
        if self.max_offset() <= 0.0 {
            return false;
        }
        let step = self.viewport_extent.powf(2.0 / 3.0).max(min_step);
        let delta = if detents != 0.0 && !finger {
            detents * step
        } else {
            pixels
        };
        if finger {
            self.set_offset(self.offset + delta);
        } else {
            self.scroll_by(delta, reduced_motion);
        }
        true
    }

    pub fn animating(&self) -> bool {
        self.animation.is_some()
    }

    pub fn tick(&mut self, elapsed_ms: f32) -> bool {
        let Some(motion) = self.animation.as_mut() else {
            return false;
        };
        let (offset, finished) = motion.tick(elapsed_ms);
        let old = self.offset;
        self.offset = self.clamp_offset(offset);
        if finished {
            self.animation = None;
        }
        self.offset != old
    }

    pub fn begin_drag(&mut self, position: f32) -> bool {
        if self.max_offset() <= 0.0 {
            return false;
        }
        self.animation = None;
        self.drag = Some(ScrollDrag {
            start_position: position,
            start_offset: self.offset,
            last_position: position,
            velocity: 0.0,
        });
        true
    }

    pub fn drag_to(&mut self, position: f32, elapsed_ms: f32) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        if elapsed_ms > 0.0 && elapsed_ms < MAX_DRAG_SAMPLE_MS {
            drag.velocity = (position - drag.last_position) / elapsed_ms;
        }
        drag.last_position = position;
        let offset = drag.start_offset - (position - drag.start_position);
        self.set_offset(offset)
    }

    pub fn end_drag(&mut self, reduced_motion: bool) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let velocity = -drag.velocity;
        if reduced_motion || velocity.abs() < MIN_FLING_VELOCITY {
            return;
        }
        let distance = velocity * velocity.abs() / (2.0 * FLING_DECELERATION);
        let target = self.clamp_offset(self.offset + distance);
        if (target - self.offset).abs() < 1.0 {
            return;
        }
        let duration =
            (distance.abs() * FLING_ANIM_MS_PER_PX).clamp(MIN_SCROLL_ANIM_MS, MAX_FLING_ANIM_MS);
        self.start_motion(target, duration, false);
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    fn reset(&mut self) {
        *self = Self {
            stick_to_bottom: self.stick_to_bottom,
            ..Self::default()
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarGeometry {
    pub track: Rect,
    pub thumb: Rect,
    pub track_hit: Rect,
    pub thumb_hit: Rect,
    pub radius: f32,
    pub travel: f32,
}

#[derive(Clone, Debug, Default)]
pub struct OverlayScrollbar {
    expansion: f32,
    motion: Option<Motion>,
    hovered: bool,
    drag: Option<(f32, f32)>,
    track_inset: f32,
}

impl OverlayScrollbar {
    pub fn set_track_inset(&mut self, inset: f32) {
        self.track_inset = inset.max(0.0);
    }

    pub fn reserved_thickness(scale: f32) -> f32 {
        Style::SCROLLBAR_WIDTH * scale.max(0.1)
    }

    pub fn gutter(scale: f32) -> f32 {
        (Style::SCROLLBAR_WIDTH + Style::SCROLLBAR_GAP) * scale.max(0.1)
    }

    pub fn set_hovered(&mut self, hovered: bool, reduced_motion: bool) {
        self.hovered = hovered;
        self.update_expanded(reduced_motion);
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn expansion(&self) -> f32 {
        self.expansion
    }

    fn update_expanded(&mut self, reduced_motion: bool) {
        let target = if self.hovered || self.drag.is_some() {
            1.0
        } else {
            0.0
        };
        if reduced_motion || target == self.expansion {
            self.expansion = target;
            self.motion = None;
        } else if !self.motion.is_some_and(|motion| motion.to == target) {
            self.motion = Some(Motion::new(
                self.expansion,
                target,
                Style::ANIM_NORMAL as f32,
            ));
        }
    }

    fn hide(&mut self) {
        self.hovered = false;
        self.drag = None;
        self.expansion = 0.0;
        self.motion = None;
    }

    pub fn animating(&self) -> bool {
        self.motion.is_some()
    }

    pub fn tick(&mut self, elapsed_ms: f32) -> bool {
        let Some(motion) = self.motion.as_mut() else {
            return false;
        };
        let (expansion, finished) = motion.tick(elapsed_ms);
        let changed = expansion != self.expansion;
        self.expansion = expansion;
        if finished {
            self.motion = None;
        }
        changed
    }

    pub fn geometry(
        &self,
        state: &ScrollState,
        axis: Axis,
        base: Point,
        rtl: bool,
        scale: f32,
    ) -> Option<ScrollbarGeometry> {
        let viewport = state.viewport_extent();
        let content = state.content_extent();
        if content <= viewport + OVERFLOW_TOLERANCE {
            return None;
        }
        let scale = scale.max(0.1);
        let thickness = (Style::SCROLLBAR_WIDTH
            + (Style::SCROLLBAR_HOVER_WIDTH - Style::SCROLLBAR_WIDTH) * self.expansion)
            * scale;
        let outset = thickness - Self::reserved_thickness(scale);
        let length = (viewport - 2.0 * self.track_inset).max(0.0);
        if length == 0.0 {
            return None;
        }
        let thumb_length = (viewport * viewport / viewport.max(content))
            .max((Style::SCROLLBAR_MIN_THUMB_HEIGHT * scale).max(thickness))
            .min(length);
        let travel = length - thumb_length;
        let offset = state.offset() / state.max_offset() * travel;
        let rect = |position, extent| match axis {
            Axis::Horizontal => Rect {
                x: base.x + position,
                y: base.y - outset,
                width: extent,
                height: thickness,
            },
            Axis::Vertical => Rect {
                x: base.x - if rtl { 0.0 } else { outset },
                y: base.y + position,
                width: thickness,
                height: extent,
            },
        };
        let track = rect(self.track_inset, length);
        let thumb = rect(self.track_inset + offset, thumb_length);
        let slop = Style::SCROLLBAR_HIT_SLOP * scale;
        let hit = |rect: Rect| match axis {
            Axis::Horizontal => Rect {
                y: rect.y - slop,
                height: rect.height + slop,
                ..rect
            },
            Axis::Vertical => Rect {
                x: rect.x - if rtl { 0.0 } else { slop },
                width: rect.width + slop,
                ..rect
            },
        };
        Some(ScrollbarGeometry {
            track,
            thumb,
            track_hit: hit(track),
            thumb_hit: hit(thumb),
            radius: thickness * 0.5,
            travel,
        })
    }

    pub fn press_thumb(
        &mut self,
        position: f32,
        geometry: ScrollbarGeometry,
        state: &ScrollState,
        reduced_motion: bool,
    ) {
        let offset = if geometry.travel > 0.0 {
            state.offset()
        } else {
            0.0
        };
        self.drag = Some((position, offset));
        self.update_expanded(reduced_motion);
    }

    pub fn drag_thumb(
        &self,
        position: f32,
        geometry: ScrollbarGeometry,
        state: &mut ScrollState,
    ) -> bool {
        if let Some((start, offset)) = self.drag.filter(|_| geometry.travel > 0.0) {
            return state
                .set_offset(offset + (position - start) * (state.max_offset() / geometry.travel));
        }
        false
    }

    pub fn release_thumb(&mut self, reduced_motion: bool) {
        self.drag = None;
        self.update_expanded(reduced_motion);
    }

    pub fn wheel(&self, state: &mut ScrollState, detents: f32, pixels: f32) -> bool {
        if state.max_offset() <= OVERFLOW_TOLERANCE {
            return false;
        }
        let delta = if detents == 0.0 {
            pixels
        } else {
            detents * Style::SCROLL_WHEEL_STEP
        };
        state.set_offset(state.offset() + delta);
        true
    }

    pub fn track_and_thumb_rects(
        &self,
        viewport: Rect,
        content_extent: f32,
        offset: f32,
        axis: Axis,
        rtl: bool,
        scale: f32,
    ) -> Option<ScrollbarGeometry> {
        let mut state = ScrollState::default();
        let view_extent = match axis {
            Axis::Horizontal => viewport.width,
            Axis::Vertical => viewport.height,
        };
        state.set_extents(view_extent, content_extent);
        state.set_offset(offset);
        let base = match axis {
            Axis::Horizontal => Point {
                x: viewport.x,
                y: viewport.y + viewport.height - Self::reserved_thickness(scale),
            },
            Axis::Vertical => Point {
                x: if rtl {
                    viewport.x
                } else {
                    viewport.x + viewport.width - Self::reserved_thickness(scale)
                },
                y: viewport.y,
            },
        };
        self.geometry(&state, axis, base, rtl, scale)
    }

    pub fn press_thumb_at(
        &mut self,
        position: f32,
        current_offset: f32,
        geometry: ScrollbarGeometry,
        reduced_motion: bool,
    ) {
        let offset = if geometry.travel > 0.0 {
            current_offset.max(0.0)
        } else {
            0.0
        };
        self.drag = Some((position, offset));
        self.update_expanded(reduced_motion);
    }

    pub fn drag_thumb_to(
        &self,
        position: f32,
        max_offset: f32,
        geometry: ScrollbarGeometry,
    ) -> Option<f32> {
        let (start, offset) = self
            .drag
            .filter(|_| geometry.travel > 0.0 && max_offset > 0.0)?;
        Some((offset + (position - start) * (max_offset / geometry.travel)).clamp(0.0, max_offset))
    }

    pub fn offset_for_track_press(
        position: f32,
        geometry: ScrollbarGeometry,
        max_offset: f32,
        axis: Axis,
    ) -> Option<f32> {
        if geometry.travel <= 0.0 || max_offset <= 0.0 || !position.is_finite() {
            return None;
        }
        let (thumb_len, track_start) = match axis {
            Axis::Horizontal => (geometry.thumb.width, geometry.track.x),
            Axis::Vertical => (geometry.thumb.height, geometry.track.y),
        };
        let fraction =
            ((position - thumb_len * 0.5 - track_start) / geometry.travel).clamp(0.0, 1.0);
        Some(fraction * max_offset)
    }
}

pub fn continuous_scroll_delta(detents: f32, pixels: f32, continuous: bool, step_px: f32) -> f32 {
    if continuous {
        if pixels.is_finite() {
            pixels
        } else {
            0.0
        }
    } else if detents.is_finite() && detents != 0.0 {
        detents * step_px
    } else if pixels.is_finite() {
        pixels
    } else {
        0.0
    }
}

pub fn apply_scroll_delta(offset: f32, max_offset: f32, delta_px: f32) -> f32 {
    let limit = max_offset.max(0.0);
    if !delta_px.is_finite() {
        offset.clamp(0.0, limit)
    } else {
        (offset + delta_px).clamp(0.0, limit)
    }
}

pub fn apply_scroll_deltas_2d(offset: Point, max_offset: Point, delta_px: Point) -> Point {
    Point {
        x: apply_scroll_delta(offset.x, max_offset.x, delta_px.x),
        y: apply_scroll_delta(offset.y, max_offset.y, delta_px.y),
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ViewGeometry {
    size: Size,
    viewport: Rect,
    clip: Rect,
    content: Rect,
    bar_base: Point,
    bar_shown: bool,
}

pub struct ScrollView {
    pub content: Box<dyn LayoutNode>,
    pub state: ScrollState,
    pub scrollbar: OverlayScrollbar,
    pub chrome: BoxChrome,
    pub padding_h: f32,
    pub padding_v: f32,
    pub show_scrollbar: bool,
    pub reserve_scrollbar_gutter: bool,
    pub min_wheel_step: f32,
    pub scale: f32,
    rect: Rect,
    geometry: ViewGeometry,
    orientation: Axis,
    horizontal_width: f32,
    horizontal_offset: f32,
    rtl: bool,
}

impl ScrollView {
    pub fn new(content: impl LayoutNode + 'static) -> Self {
        Self {
            content: Box::new(content),
            state: ScrollState::default(),
            scrollbar: OverlayScrollbar::default(),
            chrome: BoxChrome {
                radii: kaze_render::core::styles::Radii::uniform(Style::RADIUS_MD),
                radius_scale: Some(1.0),
                ..BoxChrome::default()
            },
            padding_h: Style::SPACE_XS,
            padding_v: Style::SPACE_SM,
            show_scrollbar: true,
            reserve_scrollbar_gutter: false,
            min_wheel_step: Style::SCROLL_WHEEL_STEP,
            scale: 1.0,
            rect: Rect::default(),
            geometry: ViewGeometry::default(),
            orientation: Axis::Vertical,
            horizontal_width: 0.0,
            horizontal_offset: 0.0,
            rtl: false,
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }
    pub fn orientation(&self) -> Axis {
        self.orientation
    }

    pub fn set_orientation(&mut self, axis: Axis) {
        if self.orientation != axis {
            self.orientation = axis;
            self.state.reset();
            self.scrollbar.hide();
            self.geometry = ViewGeometry::default();
        }
    }

    pub fn set_horizontal_overflow(&mut self, width: f32, offset: f32) {
        self.horizontal_width = width.max(0.0);
        self.horizontal_offset = offset.max(0.0);
    }

    pub fn wheel(
        &mut self,
        axis: Axis,
        detents: f32,
        pixels: f32,
        finger: bool,
        reduced_motion: bool,
    ) -> bool {
        axis == self.orientation
            && self.state.wheel_with_min_step(
                detents,
                pixels,
                finger,
                reduced_motion,
                self.min_wheel_step,
            )
    }

    fn plan(&mut self, constraints: LayoutConstraints, ctx: &mut LayoutContext) -> ViewGeometry {
        let width = constraints
            .constrain(Size {
                width: Style::SCROLL_VIEW_DEFAULT_WIDTH,
                height: 0.0,
            })
            .width;
        let border = self
            .chrome
            .resolved_border(&ctx.style)
            .map_or(0.0, |(_, w)| w.max(0.0));
        let inset_h = self.padding_h + border;
        let inset_v = self.padding_v + border;
        let available_w = (width - 2.0 * inset_h).max(0.0);
        let base_gutter = OverlayScrollbar::gutter(self.scale);
        let rtl = ctx.style.rtl;
        let mut gutter = 0.0;
        let mut content_w = available_w.max(self.horizontal_width);
        if self.orientation == Axis::Horizontal {
            let natural = self.content.measure(LayoutConstraints::default(), ctx);
            if self.show_scrollbar && natural.width > available_w + OVERFLOW_TOLERANCE {
                gutter = base_gutter;
            }
            content_w = available_w.max(natural.width);
        }
        let mut measured = self.content.measure(
            LayoutConstraints::default().with_exact_width(content_w),
            ctx,
        );
        let size = constraints.constrain(Size {
            width,
            height: measured.height + 2.0 * inset_v + gutter,
        });
        let available_h = (size.height - 2.0 * inset_v - gutter).max(0.0);
        let mut viewport_w = available_w;
        let mut content_dx = 0.0;
        let mut clip = Rect {
            x: border,
            y: border,
            width: (width - 2.0 * border).max(0.0),
            height: (size.height - 2.0 * border).max(0.0),
        };
        let (bar_base, bar_shown) = match self.orientation {
            Axis::Horizontal => (
                Point {
                    x: inset_h,
                    y: inset_v + available_h + Style::SCROLLBAR_GAP * self.scale.max(0.1),
                },
                gutter > 0.0,
            ),
            Axis::Vertical => {
                let overflow = measured.height > available_h + OVERFLOW_TOLERANCE;
                if (self.show_scrollbar && overflow) || self.reserve_scrollbar_gutter {
                    gutter = base_gutter;
                }
                viewport_w = (available_w - gutter).max(0.0);
                let adjusted = viewport_w.max(self.horizontal_width);
                if (content_w - adjusted).abs() >= OVERFLOW_TOLERANCE {
                    content_w = adjusted;
                    measured = self.content.measure(
                        LayoutConstraints::default().with_exact_width(content_w),
                        ctx,
                    );
                }
                if self.horizontal_width > 0.0 {
                    if rtl {
                        clip.x += gutter;
                    }
                    clip.width = (clip.width - gutter).max(0.0);
                    content_dx = if rtl { gutter } else { 0.0 };
                    content_dx -= self
                        .horizontal_offset
                        .min((self.horizontal_width - viewport_w).max(0.0));
                } else if rtl {
                    content_dx = gutter;
                }
                (
                    Point {
                        x: if rtl {
                            inset_h
                        } else {
                            inset_h + available_w - OverlayScrollbar::reserved_thickness(self.scale)
                        },
                        y: inset_v,
                    },
                    self.show_scrollbar && overflow,
                )
            }
        };
        ViewGeometry {
            size,
            clip,
            bar_base,
            bar_shown,
            viewport: Rect {
                x: inset_h
                    + if rtl && self.orientation == Axis::Vertical {
                        gutter
                    } else {
                        0.0
                    },
                y: inset_v,
                width: viewport_w,
                height: available_h,
            },
            content: Rect {
                x: inset_h + content_dx,
                y: inset_v,
                width: content_w,
                height: measured.height,
            },
        }
    }

    fn global_rect(&self, local: Rect) -> Rect {
        Rect {
            x: self.rect.x + local.x,
            y: self.rect.y + local.y,
            ..local
        }
    }

    pub fn viewport_rect(&self) -> Rect {
        self.global_rect(self.geometry.viewport)
    }

    pub fn clip_rect(&self) -> Rect {
        self.global_rect(self.geometry.clip)
    }

    pub fn content_rect(&self) -> Rect {
        let mut rect = self.global_rect(self.geometry.content);
        match self.orientation {
            Axis::Horizontal => rect.x -= self.state.offset(),
            Axis::Vertical => rect.y -= self.state.offset(),
        }
        rect
    }

    pub fn arrange_scrolled_content(&mut self, ctx: &mut LayoutContext) {
        self.content.arrange(self.content_rect(), ctx);
    }

    pub fn scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        if !self.geometry.bar_shown {
            return None;
        }
        let base = Point {
            x: self.rect.x + self.geometry.bar_base.x,
            y: self.rect.y + self.geometry.bar_base.y,
        };
        self.scrollbar
            .geometry(&self.state, self.orientation, base, self.rtl, self.scale)
    }
}

impl LayoutNode for ScrollView {
    fn measure(&mut self, constraints: LayoutConstraints, ctx: &mut LayoutContext) -> Size {
        self.plan(constraints, ctx).size
    }

    fn arrange(&mut self, rect: Rect, ctx: &mut LayoutContext) {
        let geometry = self.plan(LayoutConstraints::exact(size_of(rect)), ctx);
        self.rect = Rect {
            width: geometry.size.width,
            height: geometry.size.height,
            ..rect
        };
        self.rtl = ctx.style.rtl;
        self.geometry = geometry;
        let (viewport, content) = match self.orientation {
            Axis::Horizontal => (geometry.viewport.width, geometry.content.width),
            Axis::Vertical => (geometry.viewport.height, geometry.content.height),
        };
        self.state.set_extents(viewport, content);
        if self.scrollbar_geometry().is_none() {
            self.scrollbar.hide();
        }
        self.arrange_scrolled_content(ctx);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;

    struct Content(Rc<RefCell<Vec<Rect>>>);

    impl LayoutNode for Content {
        fn measure(&mut self, constraints: LayoutConstraints, _ctx: &mut LayoutContext) -> Size {
            constraints.constrain(Size {
                width: 420.0,
                height: 400.0,
            })
        }

        fn arrange(&mut self, rect: Rect, _ctx: &mut LayoutContext) {
            self.0.borrow_mut().push(rect);
        }
    }

    #[test]
    fn scroll_view_hover_never_reflows_and_outer_edge_stays_fixed() {
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut view = ScrollView::new(Content(Rc::clone(&frames)));
        let mut ctx = LayoutContext::default();
        let frame = Rect {
            x: 20.0,
            y: 30.0,
            width: 120.0,
            height: 116.0,
        };
        for rtl in [false, true] {
            ctx.style.rtl = rtl;
            view.arrange(frame, &mut ctx);
            let viewport = view.viewport_rect();
            let rest = view.scrollbar_geometry().expect("scrollbar at rest");
            assert_eq!(rest.track.width, 3.0);
            assert_eq!(rest.thumb.height, 32.0);
            assert_eq!(rest.track_hit.width, 9.0);
            assert_eq!(viewport.width, 101.0);
            let old_content = view.content_rect();
            let arrange_count = frames.borrow().len();
            view.scrollbar.set_hovered(true, false);
            assert!(view.scrollbar.tick(100.0));
            assert!(view.scrollbar.animating());
            assert!(view.scrollbar.tick(100.0));
            assert!(!view.scrollbar.animating());
            let hover = view.scrollbar_geometry().expect("hovered scrollbar");
            assert_eq!(hover.track.width, 8.0);
            if rtl {
                assert_eq!(rest.track.x, hover.track.x);
            } else {
                assert_eq!(
                    rest.track.x + rest.track.width,
                    hover.track.x + hover.track.width
                );
            }
            assert_eq!(view.viewport_rect(), viewport);
            assert_eq!(view.content_rect(), old_content);
            assert_eq!(frames.borrow().len(), arrange_count);
            view.scrollbar.set_hovered(false, true);
        }
    }

    #[test]
    fn measurement_does_not_apply_pending_offset_or_arrange() {
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut view = ScrollView::new(Content(Rc::clone(&frames)));
        let mut ctx = LayoutContext::default();
        view.set_orientation(Axis::Horizontal);
        view.state.request_bottom();
        let measured = view.measure(
            LayoutConstraints::default().with_exact_width(200.0),
            &mut ctx,
        );
        assert!(frames.borrow().is_empty());
        assert_eq!(view.state.max_offset(), 0.0);
        assert_eq!(measured.height, 427.0);
        view.arrange(
            Rect {
                width: measured.width,
                height: measured.height,
                ..Rect::default()
            },
            &mut ctx,
        );
        assert_eq!(view.state.offset(), 228.0);
        assert_eq!(frames.borrow()[0].x, -224.0);
        let bar = view.scrollbar_geometry().expect("horizontal scrollbar");
        assert_eq!(bar.track_hit.y, bar.track.y - 6.0);
        assert_eq!(bar.track.x + bar.track.width, bar.thumb.x + bar.thumb.width);
        view.set_orientation(Axis::Vertical);
        assert_eq!(view.state.offset(), 0.0);
    }

    #[test]
    fn scroll_wheel_animation_accumulates_and_clamps() {
        let mut state = ScrollState::default();
        assert!(!state.wheel(1.0, 0.0, false, false));
        state.set_extents(100.0, 300.0);
        assert!(state.wheel(1.0, 0.0, false, false));
        assert_eq!(state.target_offset(), 56.0);
        assert_eq!(state.offset(), 0.0);
        assert!(state.tick(25.0));
        assert_eq!(state.offset(), 49.0);
        state.wheel(1.0, 0.0, false, false);
        assert_eq!(state.target_offset(), 112.0);
        state.tick(100.0);
        assert_eq!(state.offset(), 112.0);
        assert!(state.wheel(0.0, 400.0, true, false));
        assert_eq!(state.offset(), 200.0);
        assert!(!state.animating());
    }

    #[test]
    fn drag_thumb_and_reveal_use_the_clamped_content_extent() {
        let mut state = ScrollState::default();
        state.set_extents(100.0, 500.0);
        let mut bar = OverlayScrollbar::default();
        let geometry = bar
            .geometry(&state, Axis::Vertical, Point::default(), false, 1.0)
            .expect("scrollbar");
        bar.press_thumb(0.0, geometry, &state, true);
        assert!(bar.drag_thumb(geometry.travel, geometry, &mut state));
        assert_eq!(state.offset(), 400.0);
        bar.release_thumb(true);
        assert!(state.scroll_into_view(190.0, 150.0, 4.0));
        assert_eq!(state.offset(), 186.0);
        assert!(!state.scroll_into_view(201.0, 20.0, 4.0));
        state.request_scroll_into_view(295.0, 20.0, 4.0);
        state.set_extents(100.0, 500.0);
        assert_eq!(state.offset(), 219.0);
        state.stick_to_bottom = true;
        state.request_bottom();
        state.set_extents(100.0, 500.0);
        state.set_extents(100.0, 600.0);
        assert_eq!(state.offset(), 500.0);
    }

    #[test]
    fn track_and_thumb_rects_drag_hover_reduced_motion_and_continuous_scroll() {
        let viewport = Rect {
            x: 10.0,
            y: 20.0,
            width: 200.0,
            height: 100.0,
        };
        let mut bar = OverlayScrollbar::default();
        assert!(!bar.is_hovered() && !bar.is_dragging() && bar.expansion() == 0.0);
        bar.set_hovered(true, false);
        assert!(bar.is_hovered() && bar.animating());
        assert!(bar.tick(Style::ANIM_NORMAL as f32));
        assert_eq!(bar.expansion(), 1.0);
        bar.set_hovered(false, true);
        assert!(!bar.animating() && bar.expansion() == 0.0);

        let geom = bar
            .track_and_thumb_rects(viewport, 500.0, 100.0, Axis::Vertical, false, 1.0)
            .expect("vertical scrollbar rects");
        assert_eq!(geom.track.x + geom.track.width, viewport.x + viewport.width);
        assert_eq!(geom.track.y, viewport.y);
        assert!(geom.thumb.y > geom.track.y);

        bar.press_thumb_at(geom.thumb.y + 4.0, 100.0, geom, false);
        assert!(bar.is_dragging());
        let dragged = bar
            .drag_thumb_to(geom.thumb.y + 4.0 + geom.travel * 0.5, 400.0, geom)
            .expect("dragged offset");
        assert!((dragged - 300.0).abs() < 0.01);
        bar.release_thumb(false);
        assert!(!bar.is_dragging());

        let jumped = OverlayScrollbar::offset_for_track_press(
            geom.track.y + geom.track.height,
            geom,
            400.0,
            Axis::Vertical,
        )
        .expect("track press jump");
        assert_eq!(jumped, 400.0);

        let horiz = bar
            .track_and_thumb_rects(viewport, 600.0, 0.0, Axis::Horizontal, false, 1.0)
            .expect("horizontal scrollbar rects");
        assert_eq!(
            horiz.track.y + horiz.track.height,
            viewport.y + viewport.height
        );

        let delta = continuous_scroll_delta(1.0, 13.5, true, 56.0);
        assert_eq!(delta, 13.5);
        let shifted = apply_scroll_deltas_2d(
            Point { x: 10.0, y: 20.0 },
            Point { x: 400.0, y: 400.0 },
            Point { x: delta, y: -5.0 },
        );
        assert_eq!(shifted, Point { x: 23.5, y: 15.0 });
    }
}
