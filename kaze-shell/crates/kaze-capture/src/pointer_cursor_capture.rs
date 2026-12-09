use crate::{
    screencopy_capture::{BufferSpec, PixelFormat, ShmBuffer},
    screencopy_util::Transform,
    CaptureError, Result, ScreencopyImage,
};
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct CapturedCursor {
    pub image: ScreencopyImage,
    pub visible: bool,
    pub transform: Transform,
    pub position: (i32, i32),
    pub hotspot: (i32, i32),
}

#[derive(Clone, Copy, Debug)]
pub enum SessionEvent {
    BufferSize(u32, u32),
    ShmFormat(u32),
    DmabufConstraint,
    Done,
    Stopped,
    Enter,
    Leave,
    Position(i32, i32),
    Hotspot(i32, i32),
    Transform(Transform),
    Ready,
    Failed(u32),
}

pub trait SessionTransport {
    fn capture_frame(&mut self, buffer: &ShmBuffer) -> Result<()>;
}

pub struct ImageCopySession {
    deadline: Instant,
    dimensions: Option<(u32, u32)>,
    format: Option<(u32, u8)>,
    buffer: Option<ShmBuffer>,
    cursor: bool,
    receiving_constraints: bool,
    has_position: bool,
    has_hotspot: bool,
    result: CapturedCursor,
    finished: bool,
}

impl ImageCopySession {
    pub fn new(deadline: Instant, cursor: bool) -> Self {
        Self {
            deadline,
            dimensions: None,
            format: None,
            buffer: None,
            cursor,
            receiving_constraints: false,
            has_position: false,
            has_hotspot: false,
            result: CapturedCursor::default(),
            finished: false,
        }
    }
    pub fn deadline(&self) -> Instant {
        self.deadline
    }
    pub fn cancel(&mut self) {
        self.finished = true;
        self.buffer = None;
    }
    pub fn expire(&mut self, now: Instant) -> Result<()> {
        if !self.finished && now >= self.deadline {
            self.cancel();
            return Err(CaptureError::Timeout);
        }
        Ok(())
    }
    pub fn event(
        &mut self,
        event: SessionEvent,
        transport: &mut impl SessionTransport,
        now: Instant,
    ) -> Result<Option<CapturedCursor>> {
        self.expire(now)?;
        if self.finished {
            return Ok(None);
        }
        let result = self.process(event, transport);
        if result.is_err() || matches!(result, Ok(Some(_))) {
            self.cancel();
        }
        result
    }
    fn process(
        &mut self,
        event: SessionEvent,
        transport: &mut impl SessionTransport,
    ) -> Result<Option<CapturedCursor>> {
        if matches!(
            event,
            SessionEvent::BufferSize(..)
                | SessionEvent::ShmFormat(_)
                | SessionEvent::DmabufConstraint
        ) && !self.receiving_constraints
        {
            self.receiving_constraints = true;
            self.dimensions = None;
            self.format = None;
        }
        match event {
            SessionEvent::BufferSize(w, h) => self.dimensions = Some((w, h)),
            SessionEvent::DmabufConstraint => {}
            SessionEvent::ShmFormat(raw) => {
                if let Ok(format) = PixelFormat::from_shm(raw) {
                    let rank = format.preference();
                    if self.format.is_none_or(|(_, best)| rank > best) {
                        self.format = Some((raw, rank));
                    }
                }
            }
            SessionEvent::Done if self.buffer.is_none() => {
                self.receiving_constraints = false;
                if self.cursor && !self.result.visible {
                    return Ok(Some(std::mem::take(&mut self.result)));
                }
                let (width, height) = self.dimensions.ok_or(CaptureError::Unavailable)?;
                let (format, _) = self.format.ok_or(CaptureError::Unavailable)?;
                let bpp = u32::try_from(PixelFormat::from_shm(format)?.bytes())
                    .map_err(|_| CaptureError::Geometry)?;
                let buffer = ShmBuffer::allocate(BufferSpec {
                    width,
                    height,
                    stride: width.checked_mul(bpp).ok_or(CaptureError::Geometry)?,
                    format,
                })?;
                transport.capture_frame(&buffer)?;
                self.buffer = Some(buffer);
            }
            SessionEvent::Done => self.receiving_constraints = false,
            SessionEvent::Enter => self.result.visible = true,
            SessionEvent::Leave if self.cursor => return Ok(Some(CapturedCursor::default())),
            SessionEvent::Leave => self.result.visible = false,
            SessionEvent::Position(x, y) => {
                self.result.position = (x, y);
                self.has_position = true;
            }
            SessionEvent::Hotspot(x, y) => {
                self.result.hotspot = (x, y);
                self.has_hotspot = true;
            }
            SessionEvent::Transform(transform) => self.result.transform = transform,
            SessionEvent::Ready => {
                if self.cursor && !(self.has_position && self.has_hotspot) {
                    return Err(CaptureError::Protocol(
                        "cursor position or hotspot missing".into(),
                    ));
                }
                self.result.image = self
                    .buffer
                    .as_ref()
                    .ok_or(CaptureError::Unavailable)?
                    .decode(false, true)?;
                return Ok(Some(std::mem::take(&mut self.result)));
            }
            SessionEvent::Stopped => {
                return Err(CaptureError::Protocol("image copy session stopped".into()))
            }
            SessionEvent::Failed(reason) => {
                return Err(CaptureError::Protocol(format!(
                    "image copy frame failed ({reason})"
                )))
            }
        }
        Ok(None)
    }
}
