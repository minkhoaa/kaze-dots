#![deny(clippy::unwrap_used)]

use crate::UiState;
use kaze_core::{trim_glibc_heap, CapturedOutputFrame, MonitorState, OutputInfo, SystemEvent};
use memmap2::MmapMut;
use smithay_client_toolkit::reexports::client::backend::ObjectId;
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_buffer,
    wl_output::{Transform as WlTransform, WlOutput},
    wl_shm, wl_shm_pool,
};
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use smithay_client_toolkit::shm::Shm;
use std::collections::HashMap;
use std::fs::File;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, Flags as FrameFlags, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

pub struct ScreencopyShmMarker;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapturePixelFormat {
    Argb8888,
    Xrgb8888,
    Abgr8888,
    Xbgr8888,
    Xbgr2101010,
}

impl CapturePixelFormat {
    pub fn from_wl_shm(fmt: WEnum<wl_shm::Format>) -> Option<Self> {
        match fmt {
            WEnum::Value(wl_shm::Format::Argb8888) => Some(Self::Argb8888),
            WEnum::Value(wl_shm::Format::Xrgb8888) => Some(Self::Xrgb8888),
            WEnum::Value(wl_shm::Format::Abgr8888) => Some(Self::Abgr8888),
            WEnum::Value(wl_shm::Format::Xbgr8888) => Some(Self::Xbgr8888),
            WEnum::Value(wl_shm::Format::Xbgr2101010) => Some(Self::Xbgr2101010),
            _ => None,
        }
    }

