use crate::annotation_document::{AnnotationPoint, AnnotationRect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTransform {
    pub zoom: f64,
    pub pan: AnnotationPoint,
}

impl Default for ViewTransform {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: AnnotationPoint::default(),
        }
    }
}

impl ViewTransform {
    pub fn rect(self, fitted: AnnotationRect) -> AnnotationRect {
        AnnotationRect {
            x: fitted.x + self.pan.x,
            y: fitted.y + self.pan.y,
            width: fitted.width * self.zoom,
            height: fitted.height * self.zoom,
        }
    }
    pub fn surface_to_canvas(
        self,
        fitted: AnnotationRect,
        surface: AnnotationPoint,
    ) -> AnnotationPoint {
        let rect = self.rect(fitted);
        AnnotationPoint::new(
            (surface.x - rect.x) / self.zoom,
            (surface.y - rect.y) / self.zoom,
        )
    }
    pub fn canvas_to_surface(
        self,
        fitted: AnnotationRect,
        canvas: AnnotationPoint,
    ) -> AnnotationPoint {
        let rect = self.rect(fitted);
        AnnotationPoint::new(rect.x + canvas.x * self.zoom, rect.y + canvas.y * self.zoom)
    }
    pub fn zoom_at(self, fitted: AnnotationRect, anchor: AnnotationPoint, factor: f64) -> Self {
        if !factor.is_finite() || factor <= 0.0 || !anchor.finite() {
            return self;
        }
        let p = self.surface_to_canvas(fitted, anchor);
        let zoom = (self.zoom * factor).clamp(0.5, 16.0);
        Self {
            zoom,
            pan: AnnotationPoint::new(
                anchor.x - fitted.x - p.x * zoom,
                anchor.y - fitted.y - p.y * zoom,
            ),
        }
    }
    pub fn clamp_pan(mut self, fitted: AnnotationRect, viewport: AnnotationRect) -> Self {
        let clamp = |origin: f64, length: f64, start: f64, extent: f64, pan: f64| {
            let visible = 64.0_f64.min(length).min(extent).max(0.0);
            (origin + pan).clamp(start + visible - length, start + extent - visible) - origin
        };
        self.pan.x = clamp(
            fitted.x,
            fitted.width * self.zoom,
            viewport.x,
            viewport.width,
            self.pan.x,
        );
        self.pan.y = clamp(
            fitted.y,
            fitted.height * self.zoom,
            viewport.y,
            viewport.height,
            self.pan.y,
        );
        self
    }
}

pub fn fit_canvas(
    canvas: (f64, f64),
    viewport: AnnotationRect,
    allow_upscale: bool,
) -> AnnotationRect {
    if canvas.0 <= 0.0 || canvas.1 <= 0.0 {
        return AnnotationRect::default();
    }
    let mut scale = (viewport.width / canvas.0)
        .min(viewport.height / canvas.1)
        .max(0.0);
    if !allow_upscale {
        scale = scale.min(1.0);
    }
    let (width, height) = (canvas.0 * scale, canvas.1 * scale);
    AnnotationRect {
        x: viewport.x + (viewport.width - width) / 2.0,
        y: viewport.y + (viewport.height - height) / 2.0,
        width,
        height,
    }
}
