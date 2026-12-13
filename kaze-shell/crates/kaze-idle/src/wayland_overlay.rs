use crate::idle_grace_overlay::{LayerSpec, OverlayBackend, OverlayEvents, GRACE_LAYER};
use crate::wayland_idle::{NativeHandle, NativeHandles};
use libc::{c_char, c_void};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ptr::NonNull;
use std::rc::Rc;

unsafe extern "C" {
    fn nt_fade_new(
        compositor: *mut c_void,
        shm: *mut c_void,
        layer_shell: *mut c_void,
        viewporter: *mut c_void,
        output: *mut c_void,
        name: *const c_char,
        ready: unsafe extern "C" fn(*mut c_void),
        user: *mut c_void,
    ) -> *mut c_void;
    fn nt_fade_paint(surface: *mut c_void, alpha: u8);
    fn nt_fade_request_frame(surface: *mut c_void);
    fn nt_fade_free(surface: *mut c_void);
}

type Frames = Rc<RefCell<BTreeSet<u32>>>;

struct FrameData {
    output: u32,
    events: Frames,
}

unsafe extern "C" fn frame_ready(data: *mut c_void) {
    if data.is_null() {
        return;
    }
    let data = unsafe { &*data.cast::<FrameData>() };
    if let Ok(mut events) = data.events.try_borrow_mut() {
        events.insert(data.output);
    }
}

pub struct FadeSurface(Rc<NativeHandle<NativeFade>>);

#[derive(Clone, Copy)]
struct NativeFade {
    surface: NonNull<c_void>,
    data: NonNull<FrameData>,
}

impl NativeFade {
    fn release(self) {
        let data = unsafe {
            nt_fade_free(self.surface.as_ptr());
            Box::from_raw(self.data.as_ptr())
        };
        if let Ok(mut events) = data.events.try_borrow_mut() {
            events.remove(&data.output);
        };
    }
}

#[derive(PartialEq, Eq)]
struct Globals {
    compositor: NonNull<c_void>,
    shm: NonNull<c_void>,
    layer_shell: NonNull<c_void>,
    viewporter: NonNull<c_void>,
}

#[derive(Default)]
pub struct LayerShellOverlay {
    globals: Option<Globals>,
    outputs: BTreeMap<u32, NonNull<c_void>>,
    frames: Frames,
    surfaces: NativeHandles<NativeFade>,
}

impl Drop for LayerShellOverlay {
    fn drop(&mut self) {
        self.clear_globals();
    }
}

impl LayerShellOverlay {
    #[allow(
        clippy::missing_safety_doc,
        reason = "Non-null globals must be live wl_compositor, wl_shm, zwlr_layer_shell_v1 and wp_viewporter libwayland-client proxies respectively, on the same connection and dispatch thread and kept valid until cleared, replaced or dropped"
    )]
    pub unsafe fn set_globals(
        &mut self,
        compositor: *mut c_void,
        shm: *mut c_void,
        layer_shell: *mut c_void,
        viewporter: *mut c_void,
    ) {
        let globals = NonNull::new(compositor)
            .zip(NonNull::new(shm))
            .zip(NonNull::new(layer_shell).zip(NonNull::new(viewporter)))
            .map(|((compositor, shm), (layer_shell, viewporter))| Globals {
                compositor,
                shm,
                layer_shell,
                viewporter,
            });
        if self.globals.is_some() && self.globals != globals {
            self.clear_globals();
        }
        self.globals = globals;
    }

    pub fn clear_globals(&mut self) {
        self.surfaces.clear();
        self.frames.take();
        self.globals = None;
        self.outputs.clear();
    }

    #[allow(
        clippy::missing_safety_doc,
        reason = "Output pointers must be live wl_output libwayland-client proxies from the same connection as the globals and remain live until removed; IDs identify unique output lifetimes"
    )]
    pub unsafe fn set_outputs(&mut self, outputs: impl IntoIterator<Item = (u32, *mut c_void)>) {
        self.outputs = outputs
            .into_iter()
            .filter_map(|(id, output)| NonNull::new(output).map(|output| (id, output)))
            .collect();
    }
}

impl OverlayEvents for LayerShellOverlay {
    fn take_ready_outputs(&mut self) -> BTreeSet<u32> {
        self.frames.take()
    }
}

impl OverlayBackend for LayerShellOverlay {
    type Output = u32;
    type Surface = FadeSurface;

    fn eligible_outputs(&self) -> BTreeSet<u32> {
        if self.globals.is_none() {
            BTreeSet::new()
        } else {
            self.outputs.keys().copied().collect()
        }
    }

    fn create(&mut self, output: u32, spec: LayerSpec) -> Option<FadeSurface> {
        if spec != GRACE_LAYER {
            return None;
        }
        let globals = self.globals.as_ref()?;
        let target = self.outputs.get(&output)?;
        let data = NonNull::from(Box::leak(Box::new(FrameData {
            output,
            events: Rc::clone(&self.frames),
        })));
        let surface = unsafe {
            nt_fade_new(
                globals.compositor.as_ptr(),
                globals.shm.as_ptr(),
                globals.layer_shell.as_ptr(),
                globals.viewporter.as_ptr(),
                target.as_ptr(),
                c"kaze-idle-grace".as_ptr(),
                frame_ready,
                data.as_ptr().cast(),
            )
        };
        let Some(surface) = NonNull::new(surface) else {
            unsafe {
                drop(Box::from_raw(data.as_ptr()));
            }
            return None;
        };
        let handle = self
            .surfaces
            .track(NativeFade { surface, data }, NativeFade::release);
        Some(FadeSurface(handle))
    }

    fn paint_black(&mut self, surface: &FadeSurface, alpha: f32) {
        if let Some(surface) = surface.0.get() {
            unsafe {
                nt_fade_paint(
                    surface.surface.as_ptr(),
                    (alpha.clamp(0., 1.) * 255.).round() as u8,
                )
            };
        }
    }

    fn request_frame(&mut self, surface: &FadeSurface) {
        if let Some(surface) = surface.0.get() {
            unsafe { nt_fade_request_frame(surface.surface.as_ptr()) };
        }
    }

    fn destroy(&mut self, surface: FadeSurface) {
        drop(surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_surface_can_outlive_globals() {
        for clear in [true, false] {
            let mut backend = LayerShellOverlay::default();
            let frames = Rc::clone(&backend.frames);
            let data = NonNull::from(Box::leak(Box::new(FrameData {
                output: 1,
                events: Rc::clone(&frames),
            })));
            let fade = FadeSurface(backend.surfaces.track(
                NativeFade {
                    surface: NonNull::dangling(),
                    data,
                },
                |fade| unsafe { drop(Box::from_raw(fade.data.as_ptr())) },
            ));
            if clear {
                backend.clear_globals();
                assert!(fade.0.get().is_none());
                assert_eq!(Rc::strong_count(&frames), 2);
                backend.paint_black(&fade, 1.);
                backend.request_frame(&fade);
            }
            drop(backend);
            assert!(fade.0.get().is_none());
            assert_eq!(Rc::strong_count(&frames), 1);
            drop(fade);
        }
    }
}
