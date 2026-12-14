use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::FileExt;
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
    bytes: Vec<u8>,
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
        let fd = unsafe {
            libc::memfd_create(
                c"kaze-shm".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(u64::try_from(length).map_err(|_| ShmError::SizeOverflow)?)?;
        if unsafe {
            libc::fcntl(
                file.as_raw_fd(),
                libc::F_ADD_SEALS,
                libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL,
            )
        } < 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).map_err(io::Error::other)?;
        bytes.resize(length, 0);
        Ok(Self {
            file,
            bytes,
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
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn copy_rgba(&mut self, rgba: &[u8]) -> Result<(), ShmError> {
        if rgba.len() != self.bytes.len() {
            return Err(ShmError::InvalidDimensions);
        }
        let (source_pixels, _) = rgba.as_chunks::<4>();
        let (target_pixels, _) = self.bytes.as_chunks_mut::<4>();
        for (source, target) in source_pixels.iter().zip(target_pixels.iter_mut()) {
            let alpha = u16::from(source[3]);
            target[0] = ((u16::from(source[2]) * alpha + 127) / 255) as u8;
            target[1] = ((u16::from(source[1]) * alpha + 127) / 255) as u8;
            target[2] = ((u16::from(source[0]) * alpha + 127) / 255) as u8;
            target[3] = source[3];
        }
        self.file.write_all_at(&self.bytes, 0)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_memfd_does_not_alias_rendered_bytes() -> Result<(), ShmError> {
        let mut buffer = ShmBuffer::allocate(1, 1)?;
        let seals = unsafe { libc::fcntl(buffer.file.as_raw_fd(), libc::F_GET_SEALS) };
        let required = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        assert!(seals >= 0 && seals & required == required);

        buffer.copy_rgba(&[200, 100, 50, 128])?;
        let bytes = buffer.bytes();
        let mut stored = [0; 4];
        buffer.file.read_exact_at(&mut stored, 0)?;
        assert_eq!(stored, bytes);
        buffer.file.write_all_at(&[0; 4], 0)?;
        assert_eq!(bytes, &[25, 50, 100, 128]);
        Ok(())
    }
}
