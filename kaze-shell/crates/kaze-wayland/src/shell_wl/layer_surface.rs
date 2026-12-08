use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use wayland_client::{
    protocol::{
        wl_compositor::WlCompositor, wl_output::WlOutput, wl_region::WlRegion,
        wl_surface::WlSurface,
    },
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{Anchor, Event, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

use super::background_effect_globals::BackgroundEffectGlobals;
use crate::core_wl::surface::InputRect;

pub use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer as LayerShellLayer,
    zwlr_layer_surface_v1::{
        Anchor as LayerShellAnchor, KeyboardInteractivity as LayerShellKeyboard,
    },
};

pub fn layer_from_config(layer: &str) -> Layer {
    match layer {
        "overlay" => Layer::Overlay,
        _ => Layer::Top,
    }
}

#[derive(Clone, Debug)]
pub struct LayerSurfaceConfig {
    pub namespace: String,
    pub layer: Layer,
    pub anchor: Anchor,
    pub size: (u32, u32),
    pub exclusive_zone: i32,
    pub margins: (i32, i32, i32, i32),
    pub keyboard: KeyboardInteractivity,
    pub default_size: (u32, u32),
    pub prewarm_blur: bool,
}

impl Default for LayerSurfaceConfig {
    fn default() -> Self {
        Self {
            namespace: "kaze-shell".into(),
            layer: Layer::Top,
            anchor: Anchor::empty(),
            size: (0, 0),
            exclusive_zone: 0,
            margins: (0, 0, 0, 0),
            keyboard: KeyboardInteractivity::None,
            default_size: (1920, 0),
            prewarm_blur: false,
        }
    }
}

impl LayerSurfaceConfig {
    pub fn configured_size(&self, width: u32, height: u32) -> (u32, u32) {
        (
            if width == 0 {
                self.default_size.0
            } else {
                width
            },
            if height == 0 {
                self.default_size.1
            } else {
                height
            },
        )
    }

    fn valid_size(&self, anchor: Anchor, size: (u32, u32)) -> bool {
        (size.0 != 0 || anchor.contains(Anchor::Left | Anchor::Right))
            && (size.1 != 0 || anchor.contains(Anchor::Top | Anchor::Bottom))
    }
}

#[derive(Default)]
pub struct LayerEvents {
    configure: Mutex<Option<(u32, u32, u32)>>,
    closed: AtomicBool,
}

pub struct LayerSurface {
    surface: WlSurface,
    role: ZwlrLayerSurfaceV1,
    config: LayerSurfaceConfig,
    events: Arc<LayerEvents>,
    blur: Option<ExtBackgroundEffectSurfaceV1>,
    configured_size: Option<(u32, u32)>,
}

impl LayerSurface {
    pub fn new<S: Dispatch<ZwlrLayerSurfaceV1, Arc<LayerEvents>> + 'static>(
        manager: &ZwlrLayerShellV1,
        surface: WlSurface,
        output: Option<&WlOutput>,
        config: LayerSurfaceConfig,
        queue: &QueueHandle<S>,
    ) -> Option<Self> {
        if !manager.is_alive()
            || !surface.is_alive()
            || config.namespace.contains('\0')
            || !config.valid_size(config.anchor, config.size)
        {
            return None;
        }
        if config.keyboard == KeyboardInteractivity::OnDemand && manager.version() < 4 {
            return None;
        }
        let events = Arc::new(LayerEvents::default());
        let role = manager.get_layer_surface(
            &surface,
            output,
            config.layer,
            config.namespace.clone(),
            queue,
            Arc::clone(&events),
        );
        if !role.is_alive() {
            return None;
        }
        role.set_anchor(config.anchor);
        role.set_size(config.size.0, config.size.1);
        role.set_exclusive_zone(config.exclusive_zone);
        role.set_margin(
            config.margins.0,
            config.margins.1,
            config.margins.2,
            config.margins.3,
        );
        role.set_keyboard_interactivity(config.keyboard);
        Some(Self {
            surface,
            role,
            config,
            events,
            blur: None,
            configured_size: None,
        })
    }

    pub fn surface(&self) -> &WlSurface {
        &self.surface
    }
    pub fn role(&self) -> &ZwlrLayerSurfaceV1 {
        &self.role
    }
    pub fn config(&self) -> &LayerSurfaceConfig {
        &self.config
    }
    pub fn is_closed(&self) -> bool {
        self.events.closed.load(Ordering::Relaxed)
    }
    pub fn commit(&self) {
        if !self.is_closed() {
            self.surface.commit();
        }
    }

    pub fn initialize<S: Dispatch<ExtBackgroundEffectSurfaceV1, ()> + 'static>(
        &mut self,
        effects: &BackgroundEffectGlobals,
        queue: &QueueHandle<S>,
    ) {
        if self.config.prewarm_blur {
            self.prepare_blur(effects, queue);
        }
        self.commit();
    }

    pub fn take_configure(&mut self) -> Option<(u32, u32)> {
        if self.is_closed() {
            return None;
        }
        let (serial, width, height) = self
            .events
            .configure
            .lock()
            .expect("layer configure state")
            .take()?;
        self.role.ack_configure(serial);
        let size = self.config.configured_size(width, height);
        self.configured_size = Some(size);
        Some(size)
    }

    pub fn set_anchor_and_size(&mut self, anchor: Anchor, width: u32, height: u32) -> bool {
        if !self.config.valid_size(anchor, (width, height)) || self.is_closed() {
            return false;
        }
        if self.config.anchor != anchor {
            self.config.anchor = anchor;
            self.role.set_anchor(anchor);
        }
        if self.config.size != (width, height) {
            self.config.size = (width, height);
            if width > 0 {
                self.config.default_size.0 = width;
            }
            if height > 0 {
                self.config.default_size.1 = height;
            }
            self.role.set_size(width, height);
        }
        true
    }

    pub fn request_size(&mut self, width: u32, height: u32) -> bool {
        let anchor = self.config.anchor;
        let (current_width, current_height) = self.configured_size.unwrap_or_default();
        let resolve = |requested, stretch, previous, current, default: u32| {
            if requested != 0 || stretch {
                requested
            } else if previous != 0 {
                previous
            } else if current != 0 {
                current
            } else {
                default.max(1)
            }
        };
        let width = resolve(
            width,
            anchor.contains(Anchor::Left | Anchor::Right),
            self.config.size.0,
            current_width,
            self.config.default_size.0,
        );
        let height = resolve(
            height,
            anchor.contains(Anchor::Top | Anchor::Bottom),
            self.config.size.1,
            current_height,
            self.config.default_size.1,
        );
        self.set_anchor_and_size(anchor, width, height)
    }

    pub fn set_layer(&mut self, layer: Layer) -> bool {
        if self.role.version() < 2 || self.is_closed() {
            return false;
        }
        if self.config.layer != layer {
            self.config.layer = layer;
            self.role.set_layer(layer);
        }
        true
    }

    pub fn set_margins(&mut self, top: i32, right: i32, bottom: i32, left: i32) {
        if !self.is_closed() && self.config.margins != (top, right, bottom, left) {
            self.config.margins = (top, right, bottom, left);
            self.role.set_margin(top, right, bottom, left);
        }
    }

    pub fn set_exclusive_zone(&mut self, zone: i32) {
        if !self.is_closed() && self.config.exclusive_zone != zone {
            self.config.exclusive_zone = zone;
            self.role.set_exclusive_zone(zone);
        }
    }

    pub fn set_keyboard_interactivity(&mut self, keyboard: KeyboardInteractivity) -> bool {
        if self.is_closed()
            || (keyboard == KeyboardInteractivity::OnDemand && self.role.version() < 4)
        {
            return false;
        }
        if self.config.keyboard != keyboard {
            self.config.keyboard = keyboard;
            self.role.set_keyboard_interactivity(keyboard);
        }
        true
    }

    pub fn set_click_through<S: Dispatch<WlRegion, ()> + 'static>(
        &self,
        compositor: &WlCompositor,
        enabled: bool,
        queue: &QueueHandle<S>,
    ) {
        if self.is_closed() {
            return;
        }
        if enabled {
            let region = compositor.create_region(queue, ());
            self.surface.set_input_region(Some(&region));
            region.destroy();
        } else {
            self.surface.set_input_region(None);
        }
    }

    pub fn prepare_blur<S: Dispatch<ExtBackgroundEffectSurfaceV1, ()> + 'static>(
        &mut self,
        globals: &BackgroundEffectGlobals,
        queue: &QueueHandle<S>,
    ) -> bool {
        if self.is_closed() || !globals.has_blur() {
            return false;
        }
        if self.blur.is_none() {
            self.blur = globals
                .manager()
                .map(|manager| manager.get_background_effect(&self.surface, queue, ()));
        }
        self.blur.as_ref().is_some_and(Proxy::is_alive)
    }

    pub fn set_blur_region<S: Dispatch<WlRegion, ()> + 'static>(
        &self,
        compositor: &WlCompositor,
        rects: &[InputRect],
        queue: &QueueHandle<S>,
    ) {
        if self.is_closed() {
            return;
        }
        if let Some(blur) = &self.blur {
            let (width, height) = self.configured_size.unwrap_or_default();
            if !region_intersects_bounds(rects, width, height) {
                blur.set_blur_region(None);
                return;
            }
            let region = compositor.create_region(queue, ());
            for rect in rects
                .iter()
                .filter(|rect| rect.width > 0 && rect.height > 0)
            {
                region.add(rect.x, rect.y, rect.width, rect.height);
            }
            blur.set_blur_region(Some(&region));
            region.destroy();
        }
    }

    pub fn clear_blur_region(&mut self) {
        if let Some(blur) = self.blur.take().filter(Proxy::is_alive) {
            blur.destroy();
        }
    }
}

