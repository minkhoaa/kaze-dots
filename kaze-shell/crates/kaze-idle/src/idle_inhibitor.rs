use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::OwnedFd;

pub trait InhibitBackend {
    type Surface: Copy + Ord;
    type Inhibitor;

    fn wayland_available(&self) -> bool;
    fn logind_available(&self) -> bool;
    fn acquire_logind(&mut self) -> Option<OwnedFd>;
    fn anchor_surfaces(&self) -> BTreeSet<Self::Surface>;
    fn create_wayland(&mut self, surface: Self::Surface) -> Option<Self::Inhibitor>;
    fn destroy_wayland(&mut self, inhibitor: Self::Inhibitor);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caffeine {
    Enable,
    Disable,
    Toggle,
}

#[derive(Debug, thiserror::Error)]
#[error("caffeine protocol unavailable")]
pub struct Unavailable;

pub struct IdleInhibitor<B: InhibitBackend> {
    enabled: bool,
    backend: B,
    logind: Option<OwnedFd>,
    wayland: BTreeMap<B::Surface, B::Inhibitor>,
}

impl<B: InhibitBackend> IdleInhibitor<B> {
    pub fn new(backend: B) -> Self {
        Self {
            enabled: false,
            backend,
            logind: None,
            wayland: BTreeMap::new(),
        }
    }

    pub fn available(&self) -> bool {
        self.backend.wayland_available() || self.backend.logind_available()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn active(&self) -> bool {
        self.logind.is_some() || !self.wayland.is_empty()
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        if self.enabled == enabled {
            return false;
        }
        self.enabled = enabled;
        self.sync();
        true
    }

    pub fn command(&mut self, command: Caffeine) -> Result<Option<bool>, Unavailable> {
        if !self.available() {
            return Err(Unavailable);
        }
        let next = match command {
            Caffeine::Enable => true,
            Caffeine::Disable => false,
            Caffeine::Toggle => !self.enabled,
        };
        Ok(self.set_enabled(next).then_some(next))
    }

    fn clear_wayland(&mut self) {
        for (_, handle) in std::mem::take(&mut self.wayland) {
            self.backend.destroy_wayland(handle);
        }
    }

    fn clear(&mut self) {
        self.logind = None;
        self.clear_wayland();
    }

    pub fn outputs_changed(&mut self) {
        self.clear_wayland();
        self.sync();
    }

    pub fn sync(&mut self) {
        if !self.enabled {
            self.clear();
            return;
        }
        if self.backend.logind_available() {
            if self.logind.is_none() {
                self.logind = self.backend.acquire_logind();
            }
        } else {
            self.logind = None;
        }
        let anchors = if self.logind.is_none() && self.backend.wayland_available() {
            self.backend.anchor_surfaces()
        } else {
            BTreeSet::new()
        };
        let stale: Vec<_> = self
            .wayland
            .keys()
            .filter(|s| !anchors.contains(s))
            .copied()
            .collect();
        for surface in stale {
            if let Some(handle) = self.wayland.remove(&surface) {
                self.backend.destroy_wayland(handle);
            }
        }
        for surface in anchors {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.wayland.entry(surface) {
                if let Some(handle) = self.backend.create_wayland(surface) {
                    entry.insert(handle);
                }
            }
        }
    }
}

impl<B: InhibitBackend> Drop for IdleInhibitor<B> {
    fn drop(&mut self) {
        self.clear();
    }
}
