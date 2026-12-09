use crate::{
    annotation_document::{
        can_simplify_point, snap_angle_45, snap_square, Annotation, AnnotationColor,
        AnnotationDocument, AnnotationPoint as Point, AnnotationRect as Rect, AnnotationTool,
    },
    annotation_raster::{compose_export, TextRasterizer},
    annotation_view::{fit_canvas, ViewTransform},
    screenshot_backdrop::ScreenshotBackdropSettings,
    screenshot_image::ScreenshotImage,
    CaptureError, Result, ScreencopyImage,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationMode {
    Live,
    Frozen,
    Image,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationExport {
    Copy,
    Save,
    Done,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotationFillMode {
    #[default]
    Off,
    Semi,
    Opaque,
}

impl AnnotationFillMode {
    pub fn cycle(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::Off, true) | (Self::Opaque, false) => Self::Semi,
            (Self::Semi, true) | (Self::Off, false) => Self::Opaque,
            _ => Self::Off,
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct AnnotationToolState {
    pub tool: AnnotationTool,
    pub colors: BTreeMap<AnnotationTool, AnnotationColor>,
    pub widths: BTreeMap<AnnotationTool, f64>,
    pub fill: AnnotationFillMode,
    pub toolbar_positions: BTreeMap<String, Point>,
}

impl Default for AnnotationToolState {
    fn default() -> Self {
        Self {
            tool: AnnotationTool::Brush,
            colors: AnnotationTool::ALL
                .into_iter()
                .map(|tool| {
                    (
                        tool,
                        if tool == AnnotationTool::Highlighter {
                            AnnotationColor([255, 232, 51, 255])
                        } else {
                            AnnotationColor([245, 51, 71, 255])
                        },
                    )
                })
                .collect(),
            widths: AnnotationTool::ALL
                .into_iter()
                .map(|tool| (tool, tool.default_width()))
                .collect(),
            fill: AnnotationFillMode::Off,
            toolbar_positions: BTreeMap::new(),
        }
    }
}

impl AnnotationToolState {
    pub fn width(&self) -> f64 {
        self.widths
            .get(&self.tool)
            .copied()
            .filter(|w| w.is_finite())
            .unwrap_or_else(|| self.tool.default_width())
    }
    pub fn set_width(&mut self, width: f64) {
        if width.is_finite() {
            let bounds = if self.tool == AnnotationTool::Text {
                (8.0, 200.0)
            } else {
                (1.0, 100.0)
            };
            self.widths
                .insert(self.tool, width.clamp(bounds.0, bounds.1));
        }
    }
    fn annotation(&self, p: Point) -> Annotation {
        let mut a = Annotation::new(self.tool, p);
        a.width = self.width();
        a.stroke = self.colors.get(&self.tool).copied().unwrap_or_default();
        a.fill = a.stroke;
        a.fill.0[3] = match self.fill {
            AnnotationFillMode::Off => 0,
            AnnotationFillMode::Semi => 77,
            AnnotationFillMode::Opaque => 255,
        };
        a
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    Draw(usize),
    Move(usize),
    Text(usize),
    Erase,
    Crop(Point),
    Pan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationCaptureAction {
    Freeze,
    Region,
    Window,
}

pub trait AnnotationPresentation {
    fn update(&mut self, editor: &AnnotationOverlay);
}

pub struct AnnotationOverlay {
    pub mode: AnnotationMode,
    pub document: AnnotationDocument,
    pub tools: AnnotationToolState,
    pub view: ViewTransform,
    pub backdrop: ScreenshotBackdropSettings,
    background: Option<ScreenshotImage>,
    viewport: Rect,
    logical: (f64, f64),
    fitted: Rect,
    gesture: Option<Gesture>,
    last_canvas: Point,
    last_surface: Point,
    cursor_visible: bool,
    hidden: bool,
}

impl AnnotationOverlay {
    pub fn new(
        mode: AnnotationMode,
        logical: (f64, f64),
        background: Option<ScreenshotImage>,
        viewport: Rect,
    ) -> Self {
        let mut overlay = Self {
            mode,
            document: AnnotationDocument::default(),
            tools: AnnotationToolState::default(),
            view: ViewTransform::default(),
            backdrop: ScreenshotBackdropSettings::default(),
            background,
            viewport,
            logical,
            fitted: Rect::default(),
            gesture: None,
            last_canvas: Point::default(),
            last_surface: Point::default(),
            cursor_visible: false,
            hidden: false,
        };
        overlay.cursor_visible = overlay
            .background
            .as_ref()
            .is_some_and(|bg| bg.cursor_visible);
        overlay.resize(viewport);
        overlay
    }
    pub fn present(&self, p: &mut impl AnnotationPresentation) {
        if !self.hidden {
            p.update(self);
        }
    }
    pub fn background(&self) -> Option<&ScreencopyImage> {
        self.background
            .as_ref()
            .map(|im| im.with_cursor(self.cursor_visible))
    }
    pub fn resize(&mut self, viewport: Rect) {
        self.viewport = viewport;
        self.fitted = fit_canvas(self.logical, viewport, self.mode != AnnotationMode::Image);
        self.clamp_view();
    }
    pub fn display_rect(&self) -> Rect {
        self.view.rect(self.fitted)
    }
    fn clamp_view(&mut self) {
        self.view = self.view.clamp_pan(self.fitted, self.viewport);
    }
    pub fn zoom(&mut self, p: Point, factor: f64) {
        self.view = self.view.zoom_at(self.fitted, p, factor);
        self.clamp_view();
    }
    pub fn reset_view(&mut self) {
        self.view = ViewTransform::default();
    }
    pub fn toggle_cursor(&mut self) -> bool {
        if self
            .background
            .as_ref()
            .is_some_and(|im| im.alternative.is_some())
        {
            self.cursor_visible = !self.cursor_visible;
            true
        } else {
            false
        }
    }
    pub fn begin_capture(
        &mut self,
        action: AnnotationCaptureAction,
    ) -> Option<AnnotationCaptureAction> {
        if self.hidden
            || (action == AnnotationCaptureAction::Freeze && self.mode != AnnotationMode::Live)
        {
            return None;
        }
        self.finish();
        self.hidden = true;
        Some(action)
    }
    pub fn resume_capture(&mut self, frame: Option<ScreenshotImage>) {
        self.hidden = false;
        if let Some(frame) = frame {
            self.mode = AnnotationMode::Frozen;
            self.cursor_visible = frame.cursor_visible;
            self.background = Some(frame);
        }
    }
    fn point(&self, p: Point) -> Point {
        if !self.fitted.width.is_finite()
            || !self.fitted.height.is_finite()
            || self.fitted.width <= 0.0
            || self.fitted.height <= 0.0
        {
            return Point::new(0.0, 0.0);
        }
        let max_x = if self.logical.0.is_finite() {
            self.logical.0.max(0.0)
        } else {
            0.0
        };
        let max_y = if self.logical.1.is_finite() {
            self.logical.1.max(0.0)
        } else {
            0.0
        };
        let c = self.view.surface_to_canvas(self.fitted, p);
        let x = c.x * max_x / self.fitted.width;
        let y = c.y * max_y / self.fitted.height;
        Point::new(
            if x.is_finite() {
                x.clamp(0.0, max_x)
            } else {
                0.0
            },
            if y.is_finite() {
                y.clamp(0.0, max_y)
            } else {
                0.0
            },
        )
    }
    pub fn press(&mut self, surface: Point, pan: bool) {
        use AnnotationTool::*;
        if self.hidden || !surface.finite() || self.fitted.width <= 0.0 || self.fitted.height <= 0.0
        {
            return;
        }
        self.finish();
        if pan {
            self.last_surface = surface;
            self.gesture = Some(Gesture::Pan);
            return;
        }
        if !self.display_rect().contains(surface) {
            return;
        }
        let p = self.point(surface);
        self.last_canvas = p;
        self.document.begin_interaction();
        self.gesture = match self.tools.tool {
            Move => self.document.hit_test(p, 8.0).map(Gesture::Move),
            Eraser => {
                self.document.erase_along(p, p, self.tools.width() / 2.0);
                Some(Gesture::Erase)
            }
            Crop => Some(Gesture::Crop(p)),
            tool => {
                let id = self.document.push(self.tools.annotation(p));
                Some(if tool == Text {
                    Gesture::Text(id)
                } else {
                    Gesture::Draw(id)
                })
            }
        };
        if self.gesture.is_none() {
            self.document.discard_interaction();
        }
    }
    pub fn motion(&mut self, surface: Point, snap: bool) {
        if !surface.finite() {
            return;
        }
        let Some(gesture) = self.gesture else {
            return;
        };
        if gesture == Gesture::Pan {
            self.view.pan.x += surface.x - self.last_surface.x;
            self.view.pan.y += surface.y - self.last_surface.y;
            self.last_surface = surface;
            self.clamp_view();
            return;
        }
        let p = self.point(surface);
        let prev = self.last_canvas;
        match gesture {
            Gesture::Move(id) => {
                self.document.offset(id, p.x - prev.x, p.y - prev.y);
            }
            Gesture::Erase => {
                self.document.erase_along(prev, p, self.tools.width() / 2.0);
            }
            Gesture::Crop(start) => self.document.set_crop(Some(Rect::from_points(
                start,
                if snap { snap_square(start, p) } else { p },
            ))),
            Gesture::Draw(id) => {
                let max_x = if self.logical.0.is_finite() {
                    self.logical.0.max(0.0)
                } else {
                    0.0
                };
                let max_y = if self.logical.1.is_finite() {
                    self.logical.1.max(0.0)
                } else {
                    0.0
                };
                self.document.edit(id, |a| {
                    let Some(&start) = a.points.first() else {
                        return;
                    };
                    if a.tool.is_shape() || a.tool.uses_rect_drag() {
                        let p = if snap {
                            if matches!(a.tool, AnnotationTool::Line | AnnotationTool::Arrow) {
                                snap_angle_45(start, p)
                            } else {
                                snap_square(start, p)
                            }
                        } else {
                            p
                        };
                        a.points.truncate(1);
                        a.points
                            .push(Point::new(p.x.clamp(0.0, max_x), p.y.clamp(0.0, max_y)));
                    } else if a.tool != AnnotationTool::Numbering {
                        let n = a.points.len();
                        let last = a.points[n - 1];
                        if p.distance(last) >= 2.5 {
                            if n >= 2 && can_simplify_point(a.points[n - 2], last, p, 0.75) {
                                a.points[n - 1] = p;
                            } else {
                                a.points.push(p);
                            }
                        }
                    }
                });
            }
            Gesture::Text(_) | Gesture::Pan => {}
        }
        self.last_canvas = p;
    }
    pub fn release(&mut self) {
        if !matches!(self.gesture, Some(Gesture::Text(_))) {
            self.finish();
        }
    }
    pub fn insert_text(&mut self, input: &str) -> bool {
        if let Some(Gesture::Text(id)) = self.gesture {
            self.document.edit(id, |a| {
                a.text
                    .extend(input.chars().filter(|&c| !c.is_control() || c == '\n'))
            })
        } else {
            false
        }
    }
    pub fn backspace(&mut self) -> bool {
        if let Some(Gesture::Text(id)) = self.gesture {
            self.document.edit(id, |a| {
                a.text.pop();
            })
        } else {
            false
        }
    }
    pub fn finish(&mut self) {
        if let Some(g) = self.gesture.take() {
            if matches!(g,Gesture::Text(id) if self.document.annotations().get(id).is_some_and(|a|a.text.trim().is_empty()))
            {
                self.document.discard_interaction();
                return;
            }
            if matches!(g, Gesture::Crop(_))
                && self
                    .document
                    .crop()
                    .is_some_and(|r| r.width < 1.0 || r.height < 1.0)
            {
                self.document.discard_interaction();
                return;
            }
            self.document.end_interaction();
        }
    }
    pub fn has_active_gesture(&self) -> bool {
        self.gesture.is_some()
    }
    pub fn is_editing_text(&self) -> bool {
        matches!(self.gesture, Some(Gesture::Text(_)))
    }
    pub fn cancel_gesture(&mut self) {
        if self.gesture.take().is_some() {
            self.document.discard_interaction();
        }
    }
    pub fn export(&mut self, text: &impl TextRasterizer) -> Result<ScreencopyImage> {
        self.finish();
        if self.mode == AnnotationMode::Live && self.background.is_none() {
            return Err(CaptureError::Unavailable);
        }
        compose_export(self.background(), self.logical, &self.document, text)
    }
    pub fn export_on(
        &mut self,
        background: &ScreencopyImage,
        text: &impl TextRasterizer,
    ) -> Result<ScreencopyImage> {
        self.finish();
        compose_export(Some(background), self.logical, &self.document, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesture_and_history_accessors_reflect_state() {
        let mut overlay = AnnotationOverlay::new(
            AnnotationMode::Frozen,
            (320.0, 240.0),
            None,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 320.0,
                height: 240.0,
            },
        );
        assert!(!overlay.has_active_gesture());
        assert!(!overlay.is_editing_text());
        assert!(!overlay.document.can_undo());
        assert!(!overlay.document.can_redo());

        overlay.tools.tool = AnnotationTool::Text;
        overlay.press(Point::new(40.0, 40.0), false);
        assert!(overlay.has_active_gesture());
        assert!(overlay.is_editing_text());
        assert!(overlay.insert_text("hi"));
        overlay.finish();
        assert!(!overlay.has_active_gesture());
        assert!(!overlay.is_editing_text());
        assert!(overlay.document.can_undo());
        assert!(!overlay.document.can_redo());

        assert!(overlay.document.undo());
        assert!(!overlay.document.can_undo());
        assert!(overlay.document.can_redo());
    }
}
