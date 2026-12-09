use crate::{
    pointer_cursor_capture::{SessionEvent, SessionTransport},
    screencopy_capture::{BufferSpec, FrameEvent, FrameTransport, ShmBuffer},
    screencopy_util::{orient_capture_native, Transform},
    screenshot_capture::{
        CaptureConnection, PendingImageCopy, PendingOutputFrame, ProtocolBackend,
    },
    screenshot_geometry::LogicalRect,
    CaptureError, Result, ScreencopyImage,
};
use foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1 as Toplevel;
use image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as ToplevelSourceManager,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source,
    ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as OutputSourceManager,
};
use image_copy_capture::v1::client::{
    ext_image_copy_capture_cursor_session_v1 as cursor, ext_image_copy_capture_frame_v1 as frame,
    ext_image_copy_capture_manager_v1::{
        ExtImageCopyCaptureManagerV1 as ImageCopyManager, Options,
    },
    ext_image_copy_capture_session_v1 as session,
};
use kaze_wayland::{
    core_wl::wayland_connection::{OutputId, WaylandConnection, WaylandOutput},
    shell_wl::{
        capture_globals::{
            foreign_toplevel_list, image_capture_source, image_copy_capture, screencopy,
            wayland_client,
        },
        state::ShellState,
    },
};
use screencopy::v1::client::{
    zwlr_screencopy_frame_v1 as wlr,
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as ScreencopyManager,
};
use std::{
    collections::{HashMap, VecDeque},
    io,
    os::fd::AsRawFd,
    time::Instant,
};
use wayland_client::{
    backend::WaylandError,
    protocol::{
        wl_buffer::WlBuffer,
        wl_output::WlOutput,
        wl_pointer::WlPointer,
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
    },
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};

type CursorSession = cursor::ExtImageCopyCaptureCursorSessionV1;
type ImageSession = session::ExtImageCopyCaptureSessionV1;
type ImageFrame = frame::ExtImageCopyCaptureFrameV1;
type WlrFrame = wlr::ZwlrScreencopyFrameV1;

pub struct WaylandCaptureConnection {
    connection: Connection,
    shm: Option<WlShm>,
    pointer: Option<WlPointer>,
    screencopy: Option<ScreencopyManager>,
    image_copy: Option<ImageCopyManager>,
    output_source: Option<OutputSourceManager>,
    toplevel_source: Option<ToplevelSourceManager>,
    outputs: HashMap<OutputId, (WlOutput, WaylandOutput)>,
    toplevels: HashMap<String, Toplevel>,
}

pub type WaylandCaptureBackend = ProtocolBackend<WaylandCaptureConnection>;

impl WaylandCaptureConnection {
    pub fn new(core: &WaylandConnection, shell: &ShellState) -> Result<Self> {
        let connection = core
            .live_connection()
            .ok_or(CaptureError::Unavailable)?
            .clone();
        Ok(Self {
            connection,
            shm: core.live_globals().shm.clone(),
            pointer: core.live_pointer().cloned(),
            screencopy: shell.screencopy.manager.clone(),
            image_copy: shell.image_capture.copy_capture_manager.clone(),
            output_source: shell.image_capture.output_source_manager.clone(),
            toplevel_source: shell.image_capture.foreign_toplevel_source_manager.clone(),
            outputs: core
                .outputs()
                .iter()
                .filter_map(|info| {
                    Some((info.id, (core.live_output(info.id)?.clone(), info.clone())))
                })
                .collect(),
            toplevels: shell
                .foreign_toplevels
                .ext
                .windows()
                .filter(|window| !window.properties.identifier.is_empty())
                .map(|window| (window.properties.identifier.clone(), window.handle.clone()))
                .collect(),
        })
    }

    pub fn synchronize(&mut self, core: &WaylandConnection, shell: &ShellState) -> Result<()> {
        *self = Self::new(core, shell)?;
        Ok(())
    }

    fn output(&self, id: OutputId) -> Result<(&WlOutput, &WaylandOutput)> {
        self.outputs
            .get(&id)
            .filter(|(output, _)| output.is_alive())
            .map(|(output, info)| (output, info))
            .ok_or(CaptureError::Unavailable)
    }
}

fn alive<P: Proxy>(option: &Option<P>) -> Result<&P> {
    option
        .as_ref()
        .filter(|proxy| proxy.is_alive())
        .ok_or(CaptureError::Unavailable)
}

impl CaptureConnection for WaylandCaptureConnection {
    type OutputFrame = WaylandOutputFrame;
    type ImageCopy = WaylandImageCopy;