    pub fn to_wl_shm(self) -> wl_shm::Format {
        match self {
            Self::Argb8888 => wl_shm::Format::Argb8888,
            Self::Xrgb8888 => wl_shm::Format::Xrgb8888,
            Self::Abgr8888 => wl_shm::Format::Abgr8888,
            Self::Xbgr8888 => wl_shm::Format::Xbgr8888,
            Self::Xbgr2101010 => wl_shm::Format::Xbgr2101010,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTransform {
    Normal,
    Rot90,
    Rot180,
    Rot270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl OutputTransform {
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Rot90 | Self::Rot270 | Self::Flipped90 | Self::Flipped270
        )
    }

    pub fn from_wl(t: WlTransform) -> Self {
        match t {
            WlTransform::_90 => Self::Rot90,
            WlTransform::_180 => Self::Rot180,
            WlTransform::_270 => Self::Rot270,
            WlTransform::Flipped => Self::Flipped,
            WlTransform::Flipped90 => Self::Flipped90,
            WlTransform::Flipped180 => Self::Flipped180,
            WlTransform::Flipped270 => Self::Flipped270,
            _ => Self::Normal,
        }
    }
}

pub fn should_capture_output(name: &str) -> bool {
    !name.trim().is_empty() && name != "kaze-share"
}

/// Normalizes raw SHM accounting for row padding, inversion and output transform
/// into upright straight RGBA pixels `(out_w, out_h, Vec<u8>)`.
pub fn normalize_screencopy_buffer(
    src: &[u8],
    width: u32,
    height: u32,
    stride: u32,
    format: CapturePixelFormat,
    y_invert: bool,
    transform: OutputTransform,
) -> (u32, u32, Vec<u8>) {
    let w = width as usize;
    let h = height as usize;
    let st = (stride as usize).max(w * 4);
    if w == 0 || h == 0 || src.len() < (h - 1) * st + w * 4 {
        return (0, 0, Vec::new());
    }

    let mut upright = vec![0u8; w * h * 4];
    for sy in 0..h {
        let src_y = if y_invert { h - 1 - sy } else { sy };
        let row_off = src_y * st;
        let dst_off = sy * w * 4;
        for sx in 0..w {
            let s = row_off + sx * 4;
            let d = dst_off + sx * 4;
            let (r, g, b, a) = match format {
                CapturePixelFormat::Argb8888 => (src[s + 2], src[s + 1], src[s], src[s + 3]),
                CapturePixelFormat::Xrgb8888 => (src[s + 2], src[s + 1], src[s], 255),
                CapturePixelFormat::Abgr8888 => (src[s], src[s + 1], src[s + 2], src[s + 3]),
                CapturePixelFormat::Xbgr8888 => (src[s], src[s + 1], src[s + 2], 255),
                CapturePixelFormat::Xbgr2101010 => {
                    let word = u32::from_le_bytes([src[s], src[s + 1], src[s + 2], src[s + 3]]);
                    let channel = |shift: u32| (((word >> shift & 1023) * 255 + 511) / 1023) as u8;
                    (channel(0), channel(10), channel(20), 255)
                }
            };
            let straight = |v| {
                if a == 0 || a == 255 {
                    v
                } else {
                    (u16::from(v) * 255 / u16::from(a)).min(255) as u8
                }
            };
            upright[d] = straight(r);
            upright[d + 1] = straight(g);
            upright[d + 2] = straight(b);
            upright[d + 3] = a;
        }
    }

    if transform == OutputTransform::Normal {
        (width, height, upright)
    } else {
        apply_transform(&upright, w, h, transform)
    }
}

fn apply_transform(
    src: &[u8],
    bw: usize,
    bh: usize,
    transform: OutputTransform,
) -> (u32, u32, Vec<u8>) {
    let (out_w, out_h) = if transform.swaps_axes() {
        (bh, bw)
    } else {
        (bw, bh)
    };
    let mut dst = vec![0u8; out_w * out_h * 4];
    for dy in 0..out_h {
        for dx in 0..out_w {
            let (sx, sy) = match transform {
                OutputTransform::Normal => (dx, dy),
                OutputTransform::Rot90 => (bw - 1 - dy, dx),
                OutputTransform::Rot180 => (bw - 1 - dx, bh - 1 - dy),
                OutputTransform::Rot270 => (dy, bh - 1 - dx),
                OutputTransform::Flipped => (bw - 1 - dx, dy),
                OutputTransform::Flipped90 => (dy, dx),
                OutputTransform::Flipped180 => (dx, bh - 1 - dy),
                OutputTransform::Flipped270 => (bw - 1 - dy, bh - 1 - dx),
            };
            let s = (sy * bw + sx) * 4;
            let d = (dy * out_w + dx) * 4;
            dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    (out_w as u32, out_h as u32, dst)
}

/// Samples a straight RGBA pixel at global compositor logical coordinates across
/// multi-monitor frames (supporting negative coordinates and fractional scales `1.0..=2.0`).
pub fn sample_pixel_at_logical(
    frames: &[CapturedOutputFrame],
    logical_x: f32,
    logical_y: f32,
) -> Option<[u8; 4]> {
    for f in frames {
        let fx0 = f.logical_x as f32;
        let fy0 = f.logical_y as f32;
        let fx1 = fx0 + f.logical_w as f32;
        let fy1 = fy0 + f.logical_h as f32;
        if logical_x >= fx0 && logical_x < fx1 && logical_y >= fy0 && logical_y < fy1 {
            if f.logical_w == 0 || f.logical_h == 0 || f.pixel_w == 0 || f.pixel_h == 0 {
                continue;
            }
            let norm_x = ((logical_x - fx0) / f.logical_w as f32).clamp(0.0, 0.999_999);
            let norm_y = ((logical_y - fy0) / f.logical_h as f32).clamp(0.0, 0.999_999);
            let px = ((norm_x * f.pixel_w as f32).floor() as u32).min(f.pixel_w - 1);
            let py = ((norm_y * f.pixel_h as f32).floor() as u32).min(f.pixel_h - 1);
            let idx = ((py * f.pixel_w + px) as usize) * 4;
            if idx + 3 < f.rgba.len() {
                return Some([
                    f.rgba[idx],
                    f.rgba[idx + 1],
                    f.rgba[idx + 2],
                    f.rgba[idx + 3],
                ]);
            }
        }
    }
    None
}

#[derive(Clone)]
pub struct ScreencopyFrameTag {
    pub request_id: u64,
    pub output_name: String,
    pub logical_x: i32,
    pub logical_y: i32,
    pub logical_w: u32,
    pub logical_h: u32,
    pub transform: OutputTransform,
    upright_mode: Option<(u32, u32)>,
}

impl ScreencopyFrameTag {
    pub fn new(
        request_id: u64,
        output: &OutputInfo,
        (wl_transform, wl_mode): (WlTransform, Option<(i32, i32)>),
        native: Option<&MonitorState>,
    ) -> Self {
        let transform = native
            .and_then(|monitor| WlTransform::try_from(monitor.transform?).ok())
            .unwrap_or(wl_transform);
        let transform = OutputTransform::from_wl(transform);
        let mut logical = (output.width.max(1) as u32, output.height.max(1) as u32);
        // wl_output.mode is in panel pixels, independent of the output transform.
        let upright_mode = wl_mode
            .or_else(|| native.map(|monitor| (monitor.width, monitor.height)))
            .filter(|&(w, h)| w > 0 && h > 0)
            .map(|(w, h)| {
                if transform.swaps_axes() {
                    (h as u32, w as u32)
                } else {
                    (w as u32, h as u32)
                }
            });
        if let Some((w, h)) = upright_mode {
            // Use fresh Hyprland scale even if xdg-output still has the old geometry.
            if native.is_some() || w.cmp(&h) != logical.0.cmp(&logical.1) {
                let scale = native
                    .map_or(output.scale as f32, |monitor| monitor.scale)
                    .max(0.1);
                logical = (
                    (w as f32 / scale).round().max(1.0) as u32,
                    (h as f32 / scale).round().max(1.0) as u32,
                );
            }
        }
        Self {
            request_id,
            output_name: output.name.clone(),
            logical_x: output.x,
            logical_y: output.y,
            logical_w: logical.0,
            logical_h: logical.1,
            transform,
            upright_mode,
        }
    }

    fn buffer_transform(&self, width: u32, height: u32) -> OutputTransform {
        // Only a non-square, exact mode match can identify an already-upright quarter turn.
        if self.transform.swaps_axes()
            && width != height
            && self.upright_mode == Some((width, height))
        {
            OutputTransform::Normal
        } else {
            self.transform
        }
    }
}

pub(crate) struct TransientShmBuffer {
    _file: File,
    pub(crate) mmap: MmapMut,
    pub(crate) wl_buf: wl_buffer::WlBuffer,
    wl_pool: wl_shm_pool::WlShmPool,
    pub(crate) byte_len: usize,
}

impl Drop for TransientShmBuffer {
    fn drop(&mut self) {
        self.wl_buf.destroy();
        self.wl_pool.destroy();
    }
}

pub(crate) fn create_transient_shm_buffer(
    shm: &Shm,
    qh: &QueueHandle<UiState>,
    width: u32,
    height: u32,
    stride: u32,
    fmt: CapturePixelFormat,
) -> Option<TransientShmBuffer> {
    let total = i32::try_from(u64::from(stride) * u64::from(height)).ok()?;
    if width == 0 || total == 0 || stride < width.checked_mul(4)? {
        return None;
    }
    // SAFETY: `memfd_create` creates a private anonymous CLOEXEC fd; return value checked `>= 0`.
    let raw_fd = unsafe {
        libc::memfd_create(
            c"kaze-screencopy".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if raw_fd < 0 {
        return None;
    }
    // SAFETY: `raw_fd` is newly created and owned.
    let file = unsafe { File::from(OwnedFd::from_raw_fd(raw_fd)) };
    if file.set_len(total as u64).is_err() {
        return None;
    }
    // SAFETY: `file` is private and sized cleanly to `total`.
    let mmap = unsafe { MmapMut::map_mut(&file).ok()? };
    let wl_pool = shm
        .wl_shm()
        .create_pool(file.as_fd(), total, qh, ScreencopyShmMarker);
    let wl_buf = wl_pool.create_buffer(
        0,
        width as i32,
        height as i32,
        stride as i32,
        fmt.to_wl_shm(),
        qh,
        ScreencopyShmMarker,
    );
    Some(TransientShmBuffer {
        _file: file,
        mmap,
        wl_buf,
        wl_pool,
        byte_len: total as usize,
    })
}

struct ActiveFrame {
    frame: ZwlrScreencopyFrameV1,
    tag: ScreencopyFrameTag,
    format: Option<CapturePixelFormat>,
    width: u32,
    height: u32,
    stride: u32,
    y_invert: bool,
    copy_sent: bool,
    shm_buf: Option<TransientShmBuffer>,
}

impl Drop for ActiveFrame {
    fn drop(&mut self) {
        self.shm_buf.take();
        self.frame.destroy();
    }
}

struct PendingBatch {
    expected: usize,
    frames: Vec<CapturedOutputFrame>,
    error: Option<String>,
}

#[derive(Default)]
pub struct ScreencopyState {
    manager: Option<ZwlrScreencopyManagerV1>,
    batches: HashMap<u64, PendingBatch>,
    in_flight: HashMap<ObjectId, ActiveFrame>,
}

impl ScreencopyState {
    pub fn bind_globals(globals: &GlobalList, qh: &QueueHandle<UiState>) -> Self {
        Self {
            manager: globals
                .bind::<ZwlrScreencopyManagerV1, _, _>(qh, 1..=3, ())
                .ok(),
            batches: HashMap::new(),
            in_flight: HashMap::new(),
        }
    }

    pub fn has_screencopy(&self) -> bool {
        self.manager.is_some()
    }

    pub fn cancel_capture(&mut self) -> Option<u64> {
        if self.batches.is_empty() && self.in_flight.is_empty() {
            return None;
        }
        self.in_flight.clear();
        let id = self.batches.drain().next().map(|(id, _)| id);
        trim_glibc_heap();
        id
    }

    pub fn capture_outputs<'a>(
        &mut self,
        request_id: u64,
        targets: impl Iterator<Item = (ScreencopyFrameTag, &'a WlOutput)>,
        qh: &QueueHandle<UiState>,
    ) -> Result<(), String> {
        // The capture extension accepts one batch at a time.
        self.cancel_capture();
        let Some(ref mgr) = self.manager else {
            return Err("zwlr_screencopy_manager_v1 unavailable".to_string());
        };
        let list: Vec<(ScreencopyFrameTag, &WlOutput)> = targets
            .filter(|(t, _)| should_capture_output(&t.output_name))
            .collect();
        if list.is_empty() {
            return Err("no physical outputs available to capture".to_string());
        }
        self.batches.insert(
            request_id,
            PendingBatch {
                expected: list.len(),
                frames: Vec::with_capacity(list.len()),
                error: None,
            },
        );
        for (tag, wl_out) in list {
            let frame = mgr.capture_output(0, wl_out, qh, tag.request_id);
            let oid = frame.id();
            self.in_flight.insert(
                oid,
                ActiveFrame {
                    frame,
                    tag,
                    format: None,
                    width: 0,
                    height: 0,
                    stride: 0,
                    y_invert: false,
                    copy_sent: false,
                    shm_buf: None,
                },
            );
        }
        Ok(())
    }

    fn finish_frame(
        &mut self,
        oid: &ObjectId,
        ok: bool,
        err_msg: Option<&str>,
        pending_events: &mut Vec<SystemEvent>,
    ) {
        let Some(active) = self.in_flight.remove(oid) else {
            return;
        };
        let req_id = active.tag.request_id;
        let mut out_frame: Option<CapturedOutputFrame> = None;

        if ok {
            if let (Some(fmt), Some(shm_buf)) = (active.format, active.shm_buf.as_ref()) {
                let raw = &shm_buf.mmap[..shm_buf.byte_len];
                let (pw, ph, rgba) = normalize_screencopy_buffer(
                    raw,
                    active.width,
                    active.height,
                    active.stride,
                    fmt,
                    active.y_invert,
                    active.tag.buffer_transform(active.width, active.height),
                );
                if pw > 0 && ph > 0 && !rgba.is_empty() {
                    out_frame = Some(CapturedOutputFrame {
                        output_name: active.tag.output_name.clone(),
                        logical_x: active.tag.logical_x,
                        logical_y: active.tag.logical_y,
                        logical_w: active.tag.logical_w,
                        logical_h: active.tag.logical_h,
                        pixel_w: pw,
                        pixel_h: ph,
                        rgba: Arc::<[u8]>::from(rgba),
                    });
                }
            }
        }
        drop(active);

        let Some(batch) = self.batches.get_mut(&req_id) else {
            return;
        };
        if let Some(frame) = out_frame {
            batch.frames.push(frame);
        } else if batch.error.is_none() {
            batch.error = Some(err_msg.unwrap_or("screencopy capture failed").to_string());
        }

        if batch.error.is_some() || batch.frames.len() >= batch.expected {
            if let Some(completed) = self.batches.remove(&req_id) {
                if let Some(error) = completed.error {
                    self.in_flight
                        .retain(|_, frame| frame.tag.request_id != req_id);
                    pending_events.push(SystemEvent::ScreencopyFailed {
                        request_id: req_id,
                        error,
                    });
                } else {
                    pending_events.push(SystemEvent::ScreencopyReady {
                        request_id: req_id,
                        frames: completed.frames,
                        windows: Vec::new(),
                    });
                }
            }
        }
    }
}

fn try_send_copy(
    active: &mut ActiveFrame,
    shm: &Shm,
    qh: &QueueHandle<UiState>,
) -> Result<(), String> {
    if active.copy_sent {
        return Ok(());
    }
    let Some(fmt) = active.format else {
        return Err("unsupported screencopy pixel format".to_string());
    };
    let Some(shm_buf) =
        create_transient_shm_buffer(shm, qh, active.width, active.height, active.stride, fmt)
    else {
        return Err("failed allocating screencopy memfd".to_string());
    };
    active.frame.copy(&shm_buf.wl_buf);
    active.shm_buf = Some(shm_buf);
    active.copy_sent = true;
    Ok(())
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for UiState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrScreencopyManagerV1,
        _event: <ZwlrScreencopyManagerV1 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ScreencopyShmMarker> for UiState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_shm_pool::WlShmPool,
        _event: wl_shm_pool::Event,
        _data: &ScreencopyShmMarker,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ScreencopyShmMarker> for UiState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        _event: wl_buffer::Event,
        _data: &ScreencopyShmMarker,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, u64> for UiState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        _req_id: &u64,
        conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let oid = proxy.id();
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format,
                width,
                height,
                stride,
            } => {
                if let Some(active) = state.screencopy.in_flight.get_mut(&oid) {
                    if active.format.is_none() {
                        active.format = CapturePixelFormat::from_wl_shm(format);
                        active.width = width;
                        active.height = height;
                        active.stride = stride;
                    }
                    if proxy.version() < 3 {
                        if let Err(err) = try_send_copy(active, &state.shm, qh) {
                            state.screencopy.finish_frame(
                                &oid,
                                false,
                                Some(&err),
                                &mut state.pending_events,
                            );
                        } else {
                            let _ = conn.flush();
                        }
                    }
                }
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => {
                if let Some(active) = state.screencopy.in_flight.get_mut(&oid) {
                    if let Err(err) = try_send_copy(active, &state.shm, qh) {
                        state.screencopy.finish_frame(
                            &oid,
                            false,
                            Some(&err),
                            &mut state.pending_events,
                        );
                    } else {
                        let _ = conn.flush();
                    }
                }
            }
            zwlr_screencopy_frame_v1::Event::Flags {
                flags: WEnum::Value(f),
            } => {
                if let Some(active) = state.screencopy.in_flight.get_mut(&oid) {
                    active.y_invert = f.contains(FrameFlags::YInvert);
                }
            }
            zwlr_screencopy_frame_v1::Event::Ready { .. } => {
                state
                    .screencopy
                    .finish_frame(&oid, true, None, &mut state.pending_events);
            }
            zwlr_screencopy_frame_v1::Event::Failed => {
                state.screencopy.finish_frame(
                    &oid,
                    false,
                    Some("compositor rejected screencopy"),
                    &mut state.pending_events,
                );
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_drops_pixels_from_a_partially_complete_batch() {
        let rgba: Arc<[u8]> = vec![255; 1920 * 1080 * 4].into();
        let pixels = Arc::downgrade(&rgba);
        let mut copy = ScreencopyState::default();
        copy.batches.insert(
            7,
            PendingBatch {
                expected: 2,
                error: None,
                frames: vec![CapturedOutputFrame {
                    output_name: "DP-1".into(),
                    logical_x: 0,
                    logical_y: 0,
                    logical_w: 1920,
                    logical_h: 1080,
                    pixel_w: 1920,
                    pixel_h: 1080,
                    rgba,
                }],
            },
        );
        assert_eq!(copy.cancel_capture(), Some(7));
        assert!(pixels.upgrade().is_none());
        assert_eq!(copy.cancel_capture(), None);
    }

    fn encode_pixel(fmt: CapturePixelFormat, r: u8, g: u8, b: u8, a: u8) -> [u8; 4] {
        match fmt {
            CapturePixelFormat::Argb8888 | CapturePixelFormat::Xrgb8888 => [b, g, r, a],
            CapturePixelFormat::Abgr8888 | CapturePixelFormat::Xbgr8888 => [r, g, b, a],
            CapturePixelFormat::Xbgr2101010 => unreachable!("8-bit test encoder"),
        }
    }

    #[test]
    fn screencopy_does_not_request_cursor_compositing() -> std::io::Result<()> {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use wayland_client::protocol::wl_registry::WlRegistry;

        struct TestState;
        wayland_client::delegate_noop!(TestState: ignore WlRegistry);
        wayland_client::delegate_noop!(TestState: ignore WlOutput);

        let (client, mut server) = UnixStream::pair()?;
        server.set_read_timeout(Some(std::time::Duration::from_secs(1)))?;
        let conn = Connection::from_socket(client).map_err(std::io::Error::other)?;
        let test_queue = conn.new_event_queue::<TestState>();
        let ui_queue = conn.new_event_queue::<UiState>();
        let registry = conn.display().get_registry(&test_queue.handle(), ());
        let output = registry.bind::<WlOutput, _, _>(1, 1, &test_queue.handle(), ());
        let manager = registry.bind::<ZwlrScreencopyManagerV1, _, _>(2, 3, &ui_queue.handle(), ());
        let sender = manager.id().protocol_id();
        let mut capture = ScreencopyState {
            manager: Some(manager),
            ..Default::default()
        };
        let info = OutputInfo::new("Virtual-1", 1920, 1080, 1);
        let tag =
            ScreencopyFrameTag::new(1, &info, (WlTransform::Normal, Some((1920, 1080))), None);
        capture
            .capture_outputs(1, std::iter::once((tag, &output)), &ui_queue.handle())
            .map_err(std::io::Error::other)?;
        conn.flush().map_err(std::io::Error::other)?;

        // Skip get_registry and the two binds, then check the real capture_output request.
        for _ in 0..4 {
            let mut header = [0; 8];
            server.read_exact(&mut header)?;
            let object = u32::from_ne_bytes(header[..4].try_into().expect("object id"));
            let opcode = u16::from_ne_bytes(header[4..6].try_into().expect("opcode"));
            let size = u16::from_ne_bytes(header[6..].try_into().expect("size"));
            let mut body = vec![0; usize::from(size) - header.len()];
            server.read_exact(&mut body)?;
            if object == sender {
                assert_eq!(opcode, 0);
                assert_eq!(body.len(), 12);
                assert_eq!(body[4..8], 0i32.to_ne_bytes()); // overlay_cursor
                assert_eq!(body[8..], output.id().protocol_id().to_ne_bytes());
                return Ok(());
            }
        }
        Err(std::io::Error::other("no screencopy request sent"))
    }

    #[test]
    fn decodes_hyprland_ten_bit_shm() {
        let signal = 1023u32 | (512 << 10) | (4 << 20);
        let (_, _, rgba) = normalize_screencopy_buffer(
            &signal.to_le_bytes(),
            1,
            1,
            4,
            CapturePixelFormat::Xbgr2101010,
            false,
            OutputTransform::Normal,
        );
        assert_eq!(rgba, [255, 128, 1, 255]);
    }

    #[test]
    fn normalizes_all_formats_for_exact_e61919_and_y_invert() {
        for fmt in [
            CapturePixelFormat::Argb8888,
            CapturePixelFormat::Xrgb8888,
            CapturePixelFormat::Abgr8888,
            CapturePixelFormat::Xbgr8888,
        ] {
            let mut raw = Vec::new();
            // Row 0 = blue, Row 1 = #E61919
            raw.extend_from_slice(&encode_pixel(fmt, 0, 0, 255, 255));
            raw.extend_from_slice(&encode_pixel(fmt, 0, 0, 0, 255));
            raw.extend_from_slice(&encode_pixel(fmt, 230, 25, 25, 255));
            raw.extend_from_slice(&encode_pixel(fmt, 10, 20, 30, 255));

            let (w, h, rgba) =
                normalize_screencopy_buffer(&raw, 2, 2, 8, fmt, true, OutputTransform::Normal);
            assert_eq!((w, h), (2, 2));
            // With YInvert, row 1 becomes top row (y=0, x=0) -> #E61919
            assert_eq!(&rgba[0..4], &[230, 25, 25, 255]);
        }
    }

    #[test]
    fn applies_non_swapping_transforms_and_falls_back_to_wayland_mode() {
        let output = OutputInfo::new("Virtual-1", 1920, 1080, 1);
        for (wl, expected) in [
            (WlTransform::_180, OutputTransform::Rot180),
            (WlTransform::Flipped, OutputTransform::Flipped),
            (WlTransform::Flipped180, OutputTransform::Flipped180),
            (WlTransform::_270, OutputTransform::Rot270),
        ] {
            let tag = ScreencopyFrameTag::new(1, &output, (wl, Some((1920, 1080))), None);
            assert_eq!(tag.buffer_transform(1920, 1080), expected);
        }
    }

    #[test]
    fn wayland_quarter_turns_use_live_geometry_and_exact_panel_dimensions() {
        let output = OutputInfo::new("Virtual-1", 1080, 1920, 1);
        for wl_transform in [
            WlTransform::_90,
            WlTransform::_270,
            WlTransform::Flipped90,
            WlTransform::Flipped270,
        ] {
            let tag = ScreencopyFrameTag::new(1, &output, (wl_transform, Some((1920, 1080))), None);
            assert_eq!(
                tag.buffer_transform(1920, 1080),
                OutputTransform::from_wl(wl_transform)
            );
            assert_eq!(tag.buffer_transform(1080, 1920), OutputTransform::Normal);
        }
    }

    #[test]
    fn rotates_native_hyprland_pixels_even_with_stale_wayland_geometry() {
        let mut landscape = OutputInfo::new("Virtual-1", 1920, 1080, 1);
        landscape.x = -864;
        let native = MonitorState {
            // Do not let a native snapshot in transformed coordinates replace the panel mode.
            width: 1080,
            height: 1920,
            scale: 1.25,
            transform: Some(1),
            ..Default::default()
        };
        let tag = ScreencopyFrameTag::new(
            1,
            &landscape,
            (WlTransform::Normal, Some((1920, 1080))),
            Some(&native),
        );
        assert_eq!((tag.logical_x, tag.logical_y), (-864, 0));
        assert_eq!((tag.logical_w, tag.logical_h), (864, 1536));
        assert_eq!(tag.buffer_transform(1080, 1920), OutputTransform::Normal);
        assert_eq!(tag.buffer_transform(864, 1536), OutputTransform::Rot90);

        let mut raw = vec![0; 1920 * 1080 * 4];
        let top_right = (1920 * 1080 - 1) * 4; // YInvert puts this at the top-right.
        raw[top_right..top_right + 4].copy_from_slice(&[255, 0, 0, 255]);
        raw[..4].copy_from_slice(&[0, 255, 0, 255]);
        let (width, height, pixels) = normalize_screencopy_buffer(
            &raw,
            1920,
            1080,
            1920 * 4,
            CapturePixelFormat::Xbgr8888,
            true,
            tag.buffer_transform(1920, 1080),
        );
        assert_eq!((width, height), (1080, 1920));
        assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&pixels[pixels.len() - 4..], &[0, 255, 0, 255]);
    }

    #[test]
    fn handles_all_eight_output_transforms_cleanly() {
        // 2x3 image with unique pixels so every cell identifies its exact coordinates.
        let src: Vec<u8> = (0u8..6).flat_map(|i| [i * 30, i, 255 - i, 255]).collect();
        let all = [
            (OutputTransform::Normal, (2, 3), 0),
            (OutputTransform::Rot90, (3, 2), 1),
            (OutputTransform::Rot180, (2, 3), 5),
            (OutputTransform::Rot270, (3, 2), 4),
            (OutputTransform::Flipped, (2, 3), 1),
            (OutputTransform::Flipped90, (3, 2), 0),
            (OutputTransform::Flipped180, (2, 3), 4),
            (OutputTransform::Flipped270, (3, 2), 5),
        ];
        for (tr, expected_dims, expected_tl_id) in all {
            let (ow, oh, out) =
                normalize_screencopy_buffer(&src, 2, 3, 8, CapturePixelFormat::Abgr8888, false, tr);
            assert_eq!((ow, oh), expected_dims, "transform {tr:?}");
            assert_eq!(out[1], expected_tl_id, "top-left pixel mismatch for {tr:?}");
        }
    }

    #[test]
    fn samples_negative_multi_monitor_and_fractional_scales() {
        // Left monitor at x=-1536 (1.25 scale, 1920px -> 1536 logical)
        // Right monitor at x=0 (1.5 scale, 1920px -> 1280 logical)
        let mut left = vec![0u8; 4 * 4 * 4];
        left[0..4].copy_from_slice(&[230, 25, 25, 255]);
        let mut right = vec![0u8; 4 * 4 * 4];
        let br = (3 * 4 + 3) * 4;
        right[br..br + 4].copy_from_slice(&[10, 20, 30, 255]);

        let frames = vec![
            CapturedOutputFrame {
                output_name: "DP-1".into(),
                logical_x: -1536,
                logical_y: 0,
                logical_w: 1536,
                logical_h: 864,
                pixel_w: 4,
                pixel_h: 4,
                rgba: Arc::<[u8]>::from(left),
            },
            CapturedOutputFrame {
                output_name: "DP-2".into(),
                logical_x: 0,
                logical_y: 0,
                logical_w: 1280,
                logical_h: 720,
                pixel_w: 4,
                pixel_h: 4,
                rgba: Arc::<[u8]>::from(right),
            },
        ];

        assert_eq!(
            sample_pixel_at_logical(&frames, -1536.0, 0.0),
            Some([230, 25, 25, 255])
        );
        assert_eq!(
            sample_pixel_at_logical(&frames, 1279.0, 719.0),
            Some([10, 20, 30, 255])
        );
        assert!(!should_capture_output("kaze-share"));
        assert!(should_capture_output("DP-1"));
    }
}
