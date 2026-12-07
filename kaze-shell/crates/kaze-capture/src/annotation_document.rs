use std::collections::VecDeque;

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum AnnotationTool {
    Move,
    #[default]
    Brush,
    Highlighter,
    Line,
    Arrow,
    Rectangle,
    Circle,
    Text,
    Numbering,
    Blur,
    Eraser,
    Crop,
    Pixelate,
    Redact,
}

impl AnnotationTool {
    pub const ALL: [Self; 14] = [
        Self::Move,
        Self::Brush,
        Self::Highlighter,
        Self::Line,
        Self::Arrow,
        Self::Rectangle,
        Self::Circle,
        Self::Text,
        Self::Numbering,
        Self::Blur,
        Self::Eraser,
        Self::Crop,
        Self::Pixelate,
        Self::Redact,
    ];
    pub fn name(self) -> &'static str {
        use AnnotationTool::*;
        match self {
            Move => "move",
            Brush => "brush",
            Highlighter => "highlighter",
            Line => "line",
            Arrow => "arrow",
            Rectangle => "rectangle",
            Circle => "circle",
            Text => "text",
            Numbering => "numbering",
            Blur => "blur",
            Eraser => "eraser",
            Crop => "crop",
            Pixelate => "pixelate",
            Redact => "redact",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.name() == name)
    }
    pub fn is_shape(self) -> bool {
        matches!(
            self,
            Self::Line | Self::Arrow | Self::Rectangle | Self::Circle | Self::Blur
        )
    }
    pub fn uses_rect_drag(self) -> bool {
        matches!(
            self,
            Self::Rectangle | Self::Circle | Self::Redact | Self::Pixelate
        )
    }
    pub fn default_width(self) -> f64 {
        match self {
            Self::Highlighter | Self::Text => 24.0,
            Self::Eraser => 28.0,
            Self::Blur | Self::Numbering => 32.0,
            _ => 6.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnnotationPoint {
    pub x: f64,
    pub y: f64,
}
impl AnnotationPoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn distance(self, p: Self) -> f64 {
        (self.x - p.x).hypot(self.y - p.y)
    }
    pub fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnnotationColor(pub [u8; 4]);
impl Default for AnnotationColor {
    fn default() -> Self {
        Self([0, 0, 0, 255])
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Annotation {
    pub tool: AnnotationTool,
    pub width: f64,
    pub stroke: AnnotationColor,
    pub fill: AnnotationColor,
    pub points: Vec<AnnotationPoint>,
    pub text: String,
}

impl Annotation {
    pub fn new(tool: AnnotationTool, point: AnnotationPoint) -> Self {
        Self {
            tool,
            width: tool.default_width(),
            stroke: AnnotationColor::default(),
            fill: AnnotationColor([0; 4]),
            points: vec![point],
            text: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnnotationRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl AnnotationRect {
    pub fn from_points(a: AnnotationPoint, b: AnnotationPoint) -> Self {
        Self {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            width: (a.x - b.x).abs(),
            height: (a.y - b.y).abs(),
        }
    }
    pub fn right(self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }
    pub fn contains(self, p: AnnotationPoint) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }
    pub fn inflate(self, margin: f64) -> Self {
        Self {
            x: self.x - margin,
            y: self.y - margin,
            width: self.width + 2.0 * margin,
            height: self.height + 2.0 * margin,
        }
    }
    pub fn union(self, other: Self) -> Self {
        Self::from_points(
            AnnotationPoint::new(self.x.min(other.x), self.y.min(other.y)),
            AnnotationPoint::new(
                self.right().max(other.right()),
                self.bottom().max(other.bottom()),
            ),
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct State {
    annotations: Vec<Annotation>,
    crop: Option<AnnotationRect>,
}

#[derive(Clone, Debug, Default)]
pub struct AnnotationDocument {
    state: State,
    undo: VecDeque<State>,
    redo: Vec<State>,
    interaction: Option<State>,
    generation: u64,
}

impl AnnotationDocument {
    pub const HISTORY_LIMIT: usize = 50;
    pub fn annotations(&self) -> &[Annotation] {
        &self.state.annotations
    }
    pub fn crop(&self) -> Option<AnnotationRect> {
        self.state.crop
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
    fn checkpoint(&mut self) {
        if self.interaction.is_none() {
            self.save_history(self.state.clone());
        }
        self.changed();
    }
    fn save_history(&mut self, state: State) {
        if self.undo.len() >= Self::HISTORY_LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back(state);
        self.redo.clear();
    }
    pub fn begin_interaction(&mut self) {
        if self.interaction.is_none() {
            self.interaction = Some(self.state.clone());
        }
    }
    pub fn end_interaction(&mut self) {
        if let Some(old) = self.interaction.take().filter(|old| *old != self.state) {
            self.save_history(old);
        }
    }
    pub fn discard_interaction(&mut self) {
        if let Some(old) = self.interaction.take() {
            self.state = old;
            self.changed();
        }
    }
    pub fn set_crop(&mut self, crop: Option<AnnotationRect>) {
        if self.state.crop != crop {
            self.checkpoint();
            self.state.crop = crop;
        }
    }
    pub fn push(&mut self, annotation: Annotation) -> usize {
        self.checkpoint();
        let index = self.state.annotations.len();
        self.state.annotations.push(annotation);
        self.renumber();
        index
    }
    pub fn edit(&mut self, index: usize, f: impl FnOnce(&mut Annotation)) -> bool {
        if index >= self.state.annotations.len() {
            return false;
        }
        self.checkpoint();
        f(&mut self.state.annotations[index]);
        self.renumber();
        true
    }
    pub fn erase(&mut self, index: usize) -> bool {
        if index >= self.state.annotations.len() {
            return false;
        }
        self.checkpoint();
        self.state.annotations.remove(index);
        self.renumber();
        true
    }
    pub fn erase_along(
        &mut self,
        from: AnnotationPoint,
        to: AnnotationPoint,
        radius: f64,
    ) -> usize {
        let len = self.state.annotations.len();
        let hit = |a: &Annotation| annotation_intersects_segment(a, from, to, radius);
        if !self.state.annotations.iter().any(hit) {
            return 0;
        }
        self.checkpoint();
        self.state.annotations.retain(|a| !hit(a));
        self.renumber();
        len - self.state.annotations.len()
    }
    pub fn hit_test(&self, p: AnnotationPoint, tolerance: f64) -> Option<usize> {
        self.state
            .annotations
            .iter()
            .rposition(|a| annotation_intersects_segment(a, p, p, tolerance))
    }
    pub fn offset(&mut self, index: usize, dx: f64, dy: f64) -> bool {
        self.edit(index, |a| {
            for p in &mut a.points {
                p.x += dx;
                p.y += dy;
            }
        })
    }
    pub fn undo(&mut self) -> bool {
        self.end_interaction();
        if let Some(old) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.state, old));
            self.changed();
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self) -> bool {
        self.end_interaction();
        if let Some(new) = self.redo.pop() {
            self.undo.push_back(std::mem::replace(&mut self.state, new));
            self.changed();
            true
        } else {
            false
        }
    }
    pub fn clear(&mut self) {
        if self.state != State::default() {
            self.checkpoint();
            self.state = State::default();
        }
    }
    fn renumber(&mut self) {
        for (i, a) in self
            .state
            .annotations
            .iter_mut()
            .filter(|a| a.tool == AnnotationTool::Numbering)
            .enumerate()
        {
            a.text = (i + 1).to_string();
        }
    }
}

pub fn point_segment_distance(p: AnnotationPoint, a: AnnotationPoint, b: AnnotationPoint) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(AnnotationPoint::new(a.x + t * dx, a.y + t * dy))
}

fn cross(a: AnnotationPoint, b: AnnotationPoint, p: AnnotationPoint) -> f64 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}
fn segment_distance(
    a: AnnotationPoint,
    b: AnnotationPoint,
    c: AnnotationPoint,
    d: AnnotationPoint,
) -> f64 {
    if cross(a, b, c) * cross(a, b, d) < 0.0 && cross(c, d, a) * cross(c, d, b) < 0.0 {
        return 0.0;
    }
    point_segment_distance(a, c, d)
        .min(point_segment_distance(b, c, d))
        .min(point_segment_distance(c, a, b))
        .min(point_segment_distance(d, a, b))
}

pub fn arrow_head(
    start: AnnotationPoint,
    end: AnnotationPoint,
    width: f64,
) -> [AnnotationPoint; 2] {
    let angle = (end.y - start.y).atan2(end.x - start.x);
    let len = (width * 4.0).max(12.0).min(start.distance(end) * 0.8);
    [-0.48_f64, 0.48].map(|theta| {
        AnnotationPoint::new(
            end.x - (angle + theta).cos() * len,
            end.y - (angle + theta).sin() * len,
        )
    })
}

pub fn annotation_bounds(a: &Annotation) -> AnnotationRect {
    let Some(&start) = a.points.first() else {
        return AnnotationRect::default();
    };
    if a.tool == AnnotationTool::Text {
        return crate::annotation_raster::measure_text(a);
    }
    let mut rect = a
        .points
        .iter()
        .fold(AnnotationRect::from_points(start, start), |r, &p| {
            r.union(AnnotationRect::from_points(p, p))
        });
    if let Some(&end) = a.points.last().filter(|_| a.tool == AnnotationTool::Arrow) {
        for p in arrow_head(start, end, a.width) {
            rect = rect.union(AnnotationRect::from_points(p, p));
        }
    }
    rect.inflate(a.width.max(0.0) / 2.0)
}

pub fn annotation_intersects_segment(
    annotation: &Annotation,
    a: AnnotationPoint,
    b: AnnotationPoint,
    radius: f64,
) -> bool {
    use AnnotationTool::*;
    let Some(&start) = annotation.points.first() else {
        return false;
    };
    let end = annotation.points.last().copied().unwrap_or(start);
    let reach = radius.max(0.0) + annotation.width.max(0.0) / 2.0;
    let hit = |c, d| segment_distance(a, b, c, d) <= reach;
    let rect = AnnotationRect::from_points(start, end);
    let corners = |r: AnnotationRect| {
        [
            AnnotationPoint::new(r.x, r.y),
            AnnotationPoint::new(r.right(), r.y),
            AnnotationPoint::new(r.right(), r.bottom()),
            AnnotationPoint::new(r.x, r.bottom()),
        ]
    };
    match annotation.tool {
        Text | Redact | Pixelate | Rectangle | Circle => {
            let rect = if annotation.tool == Text {
                crate::annotation_raster::measure_text(annotation)
            } else {
                rect
            };
            let filled =
                matches!(annotation.tool, Text | Redact | Pixelate) || annotation.fill.0[3] > 0;
            if annotation.tool == Circle && rect.width > 0.0 && rect.height > 0.0 {
                let cx = rect.x + rect.width / 2.0;
                let cy = rect.y + rect.height / 2.0;
                let p = |i: f64| {
                    let angle = i * std::f64::consts::TAU / 64.0;
                    AnnotationPoint::new(
                        cx + rect.width / 2.0 * angle.cos(),
                        cy + rect.height / 2.0 * angle.sin(),
                    )
                };
                let inside = |p: AnnotationPoint| {
                    ((p.x - cx) / (rect.width / 2.0)).hypot((p.y - cy) / (rect.height / 2.0)) <= 1.0
                };
                (filled && (inside(a) || inside(b)))
                    || (0..64).any(|i| hit(p(f64::from(i)), p(f64::from(i + 1))))
            } else {
                let corners = corners(rect);
                (filled && (rect.contains(a) || rect.contains(b)))
                    || (0..4).any(|i| hit(corners[i], corners[(i + 1) % 4]))
            }
        }
        Numbering => hit(start, start),
        Arrow => {
            hit(start, end)
                || arrow_head(start, end, annotation.width)
                    .into_iter()
                    .any(|p| hit(end, p))
        }
        _ => {
            annotation.points.windows(2).any(|p| hit(p[0], p[1]))
                || (annotation.points.len() == 1 && hit(start, start))
        }
    }
}

pub fn snap_angle_45(start: AnnotationPoint, end: AnnotationPoint) -> AnnotationPoint {
    let step = std::f64::consts::FRAC_PI_4;
    let angle = (((end.y - start.y).atan2(end.x - start.x)) / step).round() * step;
    let len = start.distance(end);
    AnnotationPoint::new(start.x + angle.cos() * len, start.y + angle.sin() * len)
}

pub fn snap_square(start: AnnotationPoint, end: AnnotationPoint) -> AnnotationPoint {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = dx.abs().max(dy.abs());
    AnnotationPoint::new(start.x + len.copysign(dx), start.y + len.copysign(dy))
}

pub fn can_simplify_point(
    anchor: AnnotationPoint,
    candidate: AnnotationPoint,
    next: AnnotationPoint,
    tolerance: f64,
) -> bool {
    let dot = (candidate.x - anchor.x) * (next.x - candidate.x)
        + (candidate.y - anchor.y) * (next.y - candidate.y);
    dot >= 0.0 && point_segment_distance(candidate, anchor, next) < tolerance
}