    fn screencopy_available(&self) -> bool {
        alive(&self.shm).is_ok() && alive(&self.screencopy).is_ok()
    }
    fn pointer_cursor_available(&self) -> bool {
        alive(&self.shm).is_ok()
            && alive(&self.image_copy).is_ok()
            && alive(&self.output_source).is_ok()
            && alive(&self.pointer).is_ok()
    }

    fn start_output_frame(
        &mut self,
        output: OutputId,
        region: Option<LogicalRect>,
        overlay_cursor: bool,
    ) -> Result<Self::OutputFrame> {
        let (output, info) = self.output(output)?;
        let mut pending = WaylandOutputFrame {
            queue: CaptureQueue::new(&self.connection),
            shm: alive(&self.shm)?.clone(),
            frame: None,
            buffer: None,
            output: info.clone(),
        };
        let manager = alive(&self.screencopy)?;
        let qh = pending.queue.queue.handle();
        let cursor = i32::from(overlay_cursor);
        let proxy = if let Some(r) = region {
            if r.width <= 0 || r.height <= 0 {
                return Err(CaptureError::Geometry);
            }
            manager.capture_output_region(cursor, output, r.x, r.y, r.width, r.height, &qh, ())
        } else {
            manager.capture_output(cursor, output, &qh, ())
        };
        if !proxy.is_alive() {
            return Err(CaptureError::Unavailable);
        }
        pending.frame = Some(proxy);
        Ok(pending)
    }

    fn start_pointer_cursor(&mut self, output: OutputId) -> Result<Self::ImageCopy> {
        let mut pending = WaylandImageCopy::new(&self.connection, alive(&self.shm)?);
        let qh = pending.queue.queue.handle();
        let manager = alive(&self.image_copy)?;
        let source = alive(&self.output_source)?.create_source(self.output(output)?.0, &qh, ());
        pending.source = Some(source.clone());
        let cursor = manager.create_pointer_cursor_session(&source, alive(&self.pointer)?, &qh, ());
        pending.session = Some(cursor.get_capture_session(&qh, ()));
        pending.cursor = Some(cursor);
        alive(&pending.session)?;
        Ok(pending)
    }

    fn start_toplevel_frame(&mut self, handle: &str) -> Result<Self::ImageCopy> {
        let toplevel = self
            .toplevels
            .get(handle)
            .filter(|p| p.is_alive())
            .ok_or(CaptureError::Unavailable)?;
        let mut pending = WaylandImageCopy::new(&self.connection, alive(&self.shm)?);
        let qh = pending.queue.queue.handle();
        let manager = alive(&self.image_copy)?;
        let source = alive(&self.toplevel_source)?.create_source(toplevel, &qh, ());
        pending.source = Some(source.clone());
        pending.session = Some(manager.create_session(&source, Options::empty(), &qh, ()));
        alive(&pending.session)?;
        Ok(pending)
    }
}

#[derive(Default)]
struct CaptureEvents {
    wlr: VecDeque<FrameEvent>,
    image: VecDeque<SessionEvent>,
}

struct CaptureQueue {
    queue: EventQueue<CaptureEvents>,
    events: CaptureEvents,
    connection: Connection,
}

impl CaptureQueue {
    fn new(connection: &Connection) -> Self {
        Self {
            queue: connection.new_event_queue(),
            events: CaptureEvents::default(),
            connection: connection.clone(),
        }
    }

    fn next<T>(
        &mut self,
        deadline: Instant,
        mut consume: impl FnMut(&mut CaptureEvents) -> Option<T>,
    ) -> Result<Option<T>> {
        loop {
            if Instant::now() >= deadline {
                return Ok(None);
            }
            self.queue
                .dispatch_pending(&mut self.events)
                .map_err(protocol_error)?;
            if let Some(event) = consume(&mut self.events) {
                return Ok(Some(event));
            }
            let Some(read) = self.queue.prepare_read() else {
                continue;
            };
            let mut interest = libc::POLLIN;
            match self.queue.flush() {
                Ok(()) => {}
                Err(WaylandError::Io(err)) if err.kind() == io::ErrorKind::WouldBlock => {
                    interest |= libc::POLLOUT
                }
                Err(err) => return Err(protocol_error(err)),
            }
            let timeout = deadline
                .saturating_duration_since(Instant::now())
                .as_nanos()
                .div_ceil(1_000_000)
                .min(i32::MAX as u128) as i32;
            let mut fd = libc::pollfd {
                fd: read.connection_fd().as_raw_fd(),
                events: interest,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut fd, 1, timeout) };
            if rc < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err.into());
            }
            if rc == 0 {
                continue;
            }
            if fd.revents & libc::POLLNVAL != 0 {
                return Err(CaptureError::Unavailable);
            }
            if fd.revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0 {
                match read.read() {
                    Ok(0) if fd.revents & (libc::POLLERR | libc::POLLHUP) != 0 => {
                        return Err(CaptureError::Unavailable);
                    }
                    Ok(_) => {}
                    Err(WaylandError::Io(err)) if err.kind() == io::ErrorKind::WouldBlock => {
                        if fd.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                            return Err(CaptureError::Unavailable);
                        }
                    }
                    Err(err) => return Err(protocol_error(err)),
                }
            }
        }
    }
}

