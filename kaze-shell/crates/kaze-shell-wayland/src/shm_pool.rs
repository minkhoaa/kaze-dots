use kaze_render::{RenderError, Scene, SoftwareRenderer};
use std::{
    fs::File,
    io,
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd},
        unix::fs::FileExt,
    },
};
use thiserror::Error;

pub(crate) const MAX_SLOTS_PER_SURFACE: usize = 3;
pub(crate) const MAX_TOTAL_SHM_BYTES: usize = 256 * 1024 * 1024;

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
    len: usize,
    pub width: u32,
    pub height: u32,
    pub stride: i32,
}

impl ShmSlot {
    pub const MAX_BYTES: usize = 64 * 1024 * 1024;

    pub(crate) fn layout(width: u32, height: u32) -> Result<(i32, usize), ShmPoolError> {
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
        let stride = i32::try_from(stride).map_err(|_| ShmPoolError::SizeOverflow)?;
        Ok((stride, size))
    }

    pub fn new(width: u32, height: u32) -> Result<Self, ShmPoolError> {
        let (stride, size) = Self::layout(width, height)?;
        let fd = unsafe {
            libc::memfd_create(
                c"kaze-wayland".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(u64::try_from(size).map_err(|_| ShmPoolError::SizeOverflow)?)?;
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
        Ok(Self {
            file,
            len: size,
            width,
            height,
            stride,
        })
    }

    pub(crate) fn borrowed_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
    pub fn byte_len(&self) -> usize {
        self.len
    }
    pub fn read_bytes(&self) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; self.len];
        self.file.read_exact_at(&mut bytes, 0)?;
        Ok(bytes)
    }
    pub fn clear_transparent(&mut self) -> io::Result<()> {
        static ZEROS: [u8; 65536] = [0; 65536];
        for offset in (0..self.len).step_by(ZEROS.len()) {
            let count = (self.len - offset).min(ZEROS.len());
            self.file.write_all_at(&ZEROS[..count], offset as u64)?;
        }
        Ok(())
    }
    pub fn render(&mut self, scene: &Scene, scale: f32) -> Result<(), ShmPoolError> {
        let mut pixmap = SoftwareRenderer::new(scale).render(scene, None)?;
        let src_stride = pixmap.width() as usize * 4;
        let dst_stride = self.stride as usize;
        if dst_stride.checked_mul(self.height as usize) != Some(self.len) {
            return Err(ShmPoolError::InvalidDimensions);
        }
        if src_stride < dst_stride || pixmap.height() < self.height {
            self.clear_transparent()?;
        }
        let pixels = pixmap.data_mut();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        if src_stride == dst_stride {
            self.file
                .write_all_at(&pixels[..pixels.len().min(self.len)], 0)?;
        } else {
            let row_bytes = src_stride.min(dst_stride);
            for (offset, row) in (0..self.len)
                .step_by(dst_stride)
                .zip(pixels.chunks_exact(src_stride))
            {
                self.file.write_all_at(&row[..row_bytes], offset as u64)?;
            }
        }
        if let Some(handoff) = scene
            .transition
            .as_ref()
            .and_then(|tr| tr.shm_handoff.upgrade())
        {
            handoff.replace_bgra((pixmap.data().len() <= Self::MAX_BYTES).then_some(pixmap));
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
    fn slot_memfd_has_fixed_size_and_final_seals() -> Result<(), ShmPoolError> {
        let slot = ShmSlot::new(2, 2)?;
        let seals = unsafe { libc::fcntl(slot.borrowed_fd().as_raw_fd(), libc::F_GET_SEALS) };
        let required = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        assert!(seals >= 0 && seals & required == required);
        assert_eq!(slot.byte_len(), 16);
        Ok(())
    }

    #[test]
    fn render_clears_padding_and_readback_survives_clear() -> Result<(), ShmPoolError> {
        let mut slot = ShmSlot::new(4, 4)?;
        slot.file.write_all_at(&[255; 64], 0)?;
        let mut scene = Scene::new(3, 3);
        scene.push(kaze_render::RenderCommand::Rect {
            rect: kaze_render::Rect::new(0.0, 0.0, 3.0, 3.0),
            color: kaze_render::Color::rgba(255, 0, 0, 255),
        });
        slot.render(&scene, 1.0)?;
        let frame = slot.read_bytes()?;
        slot.clear_transparent()?;
        let rows = frame.as_chunks::<16>().0;
        assert_eq!(&rows[1][4..8], &[0, 0, 255, 255]);
        for row in rows {
            assert_eq!(&row[12..], &[0; 4]);
        }
        assert_eq!(rows[3], [0; 16]);
        assert_eq!(slot.read_bytes()?, [0; 64]);
        Ok(())
    }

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
        let bytes = slot.read_bytes().expect("read rendered pixels");
        let stride = 46 * 4;
        for row in [0usize, 5, 10] {
            let left = row * stride + 2 * 4;
            let inside = row * stride + 24 * 4;
            assert_eq!(bytes[left + 3], 0);
            assert_eq!(bytes[inside + 3], 255);
        }
    }

    #[test]
    fn handoff_keeps_full_rgba_raster_when_the_shm_stride_is_fitted() -> Result<(), ShmPoolError> {
        use kaze_render::{scene::ShmHandoff, Color, Rect, RenderCommand, SurfaceTransition};
        use std::sync::Arc;

        let handoff = Arc::new(ShmHandoff::default());
        let mut scene = Scene::new(37, 10).with_transition(SurfaceTransition {
            shm_handoff: Arc::downgrade(&handoff),
            opacity: 0.61,
            ..Default::default()
        });
        scene.push(RenderCommand::Rect {
            rect: Rect::new(0.0, 0.0, 37.0, 10.0),
            color: Color::rgba(19, 73, 91, 173),
        });
        let original = SoftwareRenderer::new(1.25).render(&scene, None)?;
        for (w, h) in [(46, 13), (49, 14)] {
            let mut slot = ShmSlot::new(w, h)?;
            slot.render_fitted(&scene, 1.25)?;
            let frame = handoff.take_rgba().expect("completed software frame");
            assert!(frame.data() == original.data());
            assert!(handoff.take_rgba().is_none());
        }
        Ok(())
    }

    #[test]
    fn render_clamped_high_scale_uses_actual_pixmap_stride_without_skew() {
        let mut slot = ShmSlot::new(64, 32).expect("shm slot");
        let mut scene = Scene::new(4, 2);
        scene.push(kaze_render::RenderCommand::Rect {
            rect: kaze_render::Rect::new(2.0, 0.0, 2.0, 2.0),
            color: kaze_render::Color::rgba(255, 0, 0, 255),
        });
        assert!(slot.render(&scene, 20.0).is_ok());
        let bytes = slot.read_bytes().expect("read rendered pixels");
        let stride = 64 * 4;
        for row in [0usize, 15, 31] {
            let left = row * stride + 4 * 4;
            let right = row * stride + 40 * 4;
            assert_eq!(bytes[left + 3], 0);
            assert_eq!(&bytes[right..right + 4], &[0, 0, 255, 255]);
        }
    }
}
