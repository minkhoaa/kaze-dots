use kaze_ipc::pixel_stream_client::{PixelFrame, PixelStreamClient};
use std::{os::fd::RawFd, path::Path, time::Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageFit {
    #[default]
    Contain,
    Cover,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    Move,
    Down,
    Up,
    Cancel,
    RightClick,
    MiddleClick,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    pub kind: PointerKind,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub segment: u64,
}

#[derive(Default)]
pub struct PixelStreamView {
    client: PixelStreamClient,
    pub fit: ImageFit,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub buttons: u8,
    pub scroll: bool,
    display: (u32, u32),
    dragging: bool,
    click: Option<(u8, (f32, f32))>,
    segment: u64,
    clear_pending: bool,
}

impl PixelStreamView {
    pub fn set_path(&mut self, path: &Path) -> Option<PointerEvent> {
        if !self.client.set_path(path) {
            return None;
        }
        self.clear_pending = true;
        self.display = (0, 0);
        self.cancel()
    }
    pub fn fd(&self) -> RawFd {
        self.client.fd()
    }
    pub fn retry_at(&self) -> Option<Instant> {
        self.client.retry_at()
    }
    pub fn tick(&mut self, now: Instant) {
        self.client.tick(now);
    }
    pub fn dispatch(&mut self, events: libc::c_short) -> Option<PointerEvent> {
        self.client.dispatch(events);
        if self.client.connected() {
            None
        } else {
            self.cancel()
        }
    }
    pub fn invalidate_texture(&mut self) -> Option<PointerEvent> {
        self.clear_pending = true;
        self.display = (0, 0);
        self.client.reconnect();
        self.cancel()
    }
    pub fn take_clear(&mut self) -> bool {
        std::mem::take(&mut self.clear_pending)
    }
    pub fn upload_frame(
        &mut self,
        upload: impl FnOnce(PixelFrame<'_>) -> bool,
    ) -> Option<PointerEvent> {
        let frame = self.client.frame()?;
        let size = (frame.width, frame.height);
        let uploaded = upload(frame);
        self.client.release_frame();
        if uploaded && size != self.display {
            self.display = size;
            self.cancel()
        } else {
            None
        }
    }
    pub fn image_position(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (sw, sh) = (self.display.0 as f32, self.display.1 as f32);
        if sw <= 0.0 || sh <= 0.0 || self.width <= 0.0 || self.height <= 0.0 {
            return None;
        }
        let (w, h) = match self.fit {
            ImageFit::Stretch => (self.width, self.height),
            fit => {
                let (x, y) = (self.width / sw, self.height / sh);
                let scale = if fit == ImageFit::Cover {
                    x.max(y)
                } else {
                    x.min(y)
                };
                (sw * scale, sh * scale)
            }
        };
        let pos = (
            (x - (self.width - w) / 2.0) / w,
            (y - (self.height - h) / 2.0) / h,
        );
        (pos.0.is_finite() && pos.1.is_finite()).then_some(pos)
    }
    pub fn motion(&mut self, x: f32, y: f32) -> Option<PointerEvent> {
        let pos = self.image_position(x, y)?;
        if self.dragging || inside(pos) {
            Some(self.event(PointerKind::Move, clamp(pos), (0.0, 0.0)))
        } else {
            None
        }
    }
    pub fn press(&mut self, button: u8, x: f32, y: f32) -> Option<PointerEvent> {
        let pos = self.image_position(x, y).filter(|&pos| inside(pos))?;
        if button >= 3 || self.buttons & (1 << button) == 0 {
            return None;
        }
        if button != 0 {
            self.click = Some((button, pos));
            return None;
        }
        if self.dragging {
            return None;
        }
        self.dragging = true;
        Some(self.event(PointerKind::Down, pos, (0.0, 0.0)))
    }
    pub fn release(&mut self, button: u8, x: f32, y: f32) -> Option<PointerEvent> {
        if button != 0 {
            let (pressed, position) = self.click.take()?;
            if pressed != button
                || !(0.0..=self.width).contains(&x)
                || !(0.0..=self.height).contains(&y)
            {
                return None;
            }
            return Some(self.event(
                if button == 1 {
                    PointerKind::RightClick
                } else {
                    PointerKind::MiddleClick
                },
                position,
                (0.0, 0.0),
            ));
        }
        if !self.dragging {
            return None;
        }
        let Some(pos) = self.image_position(x, y) else {
            return self.cancel();
        };
        self.dragging = false;
        Some(self.event(PointerKind::Up, clamp(pos), (0.0, 0.0)))
    }
    pub fn axis(&mut self, x: f32, y: f32, axis: u8, steps: f32) -> Option<PointerEvent> {
        if !self.scroll || self.dragging || axis > 1 || !steps.is_finite() || steps == 0.0 {
            return None;
        }
        let pos = self.image_position(x, y).filter(|&pos| inside(pos))?;
        Some(self.event(
            PointerKind::Scroll,
            pos,
            if axis == 0 {
                (0.0, steps)
            } else {
                (steps, 0.0)
            },
        ))
    }
    pub fn cancel(&mut self) -> Option<PointerEvent> {
        self.click = None;
        if !std::mem::take(&mut self.dragging) {
            return None;
        }
        Some(self.event(PointerKind::Cancel, (0.0, 0.0), (0.0, 0.0)))
    }
    fn event(
        &mut self,
        kind: PointerKind,
        (x, y): (f32, f32),
        (dx, dy): (f32, f32),
    ) -> PointerEvent {
        if kind != PointerKind::Move {
            self.segment = self.segment.wrapping_add(1);
        }
        PointerEvent {
            kind,
            x,
            y,
            dx,
            dy,
            segment: self.segment,
        }
    }
}

fn inside((x, y): (f32, f32)) -> bool {
    (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)
}
fn clamp((x, y): (f32, f32)) -> (f32, f32) {
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
}