fn protocol_error(error: impl std::fmt::Display) -> CaptureError {
    CaptureError::Protocol(error.to_string())
}

fn wire_buffer(
    shm: &WlShm,
    buffer: &ShmBuffer,
    qh: &QueueHandle<CaptureEvents>,
) -> Result<WlBuffer> {
    if !shm.is_alive() {
        return Err(CaptureError::Unavailable);
    }
    let spec = buffer.spec();
    let format = Format::try_from(spec.format).map_err(|_| CaptureError::Format(spec.format))?;
    let pool_len = i32::try_from(buffer.len()).map_err(|_| CaptureError::Geometry)?;
    let width = i32::try_from(spec.width).map_err(|_| CaptureError::Geometry)?;
    let height = i32::try_from(spec.height).map_err(|_| CaptureError::Geometry)?;
    let stride = i32::try_from(spec.stride).map_err(|_| CaptureError::Geometry)?;
    let pool = shm.create_pool(buffer.fd(), pool_len, qh, ());
    let buffer = pool.create_buffer(0, width, height, stride, format, qh, ());
    pool.destroy();
    if !buffer.is_alive() {
        return Err(CaptureError::Unavailable);
    }
    Ok(buffer)
}

pub struct WaylandOutputFrame {
    queue: CaptureQueue,
    shm: WlShm,
    frame: Option<WlrFrame>,
    buffer: Option<WlBuffer>,
    output: WaylandOutput,
}

impl FrameTransport for WaylandOutputFrame {
    fn copy(&mut self, buffer: &ShmBuffer) -> Result<()> {
        let frame = alive(&self.frame)?;
        let proxy = wire_buffer(&self.shm, buffer, &self.queue.queue.handle())?;
        if let Some(prev) = self.buffer.take().filter(Proxy::is_alive) {
            prev.destroy();
        }
        frame.copy(&proxy);
        self.buffer = Some(proxy);
        Ok(())
    }
}

impl PendingOutputFrame for WaylandOutputFrame {
    fn version(&self) -> u32 {
        self.frame.as_ref().map_or(0, Proxy::version)
    }
    fn next_event(&mut self, deadline: Instant) -> Result<Option<FrameEvent>> {
        self.queue.next(deadline, |events| events.wlr.pop_front())
    }
    fn orient(&self, image: ScreencopyImage) -> ScreencopyImage {
        orient_capture_native(image, false, &self.output)
    }
}

impl Drop for WaylandOutputFrame {
    fn drop(&mut self) {
        if let Some(frame) = self.frame.take().filter(Proxy::is_alive) {
            frame.destroy();
        }
        if let Some(buffer) = self.buffer.take().filter(Proxy::is_alive) {
            buffer.destroy();
        }
        let _ = self.queue.connection.flush();
    }
}

pub struct WaylandImageCopy {
    queue: CaptureQueue,
    shm: WlShm,
    source: Option<Source>,
    cursor: Option<CursorSession>,
    session: Option<ImageSession>,
    frame: Option<ImageFrame>,
    buffer: Option<WlBuffer>,
}

impl WaylandImageCopy {
    fn new(connection: &Connection, shm: &WlShm) -> Self {
        Self {
            queue: CaptureQueue::new(connection),
            shm: shm.clone(),
            source: None,
            cursor: None,
            session: None,
            frame: None,
            buffer: None,
        }
    }
}

impl SessionTransport for WaylandImageCopy {
    fn capture_frame(&mut self, buffer: &ShmBuffer) -> Result<()> {
        let session = alive(&self.session)?;
        let qh = self.queue.queue.handle();
        let proxy = wire_buffer(&self.shm, buffer, &qh)?;
        if let Some(prev_frame) = self.frame.take().filter(Proxy::is_alive) {
            prev_frame.destroy();
        }
        if let Some(prev_buf) = self.buffer.take().filter(Proxy::is_alive) {
            prev_buf.destroy();
        }
        self.buffer = Some(proxy.clone());
        let frame = session.create_frame(&qh, ());
        if !frame.is_alive() {
            return Err(CaptureError::Unavailable);
        }
        let spec = buffer.spec();
        let width = i32::try_from(spec.width).map_err(|_| CaptureError::Geometry)?;
        let height = i32::try_from(spec.height).map_err(|_| CaptureError::Geometry)?;
        frame.attach_buffer(&proxy);
        frame.damage_buffer(0, 0, width, height);
        frame.capture();
        self.frame = Some(frame);
        Ok(())
    }
}

