use crate::{
    annotation_document::AnnotationPoint, screenshot_image::FrozenScreenshot, ScreencopyImage,
};
use kaze_wayland::core_wl::wayland_connection::OutputId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickedColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl PickedColor {
    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
    pub fn rgb(self) -> String {
        format!("rgb({}, {}, {})", self.r, self.g, self.b)
    }
    pub fn hsl(self) -> String {
        let [r, g, b] = [self.r, self.g, self.b].map(|c| f64::from(c) / 255.0);
        let hi = r.max(g).max(b);
        let lo = r.min(g).min(b);
        let d = hi - lo;
        let l = (hi + lo) / 2.0;
        let (h, s) = if d == 0.0 {
            (0.0, 0.0)
        } else {
            let h = if hi == r {
                (g - b) / d
            } else if hi == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            (
                (h * 60.0).rem_euclid(360.0),
                d / (1.0 - (2.0 * l - 1.0).abs()),
            )
        };
        format!(
            "hsl({}, {:.0}%, {:.0}%)",
            h.round() as u16 % 360,
            s * 100.0,
            l * 100.0
        )
    }
}

const ZOOM_SIZES: [u32; 6] = [9, 11, 15, 21, 27, 35];

pub trait ColorPickerPresentation {
    fn update(
        &mut self,
        output: OutputId,
        pixel: (u32, u32),
        color: PickedColor,
        loupe: &ScreencopyImage,
    );
}

pub struct ColorPickerOverlay {
    frames: Vec<FrozenScreenshot>,
    sample: Option<(OutputId, u32, u32)>,
    zoom: usize,
}

impl ColorPickerOverlay {
    pub fn new(frames: Vec<FrozenScreenshot>, initial: Option<OutputId>) -> Self {
        let frame = initial
            .and_then(|id| frames.iter().find(|f| f.output == id))
            .or_else(|| frames.first());
        let sample = frame.and_then(|f| {
            let (w, h) = f.image.with_cursor(false).dimensions();
            (w > 0 && h > 0).then_some((f.output, w / 2, h / 2))
        });
        Self {
            frames,
            sample,
            zoom: 2,
        }
    }
    fn image(&self, id: OutputId) -> Option<&ScreencopyImage> {
        self.frames
            .iter()
            .find(|f| f.output == id)
            .map(|f| f.image.with_cursor(false))
    }
    pub fn aim(&mut self, output: OutputId, p: AnnotationPoint, logical: (i32, i32)) {
        if !p.finite() || logical.0 <= 0 || logical.1 <= 0 {
            return;
        }
        if let Some(im) = self
            .image(output)
            .filter(|im| im.width() > 0 && im.height() > 0)
        {
            let x = (p.x * f64::from(im.width()) / f64::from(logical.0)) as u32;
            let y = (p.y * f64::from(im.height()) / f64::from(logical.1)) as u32;
            self.sample = Some((output, x.min(im.width() - 1), y.min(im.height() - 1)));
        }
    }
    pub fn nudge(&mut self, dx: i32, dy: i32, fast: bool) {
        if let Some((id, x, y, im)) = self
            .sample
            .and_then(|(id, x, y)| self.image(id).map(|im| (id, x, y, im)))
        {
            let k = if fast { 10 } else { 1 };
            self.sample = Some((
                id,
                x.saturating_add_signed(dx.saturating_mul(k))
                    .min(im.width() - 1),
                y.saturating_add_signed(dy.saturating_mul(k))
                    .min(im.height() - 1),
            ));
        }
    }
    pub fn zoom(&mut self, steps: isize) {
        self.zoom = self
            .zoom
            .saturating_add_signed(steps)
            .min(ZOOM_SIZES.len() - 1);
    }
    pub fn current_color(&self) -> Option<PickedColor> {
        let (id, x, y) = self.sample?;
        let [r, g, b, _] = self.image(id)?.get_pixel_checked(x, y)?.0;
        Some(PickedColor { r, g, b })
    }
    pub fn present(&self, presentation: &mut impl ColorPickerPresentation) -> Option<()> {
        let (id, x, y) = self.sample?;
        let im = self.image(id)?;
        let size = ZOOM_SIZES[self.zoom];
        let loupe = ScreencopyImage::from_fn(size, size, |i, j| {
            let sx = (i64::from(x) + i64::from(i) - i64::from(size / 2))
                .clamp(0, i64::from(im.width() - 1)) as u32;
            let sy = (i64::from(y) + i64::from(j) - i64::from(size / 2))
                .clamp(0, i64::from(im.height() - 1)) as u32;
            *im.get_pixel(sx, sy)
        });
        presentation.update(id, (x, y), self.current_color()?, &loupe);
        Some(())
    }
    pub fn confirm(&mut self) -> Option<PickedColor> {
        let result = self.current_color();
        self.cancel();
        result
    }
    pub fn cancel(&mut self) {
        self.sample = None;
        self.frames.clear();
    }
}
