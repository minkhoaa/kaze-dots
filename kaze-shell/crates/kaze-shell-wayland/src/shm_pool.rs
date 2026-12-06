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
    pub fn clear_transparent(&mut self) {
        self.map.fill(0);
    }
    pub fn render(&mut self, scene: &Scene, scale: f32) -> Result<(), ShmPoolError> {
        let pixels = SoftwareRenderer::new(scale).render_argb8888(scene, None)?;
        let scene_w = scene
            .paint_scene
            .as_ref()
            .map_or(scene.width, |ps| ps.width);
        let effective_scale = if scene.paint_scene.is_some() {
            scale.clamp(0.01, 16.0)
        } else {
            scale
        };
        let src_w = ((scene_w as f32) * effective_scale)
            .ceil()
            .clamp(1.0, 16384.0) as usize;
        let dst_w = self.width as usize;
        let dst_h = self.height as usize;
        if src_w == dst_w && pixels.len() == self.map.len() {
            self.map.copy_from_slice(&pixels);
            return Ok(());
        }
        let src_h = if src_w > 0 {
            pixels.len() / (src_w * 4)
        } else {
            0
        };
        self.map.fill(0);
        let copy_w = src_w.min(dst_w) * 4;
        let copy_h = src_h.min(dst_h);
        for y in 0..copy_h {
            let s0 = y * src_w * 4;
            let d0 = y * dst_w * 4;
            if s0 + copy_w <= pixels.len() && d0 + copy_w <= self.map.len() {
                self.map[d0..d0 + copy_w].copy_from_slice(&pixels[s0..s0 + copy_w]);
            }
        }
        Ok(())
    }
    pub fn render_fitted(&mut self, scene: &Scene, scale: f32) -> Result<(), ShmPoolError> {
        self.render(scene, scale)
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

    #[test]
    fn render_fractional_scale_matches_ceil_stride_without_row_skew() {
        let mut slot = ShmSlot::new(46, 13).expect("shm slot");
        let mut scene = Scene::new(37, 10);
        scene.push(kaze_render::RenderCommand::Rect {
            rect: kaze_render::Rect::new(16.0, 0.0, 8.0, 10.0),
            color: kaze_render::Color::rgba(255, 255, 255, 255),
        });
        assert!(slot.render(&scene, 1.25).is_ok());
        let bytes = slot.bytes();
        let stride = 46 * 4;
        for row in [0usize, 5, 10] {
            let left = row * stride + 2 * 4;
            let inside = row * stride + 24 * 4;
            assert_eq!(bytes[left + 3], 0);
            assert_eq!(bytes[inside + 3], 255);
        }
    }
}
