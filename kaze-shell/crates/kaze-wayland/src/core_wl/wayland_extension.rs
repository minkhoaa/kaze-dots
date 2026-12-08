use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AdvertisedGlobal {
    pub name: u32,
    pub interface: String,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundGlobal {
    pub name: u32,
    pub interface: String,
    pub version: u32,
}

pub trait WaylandExtension {
    fn on_global(&mut self, name: u32, interface: &str, version: u32);

    fn on_global_remove(&mut self, _name: u32) {}

    fn release_globals(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestExt {
        seen: Vec<AdvertisedGlobal>,
        removed: Vec<u32>,
        released: bool,
    }

    impl WaylandExtension for TestExt {
        fn on_global(&mut self, name: u32, interface: &str, version: u32) {
            self.seen.push(AdvertisedGlobal {
                name,
                interface: interface.to_owned(),
                version,
            });
        }

        fn on_global_remove(&mut self, name: u32) {
            self.removed.push(name);
        }

        fn release_globals(&mut self) {
            self.released = true;
            self.seen.clear();
        }
    }

    #[test]
    fn extension_tracks_globals_removals_and_release() {
        let mut ext = TestExt {
            seen: Vec::new(),
            removed: Vec::new(),
            released: false,
        };
        ext.on_global(1, "wl_compositor", 5);
        ext.on_global_remove(1);
        assert_eq!(ext.seen.len(), 1);
        assert_eq!(ext.removed, vec![1]);
        ext.release_globals();
        assert!(ext.released);
        assert!(ext.seen.is_empty());
    }
}