impl PendingImageCopy for WaylandImageCopy {
    fn next_event(&mut self, deadline: Instant) -> Result<Option<SessionEvent>> {
        self.queue.next(deadline, |events| events.image.pop_front())
    }
}

impl Drop for WaylandImageCopy {
    fn drop(&mut self) {
        if let Some(frame) = self.frame.take().filter(Proxy::is_alive) {
            frame.destroy();
        }
        if let Some(buffer) = self.buffer.take().filter(Proxy::is_alive) {
            buffer.destroy();
        }
        if let Some(session) = self.session.take().filter(Proxy::is_alive) {
            session.destroy();
        }
        if let Some(cursor) = self.cursor.take().filter(Proxy::is_alive) {
            cursor.destroy();
        }
        if let Some(source) = self.source.take().filter(Proxy::is_alive) {
            source.destroy();
        }
        let _ = self.queue.connection.flush();
    }
}

impl Dispatch<WlrFrame, ()> for CaptureEvents {
    fn event(
        state: &mut Self,
        _: &WlrFrame,
        event: wlr::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            wlr::Event::Buffer {
                format,
                width,
                height,
                stride,
            } => FrameEvent::Buffer(BufferSpec {
                width,
                height,
                stride,
                format: format.into(),
            }),
            wlr::Event::BufferDone => FrameEvent::BufferDone,
            wlr::Event::Flags { flags } => FrameEvent::Flags {
                y_invert: u32::from(flags) & wlr::Flags::YInvert.bits() != 0,
            },
            wlr::Event::Ready { .. } => FrameEvent::Ready,
            wlr::Event::Failed => FrameEvent::Failed,
            _ => return,
        };
        state.wlr.push_back(event);
    }
}

impl Dispatch<ImageSession, ()> for CaptureEvents {
    fn event(
        state: &mut Self,
        _: &ImageSession,
        event: session::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            session::Event::BufferSize { width, height } => SessionEvent::BufferSize(width, height),
            session::Event::ShmFormat { format } => SessionEvent::ShmFormat(format.into()),
            session::Event::DmabufDevice { .. } | session::Event::DmabufFormat { .. } => {
                SessionEvent::DmabufConstraint
            }
            session::Event::Done => SessionEvent::Done,
            session::Event::Stopped => SessionEvent::Stopped,
            _ => return,
        };
        state.image.push_back(event);
    }
}

impl Dispatch<CursorSession, ()> for CaptureEvents {
    fn event(
        state: &mut Self,
        _: &CursorSession,
        event: cursor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            cursor::Event::Enter => SessionEvent::Enter,
            cursor::Event::Leave => SessionEvent::Leave,
            cursor::Event::Position { x, y } => SessionEvent::Position(x, y),
            cursor::Event::Hotspot { x, y } => SessionEvent::Hotspot(x, y),
            _ => return,
        };
        state.image.push_back(event);
    }
}

impl Dispatch<ImageFrame, ()> for CaptureEvents {
    fn event(
        state: &mut Self,
        _: &ImageFrame,
        event: frame::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            frame::Event::Transform { transform } => {
                SessionEvent::Transform(Transform::from(u32::from(transform) as i32))
            }
            frame::Event::Ready => SessionEvent::Ready,
            frame::Event::Failed { reason } => SessionEvent::Failed(reason.into()),
            _ => return,
        };
        state.image.push_back(event);
    }
}

wayland_client::delegate_noop!(CaptureEvents: ignore WlBuffer);
wayland_client::delegate_noop!(CaptureEvents: ignore WlShmPool);
wayland_client::delegate_noop!(CaptureEvents: ignore Source);

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    #[test]
    fn capture_queue_exits_immediately_on_peer_hangup_without_spinning() {
        let (client, server) = UnixStream::pair().expect("unix socket pair");
        let connection = Connection::from_socket(client).expect("wayland connection from socket");
        let mut queue = CaptureQueue::new(&connection);
        drop(server);
        let started = Instant::now();
        let result: Result<Option<()>> = queue.next(started + Duration::from_secs(5), |_| None);
        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