pub fn region_intersects_bounds(rects: &[InputRect], width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && rects.iter().any(|r| {
            r.width > 0
                && r.height > 0
                && i64::from(r.x) < i64::from(width)
                && i64::from(r.y) < i64::from(height)
                && i64::from(r.x) + i64::from(r.width) > 0
                && i64::from(r.y) + i64::from(r.height) > 0
        })
}

impl Drop for LayerSurface {
    fn drop(&mut self) {
        if let Some(blur) = self.blur.take().filter(Proxy::is_alive) {
            blur.destroy();
        }
        if self.role.is_alive() {
            self.role.destroy();
        }
    }
}

impl<S: Dispatch<ZwlrLayerSurfaceV1, Arc<LayerEvents>>>
    Dispatch<ZwlrLayerSurfaceV1, Arc<LayerEvents>, S> for LayerSurface
{
    fn event(
        _: &mut S,
        _: &ZwlrLayerSurfaceV1,
        event: Event,
        events: &Arc<LayerEvents>,
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        match event {
            Event::Configure {
                serial,
                width,
                height,
            } => {
                *events.configure.lock().expect("layer configure state") =
                    Some((serial, width, height))
            }
            Event::Closed => events.closed.store(true, Ordering::Relaxed),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_extent_requires_opposite_anchors_and_configure_uses_defaults() {
        let config = LayerSurfaceConfig {
            default_size: (1920, 32),
            ..LayerSurfaceConfig::default()
        };
        assert!(!config.valid_size(Anchor::Left, (0, 32)));
        assert!(config.valid_size(Anchor::Left | Anchor::Right | Anchor::Top, (0, 32)));
        assert_eq!(config.configured_size(1280, 0), (1280, 32));
    }

    #[test]
    fn off_surface_blur_is_rejected_without_coordinate_overflow() {
        let overlaps = InputRect {
            x: -10,
            y: 0,
            width: 11,
            height: 1,
        };
        let off_surface = InputRect {
            x: i32::MAX,
            y: 0,
            width: i32::MAX,
            height: 1,
        };
        assert!(region_intersects_bounds(&[overlaps], 10, 10));
        assert!(!region_intersects_bounds(&[off_surface], 10, 10));
    }
}
