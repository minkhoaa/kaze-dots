use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::path::Path;
use std::ptr;

use kaze_render::{GlesApi, GlesPaintRenderer, GpuRenderError, PaintScene, Scene};

type EGLDisplay = *mut c_void;
type EGLConfig = *mut c_void;
type EGLContext = *mut c_void;
type EGLSurface = *mut c_void;
type EGLDeviceEXT = *mut c_void;
type EGLBoolean = c_uint;
type EGLenum = c_uint;
type EGLint = i32;
type EGLAttrib = isize;
type EglProc = Option<unsafe extern "C" fn()>;
type SwapBuffersWithDamage =
    unsafe extern "C" fn(EGLDisplay, EGLSurface, *const EGLint, EGLint) -> EGLBoolean;

const EGL_NO_DISPLAY: EGLDisplay = ptr::null_mut();
const EGL_FALSE: EGLBoolean = 0;
const EGL_TRUE: EGLBoolean = 1;
const EGL_ALPHA_SIZE: EGLint = 0x3021;
const EGL_BLUE_SIZE: EGLint = 0x3022;
const EGL_GREEN_SIZE: EGLint = 0x3023;
const EGL_RED_SIZE: EGLint = 0x3024;
const EGL_SURFACE_TYPE: EGLint = 0x3033;
const EGL_NONE: EGLint = 0x3038;
const EGL_RENDERABLE_TYPE: EGLint = 0x3040;
const EGL_EXTENSIONS: EGLint = 0x3055;
const EGL_CONTEXT_CLIENT_VERSION: EGLint = 0x3098;
const EGL_OPENGL_ES_API: EGLenum = 0x30A0;
const EGL_WINDOW_BIT: EGLint = 0x0004;
const EGL_OPENGL_ES2_BIT: EGLint = 0x0004;
const EGL_CONTEXT_LOST: EGLint = 0x300E;
const EGL_PLATFORM_WAYLAND_KHR: EGLenum = 0x31D8;
const EGL_DEVICE_EXT: EGLint = 0x322C;

const GL_RENDERER: c_uint = 0x1F01;

#[derive(Debug)]
pub enum EglCallError {
    ContextLost,
    Fatal(String),
    Surface(String),
}

impl EglCallError {
    fn from_egl_code(op: &str, code: EGLint) -> Self {
        if code == EGL_CONTEXT_LOST {
            Self::ContextLost
        } else {
            Self::Surface(format!("{op} failed with EGL error 0x{code:04x}"))
        }
    }

    fn teardown(op: &str, code: EGLint) -> Self {
        match Self::from_egl_code(op, code) {
            Self::Surface(message) => Self::Fatal(message),
            error => error,
        }
    }

    pub fn is_fatal(&self) -> bool {
        matches!(self, Self::ContextLost | Self::Fatal(_))
    }
}

impl std::fmt::Display for EglCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ContextLost => f.write_str("EGL_CONTEXT_LOST"),
            Self::Fatal(msg) | Self::Surface(msg) => f.write_str(msg),
        }
    }
}

