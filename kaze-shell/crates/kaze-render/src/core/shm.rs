use memmap2::{MmapMut, MmapOptions};
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::fd::FromRawFd;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ShmError {
    #[error("invalid buffer dimensions")]
    InvalidDimensions,
    #[error("shared memory operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("buffer size overflow")]
    SizeOverflow,
}

pub struct ShmBuffer {
    file: File,
    map: MmapMut,
    width: u32,
    height: u32,
    stride: u32,
}

impl ShmBuffer {
    fn allocate(width: u32, height: u32) -> Result<Self, ShmError> {
        if width == 0 || height == 0 {
            return Err(ShmError::InvalidDimensions);
        }
        let stride = width.checked_mul(4).ok_or(ShmError::SizeOverflow)?;
        let length = usize::try_from(stride)
            .map_err(|_| ShmError::SizeOverflow)?
            .checked_mul(usize::try_from(height).map_err(|_| ShmError::SizeOverflow)?)
            .ok_or(ShmError::SizeOverflow)?;
        let name = std::ffi::CString::new("kaze-shm").map_err(|_| ShmError::InvalidDimensions)?;
        let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(u64::try_from(length).map_err(|_| ShmError::SizeOverflow)?)?;
        let map = unsafe { MmapOptions::new().len(length).map_mut(&file)? };
        Ok(Self {
            file,
            map,
            width,
            height,
            stride,
        })
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn stride(&self) -> u32 {
        self.stride
    }
    pub fn fd(&self) -> std::os::fd::RawFd {
        std::os::fd::AsRawFd::as_raw_fd(&self.file)
    }
    pub fn bytes(&self) -> &[u8] {
        &self.map
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.map
    }
    pub fn copy_rgba(&mut self, rgba: &[u8]) -> Result<(), ShmError> {
        if rgba.len() != self.map.len() {
            return Err(ShmError::InvalidDimensions);
        }
        let (source_pixels, _) = rgba.as_chunks::<4>();
        let (target_pixels, _) = self.map.as_chunks_mut::<4>();
        for (source, target) in source_pixels.iter().zip(target_pixels.iter_mut()) {
            let alpha = u16::from(source[3]);
            target[0] = ((u16::from(source[2]) * alpha + 127) / 255) as u8;
            target[1] = ((u16::from(source[1]) * alpha + 127) / 255) as u8;
            target[2] = ((u16::from(source[0]) * alpha + 127) / 255) as u8;
            target[3] = source[3];
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct ShmBufferPool {
    buffers: VecDeque<ShmBuffer>,
    capacity: usize,
}

impl ShmBufferPool {
    pub fn new(capacity: usize) -> Self {
        Self {
            buffers: VecDeque::new(),
            capacity,
        }
    }
    pub fn acquire(&mut self, width: u32, height: u32) -> Result<ShmBuffer, ShmError> {
        if let Some(index) = self
            .buffers
            .iter()
            .position(|buffer| buffer.width == width && buffer.height == height)
        {
            return self
                .buffers
                .remove(index)
                .ok_or(ShmError::InvalidDimensions);
        }
        ShmBuffer::allocate(width, height)
    }
    pub fn release(&mut self, buffer: ShmBuffer) {
        if self.capacity > 0 && self.buffers.len() < self.capacity {
            self.buffers.push_back(buffer);
        }
    }
    pub fn len(&self) -> usize {
        self.buffers.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }
}
