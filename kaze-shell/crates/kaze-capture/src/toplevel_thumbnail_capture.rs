use crate::{
    pointer_cursor_capture::{ImageCopySession, SessionEvent, SessionTransport},
    screencopy_util::Transform,
    CaptureError, Result, ScreencopyImage,
};
use image::imageops::{resize, FilterType};
use std::time::Instant;

pub fn make_toplevel_thumbnail(
    image: ScreencopyImage,
    transform: Transform,
    bounds: Option<(u32, u32)>,
) -> Result<ScreencopyImage> {
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return Err(CaptureError::Geometry);
    }
    let image = if let Some((mut max_w, mut max_h)) = bounds {
        if max_w == 0 || max_h == 0 {
            return Err(CaptureError::Geometry);
        }
        if transform.swaps_axes() {
            std::mem::swap(&mut max_w, &mut max_h);
        }
        let scale = (f64::from(max_w) / f64::from(w))
            .min(f64::from(max_h) / f64::from(h))
            .min(1.0);
        if scale < 1.0 {
            resize(
                &image,
                ((f64::from(w) * scale).round() as u32).max(1),
                ((f64::from(h) * scale).round() as u32).max(1),
                FilterType::Triangle,
            )
        } else {
            image
        }
    } else {
        image
    };
    Ok(transform.apply(image, false))
}

pub struct ToplevelThumbnailCapture {
    session: ImageCopySession,
    bounds: Option<(u32, u32)>,
}

impl ToplevelThumbnailCapture {
    pub fn new(deadline: Instant, bounds: Option<(u32, u32)>) -> Self {
        Self {
            session: ImageCopySession::new(deadline, false),
            bounds,
        }
    }
    pub fn deadline(&self) -> Instant {
        self.session.deadline()
    }
    pub fn expire(&mut self, now: Instant) -> Result<()> {
        self.session.expire(now)
    }
    pub fn cancel(&mut self) {
        self.session.cancel();
    }
    pub fn event(
        &mut self,
        event: SessionEvent,
        transport: &mut impl SessionTransport,
        now: Instant,
    ) -> Result<Option<ScreencopyImage>> {
        self.session
            .event(event, transport, now)?
            .map(|frame| make_toplevel_thumbnail(frame.image, frame.transform, self.bounds))
            .transpose()
    }
}
