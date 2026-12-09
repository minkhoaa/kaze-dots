use std::collections::HashMap;

use crate::core::styles::{
    ColorF, ImageStyle, Mat3, PipelineBlend, RectStyle, RingStyle, SpinnerStyle,
};
use crate::core::{Rect, Texture};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NodeId(pub u64);

pub struct Invalidation;

impl Invalidation {
    pub const LAYOUT: u8 = 1;
    pub const PAINT: u8 = 2;
    pub const TRANSFORM: u8 = 4;
    pub const ALL: u8 = 7;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextWrap {
    None,
    Word,
    WordOrGlyph,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextBaselineMode {
    CapCentered,
    FixedHeight,
    Pictographic,
    Multiline,
}

#[derive(Clone, Debug)]
pub struct TextPayload {
    pub text: String,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub color: ColorF,
    pub align: TextAlign,
    pub wrap: TextWrap,
    pub max_lines: u32,
    pub ellipsis: bool,
    pub baseline_mode: TextBaselineMode,
    pub single_pua_ink_center: bool,
}

#[derive(Clone, Debug)]
pub struct GlyphPayload {
    pub name: String,
    pub size: f32,
    pub color: ColorF,
}

#[derive(Clone, Debug)]
pub struct ImagePayload {
    pub texture: Texture,
    pub style: ImageStyle,
}

#[derive(Clone, Debug)]
pub enum NodeKind {
    Group,
    Rect(RectStyle),
    Text(TextPayload),
    Glyph(GlyphPayload),
    Image(ImagePayload),
    Ring(RingStyle),
    Spinner(SpinnerStyle),
    Custom(Vec<PaintOp>),
}

#[derive(Clone, Debug)]
pub struct NodeState {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub rect: Rect,
    pub visible: bool,
    pub opacity: f32,
    pub clip_children: bool,
    pub clip_radius: f32,
    pub z_order: i32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_rad: f32,
    pub hit_id: Option<String>,
    pub hit_circle: bool,
    pub dirty: u8,
    pub kind: NodeKind,
}

#[derive(Clone, Debug)]
pub enum PaintOp {
    PushClip {
        rect: Rect,
        radius: f32,
    },
    PopClip,
    PushOpacity(f32),
    PopOpacity,
    SetBlend(PipelineBlend),
    Rect {
        rect: Rect,
        style: RectStyle,
        transform: Mat3,
    },
    Text {
        rect: Rect,
        payload: TextPayload,
        transform: Mat3,
    },
    Glyph {
        rect: Rect,
        payload: GlyphPayload,
        transform: Mat3,
    },
    Image {
        rect: Rect,
        texture: Texture,
        style: ImageStyle,
        transform: Mat3,
    },
    Ring {
        rect: Rect,
        style: RingStyle,
        transform: Mat3,
    },
    Spinner {
        rect: Rect,
        style: SpinnerStyle,
        transform: Mat3,
    },
    BlurRegion {
        rect: Rect,
        radius: f32,
    },
}

impl PaintOp {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Self::PushClip { rect, .. } | Self::BlurRegion { rect, .. } => {
                rect.x += dx;
                rect.y += dy;
            }
            Self::Rect {
                rect, transform, ..
            }
            | Self::Text {
                rect, transform, ..
            }
            | Self::Glyph {
                rect, transform, ..
            }
            | Self::Image {
                rect, transform, ..
            }
            | Self::Ring {
                rect, transform, ..
            }
            | Self::Spinner {
                rect, transform, ..
            } => {
                if *transform == Mat3::identity() {
                    rect.x += dx;
                    rect.y += dy;
                } else {
                    *transform = Mat3::translate(dx, dy).mul(*transform);
                }
            }
            Self::PopClip | Self::PushOpacity(_) | Self::PopOpacity | Self::SetBlend(_) => {}
        }
    }
}

pub fn translate_paint_ops(ops: &mut [PaintOp], dx: f32, dy: f32) {
    if !dx.is_finite() || !dy.is_finite() || (dx.abs() <= 0.001 && dy.abs() <= 0.001) {
        return;
    }
    for op in ops {
        op.translate(dx, dy);
    }
}

#[derive(Clone, Debug)]
pub struct PaintScene {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub ops: Vec<PaintOp>,
}

#[derive(Clone, Debug, Default)]
pub struct SceneGraph {
    nodes: HashMap<NodeId, NodeState>,
    roots: Vec<NodeId>,
    next_id: u64,
}

