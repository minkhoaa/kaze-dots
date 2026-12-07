use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

impl Texture {
    pub fn new(width: u32, height: u32, mut pixels: Vec<u8>) -> Option<Self> {
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        if pixels.len() != expected {
            return None;
        }
        pixels.shrink_to_fit();
        Some(Self {
            width,
            height,
            pixels: Arc::new(pixels),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TextureHandle(pub u64);

#[derive(Clone, Default)]
pub struct SharedTextureCache {
    textures: Arc<RwLock<HashMap<TextureHandle, Arc<Texture>>>>,
}

impl SharedTextureCache {
    pub fn insert(&self, handle: TextureHandle, texture: Texture) -> bool {
        if let Ok(mut textures) = self.textures.write() {
            textures.insert(handle, Arc::new(texture));
            true
        } else {
            false
        }
    }
    pub fn get(&self, handle: TextureHandle) -> Option<Arc<Texture>> {
        self.textures.read().ok()?.get(&handle).cloned()
    }
    pub fn remove(&self, handle: TextureHandle) -> Option<Arc<Texture>> {
        self.textures.write().ok()?.remove(&handle)
    }
    pub fn len(&self) -> usize {
        self.textures.read().map_or(0, |textures| textures.len())
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Default)]
pub struct AsyncTextureCache {
    cache: SharedTextureCache,
}

impl AsyncTextureCache {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn complete(&self, handle: TextureHandle, texture: Texture) -> bool {
        self.cache.insert(handle, texture)
    }
    pub fn get(&self, handle: TextureHandle) -> Option<Arc<Texture>> {
        self.cache.get(handle)
    }
    pub fn cache(&self) -> SharedTextureCache {
        self.cache.clone()
    }
}
