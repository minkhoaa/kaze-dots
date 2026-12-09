use crate::idle_grace_overlay::{LayerSpec, OverlayBackend, OverlayEvents, GRACE_LAYER};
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

pub struct FadeSurface {
    surface: NonNull<c_void>,
    data: NonNull<FrameData>,
}

impl Drop for FadeSurface {
    fn drop(&mut self) {
        let data = unsafe {
            nt_fade_free(self.surface.as_ptr());
            Box::from_raw(self.data.as_ptr())
        };
        if let Ok(mut events) = data.events.try_borrow_mut() {
            events.remove(&data.output);
        };
    }
}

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
}

impl LayerShellOverlay {
    #[allow(
        clippy::missing_safety_doc,
        reason = "Non-null globals must be live wl_compositor, wl_shm, zwlr_layer_shell_v1 and wp_viewporter libwayland-client proxies respectively, on the same connection and dispatch thread and kept valid until the globals are cleared"
    )]
    pub unsafe fn set_globals(
        &mut self,
        compositor: *mut c_void,
        shm: *mut c_void,
        layer_shell: *mut c_void,
        viewporter: *mut c_void,
    ) {
        self.globals = NonNull::new(compositor)
            .zip(NonNull::new(shm))
            .zip(NonNull::new(layer_shell).zip(NonNull::new(viewporter)))
            .map(|((compositor, shm), (layer_shell, viewporter))| Globals {
                compositor,
                shm,
                layer_shell,
                viewporter,
            });
    }

    pub fn clear_globals(&mut self) {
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
        let data_ptr = Box::into_raw(Box::new(FrameData {
            output,
            events: Rc::clone(&self.frames),
        }));
        let surface = unsafe {
            nt_fade_new(
                globals.compositor.as_ptr(),
                globals.shm.as_ptr(),
                globals.layer_shell.as_ptr(),
                globals.viewporter.as_ptr(),
                target.as_ptr(),
                c"kaze-idle-grace".as_ptr(),
                frame_ready,
                data_ptr.cast(),
            )
        };
        let Some(surface) = NonNull::new(surface) else {
            unsafe {
                drop(Box::from_raw(data_ptr));
            }
            return None;
        };
        Some(FadeSurface {
            surface,
            data: unsafe { NonNull::new_unchecked(data_ptr) },
        })
    }

    fn paint_black(&mut self, surface: &FadeSurface, alpha: f32) {
        unsafe {
            nt_fade_paint(
                surface.surface.as_ptr(),
                (alpha.clamp(0., 1.) * 255.).round() as u8,
            )
        };
    }

    fn request_frame(&mut self, surface: &FadeSurface) {
        unsafe { nt_fade_request_frame(surface.surface.as_ptr()) };
    }

    fn destroy(&mut self, surface: FadeSurface) {
        drop(surface);
    }
}