impl SceneGraph {
    pub fn create_node(&mut self, kind: NodeKind) -> NodeId {
        self.next_id = self.next_id.saturating_add(1).max(1);
        let id = NodeId(self.next_id);
        self.nodes.insert(
            id,
            NodeState {
                id,
                parent: None,
                children: Vec::new(),
                rect: Rect::default(),
                visible: true,
                opacity: 1.0,
                clip_children: false,
                clip_radius: 0.0,
                z_order: 0,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation_rad: 0.0,
                hit_id: None,
                hit_circle: false,
                dirty: Invalidation::ALL,
                kind,
            },
        );
        self.roots.push(id);
        id
    }

    pub fn remove_node(&mut self, id: NodeId) -> bool {
        if !self.nodes.contains_key(&id) {
            return false;
        }
        self.detach(id);
        let mut pending = vec![id];
        while let Some(current) = pending.pop() {
            if let Some(node) = self.nodes.remove(&current) {
                pending.extend(node.children);
            }
        }
        true
    }

    fn detach(&mut self, id: NodeId) {
        if let Some(parent) = self.nodes.get(&id).and_then(|node| node.parent) {
            if let Some(parent_node) = self.nodes.get_mut(&parent) {
                parent_node.children.retain(|child| *child != id);
                parent_node.dirty |= Invalidation::LAYOUT | Invalidation::PAINT;
            }
        }
        self.roots.retain(|root| *root != id);
    }

    pub fn append_child(&mut self, parent: NodeId, child: NodeId) -> bool {
        if parent == child || !self.nodes.contains_key(&parent) || !self.nodes.contains_key(&child)
        {
            return false;
        }
        let mut ancestor = Some(parent);
        while let Some(id) = ancestor {
            if id == child {
                return false;
            }
            ancestor = self.nodes.get(&id).and_then(|node| node.parent);
        }
        self.detach(child);
        if let Some(parent_node) = self.nodes.get_mut(&parent) {
            parent_node.children.push(child);
            parent_node.dirty |= Invalidation::LAYOUT | Invalidation::PAINT;
        }
        if let Some(child_node) = self.nodes.get_mut(&child) {
            child_node.parent = Some(parent);
        }
        true
    }

    pub fn clear_children(&mut self, parent: NodeId) {
        let children = match self.nodes.get_mut(&parent) {
            Some(node) => {
                node.dirty |= Invalidation::LAYOUT | Invalidation::PAINT;
                std::mem::take(&mut node.children)
            }
            None => return,
        };
        for child in children {
            if let Some(node) = self.nodes.get_mut(&child) {
                node.parent = None;
            }
            self.roots.push(child);
        }
    }

    pub fn set_rect(&mut self, id: NodeId, rect: Rect) {
        if let Some(node) = self.nodes.get_mut(&id) {
            if node.rect != rect {
                node.rect = rect;
                node.dirty |= Invalidation::LAYOUT | Invalidation::PAINT | Invalidation::TRANSFORM;
            }
        }
    }

    pub fn set_visible(&mut self, id: NodeId, visible: bool) {
        if let Some(node) = self.nodes.get_mut(&id) {
            if node.visible != visible {
                node.visible = visible;
                node.dirty |= Invalidation::ALL;
            }
        }
    }

