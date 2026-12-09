use crate::{canvas, CaptureError, Result, ScreencopyImage};
use memmap2::{MmapMut, MmapOptions};
use std::{
    fs::File,
    io,
    os::fd::{AsFd, BorrowedFd, FromRawFd},
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Argb,
    Xrgb,
    Abgr,
    Xbgr,
    Rgb,
    Bgr,
    Argb2101010,
    Xrgb2101010,
    Abgr2101010,
    Xbgr2101010,
    Rgba1010102,
    Rgbx1010102,
    Bgra1010102,
    Bgrx1010102,
}

impl PixelFormat {
    pub fn from_shm(value: u32) -> Result<Self> {
        use PixelFormat::*;
        Ok(match value.to_le_bytes() {
            [0, 0, 0, 0] | [b'A', b'R', b'2', b'4'] => Argb,
            [1, 0, 0, 0] | [b'X', b'R', b'2', b'4'] => Xrgb,
            [b'A', b'B', b'2', b'4'] => Abgr,
            [b'X', b'B', b'2', b'4'] => Xbgr,
            [b'B', b'G', b'2', b'4'] => Rgb,
            [b'R', b'G', b'2', b'4'] => Bgr,
            [b'A', b'R', b'3', b'0'] => Argb2101010,
            [b'X', b'R', b'3', b'0'] => Xrgb2101010,
            [b'A', b'B', b'3', b'0'] => Abgr2101010,
            [b'X', b'B', b'3', b'0'] => Xbgr2101010,
            [b'R', b'A', b'3', b'0'] => Rgba1010102,
            [b'R', b'X', b'3', b'0'] => Rgbx1010102,
            [b'B', b'A', b'3', b'0'] => Bgra1010102,
            [b'B', b'X', b'3', b'0'] => Bgrx1010102,
            _ => return Err(CaptureError::Format(value)),
        })
    }
    pub fn bytes(self) -> usize {
        if matches!(self, Self::Rgb | Self::Bgr) {
            3
        } else {
            4
        }
    }
    pub fn preference(self) -> u8 {
        match self {
            Self::Argb => 6,
            Self::Abgr => 5,
            Self::Xrgb => 4,
            Self::Xbgr => 3,
            Self::Argb2101010 | Self::Abgr2101010 | Self::Rgba1010102 | Self::Bgra1010102 => 2,
            Self::Xrgb2101010
            | Self::Xbgr2101010
            | Self::Rgbx1010102
            | Self::Bgrx1010102
            | Self::Rgb
            | Self::Bgr => 1,
        }
    }
    fn rgba(self, p: &[u8]) -> [u8; 4] {
        use PixelFormat::*;
        match self {
            Argb => [p[2], p[1], p[0], p[3]],
            Xrgb | Bgr => [p[2], p[1], p[0], 255],
            Abgr => [p[0], p[1], p[2], p[3]],
            Xbgr | Rgb => [p[0], p[1], p[2], 255],
            f => {
                let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                let (color, a) =
                    if matches!(f, Rgba1010102 | Rgbx1010102 | Bgra1010102 | Bgrx1010102) {
                        (v >> 2, v & 3)
                    } else {
                        (v, v >> 30)
                    };
                let (mut r, g, mut b) = (
                    ((color >> 22) & 255) as u8,
                    ((color >> 12) & 255) as u8,
                    ((color >> 2) & 255) as u8,
                );
                if matches!(f, Abgr2101010 | Xbgr2101010 | Bgra1010102 | Bgrx1010102) {
                    std::mem::swap(&mut r, &mut b);
                }
                [
                    r,
                    g,
                    b,
                    if matches!(f, Argb2101010 | Abgr2101010 | Rgba1010102 | Bgra1010102) {
                        (a * 85) as u8
                    } else {
                        255
                    },
                ]
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BufferSpec {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: u32,
}

impl BufferSpec {
    fn checked(self) -> Result<(PixelFormat, usize)> {
        let format = PixelFormat::from_shm(self.format)?;
        let size = u64::from(self.stride) * u64::from(self.height);
        if self.width == 0
            || self.height == 0
            || u64::from(self.width) * format.bytes() as u64 > u64::from(self.stride)
            || size > 512 * 1024 * 1024
        {
            return Err(CaptureError::Geometry);
        }
        Ok((format, size as usize))
    }
    pub fn decode(
        self,
        bytes: &[u8],
        y_invert: bool,
        premultiplied: bool,
    ) -> Result<ScreencopyImage> {
        let (format, size) = self.checked()?;
        let bytes = bytes.get(..size).ok_or(CaptureError::Geometry)?;
        let mut image = canvas(self.width, self.height)?;
        for (y, row) in image
            .as_mut()
            .chunks_exact_mut(self.width as usize * 4)
            .enumerate()
        {
            let src_y = if y_invert {
                self.height as usize - 1 - y
            } else {
                y
            };
            let start = src_y * self.stride as usize;
            for (dst, src) in row
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bytes[start..start + self.stride as usize].chunks_exact(format.bytes()))
            {
                let mut p = format.rgba(src);
                if premultiplied && p[3] != 255 {
                    let a = u32::from(p[3]);
                    for c in &mut p[..3] {
                        *c = (u32::from(*c) * 255 + a / 2)
                            .checked_div(a)
                            .unwrap_or(0)
                            .min(255) as u8;
                    }
                }
                dst.copy_from_slice(&p);
            }
        }
        Ok(image)
    }
}

pub struct ShmBuffer {
    spec: BufferSpec,
    file: File,
    mapping: MmapMut,
}

impl ShmBuffer {
    pub fn allocate(spec: BufferSpec) -> Result<Self> {
        let (_, size) = spec.checked()?;
        let fd = unsafe {
            libc::memfd_create(
                c"kaze-capture".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(size as u64)?;
        if unsafe {
            libc::fcntl(
                fd,
                libc::F_ADD_SEALS,
                libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL,
            )
        } < 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let mapping = unsafe { MmapOptions::new().len(size).map_mut(&file)? };
        Ok(Self {
            spec,
            file,
            mapping,
        })
    }
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
    pub fn spec(&self) -> BufferSpec {
        self.spec
    }
    pub fn len(&self) -> usize {
        self.mapping.len()
    }
    pub fn is_empty(&self) -> bool {
        self.mapping.is_empty()
    }
    pub fn decode(&self, y_invert: bool, premultiplied: bool) -> Result<ScreencopyImage> {
        self.spec.decode(&self.mapping, y_invert, premultiplied)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FrameEvent {
    Buffer(BufferSpec),
    BufferDone,
    Flags { y_invert: bool },
    Ready,
    Failed,
}

pub trait FrameTransport {
    fn copy(&mut self, buffer: &ShmBuffer) -> Result<()>;
}

pub struct ScreencopyCapture {
    version: u32,
    deadline: Instant,
    spec: Option<BufferSpec>,
    best_rank: u8,
    fallback_spec: Option<BufferSpec>,
    buffer: Option<ShmBuffer>,
    y_invert: bool,
    finished: bool,
}

impl ScreencopyCapture {
    pub fn new(version: u32, deadline: Instant) -> Self {
        Self {
            version,
            deadline,
            spec: None,
            best_rank: 0,
            fallback_spec: None,
            buffer: None,
            y_invert: false,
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
        event: FrameEvent,
        transport: &mut impl FrameTransport,
        now: Instant,
    ) -> Result<Option<ScreencopyImage>> {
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
        event: FrameEvent,
        transport: &mut impl FrameTransport,
    ) -> Result<Option<ScreencopyImage>> {
        match event {
            FrameEvent::Buffer(spec) => {
                if let Ok((format, _)) = spec.checked() {
                    let rank = format.preference();
                    if self.spec.is_none() || rank > self.best_rank {
                        self.spec = Some(spec);
                        self.best_rank = rank;
                    }
                } else {
                    self.fallback_spec = Some(spec);
                }
                if self.version < 3 {
                    self.copy(transport)?;
                }
            }
            FrameEvent::BufferDone => self.copy(transport)?,
            FrameEvent::Flags { y_invert } => self.y_invert = y_invert,
            FrameEvent::Ready => {
                return Ok(Some(
                    self.buffer
                        .as_ref()
                        .ok_or(CaptureError::Unavailable)?
                        .decode(self.y_invert, false)?,
                ))
            }
            FrameEvent::Failed => {
                return Err(CaptureError::Protocol("screencopy frame failed".into()))
            }
        }
        Ok(None)
    }
    fn copy(&mut self, transport: &mut impl FrameTransport) -> Result<()> {
        if self.buffer.is_none() {
            let chosen = self
                .spec
                .or(self.fallback_spec)
                .ok_or(CaptureError::Unavailable)?;
            let buffer = ShmBuffer::allocate(chosen)?;
            transport.copy(&buffer)?;
            self.buffer = Some(buffer);
        }
        Ok(())
    }
}
