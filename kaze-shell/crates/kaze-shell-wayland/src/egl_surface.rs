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

const EGL_FALSE: EGLBoolean = 0;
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
    egl_get_proc_address: unsafe extern "C" fn(*const c_char) -> *mut c_void,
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
    egl_swap_buffers_with_damage:
        Option<unsafe extern "C" fn(EGLDisplay, EGLSurface, *const EGLint, EGLint) -> EGLBoolean>,
    egl_get_error: unsafe extern "C" fn() -> EGLint,
}

unsafe fn load_sym<T>(handle: *mut c_void, name: &CStr) -> Result<T, String> {
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return Err(format!("missing symbol {}", name.to_string_lossy()));
    }
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

unsafe fn load_opt_sym<T>(handle: *mut c_void, name: &CStr) -> Option<T> {
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy(&ptr) })
    }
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
                    egl_get_platform_display: load_opt_sym(lib_egl, c"eglGetPlatformDisplay"),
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

    fn proc_addr(&self, name: &CStr) -> *mut c_void {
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
        if exts.contains("EGL_KHR_swap_buffers_with_damage") {
            let ptr = api.proc_addr(c"eglSwapBuffersWithDamageKHR");
            if !ptr.is_null() {
                api.egl_swap_buffers_with_damage = Some(unsafe { std::mem::transmute_copy(&ptr) });
            }
        } else if exts.contains("EGL_EXT_swap_buffers_with_damage") {
            let ptr = api.proc_addr(c"eglSwapBuffersWithDamageEXT");
            if !ptr.is_null() {
                api.egl_swap_buffers_with_damage = Some(unsafe { std::mem::transmute_copy(&ptr) });
            }
        }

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
        })
    }

    fn is_software_egl_device(api: &EglApi, display: EGLDisplay) -> bool {
        let query_dpy_ptr = api.proc_addr(c"eglQueryDisplayAttribEXT");
        let query_dev_ptr = api.proc_addr(c"eglQueryDeviceStringEXT");
        if query_dpy_ptr.is_null() || query_dev_ptr.is_null() {
            return false;
        }
        let query_dpy: unsafe extern "C" fn(EGLDisplay, EGLint, *mut EGLAttrib) -> EGLBoolean =
            unsafe { std::mem::transmute_copy(&query_dpy_ptr) };
        let query_dev: unsafe extern "C" fn(EGLDeviceEXT, EGLint) -> *const c_char =
            unsafe { std::mem::transmute_copy(&query_dev_ptr) };
        let mut dev: EGLAttrib = 0;
        if unsafe { query_dpy(display, EGL_DEVICE_EXT, &mut dev) } == EGL_FALSE || dev == 0 {
            return false;
        }
        let ext_ptr = unsafe { query_dev(dev as EGLDeviceEXT, EGL_EXTENSIONS) };
        if ext_ptr.is_null() {
            return false;
        }
        let dev_exts = unsafe { CStr::from_ptr(ext_ptr) }.to_string_lossy();
        dev_exts.contains("EGL_MESA_device_software")
    }

    pub fn renderer_name(&self) -> &str {
        &self.renderer_name
    }

    pub fn trim_idle_caches(&mut self, win: &mut EglWindow) -> usize {
        if self.terminated
            || !self
                .renderer
                .as_ref()
                .is_some_and(GlesPaintRenderer::has_idle_trim_work)
        {
            return 0;
        }
        match self.ensure_current_renderer(win) {
            Ok(renderer) => renderer.trim_idle_caches(),
            Err(_) => 0,
        }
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

    fn ensure_current_renderer(
        &mut self,
        win: &mut EglWindow,
    ) -> Result<&mut GlesPaintRenderer, EglCallError> {
        if self.current_surface != win.egl_surface {
            let ok = unsafe {
                (self.api.egl_make_current)(
                    self.display,
                    win.egl_surface,
                    win.egl_surface,
                    self.context,
                )
            };
            if ok == EGL_FALSE {
                let code = unsafe { (self.api.egl_get_error)() };
                self.current_surface = ptr::null_mut();
                return Err(EglCallError::from_egl_code("eglMakeCurrent", code));
            }
            self.current_surface = win.egl_surface;
        }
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

    pub fn clear_current(&mut self) {
        if !self.current_surface.is_null() && !self.terminated {
            unsafe {
                (self.api.egl_make_current)(
                    self.display,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
            }
            self.current_surface = ptr::null_mut();
        }
    }

    pub fn destroy_window(&mut self, win: EglWindow) {
        if self.current_surface == win.egl_surface {
            self.clear_current();
        }
        if !self.terminated && !win.egl_surface.is_null() {
            unsafe {
                (self.api.egl_destroy_surface)(self.display, win.egl_surface);
            }
        }
        if !win.wl_window.is_null() {
            unsafe {
                (self.api.wl_egl_window_destroy)(win.wl_window);
            }
        }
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
        self.clear_current();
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