    pub fn set_opacity(&mut self, id: NodeId, opacity: f32) {
        if let Some(node) = self.nodes.get_mut(&id) {
            let value = if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                0.0
            };
            if node.opacity != value {
                node.opacity = value;
                node.dirty |= Invalidation::PAINT;
            }
        }
    }

    pub fn set_z_order(&mut self, id: NodeId, z_order: i32) {
        if let Some(node) = self.nodes.get_mut(&id) {
            if node.z_order != z_order {
                node.z_order = z_order;
                node.dirty |= Invalidation::PAINT;
            }
        }
    }

    pub fn set_transform(&mut self, id: NodeId, scale_x: f32, scale_y: f32, rotation_rad: f32) {
        if let Some(node) = self.nodes.get_mut(&id) {
            if node.scale_x != scale_x
                || node.scale_y != scale_y
                || node.rotation_rad != rotation_rad
            {
                node.scale_x = scale_x;
                node.scale_y = scale_y;
                node.rotation_rad = rotation_rad;
                node.dirty |= Invalidation::TRANSFORM | Invalidation::PAINT;
            }
        }
    }

    pub fn set_clip(&mut self, id: NodeId, clip_children: bool, clip_radius: f32) {
        if let Some(node) = self.nodes.get_mut(&id) {
            let radius = if clip_radius.is_finite() {
                clip_radius.max(0.0)
            } else {
                0.0
            };
            if node.clip_children != clip_children || node.clip_radius != radius {
                node.clip_children = clip_children;
                node.clip_radius = radius;
                node.dirty |= Invalidation::PAINT;
            }
        }
    }

    pub fn set_hit_id(&mut self, id: NodeId, hit_id: Option<String>, hit_circle: bool) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.hit_id = hit_id;
            node.hit_circle = hit_circle;
        }
    }

    pub fn node(&self, id: NodeId) -> Option<&NodeState> {
        self.nodes.get(&id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut NodeState> {
        self.nodes.get_mut(&id)
    }

    pub fn mark_dirty(&mut self, id: NodeId, flags: u8) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.dirty |= flags & Invalidation::ALL;
        }
    }

    pub fn has_dirty(&self) -> bool {
        self.nodes.values().any(|node| node.dirty != 0)
    }

    pub fn clear_dirty(&mut self) {
        for node in self.nodes.values_mut() {
            node.dirty = 0;
        }
    }

    pub fn flatten(&self, width: u32, height: u32, scale: f32) -> PaintScene {
        let mut scene = PaintScene {
            width,
            height,
            scale,
            ops: Vec::new(),
        };
        let mut roots = self.roots.clone();
        sort_ids(&mut roots, &self.nodes);
        for id in roots {
            self.flatten_node(id, identity(), &mut scene.ops);
        }
        scene
    }

    fn flatten_node(&self, id: NodeId, parent: Mat3, ops: &mut Vec<PaintOp>) {
        let node = match self.nodes.get(&id) {
            Some(node) if node.visible => node,
            _ => return,
        };
        let world = multiply(parent, local_transform(node));
        if !node.opacity.is_finite() || node.opacity <= 0.0 || try_inverse(world).is_none() {
            return;
        }
        if node.opacity < 1.0 {
            ops.push(PaintOp::PushOpacity(node.opacity));
        }
        if node.clip_children {
            ops.push(PaintOp::PushClip {
                rect: transformed_bounds(node.rect, world),
                radius: node.clip_radius,
            });
        }
        let local_rect = Rect::new(0.0, 0.0, node.rect.width, node.rect.height);
        match &node.kind {
            NodeKind::Group => {}
            NodeKind::Rect(style) => ops.push(PaintOp::Rect {
                rect: local_rect,
                style: *style,
                transform: world,
            }),
            NodeKind::Text(payload) => ops.push(PaintOp::Text {
                rect: local_rect,
                payload: payload.clone(),
                transform: world,
            }),
            NodeKind::Glyph(payload) => ops.push(PaintOp::Glyph {
                rect: local_rect,
                payload: payload.clone(),
                transform: world,
            }),
            NodeKind::Image(payload) => ops.push(PaintOp::Image {
                rect: local_rect,
                texture: payload.texture.clone(),
                style: payload.style,
                transform: world,
            }),
            NodeKind::Ring(style) => ops.push(PaintOp::Ring {
                rect: local_rect,
                style: *style,
                transform: world,
            }),
            NodeKind::Spinner(style) => ops.push(PaintOp::Spinner {
                rect: local_rect,
                style: *style,
                transform: world,
            }),
            NodeKind::Custom(custom) => ops.extend(custom.iter().cloned()),
        }
        let mut children = node.children.clone();
        sort_ids(&mut children, &self.nodes);
        for child in children {
            self.flatten_node(child, world, ops);
        }
        if node.clip_children {
            ops.push(PaintOp::PopClip);
        }
        if node.opacity < 1.0 {
            ops.push(PaintOp::PopOpacity);
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<(&str, NodeId)> {
        let mut ordered = Vec::new();
        let mut roots = self.roots.clone();
        sort_ids(&mut roots, &self.nodes);
        for id in roots {
            self.collect_paint_order(id, identity(), &mut ordered);
        }
        for (id, world, clips) in ordered.into_iter().rev() {
            let node = match self.nodes.get(&id) {
                Some(node) if node.visible => node,
                _ => continue,
            };
            if clips
                .iter()
                .any(|(rect, transform)| !inside_rect(*rect, *transform, x, y))
            {
                continue;
            }
            let hit_id = match node.hit_id.as_deref() {
                Some(hit_id) => hit_id,
                None => continue,
            };
            let Some(inv) = try_inverse(world) else {
                continue;
            };
            let point = transform_point(inv, x, y);
            let inside = if node.hit_circle {
                if !node.rect.width.is_finite()
                    || !node.rect.height.is_finite()
                    || node.rect.width <= 0.0
                    || node.rect.height <= 0.0
                {
                    false
                } else {
                    let dx = point.0 - node.rect.width * 0.5;
                    let dy = point.1 - node.rect.height * 0.5;
                    dx * dx + dy * dy <= (node.rect.width.min(node.rect.height) * 0.5).powi(2)
                }
            } else {
                point.0 >= 0.0
                    && point.0 < node.rect.width
                    && point.1 >= 0.0
                    && point.1 < node.rect.height
            };
            if inside {
                return Some((hit_id, id));
            }
        }
        None
    }

    #[allow(clippy::type_complexity)]
    fn collect_paint_order(
        &self,
        id: NodeId,
        parent: Mat3,
        result: &mut Vec<(NodeId, Mat3, Vec<(Rect, Mat3)>)>,
    ) {
        let node = match self.nodes.get(&id) {
            Some(node) if node.visible && node.opacity.is_finite() && node.opacity > 0.0 => node,
            _ => return,
        };
        let world = multiply(parent, local_transform(node));
        if try_inverse(world).is_none() {
            return;
        }
        let mut clips = self.ancestor_clips(id);
        if node.clip_children {
            clips.push((node.rect, world));
        }
        result.push((id, world, clips.clone()));
        let mut children = node.children.clone();
        sort_ids(&mut children, &self.nodes);
        for child in children {
            self.collect_paint_order(child, world, result);
        }
    }

    fn ancestor_clips(&self, id: NodeId) -> Vec<(Rect, Mat3)> {
        let mut chain = Vec::new();
        let mut current = self.nodes.get(&id).and_then(|node| node.parent);
        while let Some(parent) = current {
            chain.push(parent);
            current = self.nodes.get(&parent).and_then(|node| node.parent);
        }
        chain.reverse();
        let mut world = identity();
        let mut clips = Vec::new();
        for ancestor in chain {
            if let Some(node) = self.nodes.get(&ancestor) {
                world = multiply(world, local_transform(node));
                if node.clip_children {
                    clips.push((node.rect, world));
                }
            }
        }
        clips
    }
}

fn sort_ids(ids: &mut [NodeId], nodes: &HashMap<NodeId, NodeState>) {
    ids.sort_by_key(|id| nodes.get(id).map_or(0, |node| node.z_order));
}

fn identity() -> Mat3 {
    Mat3 {
        m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
    }
}

fn multiply(a: Mat3, b: Mat3) -> Mat3 {
    let mut m = [0.0; 9];
    for col in 0..3 {
        for row in 0..3 {
            m[col * 3 + row] = a.m[row] * b.m[col * 3]
                + a.m[3 + row] * b.m[col * 3 + 1]
                + a.m[6 + row] * b.m[col * 3 + 2];
        }
    }
    Mat3 { m }
}

fn local_transform(node: &NodeState) -> Mat3 {
    let cx = node.rect.width * 0.5;
    let cy = node.rect.height * 0.5;
    let (sin, cos) = node.rotation_rad.sin_cos();
    let translate = Mat3 {
        m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, node.rect.x, node.rect.y, 1.0],
    };
    let before = Mat3 {
        m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, cx, cy, 1.0],
    };
    let rotate = Mat3 {
        m: [cos, sin, 0.0, -sin, cos, 0.0, 0.0, 0.0, 1.0],
    };
    let scale = Mat3 {
        m: [
            node.scale_x,
            0.0,
            0.0,
            0.0,
            node.scale_y,
            0.0,
            0.0,
            0.0,
            1.0,
        ],
    };
    let after = Mat3 {
        m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -cx, -cy, 1.0],
    };
    multiply(
        multiply(multiply(multiply(translate, before), rotate), scale),
        after,
    )
}