struct EglApi {
    lib_wlegl: *mut c_void,
    lib_egl: *mut c_void,
    wl_egl_window_create: unsafe extern "C" fn(*mut c_void, c_int, c_int) -> *mut c_void,
    wl_egl_window_destroy: unsafe extern "C" fn(*mut c_void),
    wl_egl_window_resize: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int),
    egl_get_proc_address: unsafe extern "C" fn(*const c_char) -> EglProc,
    egl_get_display: unsafe extern "C" fn(*mut c_void) -> EGLDisplay,
    egl_get_platform_display:
        Option<unsafe extern "C" fn(EGLenum, *mut c_void, *const EGLAttrib) -> EGLDisplay>,
    egl_initialize: unsafe extern "C" fn(EGLDisplay, *mut EGLint, *mut EGLint) -> EGLBoolean,
    egl_terminate: unsafe extern "C" fn(EGLDisplay) -> EGLBoolean,
    egl_query_string: unsafe extern "C" fn(EGLDisplay, EGLint) -> *const c_char,
    egl_bind_api: unsafe extern "C" fn(EGLenum) -> EGLBoolean,
    egl_choose_config: unsafe extern "C" fn(
        EGLDisplay,
        *const EGLint,
        *mut EGLConfig,
        EGLint,
        *mut EGLint,
    ) -> EGLBoolean,
    egl_create_context:
        unsafe extern "C" fn(EGLDisplay, EGLConfig, EGLContext, *const EGLint) -> EGLContext,
    egl_destroy_context: unsafe extern "C" fn(EGLDisplay, EGLContext) -> EGLBoolean,
    egl_create_window_surface:
        unsafe extern "C" fn(EGLDisplay, EGLConfig, *mut c_void, *const EGLint) -> EGLSurface,
    egl_destroy_surface: unsafe extern "C" fn(EGLDisplay, EGLSurface) -> EGLBoolean,
    egl_make_current:
        unsafe extern "C" fn(EGLDisplay, EGLSurface, EGLSurface, EGLContext) -> EGLBoolean,
    egl_swap_interval: unsafe extern "C" fn(EGLDisplay, EGLint) -> EGLBoolean,
    egl_swap_buffers: unsafe extern "C" fn(EGLDisplay, EGLSurface) -> EGLBoolean,
    egl_swap_buffers_with_damage: Option<SwapBuffersWithDamage>,
    egl_get_error: unsafe extern "C" fn() -> EGLint,
}

trait EglFn: Copy {}

macro_rules! impl_egl_fn {
    ($($arg:ident),*) => {
        impl<R, $($arg),*> EglFn for unsafe extern "C" fn($($arg),*) -> R {}
    };
}

impl_egl_fn!();
impl_egl_fn!(A);
impl_egl_fn!(A, B);
impl_egl_fn!(A, B, C);
impl_egl_fn!(A, B, C, D);
impl_egl_fn!(A, B, C, D, E);

unsafe fn load_sym<T: EglFn>(handle: *mut c_void, name: &CStr) -> Result<T, String> {
    const { assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>()) };
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return Err(format!("missing symbol {}", name.to_string_lossy()));
    }
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

fn has_extension(extensions: &str, name: &str) -> bool {
    extensions.split_ascii_whitespace().any(|ext| ext == name)
}

impl EglApi {
    fn load() -> Result<Self, String> {
        Self::load_from_libraries(c"libwayland-egl.so.1", c"libEGL.so.1")
    }

