use crate::codecs::image_codec::open_regular_file_nonblocking;
use crate::codecs::{decode_dynamic_image_oriented, decode_image, CodecError};
use crate::core::Texture;
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

const MAX_THUMBNAIL_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_THUMBNAIL_DIM: u32 = 8192;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

pub struct ThumbnailService {
    capacity_bytes: usize,
    used_bytes: usize,
    entries: HashMap<u64, Texture>,
    order: VecDeque<u64>,
    disk_dir: Option<PathBuf>,
}

impl ThumbnailService {
    pub fn new(capacity_bytes: usize) -> Self {
        Self {
            capacity_bytes,
            used_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
            disk_dir: None,
        }
    }

    pub fn with_disk_cache(capacity_bytes: usize, disk_dir: Option<PathBuf>) -> Self {
        Self {
            disk_dir,
            ..Self::new(capacity_bytes)
        }
    }

    pub fn cache_dir() -> PathBuf {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("kaze-shell").join("thumbnails");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join(".cache")
                .join("kaze-shell")
                .join("thumbnails");
        }
        std::env::temp_dir().join("kaze-shell").join("thumbnails")
    }

    pub fn disk_cache_path(
        source_path: &Path,
        width: u32,
        height: u32,
        cover: bool,
    ) -> Option<PathBuf> {
        Self::disk_cache_path_in(&Self::cache_dir(), source_path, width, height, cover)
    }

    pub fn disk_cache_path_in(
        cache_dir: &Path,
        source_path: &Path,
        width: u32,
        height: u32,
        cover: bool,
    ) -> Option<PathBuf> {
        let meta = fs::metadata(source_path).ok()?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let key = format!(
            "{}\n{}\n{modified}\n{width}\n{height}\n{}\nthumbnail-service-v1",
            source_path.to_string_lossy(),
            meta.len(),
            u8::from(cover)
        );
        Some(cache_dir.join(format!("{:016x}.png", fnv1a_64(key.as_bytes()))))
    }

    pub fn load_cached_thumbnail(cache_path: &Path) -> Option<Texture> {
        let file = open_regular_file_nonblocking(cache_path, MAX_THUMBNAIL_FILE_BYTES as u64)?;
        let mut bytes = Vec::new();
        file.take((MAX_THUMBNAIL_FILE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_THUMBNAIL_FILE_BYTES {
            return None;
        }
        decode_image(&bytes).ok()
    }

    pub fn store_cached_thumbnail(cache_path: &Path, texture: &Texture) -> bool {
        let Some(parent) = cache_path.parent() else {
            return false;
        };
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
        let mut encoded = Vec::new();
        if PngEncoder::new(&mut encoded)
            .write_image(
                &texture.pixels,
                texture.width,
                texture.height,
                ExtendedColorType::Rgba8,
            )
            .is_err()
        {
            return false;
        }
        let mut created = None;
        for _ in 0..64 {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".thumb-{}-{seq}.tmp", std::process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            match options.open(&candidate) {
                Ok(file) => {
                    created = Some((candidate, file));
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return false,
            }
        }
        let Some((tmp_path, mut file)) = created else {
            return false;
        };
        if file.write_all(&encoded).is_err() {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return false;
        }
        drop(file);
        if fs::rename(&tmp_path, cache_path).is_err() {
            let _ = fs::remove_file(&tmp_path);
            return false;
        }
        true
    }

    fn insert_mem(&mut self, id: u64, texture: Texture) {
        if let Some(prev) = self.entries.remove(&id) {
            self.used_bytes = self.used_bytes.saturating_sub(prev.pixels.len());
            self.order.retain(|entry| *entry != id);
        }
        let size = texture.pixels.len();
        if size <= self.capacity_bytes {
            while self.used_bytes.saturating_add(size) > self.capacity_bytes {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                if let Some(removed) = self.entries.remove(&oldest) {
                    self.used_bytes = self.used_bytes.saturating_sub(removed.pixels.len());
                }
            }
            self.used_bytes = self.used_bytes.saturating_add(size);
            self.order.push_back(id);
            self.entries.insert(id, texture);
        }
    }

    pub fn get_or_decode(&mut self, key: &[u8]) -> Result<Texture, CodecError> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        let id = hasher.finish();
        if let Some(texture) = self.entries.get(&id).cloned() {
            self.order.retain(|entry| *entry != id);
            self.order.push_back(id);
            return Ok(texture);
        }
        let texture = decode_image(key)?;
        self.insert_mem(id, texture.clone());
        Ok(texture)
    }

    pub fn get_or_decode_cover(
        &mut self,
        source_path: &Path,
        width: u32,
        height: u32,
    ) -> Result<Texture, CodecError> {
        if width == 0 || height == 0 {
            return Err(CodecError::InvalidDimensions);
        }
        let width = width.min(MAX_THUMBNAIL_DIM);
        let height = height.min(MAX_THUMBNAIL_DIM);
        let meta = fs::metadata(source_path).map_err(image::ImageError::IoError)?;
        if !meta.is_file() {
            return Err(CodecError::InvalidDimensions);
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let disk_dir = self.disk_dir.clone().unwrap_or_else(Self::cache_dir);
        let cache_path = Self::disk_cache_path_in(&disk_dir, source_path, width, height, true);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        source_path.hash(&mut hasher);
        meta.len().hash(&mut hasher);
        modified.hash(&mut hasher);
        width.hash(&mut hasher);
        height.hash(&mut hasher);
        let id = hasher.finish();
        if let Some(texture) = self.entries.get(&id).cloned() {
            self.order.retain(|entry| *entry != id);
            self.order.push_back(id);
            return Ok(texture);
        }
        if let Some(texture) = cache_path.as_deref().and_then(Self::load_cached_thumbnail) {
            self.insert_mem(id, texture.clone());
            return Ok(texture);
        }
        let source =
            decode_dynamic_image_oriented(source_path).ok_or(CodecError::InvalidDimensions)?;
        let resized = source
            .resize_to_fill(width, height, image::imageops::FilterType::Triangle)
            .to_rgba8();
        let (w, h) = resized.dimensions();
        let texture =
            Texture::new(w, h, resized.into_raw()).ok_or(CodecError::InvalidDimensions)?;
        if let Some(path) = cache_path.as_deref() {
            let _ = Self::store_cached_thumbnail(path, &texture);
        }
        self.insert_mem(id, texture.clone());
        Ok(texture)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_cache_round_trips_cover_thumbnail_without_reopening_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("wall.png");
        let img = image::RgbaImage::from_fn(32, 16, |x, y| {
            image::Rgba([(x * 7) as u8, (y * 15) as u8, 200, 255])
        });
        img.save(&source).expect("save source");

        let cache_dir = dir.path().join("thumbs");
        let mut svc = ThumbnailService::with_disk_cache(1024 * 1024, Some(cache_dir.clone()));
        let first = svc
            .get_or_decode_cover(&source, 12, 12)
            .expect("first decode");
        assert_eq!((first.width, first.height), (12, 12));
        let disk_path =
            ThumbnailService::disk_cache_path_in(&cache_dir, &source, 12, 12, true).expect("path");
        assert!(disk_path.is_file());

        let mut svc2 = ThumbnailService::with_disk_cache(1024 * 1024, Some(cache_dir.clone()));
        let direct = ThumbnailService::load_cached_thumbnail(&disk_path).expect("disk cache hit");
        assert_eq!(direct.pixels, first.pixels);
        let cached = svc2
            .get_or_decode_cover(&source, 12, 12)
            .expect("second service loads from disk cache");
        assert_eq!(cached.pixels, first.pixels);

        fs::write(&source, b"not an image").expect("overwrite source");
        let invalidated_path =
            ThumbnailService::disk_cache_path_in(&cache_dir, &source, 12, 12, true).expect("path2");
        assert_ne!(invalidated_path, disk_path);
        assert!(svc2.get_or_decode_cover(&source, 12, 12).is_err());
    }

    #[test]
    fn duplicate_insert_keeps_used_bytes_exact_and_rejects_non_file() {
        let mut svc = ThumbnailService::new(256);
        let tex_a = Texture::new(4, 4, vec![1u8; 64]).expect("tex_a");
        let tex_b = Texture::new(2, 2, vec![2u8; 16]).expect("tex_b");
        svc.insert_mem(42, tex_a);
        assert_eq!(svc.used_bytes(), 64);
        svc.insert_mem(42, tex_b);
        assert_eq!(svc.used_bytes(), 16);
        assert_eq!(svc.len(), 1);
        assert_eq!(svc.order.len(), 1);

        let dir = tempfile::tempdir().expect("tempdir");
        assert!(svc.get_or_decode_cover(dir.path(), 16, 16).is_err());

        #[cfg(unix)]
        {
            let fifo = dir.path().join("thumb.fifo");
            let c_fifo =
                std::ffi::CString::new(fifo.to_str().expect("fifo utf8")).expect("fifo cstring");
            assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
            assert!(ThumbnailService::load_cached_thumbnail(&fifo).is_none());
        }
    }
}
