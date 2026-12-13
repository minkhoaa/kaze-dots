use std::collections::HashMap;
use std::ffi::c_void;

use crate::core::Texture;

use super::loader::{
    GLint, GLsizei, GLuint, GlesApi, GL_ALPHA, GL_CLAMP_TO_EDGE, GL_LINEAR, GL_NEAREST,
    GL_NO_ERROR, GL_RGBA, GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_TEXTURE_MIN_FILTER,
    GL_TEXTURE_WRAP_S, GL_TEXTURE_WRAP_T, GL_UNPACK_ALIGNMENT, GL_UNSIGNED_BYTE,
};

pub const ALPHA_ATLAS_SIZE: u32 = 1024;
pub const MAX_RGBA_CACHE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AtlasStats {
    pub alpha_entries: usize,
    pub rgba_entries: usize,
    pub alpha_bytes: usize,
    pub rgba_bytes: usize,
    pub alpha_resets: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AtlasRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl AtlasRegion {
    pub fn uv(self, atlas_w: u32, atlas_h: u32) -> [f32; 4] {
        let aw = atlas_w.max(1) as f32;
        let ah = atlas_h.max(1) as f32;
        [
            self.x as f32 / aw,
            self.y as f32 / ah,
            (self.x + self.width) as f32 / aw,
            (self.y + self.height) as f32 / ah,
        ]
    }
}

#[derive(Debug)]
pub struct ShelfPacker {
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
}

impl ShelfPacker {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            cursor_x: 1,
            cursor_y: 1,
            row_height: 0,
        }
    }

    pub fn reset(&mut self) {
        self.cursor_x = 1;
        self.cursor_y = 1;
        self.row_height = 0;
    }

    pub fn allocate(&mut self, w: u32, h: u32) -> Option<AtlasRegion> {
        if w == 0 || h == 0 || w.saturating_add(2) > self.width || h.saturating_add(2) > self.height
        {
            return None;
        }
        if self.cursor_x + w + 1 > self.width {
            self.cursor_x = 1;
            self.cursor_y = self.cursor_y.saturating_add(self.row_height + 1);
            self.row_height = 0;
        }
        if self.cursor_y + h + 1 > self.height {
            return None;
        }
        let region = AtlasRegion {
            x: self.cursor_x,
            y: self.cursor_y,
            width: w,
            height: h,
        };
        self.cursor_x = self.cursor_x.saturating_add(w + 1);
        self.row_height = self.row_height.max(h);
        Some(region)
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TextAtlasKey {
    pub text: String,
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    pub size_q: i32,
    pub scale_q: i32,
    pub max_width_q: Option<i32>,
    pub box_w_q: i32,
    pub box_h_q: i32,
    pub align: u8,
    pub baseline_mode: u8,
    pub max_lines: u32,
    pub wrap: bool,
    pub word_wrap: bool,
    pub ellipsis: bool,
    pub single_pua_ink_center: bool,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct IconAtlasKey {
    pub name: String,
    pub size_q: i32,
    pub scale_q: i32,
    pub rect_w_q: i32,
    pub rect_h_q: i32,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum AlphaEntryKey {
    Text(TextAtlasKey),
    Icon(IconAtlasKey),
}

#[derive(Clone, Copy, Debug)]
pub struct AlphaEntry {
    pub region: AtlasRegion,
    pub offset_x: i32,
    pub offset_y: i32,
    pub is_rgba_text: bool,
}

pub struct RgbaTexEntry {
    pub tex: GLuint,
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub bytes: usize,
    pub last_used: u64,
    pub linear: bool,
}

pub fn texture_fingerprint(texture: &Texture) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    mix(&mut hash, u64::from(texture.width));
    mix(&mut hash, u64::from(texture.height));
    let pixels = texture.pixels.as_slice();
    let len = pixels.len();
    mix(&mut hash, len as u64);
    if len == 0 {
        return hash;
    }
    const FULL_HASH_LIMIT: usize = 64 * 64 * 4;
    if len <= FULL_HASH_LIMIT {
        let (chunks, remainder) = pixels.as_chunks::<8>();
        for &chunk in chunks {
            mix(&mut hash, u64::from_le_bytes(chunk));
        }
        for &b in remainder {
            mix(&mut hash, u64::from(b));
        }
        return hash;
    }
    let pixel_count = len / 4;
    let head_pixels = pixel_count.min(32);
    for px in 0..head_pixels {
        let off = px * 4;
        let v = u32::from_le_bytes([
            pixels[off],
            pixels[off + 1],
            pixels[off + 2],
            pixels[off + 3],
        ]);
        mix(&mut hash, u64::from(v));
    }
    let tail_start = pixel_count.saturating_sub(32);
    for px in tail_start..pixel_count {
        let off = px * 4;
        let v = u32::from_le_bytes([
            pixels[off],
            pixels[off + 1],
            pixels[off + 2],
            pixels[off + 3],
        ]);
        mix(&mut hash, u64::from(v));
    }
    let px_step = (pixel_count / 256).max(1) | 1;
    let mut px = 0;
    while px < pixel_count {
        let off = px * 4;
        let v = u32::from_le_bytes([
            pixels[off],
            pixels[off + 1],
            pixels[off + 2],
            pixels[off + 3],
        ]);
        mix(&mut hash, u64::from(v));
        px += px_step;
    }
    for &b in &pixels[pixel_count * 4..] {
        mix(&mut hash, u64::from(b));
    }
    hash
}

pub fn rgba_text_fingerprint(key: &TextAtlasKey, color_u32: u32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    0x5247_4241_u32.hash(&mut hasher);
    key.hash(&mut hasher);
    color_u32.hash(&mut hasher);
    hasher.finish()
}

pub struct GpuResourceCache {
    alpha_tex: GLuint,
    packer: ShelfPacker,
    alpha_entries: HashMap<AlphaEntryKey, AlphaEntry>,
    alpha_resets: u64,
    rgba_entries: HashMap<u64, RgbaTexEntry>,
    rgba_bytes: usize,
    tick: u64,
}

impl GpuResourceCache {
    pub fn new(gl: &GlesApi) -> Self {
        let mut tex: GLuint = 0;
        gl.clear_errors();
        unsafe {
            (gl.gen_textures)(1, &mut tex);
            if tex != 0 {
                (gl.bind_texture)(GL_TEXTURE_2D, tex);
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
                (gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
                let zeros = vec![0u8; (ALPHA_ATLAS_SIZE as usize) * (ALPHA_ATLAS_SIZE as usize)];
                (gl.tex_image_2d)(
                    GL_TEXTURE_2D,
                    0,
                    GL_ALPHA as GLint,
                    ALPHA_ATLAS_SIZE as GLsizei,
                    ALPHA_ATLAS_SIZE as GLsizei,
                    0,
                    GL_ALPHA,
                    GL_UNSIGNED_BYTE,
                    zeros.as_ptr().cast::<c_void>(),
                );
                if (gl.get_error)() != GL_NO_ERROR {
                    (gl.delete_textures)(1, &tex);
                    tex = 0;
                } else {
                    (gl.bind_texture)(GL_TEXTURE_2D, 0);
                }
            }
        }
        Self {
            alpha_tex: tex,
            packer: ShelfPacker::new(ALPHA_ATLAS_SIZE, ALPHA_ATLAS_SIZE),
            alpha_entries: HashMap::new(),
            alpha_resets: 0,
            rgba_entries: HashMap::new(),
            rgba_bytes: 0,
            tick: 0,
        }
    }

    pub fn alpha_texture(&self) -> GLuint {
        self.alpha_tex
    }

    pub fn get_alpha(&self, key: &AlphaEntryKey) -> Option<AlphaEntry> {
        self.alpha_entries.get(key).copied()
    }

    pub fn mark_rgba_text(&mut self, key: AlphaEntryKey) {
        self.alpha_entries.insert(
            key,
            AlphaEntry {
                region: AtlasRegion {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                },
                offset_x: 0,
                offset_y: 0,
                is_rgba_text: true,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_alpha(
        &mut self,
        gl: &GlesApi,
        key: AlphaEntryKey,
        w: u32,
        h: u32,
        offset_x: i32,
        offset_y: i32,
        pixels: &[u8],
    ) -> Option<AlphaEntry> {
        if self.alpha_tex == 0
            || w == 0
            || h == 0
            || w.saturating_add(2) > ALPHA_ATLAS_SIZE
            || h.saturating_add(2) > ALPHA_ATLAS_SIZE
            || pixels.len() < (w as usize).saturating_mul(h as usize)
        {
            return None;
        }
        let region = match self.packer.allocate(w, h) {
            Some(r) => r,
            None => {
                self.packer.reset();
                self.alpha_entries.clear();
                self.alpha_resets = self.alpha_resets.saturating_add(1);
                let zeros = vec![0u8; (ALPHA_ATLAS_SIZE as usize) * (ALPHA_ATLAS_SIZE as usize)];
                gl.clear_errors();
                unsafe {
                    (gl.bind_texture)(GL_TEXTURE_2D, self.alpha_tex);
                    (gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
                    (gl.tex_sub_image_2d)(
                        GL_TEXTURE_2D,
                        0,
                        0,
                        0,
                        ALPHA_ATLAS_SIZE as GLsizei,
                        ALPHA_ATLAS_SIZE as GLsizei,
                        GL_ALPHA,
                        GL_UNSIGNED_BYTE,
                        zeros.as_ptr().cast::<c_void>(),
                    );
                    if (gl.get_error)() != GL_NO_ERROR {
                        self.discard_alpha_texture(gl);
                        return None;
                    }
                }
                self.packer.allocate(w, h)?
            }
        };
        gl.clear_errors();
        unsafe {
            (gl.bind_texture)(GL_TEXTURE_2D, self.alpha_tex);
            (gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (gl.tex_sub_image_2d)(
                GL_TEXTURE_2D,
                0,
                region.x as GLint,
                region.y as GLint,
                w as GLsizei,
                h as GLsizei,
                GL_ALPHA,
                GL_UNSIGNED_BYTE,
                pixels.as_ptr().cast::<c_void>(),
            );
            if (gl.get_error)() != GL_NO_ERROR {
                self.discard_alpha_texture(gl);
                return None;
            }
        }
        let entry = AlphaEntry {
            region,
            offset_x,
            offset_y,
            is_rgba_text: false,
        };
        self.alpha_entries.insert(key, entry);
        Some(entry)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_or_upload_rgba(
        &mut self,
        gl: &GlesApi,
        fingerprint: u64,
        w: u32,
        h: u32,
        offset_x: i32,
        offset_y: i32,
        pixels: &[u8],
        linear: bool,
    ) -> Option<GLuint> {
        let need = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        if w == 0 || h == 0 || w > i32::MAX as u32 || h > i32::MAX as u32 || pixels.len() < need {
            return None;
        }
        self.tick = self.tick.wrapping_add(1);
        let now = self.tick;
        if let Some(entry) = self.rgba_entries.get_mut(&fingerprint) {
            if entry.width == w && entry.height == h {
                entry.last_used = now;
                if entry.linear != linear {
                    let filter = if linear { GL_LINEAR } else { GL_NEAREST };
                    unsafe {
                        (gl.bind_texture)(GL_TEXTURE_2D, entry.tex);
                        (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filter);
                        (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, filter);
                        (gl.bind_texture)(GL_TEXTURE_2D, 0);
                    }
                    entry.linear = linear;
                }
                return Some(entry.tex);
            }
        }
        while self.rgba_bytes.saturating_add(need) > MAX_RGBA_CACHE_BYTES
            && !self.rgba_entries.is_empty()
        {
            if let Some(oldest_key) = self
                .rgba_entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(&k, _)| k)
            {
                if let Some(old) = self.rgba_entries.remove(&oldest_key) {
                    self.rgba_bytes = self.rgba_bytes.saturating_sub(old.bytes);
                    unsafe {
                        (gl.delete_textures)(1, &old.tex);
                    }
                }
            } else {
                break;
            }
        }
        let mut tex: GLuint = 0;
        let filter = if linear { GL_LINEAR } else { GL_NEAREST };
        gl.clear_errors();
        unsafe {
            (gl.gen_textures)(1, &mut tex);
            if tex == 0 {
                return None;
            }
            (gl.bind_texture)(GL_TEXTURE_2D, tex);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filter);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, filter);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (gl.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
            (gl.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_RGBA as GLint,
                w as GLsizei,
                h as GLsizei,
                0,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                pixels.as_ptr().cast::<c_void>(),
            );
            if (gl.get_error)() != GL_NO_ERROR {
                (gl.delete_textures)(1, &tex);
                return None;
            }
            (gl.bind_texture)(GL_TEXTURE_2D, 0);
        }
        if let Some(prev) = self.rgba_entries.insert(
            fingerprint,
            RgbaTexEntry {
                tex,
                width: w,
                height: h,
                offset_x,
                offset_y,
                bytes: need,
                last_used: now,
                linear,
            },
        ) {
            self.rgba_bytes = self.rgba_bytes.saturating_sub(prev.bytes);
            unsafe {
                (gl.delete_textures)(1, &prev.tex);
            }
        }
        self.rgba_bytes = self.rgba_bytes.saturating_add(need);
        Some(tex)
    }

    pub fn get_rgba_entry(&mut self, fingerprint: u64) -> Option<(GLuint, u32, u32, i32, i32)> {
        self.tick = self.tick.wrapping_add(1);
        let now = self.tick;
        let entry = self.rgba_entries.get_mut(&fingerprint)?;
        entry.last_used = now;
        Some((
            entry.tex,
            entry.width,
            entry.height,
            entry.offset_x,
            entry.offset_y,
        ))
    }

    pub fn stats(&self) -> AtlasStats {
        AtlasStats {
            alpha_entries: self.alpha_entries.len(),
            rgba_entries: self.rgba_entries.len(),
            alpha_bytes: if self.alpha_tex != 0 {
                (ALPHA_ATLAS_SIZE as usize) * (ALPHA_ATLAS_SIZE as usize)
            } else {
                0
            },
            rgba_bytes: self.rgba_bytes,
            alpha_resets: self.alpha_resets,
        }
    }

    pub fn has_large_rgba(&self, min_bytes: usize) -> bool {
        self.rgba_entries
            .values()
            .any(|entry| entry.bytes >= min_bytes)
    }

    pub fn trim_large_rgba(&mut self, gl: &GlesApi, min_bytes: usize) -> usize {
        if !self.has_large_rgba(min_bytes) {
            return 0;
        }
        let keys: Vec<u64> = self
            .rgba_entries
            .iter()
            .filter(|(_, entry)| entry.bytes >= min_bytes)
            .map(|(&k, _)| k)
            .collect();
        let mut freed = 0usize;
        for key in keys {
            if let Some(entry) = self.rgba_entries.remove(&key) {
                self.rgba_bytes = self.rgba_bytes.saturating_sub(entry.bytes);
                freed = freed.saturating_add(entry.bytes);
                if entry.tex != 0 {
                    unsafe {
                        (gl.delete_textures)(1, &entry.tex);
                    }
                }
            }
        }
        self.rgba_entries.shrink_to_fit();
        freed
    }

    fn discard_alpha_texture(&mut self, gl: &GlesApi) {
        if self.alpha_tex != 0 {
            unsafe {
                (gl.delete_textures)(1, &self.alpha_tex);
            }
            self.alpha_tex = 0;
        }
        self.alpha_entries.clear();
    }

    pub fn destroy(&mut self, gl: &GlesApi) {
        self.discard_alpha_texture(gl);
        for (_, entry) in self.rgba_entries.drain() {
            if entry.tex != 0 {
                unsafe {
                    (gl.delete_textures)(1, &entry.tex);
                }
            }
        }
        self.rgba_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::super::loader::mock;
    use super::*;

    #[test]
    fn shelf_packer_packs_and_rejects_oversized() {
        let mut packer = ShelfPacker::new(64, 64);
        let a = packer.allocate(20, 12);
        let b = packer.allocate(30, 16);
        let c = packer.allocate(20, 10);
        assert!(a.is_some());
        assert!(b.is_some());
        assert!(c.is_some());
        if let (Some(ra), Some(rb), Some(rc)) = (a, b, c) {
            assert_eq!(ra.x, 1);
            assert_eq!(ra.y, 1);
            assert_eq!(rb.x, 22);
            assert_eq!(rb.y, 1);
            assert_eq!(rc.x, 1);
            assert_eq!(rc.y, 18);
            let uv = ra.uv(64, 64);
            assert!((uv[0] - 1.0 / 64.0).abs() < 1e-6);
            assert!((uv[2] - 21.0 / 64.0).abs() < 1e-6);
        }
        assert!(packer.allocate(64, 10).is_none());
        assert!(packer.allocate(0, 10).is_none());
    }

    #[test]
    fn texture_fingerprint_matches_equal_pixels_across_allocations() {
        let a = Texture::new(4, 4, vec![42; 64]).expect("tex a");
        let b = Texture::new(4, 4, vec![42; 64]).expect("tex b");
        let c = Texture::new(4, 4, vec![99; 64]).expect("tex c");
        assert_eq!(texture_fingerprint(&a), texture_fingerprint(&b));
        assert_ne!(texture_fingerprint(&a), texture_fingerprint(&c));
    }

    #[test]
    fn texture_fingerprint_distinguishes_green_and_blue_transparent_bordered_icons() {
        let make = |size: u32, fill: [u8; 4]| {
            let mut pixels = vec![0u8; (size as usize) * (size as usize) * 4];
            for y in 4..(size - 4) {
                for x in 4..(size - 4) {
                    let off = ((y * size + x) * 4) as usize;
                    pixels[off..off + 4].copy_from_slice(&fill);
                }
            }
            Texture::new(size, size, pixels).expect("bordered texture")
        };
        let green64 = make(64, [0, 255, 0, 255]);
        let blue64 = make(64, [0, 0, 255, 255]);
        assert_ne!(texture_fingerprint(&green64), texture_fingerprint(&blue64));

        let green128 = make(128, [0, 255, 0, 255]);
        let blue128 = make(128, [0, 0, 255, 255]);
        assert_ne!(
            texture_fingerprint(&green128),
            texture_fingerprint(&blue128)
        );
    }

    #[test]
    fn context_loss_gen_textures_zero_never_uploads_to_texture_zero() {
        let _guard = super::super::loader::mock::TEST_GL_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        super::super::loader::mock::reset(true);
        let gl = super::super::loader::mock::api();
        let mut cache = GpuResourceCache::new(&gl);
        assert_eq!(cache.alpha_texture(), 0);
        assert_eq!(super::super::loader::mock::tex0_uploads(), 0);

        let key = AlphaEntryKey::Icon(IconAtlasKey {
            name: "close".to_owned(),
            size_q: 1024,
            scale_q: 64,
            rect_w_q: 1024,
            rect_h_q: 1024,
        });
        assert!(cache
            .insert_alpha(&gl, key, 4, 4, 0, 0, &[255; 16])
            .is_none());
        assert!(cache
            .get_or_upload_rgba(&gl, 77, 4, 4, 0, 0, &[255; 64], true)
            .is_none());
        assert_eq!(super::super::loader::mock::tex0_uploads(), 0);
        cache.destroy(&gl);
    }

    #[test]
    fn failed_texture_allocations_delete_without_caching() {
        let _guard = mock::TEST_GL_LOCK.lock().expect("mock GL lock");
        mock::reset(false);
        let gl = mock::api();
        mock::fail_next_texture_upload();
        let mut cache = GpuResourceCache::new(&gl);
        assert_eq!(cache.alpha_texture(), 0);
        assert_eq!(cache.stats().alpha_bytes, 0);
        assert_eq!(mock::deleted_textures(), 1);

        mock::fail_next_texture_upload();
        assert!(cache
            .get_or_upload_rgba(&gl, 77, 1, 1, 0, 0, &[255; 4], false)
            .is_none());
        assert!(cache.get_rgba_entry(77).is_none());
        assert_eq!(cache.stats().rgba_bytes, 0);
        cache.destroy(&gl);
        assert_eq!(mock::deleted_textures(), 2);
    }

    #[test]
    fn failed_alpha_sub_upload_discards_atlas_and_entries() {
        let _guard = mock::TEST_GL_LOCK.lock().expect("mock GL lock");
        let gl = mock::api();
        let key = |name: &str| {
            AlphaEntryKey::Icon(IconAtlasKey {
                name: name.to_owned(),
                size_q: 64,
                scale_q: 64,
                rect_w_q: 64,
                rect_h_q: 64,
            })
        };
        for reset_atlas in [false, true] {
            mock::reset(false);
            let mut cache = GpuResourceCache::new(&gl);
            assert!(cache
                .insert_alpha(&gl, key("first"), 1, 1, 0, 0, &[255])
                .is_some());
            if reset_atlas {
                cache.packer.cursor_y = ALPHA_ATLAS_SIZE;
            }
            mock::fail_next_texture_upload();
            assert!(cache
                .insert_alpha(&gl, key("second"), 1, 1, 0, 0, &[255])
                .is_none());
            assert_eq!(cache.alpha_texture(), 0);
            assert_eq!(cache.stats().alpha_entries, 0);
            cache.destroy(&gl);
            assert_eq!(mock::deleted_textures(), 1);
        }
    }

    #[test]
    fn get_rgba_entry_promotes_lru_recency_so_hot_entry_survives_eviction() {
        let _guard = super::super::loader::mock::TEST_GL_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        super::super::loader::mock::reset(false);
        let gl = super::super::loader::mock::api();
        let mut cache = GpuResourceCache::new(&gl);
        let tile = vec![255u8; 1024 * 1024 * 4];
        let t1 = cache
            .get_or_upload_rgba(&gl, 1, 1024, 1024, 0, 0, &tile, false)
            .expect("t1");
        let t2 = cache
            .get_or_upload_rgba(&gl, 2, 1024, 1024, 0, 0, &tile, false)
            .expect("t2");
        assert!(cache.get_rgba_entry(1).is_some());
        let t3 = cache
            .get_or_upload_rgba(&gl, 3, 1024, 1024, 0, 0, &tile, false)
            .expect("t3");
        assert_eq!(cache.get_rgba_entry(1).map(|e| e.0), Some(t1));
        assert!(cache.get_rgba_entry(2).is_none());
        assert_eq!(cache.get_rgba_entry(3).map(|e| e.0), Some(t3));
        assert!(super::super::loader::mock::deleted_textures() >= 1);
        assert_eq!(
            super::super::loader::mock::last_filters(),
            (GL_NEAREST, GL_NEAREST)
        );
        let t1_linear = cache
            .get_or_upload_rgba(&gl, 1, 1024, 1024, 0, 0, &tile, true)
            .expect("t1 linear hit");
        assert_eq!(t1_linear, t1);
        assert_eq!(
            super::super::loader::mock::last_filters(),
            (GL_LINEAR, GL_LINEAR)
        );
        let _ = t2;
        cache.destroy(&gl);
    }
}
