use crate::{
    pointer_cursor_capture::CapturedCursor,
    screenshot_geometry::LogicalRect,
    screenshot_image::{
        compose_captured_cursor, crop_screenshot_image, CursorToggleStatus, ScreenshotImage,
    },
    Result, ScreencopyImage,
};
use kaze_wayland::core_wl::wayland_connection::OutputId;
use std::time::Instant;

pub trait CaptureBackend {
    fn available(&self) -> bool;
    fn cursor_available(&self) -> bool;
    fn output_frame(
        &mut self,
        output: OutputId,
        region: Option<LogicalRect>,
        overlay_cursor: bool,
        deadline: Instant,
    ) -> Result<ScreencopyImage>;
    fn cursor_frame(&mut self, output: OutputId, deadline: Instant) -> Result<CapturedCursor>;
    fn toplevel_frame(&mut self, handle: &str, deadline: Instant) -> Result<ScreencopyImage>;
}

#[derive(Clone, Copy, Debug)]
pub struct CaptureRequest {
    pub output: OutputId,
    pub logical_size: (i32, i32),
    pub region: Option<LogicalRect>,
    pub show_cursor: bool,
    pub retain_cursor: bool,
    pub deadline: Instant,
}

pub fn capture(
    backend: &mut impl CaptureBackend,
    request: CaptureRequest,
) -> Result<ScreenshotImage> {
    let CaptureRequest {
        output,
        logical_size,
        region,
        show_cursor,
        retain_cursor,
        deadline,
    } = request;
    if !backend.available() {
        return Err(crate::CaptureError::Unavailable);
    }
    if Instant::now() >= deadline {
        return Err(crate::CaptureError::Timeout);
    }
    let cursor = if retain_cursor && backend.cursor_available() {
        backend.cursor_frame(output, deadline).ok()
    } else {
        None
    };
    if let Some(cursor) = cursor {
        let mut image =
            compose_captured_cursor(backend.output_frame(output, None, false, deadline)?, cursor);
        image.select_cursor(show_cursor);
        return match region {
            Some(region) => crop_screenshot_image(&image, logical_size, region),
            None => Ok(image),
        };
    }
    Ok(ScreenshotImage {
        image: backend.output_frame(output, region, show_cursor, deadline)?,
        alternative: None,
        cursor_visible: show_cursor,
        cursor_status: if retain_cursor {
            CursorToggleStatus::CaptureFailed
        } else {
            CursorToggleStatus::NotCaptured
        },
    })
}

use crate::{
    pointer_cursor_capture::{ImageCopySession, SessionEvent, SessionTransport},
    screencopy_capture::{FrameEvent, FrameTransport, ScreencopyCapture},
    toplevel_thumbnail_capture::ToplevelThumbnailCapture,
};

pub trait PendingOutputFrame: FrameTransport {
    fn version(&self) -> u32;
    fn next_event(&mut self, deadline: Instant) -> Result<Option<FrameEvent>>;
    fn orient(&self, image: ScreencopyImage) -> ScreencopyImage;
}

pub trait PendingImageCopy: SessionTransport {
    fn next_event(&mut self, deadline: Instant) -> Result<Option<SessionEvent>>;
}

pub trait CaptureConnection {
    type OutputFrame: PendingOutputFrame;
    type ImageCopy: PendingImageCopy;

    fn screencopy_available(&self) -> bool;
    fn pointer_cursor_available(&self) -> bool;
    fn start_output_frame(
        &mut self,
        output: OutputId,
        region: Option<LogicalRect>,
        overlay_cursor: bool,
    ) -> Result<Self::OutputFrame>;
    fn start_pointer_cursor(&mut self, output: OutputId) -> Result<Self::ImageCopy>;
    fn start_toplevel_frame(&mut self, handle: &str) -> Result<Self::ImageCopy>;
}

pub struct ProtocolBackend<C> {
    pub connection: C,
}

impl<C: CaptureConnection> CaptureBackend for ProtocolBackend<C> {
    fn available(&self) -> bool {
        self.connection.screencopy_available()
    }
    fn cursor_available(&self) -> bool {
        self.connection.pointer_cursor_available()
    }
    fn output_frame(
        &mut self,
        output: OutputId,
        region: Option<LogicalRect>,
        overlay_cursor: bool,
        deadline: Instant,
    ) -> Result<ScreencopyImage> {
        if Instant::now() >= deadline {
            return Err(crate::CaptureError::Timeout);
        }
        let mut transport = self
            .connection
            .start_output_frame(output, region, overlay_cursor)?;
        let mut frame = ScreencopyCapture::new(transport.version(), deadline);
        loop {
            frame.expire(Instant::now())?;
            let event = transport
                .next_event(deadline)?
                .ok_or(crate::CaptureError::Timeout)?;
            if let Some(image) = frame.event(event, &mut transport, Instant::now())? {
                return Ok(transport.orient(image));
            }
        }
    }
    fn cursor_frame(&mut self, output: OutputId, deadline: Instant) -> Result<CapturedCursor> {
        if Instant::now() >= deadline {
            return Err(crate::CaptureError::Timeout);
        }
        let mut transport = self.connection.start_pointer_cursor(output)?;
        let mut frame = ImageCopySession::new(deadline, true);
        loop {
            frame.expire(Instant::now())?;
            let event = transport
                .next_event(deadline)?
                .ok_or(crate::CaptureError::Timeout)?;
            if let Some(cursor) = frame.event(event, &mut transport, Instant::now())? {
                return Ok(cursor);
            }
        }
    }
    fn toplevel_frame(&mut self, handle: &str, deadline: Instant) -> Result<ScreencopyImage> {
        if Instant::now() >= deadline {
            return Err(crate::CaptureError::Timeout);
        }
        let mut transport = self.connection.start_toplevel_frame(handle)?;
        let mut frame = ToplevelThumbnailCapture::new(deadline, None);
        loop {
            frame.expire(Instant::now())?;
            let event = transport
                .next_event(deadline)?
                .ok_or(crate::CaptureError::Timeout)?;
            if let Some(image) = frame.event(event, &mut transport, Instant::now())? {
                return Ok(image);
            }
        }
    }
}
