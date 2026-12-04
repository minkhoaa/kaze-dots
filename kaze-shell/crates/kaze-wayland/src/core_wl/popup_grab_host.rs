use crate::core_wl::wayland_connection::SurfaceId;

pub trait PopupGrabHost {
    fn register_popup_surface(&mut self, surface: SurfaceId);
    fn unregister_popup_surface(&mut self, surface: SurfaceId);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockHost {
        surfaces: Vec<SurfaceId>,
    }

    impl PopupGrabHost for MockHost {
        fn register_popup_surface(&mut self, surface: SurfaceId) {
            if !self.surfaces.contains(&surface) {
                self.surfaces.push(surface);
            }
        }

        fn unregister_popup_surface(&mut self, surface: SurfaceId) {
            self.surfaces.retain(|&s| s != surface);
        }
    }

    #[test]
    fn host_registers_and_unregisters_surfaces() {
        let mut host = MockHost {
            surfaces: Vec::new(),
        };
        host.register_popup_surface(SurfaceId(10));
        host.register_popup_surface(SurfaceId(20));
        assert_eq!(host.surfaces, vec![SurfaceId(10), SurfaceId(20)]);
        host.unregister_popup_surface(SurfaceId(10));
        assert_eq!(host.surfaces, vec![SurfaceId(20)]);
    }
}
