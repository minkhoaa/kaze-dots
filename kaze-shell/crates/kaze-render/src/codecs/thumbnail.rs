use crate::codecs::{decode_image, CodecError};
use crate::core::Texture;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

pub struct ThumbnailService {
    capacity_bytes: usize,
    used_bytes: usize,
    entries: HashMap<u64, Texture>,
    order: VecDeque<u64>,
}

impl ThumbnailService {
    pub fn new(capacity_bytes: usize) -> Self {
        Self {
            capacity_bytes,
            used_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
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
            self.used_bytes += size;
            self.order.push_back(id);
            self.entries.insert(id, texture.clone());
        }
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