fn try_inverse(matrix: Mat3) -> Option<Mat3> {
    matrix.inverse()
}

fn transform_point(matrix: Mat3, x: f32, y: f32) -> (f32, f32) {
    (
        matrix.m[0] * x + matrix.m[3] * y + matrix.m[6],
        matrix.m[1] * x + matrix.m[4] * y + matrix.m[7],
    )
}

fn inside_rect(rect: Rect, transform: Mat3, x: f32, y: f32) -> bool {
    let Some(inv) = try_inverse(transform) else {
        return false;
    };
    let point = transform_point(inv, x, y);
    point.0 >= 0.0 && point.0 < rect.width && point.1 >= 0.0 && point.1 < rect.height
}

fn transformed_bounds(rect: Rect, transform: Mat3) -> Rect {
    let corners = [
        transform_point(transform, 0.0, 0.0),
        transform_point(transform, rect.width, 0.0),
        transform_point(transform, rect.width, rect.height),
        transform_point(transform, 0.0, rect.height),
    ];
    let mut min_x = corners[0].0;
    let mut max_x = min_x;
    let mut min_y = corners[0].1;
    let mut max_y = min_y;
    for point in corners.iter().skip(1) {
        min_x = min_x.min(point.0);
        max_x = max_x.max(point.0);
        min_y = min_y.min(point.1);
        max_y = max_y.max(point.1);
    }
    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph_with_two_hits() -> (SceneGraph, NodeId, NodeId) {
        let mut graph = SceneGraph::default();
        let first = graph.create_node(NodeKind::Group);
        let second = graph.create_node(NodeKind::Group);
        graph.set_rect(first, Rect::new(0.0, 0.0, 20.0, 20.0));
        graph.set_rect(second, Rect::new(0.0, 0.0, 20.0, 20.0));
        graph.set_hit_id(first, Some(String::from("first")), false);
        graph.set_hit_id(second, Some(String::from("second")), false);
        (graph, first, second)
    }

    #[test]
    fn hit_test_uses_highest_stable_z_order() {
        let (mut graph, first, second) = graph_with_two_hits();
        graph.set_z_order(first, 3);
        graph.set_z_order(second, 7);
        assert_eq!(graph.hit_test(5.0, 5.0).map(|hit| hit.1), Some(second));
        graph.set_z_order(first, 7);
        assert_eq!(graph.hit_test(5.0, 5.0).map(|hit| hit.1), Some(second));
    }

    #[test]
    fn clipped_ancestor_excludes_overflowing_child() {
        let mut graph = SceneGraph::default();
        let parent = graph.create_node(NodeKind::Group);
        let child = graph.create_node(NodeKind::Group);
        graph.set_rect(parent, Rect::new(0.0, 0.0, 10.0, 10.0));
        graph.set_rect(child, Rect::new(8.0, 0.0, 10.0, 10.0));
        graph.set_hit_id(child, Some(String::from("child")), false);
        graph.set_clip(parent, true, 0.0);
        assert!(graph.append_child(parent, child));
        assert!(graph.hit_test(12.0, 5.0).is_none());
        assert_eq!(graph.hit_test(9.0, 5.0).map(|hit| hit.1), Some(child));
    }

    #[test]
    fn hit_test_inverts_center_pivot_transform() {
        let mut graph = SceneGraph::default();
        let id = graph.create_node(NodeKind::Group);
        graph.set_rect(id, Rect::new(20.0, 30.0, 20.0, 10.0));
        graph.set_transform(id, 2.0, 1.0, 0.0);
        graph.set_hit_id(id, Some(String::from("target")), false);
        assert_eq!(graph.hit_test(20.0, 30.0).map(|hit| hit.1), Some(id));
        assert!(graph.hit_test(0.0, 0.0).is_none());
    }

    #[test]
    fn flatten_orders_siblings_by_stable_z_order() {
        let mut graph = SceneGraph::default();
        let low = graph.create_node(NodeKind::Group);
        let high = graph.create_node(NodeKind::Group);
        let mid = graph.create_node(NodeKind::Group);
        graph.set_z_order(high, 8);
        graph.set_z_order(mid, 4);
        graph.set_clip(low, true, 1.0);
        graph.set_clip(high, true, 3.0);
        graph.set_clip(mid, true, 2.0);
        let scene = graph.flatten(100, 50, 1.0);
        let radii: Vec<_> = scene
            .ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::PushClip { radius, .. } => Some(*radius),
                _ => None,
            })
            .collect();
        assert_eq!(radii, vec![1.0, 2.0, 3.0]);
        let hit_order: Vec<_> = graph.roots.to_vec();
        assert_eq!(hit_order, vec![low, high, mid]);
    }

    #[test]
    fn singular_transform_never_matches_hit_test_or_clip() {
        let mut graph = SceneGraph::default();
        let collapsed = graph.create_node(NodeKind::Group);
        graph.set_rect(collapsed, Rect::new(0.0, 0.0, 50.0, 50.0));
        graph.set_transform(collapsed, 0.0, 1.0, 0.0);
        graph.set_hit_id(collapsed, Some(String::from("collapsed")), false);
        assert!(graph.hit_test(10.0, 10.0).is_none());

        let clip_parent = graph.create_node(NodeKind::Group);
        let child = graph.create_node(NodeKind::Group);
        graph.set_rect(clip_parent, Rect::new(0.0, 0.0, 50.0, 50.0));
        graph.set_transform(clip_parent, 1.0, 0.0, 0.0);
        graph.set_clip(clip_parent, true, 0.0);
        graph.set_rect(child, Rect::new(0.0, 0.0, 50.0, 50.0));
        graph.set_hit_id(child, Some(String::from("child")), false);
        assert!(graph.append_child(clip_parent, child));
        assert!(graph.hit_test(10.0, 10.0).is_none());
    }

    #[test]
    fn non_finite_opacity_and_negative_clip_radius_are_sanitized() {
        let mut graph = SceneGraph::default();
        let id = graph.create_node(NodeKind::Group);
        graph.set_opacity(id, f32::NAN);
        assert_eq!(graph.node(id).map(|n| n.opacity), Some(0.0));
        graph.clear_dirty();
        graph.set_opacity(id, f32::NAN);
        assert_eq!(graph.node(id).map(|n| n.dirty), Some(0));

        graph.set_clip(id, true, -8.0);
        assert_eq!(graph.node(id).map(|n| n.clip_radius), Some(0.0));
        graph.clear_dirty();
        graph.set_clip(id, true, -8.0);
        assert_eq!(graph.node(id).map(|n| n.dirty), Some(0));
    }

    #[test]
    fn negative_hit_circle_nan_opacity_and_singular_subtree_are_excluded() {
        let mut graph = SceneGraph::default();
        let circle = graph.create_node(NodeKind::Group);
        graph.set_rect(circle, Rect::new(0.0, 0.0, -20.0, -20.0));
        graph.set_hit_id(circle, Some(String::from("neg-circle")), true);
        assert!(graph.hit_test(-10.0, -10.0).is_none());

        let collapsed = graph.create_node(NodeKind::Text(TextPayload {
            text: "Collapsed".to_owned(),
            font_family: String::new(),
            font_size: 14.0,
            font_weight: 400,
            italic: false,
            color: ColorF::white(),
            align: TextAlign::Start,
            wrap: TextWrap::None,
            max_lines: 1,
            ellipsis: false,
            baseline_mode: TextBaselineMode::CapCentered,
            single_pua_ink_center: false,
        }));
        graph.set_rect(collapsed, Rect::new(0.0, 0.0, 80.0, 24.0));
        graph.set_transform(collapsed, 0.0, 1.0, 0.0);

        let nan_node = graph.create_node(NodeKind::Rect(RectStyle::default()));
        graph.set_rect(nan_node, Rect::new(0.0, 0.0, 40.0, 40.0));
        if let Some(node) = graph.node_mut(nan_node) {
            node.opacity = f32::NAN;
        }
        let paint = graph.flatten(100, 100, 1.0);
        assert!(paint.ops.is_empty());

        let overflow = graph.create_node(NodeKind::Rect(RectStyle::default()));
        graph.set_rect(overflow, Rect::new(1.0e38, 0.0, 20.0, 20.0));
        graph.set_transform(overflow, 1.0e-2, 1.0e-2, 0.0);
        graph.set_hit_id(overflow, Some(String::from("overflow")), false);
        assert!(graph.hit_test(1.0e38, 10.0).is_none());
        assert!(graph.flatten(100, 100, 1.0).ops.is_empty());

        let mut ops = vec![PaintOp::Rect {
            rect: Rect::new(5.0, 6.0, 10.0, 10.0),
            style: RectStyle::default(),
            transform: Mat3::identity(),
        }];
        translate_paint_ops(&mut ops, f32::NAN, f32::INFINITY);
        match &ops[0] {
            PaintOp::Rect { rect, .. } => assert_eq!(*rect, Rect::new(5.0, 6.0, 10.0, 10.0)),
            _ => panic!("expected rect op"),
        }
    }
}
