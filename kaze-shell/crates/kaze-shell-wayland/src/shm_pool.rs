use kaze_render::{RenderError, Scene, SoftwareRenderer};
use memmap2::{MmapMut, MmapOptions};
use std::{
    fs::File,
    io,
    os::fd::{AsFd, AsRawFd, FromRawFd, RawFd},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ShmPoolError {
    #[error("invalid buffer dimensions")]
    InvalidDimensions,
    #[error("shared memory operation failed: {0}")]
    Io(#[from] io::Error),
    #[error("rendering failed: {0}")]
    Render(#[from] RenderError),
    #[error("buffer size overflow")]
    SizeOverflow,
}

pub struct ShmSlot {
    file: File,
    map: MmapMut,
    pub width: u32,
    pub height: u32,
    pub stride: i32,
}

impl ShmSlot {
    pub const MAX_BYTES: usize = 64 * 1024 * 1024;

    pub fn new(width: u32, height: u32) -> Result<Self, ShmPoolError> {
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err(ShmPoolError::InvalidDimensions);
        }
        let stride = width.checked_mul(4).ok_or(ShmPoolError::SizeOverflow)?;
        let size = usize::try_from(stride)
            .map_err(|_| ShmPoolError::SizeOverflow)?
            .checked_mul(usize::try_from(height).map_err(|_| ShmPoolError::SizeOverflow)?)
            .ok_or(ShmPoolError::SizeOverflow)?;
        if size > Self::MAX_BYTES {
            return Err(ShmPoolError::SizeOverflow);
        }
        let name =
            std::ffi::CString::new("kaze-wayland").map_err(|_| ShmPoolError::InvalidDimensions)?;
        let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(u64::try_from(size).map_err(|_| ShmPoolError::SizeOverflow)?)?;
        let map = unsafe { MmapOptions::new().len(size).map_mut(&file)? };
        Ok(Self {
            file,
            map,
            width,
            height,
            stride: i32::try_from(stride).map_err(|_| ShmPoolError::SizeOverflow)?,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }
    pub fn borrowed_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.file.as_fd()
    }
    pub fn bytes(&self) -> &[u8] {
        &self.map
    }
    pub fn render(&mut self, scene: &Scene, scale: f32) -> Result<(), ShmPoolError> {
        let pixels = SoftwareRenderer::new(scale).render_argb8888(scene, None)?;
        if pixels.len() != self.map.len() {
            return Err(ShmPoolError::InvalidDimensions);
        }
        self.map.copy_from_slice(&pixels);
        Ok(())
    }
    pub fn render_fitted(&mut self, scene: &Scene, scale: f32) -> Result<(), ShmPoolError> {
        let scaled_w = ((scene.width.max(1) as f32) * scale).round().max(1.0) as u32;
        let scaled_h = ((scene.height.max(1) as f32) * scale).round().max(1.0) as u32;
        if scaled_w == self.width && scaled_h == self.height {
            return self.render(scene, scale);
        }
        let mut fitted = Scene::new(self.width, self.height);
        fitted.commands = scene.commands.clone();
        fitted.transition = scene.transition.clone();
        self.render(&fitted, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_fitted_handles_rotated_dimensions() {
        let mut slot = ShmSlot::new(108, 192).expect("shm slot");
        let scene = Scene::new(192, 108);
        assert!(slot.render_fitted(&scene, 108.0 / 192.0).is_ok());
    }
}