    fn load_from_libraries(wlegl_name: &CStr, egl_name: &CStr) -> Result<Self, String> {
        let lib_wlegl =
            unsafe { libc::dlopen(wlegl_name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if lib_wlegl.is_null() {
            return Err(format!("unable to dlopen {}", wlegl_name.to_string_lossy()));
        }
        let lib_egl =
            unsafe { libc::dlopen(egl_name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if lib_egl.is_null() {
            unsafe {
                libc::dlclose(lib_wlegl);
            }
            return Err(format!("unable to dlopen {}", egl_name.to_string_lossy()));
        }
        let loaded = (|| -> Result<Self, String> {
            unsafe {
                Ok(Self {
                    lib_wlegl,
                    lib_egl,
                    wl_egl_window_create: load_sym(lib_wlegl, c"wl_egl_window_create")?,
                    wl_egl_window_destroy: load_sym(lib_wlegl, c"wl_egl_window_destroy")?,
                    wl_egl_window_resize: load_sym(lib_wlegl, c"wl_egl_window_resize")?,
                    egl_get_proc_address: load_sym(lib_egl, c"eglGetProcAddress")?,
                    egl_get_display: load_sym(lib_egl, c"eglGetDisplay")?,
                    egl_get_platform_display: load_sym(lib_egl, c"eglGetPlatformDisplay").ok(),
                    egl_initialize: load_sym(lib_egl, c"eglInitialize")?,
                    egl_terminate: load_sym(lib_egl, c"eglTerminate")?,
                    egl_query_string: load_sym(lib_egl, c"eglQueryString")?,
                    egl_bind_api: load_sym(lib_egl, c"eglBindAPI")?,
                    egl_choose_config: load_sym(lib_egl, c"eglChooseConfig")?,
                    egl_create_context: load_sym(lib_egl, c"eglCreateContext")?,
                    egl_destroy_context: load_sym(lib_egl, c"eglDestroyContext")?,
                    egl_create_window_surface: load_sym(lib_egl, c"eglCreateWindowSurface")?,
                    egl_destroy_surface: load_sym(lib_egl, c"eglDestroySurface")?,
                    egl_make_current: load_sym(lib_egl, c"eglMakeCurrent")?,
                    egl_swap_interval: load_sym(lib_egl, c"eglSwapInterval")?,
                    egl_swap_buffers: load_sym(lib_egl, c"eglSwapBuffers")?,
                    egl_swap_buffers_with_damage: None,
                    egl_get_error: load_sym(lib_egl, c"eglGetError")?,
                })
            }
        })();
        if loaded.is_err() {
            unsafe {
                libc::dlclose(lib_egl);
                libc::dlclose(lib_wlegl);
            }
        }
        loaded
    }

    fn query_string(&self, dpy: EGLDisplay, name: EGLint) -> Option<String> {
        let ptr = unsafe { (self.egl_query_string)(dpy, name) };
        if ptr.is_null() {
            return None;
        }
        Some(
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    }

    fn proc_addr(&self, name: &CStr) -> EglProc {
        unsafe { (self.egl_get_proc_address)(name.as_ptr()) }
    }
}

impl Drop for EglApi {
    fn drop(&mut self) {
        if !self.lib_egl.is_null() {
            unsafe {
                libc::dlclose(self.lib_egl);
            }
            self.lib_egl = ptr::null_mut();
        }
        if !self.lib_wlegl.is_null() {
            unsafe {
                libc::dlclose(self.lib_wlegl);
            }
            self.lib_wlegl = ptr::null_mut();
        }
    }
}

pub struct EglWindow {
    wl_window: *mut c_void,
    egl_surface: EGLSurface,
    pub width: u32,
    pub height: u32,
    swap_interval_set: bool,
}

pub struct EglRuntime {
    api: EglApi,
    display: EGLDisplay,
    config: EGLConfig,
    context: EGLContext,
    current_surface: EGLSurface,
    renderer: Option<GlesPaintRenderer>,
    renderer_name: String,
    allow_software_gl: bool,
    terminated: bool,
    deferred_destroy_windows: Vec<EglWindow>,
}

pub fn has_drm_render_node() -> bool {
    let Ok(entries) = std::fs::read_dir(Path::new("/dev/dri")) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
}

pub fn is_software_renderer_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("llvmpipe") || lower.contains("softpipe") || lower.contains("swrast")
}

pub fn egl_damage_rect(damage: (i32, i32, i32, i32), height: u32) -> [EGLint; 4] {
    let (bx, by, bw, bh) = damage;
    let h = height.min(i32::MAX as u32) as i32;
    let egl_y = h.saturating_sub(by.saturating_add(bh)).clamp(0, h);
    [bx.max(0), egl_y, bw.max(0), bh.max(0)]
}

impl EglRuntime {
    pub(crate) unsafe fn init(
        wl_display_ptr: *mut c_void,
        allow_software_gl: bool,
    ) -> Result<Self, String> {
        if wl_display_ptr.is_null() {
            return Err("null wl_display pointer".to_owned());
        }
        if !allow_software_gl && !has_drm_render_node() {
            return Err("no /dev/dri/renderD* node available".to_owned());
        }
        let mut api = EglApi::load()?;
        let display = if let Some(get_platform) = api.egl_get_platform_display {
            let d = unsafe { get_platform(EGL_PLATFORM_WAYLAND_KHR, wl_display_ptr, ptr::null()) };
            if !d.is_null() {
                d
            } else {
                unsafe { (api.egl_get_display)(wl_display_ptr) }
            }
        } else {
            unsafe { (api.egl_get_display)(wl_display_ptr) }
        };
        if display.is_null() {
            return Err("eglGetDisplay returned EGL_NO_DISPLAY".to_owned());
        }
        let mut major: EGLint = 0;
        let mut minor: EGLint = 0;
        if unsafe { (api.egl_initialize)(display, &mut major, &mut minor) } == EGL_FALSE {
            let code = unsafe { (api.egl_get_error)() };
            return Err(format!("eglInitialize failed (0x{code:04x})"));
        }

        if !allow_software_gl && Self::is_software_egl_device(&api, display) {
            unsafe {
                (api.egl_terminate)(display);
            }
            return Err("software EGL device rejected".to_owned());
        }

        let exts = api
            .query_string(display, EGL_EXTENSIONS)
            .unwrap_or_default();
        api.egl_swap_buffers_with_damage = [
            (
                "EGL_KHR_swap_buffers_with_damage",
                c"eglSwapBuffersWithDamageKHR",
            ),
            (
                "EGL_EXT_swap_buffers_with_damage",
                c"eglSwapBuffersWithDamageEXT",
            ),
        ]
        .into_iter()
        .filter(|(ext, _)| has_extension(&exts, ext))
        .find_map(|(_, name)| api.proc_addr(name))
        .map(|proc| unsafe {
            std::mem::transmute::<unsafe extern "C" fn(), SwapBuffersWithDamage>(proc)
        });

        if unsafe { (api.egl_bind_api)(EGL_OPENGL_ES_API) } == EGL_FALSE {
            unsafe {
                (api.egl_terminate)(display);
            }
            return Err("eglBindAPI(OPENGL_ES) failed".to_owned());
        }

        let cfg_attrs: [EGLint; 13] = [
            EGL_SURFACE_TYPE,
            EGL_WINDOW_BIT,
            EGL_RED_SIZE,
            8,
            EGL_GREEN_SIZE,
            8,
            EGL_BLUE_SIZE,
            8,
            EGL_ALPHA_SIZE,
            8,
            EGL_RENDERABLE_TYPE,
            EGL_OPENGL_ES2_BIT,
            EGL_NONE,
        ];
        let mut config: EGLConfig = ptr::null_mut();
        let mut ncfg: EGLint = 0;
        if unsafe {
            (api.egl_choose_config)(display, cfg_attrs.as_ptr(), &mut config, 1, &mut ncfg)
        } == EGL_FALSE
            || ncfg < 1
            || config.is_null()
        {
            unsafe {
                (api.egl_terminate)(display);
            }
            return Err("eglChooseConfig found no RGBA8 GLES2 config".to_owned());
        }

        let ctx_attrs: [EGLint; 3] = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
        let context = unsafe {
            (api.egl_create_context)(display, config, ptr::null_mut(), ctx_attrs.as_ptr())
        };
        if context.is_null() {
            let code = unsafe { (api.egl_get_error)() };
            unsafe {
                (api.egl_terminate)(display);
            }
            return Err(format!("eglCreateContext failed (0x{code:04x})"));
        }

        Ok(Self {
            api,
            display,
            config,
            context,
            current_surface: ptr::null_mut(),
            renderer: None,
            renderer_name: String::new(),
            allow_software_gl,
            terminated: false,
            deferred_destroy_windows: Vec::new(),
        })
    }

    fn is_software_egl_device(api: &EglApi, display: EGLDisplay) -> bool {
        let Some(exts) = api.query_string(EGL_NO_DISPLAY, EGL_EXTENSIONS) else {
            return false;
        };
        if !has_extension(&exts, "EGL_EXT_device_query")
            && !has_extension(&exts, "EGL_EXT_device_base")
        {
            return false;
        }
        let (Some(query_dpy), Some(query_dev)) = (
            api.proc_addr(c"eglQueryDisplayAttribEXT"),
            api.proc_addr(c"eglQueryDeviceStringEXT"),
        ) else {
            return false;
        };
        let query_dpy = unsafe {
            std::mem::transmute::<
                unsafe extern "C" fn(),
                unsafe extern "C" fn(EGLDisplay, EGLint, *mut EGLAttrib) -> EGLBoolean,
            >(query_dpy)
        };
        let query_dev = unsafe {
            std::mem::transmute::<
                unsafe extern "C" fn(),
                unsafe extern "C" fn(EGLDeviceEXT, EGLint) -> *const c_char,
            >(query_dev)
        };
        let mut dev: EGLAttrib = 0;
        if unsafe { query_dpy(display, EGL_DEVICE_EXT, &mut dev) } == EGL_FALSE || dev == 0 {
            return false;
        }
        let ext_ptr = unsafe { query_dev(dev as EGLDeviceEXT, EGL_EXTENSIONS) };
        if ext_ptr.is_null() {
            return false;
        }
        let dev_exts = unsafe { CStr::from_ptr(ext_ptr) }.to_string_lossy();
        has_extension(&dev_exts, "EGL_MESA_device_software")
    }

    pub fn renderer_name(&self) -> &str {
        &self.renderer_name
    }

    pub fn trim_idle_caches(&mut self, win: &mut EglWindow) -> Result<usize, EglCallError> {
        if self.terminated
            || !self
                .renderer
                .as_ref()
                .is_some_and(GlesPaintRenderer::has_idle_trim_work)
        {
            return Ok(0);
        }
        Ok(self.ensure_current_renderer(win)?.trim_idle_caches())
    }

    pub(crate) unsafe fn create_window(
        &self,
        wl_surface_ptr: *mut c_void,
        width: u32,
        height: u32,
    ) -> Result<EglWindow, EglCallError> {
        if wl_surface_ptr.is_null()
            || width == 0
            || height == 0
            || width > i32::MAX as u32
            || height > i32::MAX as u32
        {
            return Err(EglCallError::Surface(
                "invalid wl_surface or out-of-range dimensions".to_owned(),
            ));
        }
        let wl_window = unsafe {
            (self.api.wl_egl_window_create)(wl_surface_ptr, width as c_int, height as c_int)
        };
        if wl_window.is_null() {
            return Err(EglCallError::Surface(
                "wl_egl_window_create returned null".to_owned(),
            ));
        }
        let egl_surface = unsafe {
            (self.api.egl_create_window_surface)(self.display, self.config, wl_window, ptr::null())
        };
        if egl_surface.is_null() {
            let code = unsafe { (self.api.egl_get_error)() };
            unsafe {
                (self.api.wl_egl_window_destroy)(wl_window);
            }
            return Err(EglCallError::from_egl_code("eglCreateWindowSurface", code));
        }
        Ok(EglWindow {
            wl_window,
            egl_surface,
            width,
            height,
            swap_interval_set: false,
        })
    }

    pub fn resize_window(&self, win: &mut EglWindow, width: u32, height: u32) {
        let w = width.clamp(1, i32::MAX as u32);
        let h = height.clamp(1, i32::MAX as u32);
        if win.width != w || win.height != h {
            unsafe {
                (self.api.wl_egl_window_resize)(win.wl_window, w as c_int, h as c_int, 0, 0);
            }
            win.width = w;
            win.height = h;
        }
    }

    fn make_current(&mut self, surface: EGLSurface) -> Result<(), EglCallError> {
        if self.terminated {
            return Err(EglCallError::ContextLost);
        }
        if self.current_surface == surface {
            return Ok(());
        }
        let context = if surface.is_null() {
            ptr::null_mut()
        } else {
            self.context
        };
        let ok = unsafe { (self.api.egl_make_current)(self.display, surface, surface, context) };
        if ok != EGL_TRUE {
            let code = unsafe { (self.api.egl_get_error)() };
            return Err(if surface.is_null() {
                EglCallError::teardown("eglMakeCurrent(unbind)", code)
            } else {
                EglCallError::from_egl_code("eglMakeCurrent", code)
            });
        }
        self.current_surface = surface;
        Ok(())
    }

    fn ensure_current_renderer(
        &mut self,
        win: &mut EglWindow,
    ) -> Result<&mut GlesPaintRenderer, EglCallError> {
        self.make_current(win.egl_surface)?;
        if !win.swap_interval_set {
            unsafe {
                (self.api.egl_swap_interval)(self.display, 0);
            }
            win.swap_interval_set = true;
        }
        if self.renderer.is_none() {
            let gl = GlesApi::load().map_err(|e| EglCallError::Fatal(e.to_string()))?;
            let name = gl.get_string_lossy(GL_RENDERER).unwrap_or_default();
            if !self.allow_software_gl && is_software_renderer_name(&name) {
                return Err(EglCallError::Fatal(format!(
                    "software GL renderer rejected: {name}"
                )));
            }
            self.renderer_name = name;
            let renderer =
                GlesPaintRenderer::new(gl).map_err(|e| EglCallError::Fatal(e.to_string()))?;
            self.renderer = Some(renderer);
        }
        self.renderer
            .as_mut()
            .ok_or_else(|| EglCallError::Fatal("GLES renderer unavailable".to_owned()))
    }

    pub fn render_paint_scene(
        &mut self,
        win: &mut EglWindow,
        scene: &PaintScene,
        scale: f32,
    ) -> Result<(), EglCallError> {
        let w = win.width;
        let h = win.height;
        let renderer = self.ensure_current_renderer(win)?;
        renderer
            .render(scene, w, h, scale)
            .map_err(|err| match err {
                GpuRenderError::UnsupportedOp(op) => {
                    EglCallError::Surface(format!("unsupported op: {op}"))
                }
                other => EglCallError::Surface(other.to_string()),
            })
    }

    pub fn render_scene(
        &mut self,
        win: &mut EglWindow,
        scene: &Scene,
        scale: f32,
    ) -> Result<(), EglCallError> {
        let w = win.width;
        let h = win.height;
        let renderer = self.ensure_current_renderer(win)?;
        renderer
            .render_scene(scene, w, h, scale)
            .map_err(|err| match err {
                GpuRenderError::UnsupportedOp(op) => {
                    EglCallError::Surface(format!("unsupported op: {op}"))
                }
                other => EglCallError::Surface(other.to_string()),
            })
    }

    pub fn swap_buffers(
        &mut self,
        win: &EglWindow,
        damage: Option<(i32, i32, i32, i32)>,
    ) -> Result<(), EglCallError> {
        let ok =
            if let (Some(dmg), Some(swap_dmg)) = (damage, self.api.egl_swap_buffers_with_damage) {
                let rect = egl_damage_rect(dmg, win.height);
                unsafe { swap_dmg(self.display, win.egl_surface, rect.as_ptr(), 1) }
            } else {
                unsafe { (self.api.egl_swap_buffers)(self.display, win.egl_surface) }
            };
        if ok == EGL_FALSE {
            let code = unsafe { (self.api.egl_get_error)() };
            return Err(EglCallError::from_egl_code("eglSwapBuffers", code));
        }
        Ok(())
    }

    pub fn clear_current(&mut self) -> Result<(), EglCallError> {
        self.make_current(ptr::null_mut())
    }

    pub fn destroy_window(&mut self, win: EglWindow) -> Result<(), EglCallError> {
        if self.terminated {
            self.deferred_destroy_windows.push(win);
            return Err(EglCallError::ContextLost);
        }
        if self.current_surface == win.egl_surface {
            if let Err(err) = self.clear_current() {
                self.deferred_destroy_windows.push(win);
                return Err(err);
            }
        }
        if unsafe { (self.api.egl_destroy_surface)(self.display, win.egl_surface) } != EGL_TRUE {
            let code = unsafe { (self.api.egl_get_error)() };
            self.deferred_destroy_windows.push(win);
            return Err(EglCallError::teardown("eglDestroySurface", code));
        }
        unsafe {
            (self.api.wl_egl_window_destroy)(win.wl_window);
        }
        Ok(())
    }

    pub fn shutdown(&mut self) {
        if self.terminated {
            return;
        }
        if let Some(mut renderer) = self.renderer.take() {
            if !self.current_surface.is_null() {
                renderer.destroy();
            }
        }
        if self.clear_current().is_err() {
            self.terminated = true;
            self.api.lib_egl = ptr::null_mut();
            self.api.lib_wlegl = ptr::null_mut();
            return;
        }
        if !self.context.is_null() {
            unsafe {
                (self.api.egl_destroy_context)(self.display, self.context);
            }
            self.context = ptr::null_mut();
        }
        if !self.display.is_null() {
            unsafe {
                (self.api.egl_terminate)(self.display);
            }
            self.display = ptr::null_mut();
        }
        for win in self.deferred_destroy_windows.drain(..) {
            unsafe {
                (self.api.wl_egl_window_destroy)(win.wl_window);
            }
        }
        self.terminated = true;
    }
}

impl Drop for EglRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_bind_and_teardown_preserve_native_window_lifetime() {
        unsafe extern "C" fn stub_create_window(_: *mut c_void, _: c_int, _: c_int) -> *mut c_void {
            ptr::null_mut()
        }
        unsafe extern "C" fn stub_resize(_: *mut c_void, _: c_int, _: c_int, _: c_int, _: c_int) {}
        unsafe extern "C" fn stub_proc_address(_: *const c_char) -> EglProc {
            None
        }
        unsafe extern "C" fn stub_get_display(_: *mut c_void) -> EGLDisplay {
            ptr::null_mut()
        }
        unsafe extern "C" fn stub_initialize(
            _: EGLDisplay,
            _: *mut EGLint,
            _: *mut EGLint,
        ) -> EGLBoolean {
            EGL_FALSE
        }
        unsafe extern "C" fn stub_terminate(_: EGLDisplay) -> EGLBoolean {
            EGL_TRUE
        }
        unsafe extern "C" fn stub_query_string(_: EGLDisplay, _: EGLint) -> *const c_char {
            ptr::null()
        }
        unsafe extern "C" fn stub_bind_api(_: EGLenum) -> EGLBoolean {
            EGL_FALSE
        }
        unsafe extern "C" fn stub_choose_config(
            _: EGLDisplay,
            _: *const EGLint,
            _: *mut EGLConfig,
            _: EGLint,
            _: *mut EGLint,
        ) -> EGLBoolean {
            EGL_FALSE
        }
        unsafe extern "C" fn stub_create_context(
            _: EGLDisplay,
            _: EGLConfig,
            _: EGLContext,
            _: *const EGLint,
        ) -> EGLContext {
            ptr::null_mut()
        }
        unsafe extern "C" fn stub_destroy_context(_: EGLDisplay, _: EGLContext) -> EGLBoolean {
            EGL_TRUE
        }
        unsafe extern "C" fn stub_create_surface(
            _: EGLDisplay,
            _: EGLConfig,
            _: *mut c_void,
            _: *const EGLint,
        ) -> EGLSurface {
            ptr::null_mut()
        }
        unsafe extern "C" fn stub_swap_interval(_: EGLDisplay, _: EGLint) -> EGLBoolean {
            EGL_FALSE
        }
        unsafe extern "C" fn stub_swap_buffers(_: EGLDisplay, _: EGLSurface) -> EGLBoolean {
            EGL_FALSE
        }
        unsafe extern "C" fn fail_bind(
            _: EGLDisplay,
            _: EGLSurface,
            _: EGLSurface,
            _: EGLContext,
        ) -> EGLBoolean {
            EGL_FALSE
        }
        unsafe extern "C" fn fail_destroy(_: EGLDisplay, surface: EGLSurface) -> EGLBoolean {
            unsafe { *surface.cast::<bool>() = true };
            EGL_FALSE
        }
        unsafe extern "C" fn destroy_native(window: *mut c_void) {
            unsafe { *window.cast::<bool>() = true };
        }
        unsafe extern "C" fn get_error() -> EGLint {
            0x300D
        }

        let api = EglApi {
            lib_wlegl: ptr::null_mut(),
            lib_egl: ptr::null_mut(),
            wl_egl_window_create: stub_create_window,
            wl_egl_window_destroy: destroy_native,
            wl_egl_window_resize: stub_resize,
            egl_get_proc_address: stub_proc_address,
            egl_get_display: stub_get_display,
            egl_get_platform_display: None,
            egl_initialize: stub_initialize,
            egl_terminate: stub_terminate,
            egl_query_string: stub_query_string,
            egl_bind_api: stub_bind_api,
            egl_choose_config: stub_choose_config,
            egl_create_context: stub_create_context,
            egl_destroy_context: stub_destroy_context,
            egl_create_window_surface: stub_create_surface,
            egl_destroy_surface: fail_destroy,
            egl_make_current: fail_bind,
            egl_swap_interval: stub_swap_interval,
            egl_swap_buffers: stub_swap_buffers,
            egl_swap_buffers_with_damage: None,
            egl_get_error: get_error,
        };
        let mut destroy_attempted = false;
        let mut native_destroyed = false;
        let surface = ptr::from_mut(&mut destroy_attempted).cast();
        let native = ptr::from_mut(&mut native_destroyed).cast();
        let window = || EglWindow {
            egl_surface: surface,
            wl_window: native,
            width: 1,
            height: 1,
            swap_interval_set: false,
        };
        let mut runtime = EglRuntime {
            api,
            display: ptr::null_mut(),
            config: ptr::null_mut(),
            context: ptr::null_mut(),
            current_surface: surface,
            renderer: None,
            renderer_name: String::new(),
            allow_software_gl: false,
            terminated: false,
            deferred_destroy_windows: Vec::new(),
        };
        let assert_fatal = |result: Result<(), EglCallError>| {
            assert!(result.is_err_and(|err| err.is_fatal()));
        };
        assert!(runtime.make_current(native).is_err());
        assert_eq!(runtime.current_surface, surface);
        assert_fatal(runtime.clear_current());
        assert_eq!(runtime.current_surface, surface);
        assert_fatal(runtime.destroy_window(window()));
        assert_eq!(runtime.current_surface, surface);
        assert!(!destroy_attempted);
        assert!(!native_destroyed);

        runtime.current_surface = ptr::null_mut();
        assert_fatal(runtime.destroy_window(window()));
        assert!(destroy_attempted);
        assert!(!native_destroyed);
    }

    #[test]
    fn egl_extension_names_require_exact_tokens() {
        let exts = "EGL_EXT_device_enumeration EGL_EXT_device_query_extra EGL_EXT_device_base";
        assert!(!has_extension(exts, "EGL_EXT_device_query"));
        assert!(has_extension(exts, "EGL_EXT_device_base"));
    }

    #[test]
    fn software_renderer_names_and_egl_damage_y_flip() {
        assert!(is_software_renderer_name(
            "llvmpipe (LLVM 19.1.7, 256 bits)"
        ));
        assert!(is_software_renderer_name("softpipe"));
        assert!(!is_software_renderer_name(
            "virgl (Mesa Intel(R) Graphics (ADL GT2))"
        ));
        assert_eq!(egl_damage_rect((10, 5, 100, 20), 44), [10, 19, 100, 20]);
        assert_eq!(egl_damage_rect((0, 0, 1920, 44), 44), [0, 0, 1920, 44]);
        assert_eq!(
            egl_damage_rect((0, 0, 10, 10), u32::MAX),
            [0, i32::MAX - 10, 10, 10]
        );
    }

    #[test]
    fn egl_api_load_closes_handles_on_missing_library_or_symbol() {
        assert!(EglApi::load_from_libraries(
            c"libkaze_nonexistent_wlegl.so.0",
            c"libkaze_nonexistent_egl.so.0",
        )
        .is_err());
        assert!(
            EglApi::load_from_libraries(c"libc.so.6", c"libkaze_nonexistent_egl.so.0").is_err()
        );
        let err = match EglApi::load_from_libraries(c"libc.so.6", c"libc.so.6") {
            Ok(_) => panic!("libc should not export EGL symbols"),
            Err(err) => err,
        };
        assert!(err.contains("missing symbol"));
    }
}
