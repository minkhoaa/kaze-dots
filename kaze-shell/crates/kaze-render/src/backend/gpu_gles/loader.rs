use std::ffi::{c_char, c_int, c_uchar, c_uint, c_void, CStr, CString};

use super::GpuRenderError;

pub type GLenum = c_uint;
pub type GLuint = c_uint;
pub type GLint = c_int;
pub type GLsizei = c_int;
pub type GLfloat = f32;
pub type GLboolean = c_uchar;
pub type GLbitfield = c_uint;

pub const GL_NO_ERROR: GLenum = 0;
pub const GL_ZERO: GLenum = 0;
pub const GL_TRIANGLE_STRIP: GLenum = 0x0005;
pub const GL_ONE: GLenum = 1;
pub const GL_ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
pub const GL_BLEND: GLenum = 0x0BE2;
pub const GL_SCISSOR_TEST: GLenum = 0x0C11;
pub const GL_UNPACK_ALIGNMENT: GLenum = 0x0CF5;
pub const GL_TEXTURE_2D: GLenum = 0x0DE1;
pub const GL_UNSIGNED_BYTE: GLenum = 0x1401;
pub const GL_FLOAT: GLenum = 0x1406;
pub const GL_ALPHA: GLenum = 0x1906;
pub const GL_RGBA: GLenum = 0x1908;
pub const GL_VENDOR: GLenum = 0x1F00;
pub const GL_RENDERER: GLenum = 0x1F01;
pub const GL_VERSION: GLenum = 0x1F02;
pub const GL_EXTENSIONS: GLenum = 0x1F03;
pub const GL_NEAREST: GLint = 0x2600;
pub const GL_LINEAR: GLint = 0x2601;
pub const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
pub const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
pub const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
pub const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
pub const GL_COLOR_BUFFER_BIT: GLbitfield = 0x0000_4000;
pub const GL_CONSTANT_COLOR: GLenum = 0x8001;
pub const GL_ONE_MINUS_CONSTANT_COLOR: GLenum = 0x8002;
pub const GL_CLAMP_TO_EDGE: GLint = 0x812F;
pub const GL_TEXTURE0: GLenum = 0x84C0;
pub const GL_FRAGMENT_SHADER: GLenum = 0x8B30;
pub const GL_VERTEX_SHADER: GLenum = 0x8B31;
pub const GL_COMPILE_STATUS: GLenum = 0x8B81;
pub const GL_LINK_STATUS: GLenum = 0x8B82;
pub const GL_INFO_LOG_LENGTH: GLenum = 0x8B84;
pub const GL_FRAMEBUFFER_COMPLETE: GLenum = 0x8CD5;
pub const GL_COLOR_ATTACHMENT0: GLenum = 0x8CE0;
pub const GL_FRAMEBUFFER: GLenum = 0x8D40;

pub struct GlesApi {
    handle: *mut c_void,
    pub(super) viewport: unsafe extern "C" fn(GLint, GLint, GLsizei, GLsizei),
    pub(super) scissor: unsafe extern "C" fn(GLint, GLint, GLsizei, GLsizei),
    pub(super) enable: unsafe extern "C" fn(GLenum),
    pub(super) disable: unsafe extern "C" fn(GLenum),
    pub(super) blend_func: unsafe extern "C" fn(GLenum, GLenum),
    pub(super) blend_color: unsafe extern "C" fn(GLfloat, GLfloat, GLfloat, GLfloat),
    pub(super) clear_color: unsafe extern "C" fn(GLfloat, GLfloat, GLfloat, GLfloat),
    pub(super) clear: unsafe extern "C" fn(GLbitfield),
    pub(super) get_error: unsafe extern "C" fn() -> GLenum,
    pub(super) get_string: unsafe extern "C" fn(GLenum) -> *const c_uchar,
    pub(super) create_shader: unsafe extern "C" fn(GLenum) -> GLuint,
    pub(super) shader_source:
        unsafe extern "C" fn(GLuint, GLsizei, *const *const c_char, *const GLint),
    pub(super) compile_shader: unsafe extern "C" fn(GLuint),
    pub(super) get_shaderiv: unsafe extern "C" fn(GLuint, GLenum, *mut GLint),
    pub(super) get_shader_info_log:
        unsafe extern "C" fn(GLuint, GLsizei, *mut GLsizei, *mut c_char),
    pub(super) delete_shader: unsafe extern "C" fn(GLuint),
    pub(super) create_program: unsafe extern "C" fn() -> GLuint,
    pub(super) attach_shader: unsafe extern "C" fn(GLuint, GLuint),
    pub(super) link_program: unsafe extern "C" fn(GLuint),
    pub(super) get_programiv: unsafe extern "C" fn(GLuint, GLenum, *mut GLint),
    pub(super) get_program_info_log:
        unsafe extern "C" fn(GLuint, GLsizei, *mut GLsizei, *mut c_char),
    pub(super) delete_program: unsafe extern "C" fn(GLuint),
    pub(super) use_program: unsafe extern "C" fn(GLuint),
    pub(super) get_attrib_location: unsafe extern "C" fn(GLuint, *const c_char) -> GLint,
    pub(super) get_uniform_location: unsafe extern "C" fn(GLuint, *const c_char) -> GLint,
    pub(super) uniform1i: unsafe extern "C" fn(GLint, GLint),
    pub(super) uniform1f: unsafe extern "C" fn(GLint, GLfloat),
    pub(super) uniform2f: unsafe extern "C" fn(GLint, GLfloat, GLfloat),
    pub(super) uniform4f: unsafe extern "C" fn(GLint, GLfloat, GLfloat, GLfloat, GLfloat),
    #[allow(dead_code)]
    pub(super) uniform4fv: unsafe extern "C" fn(GLint, GLsizei, *const GLfloat),
    pub(super) enable_vertex_attrib_array: unsafe extern "C" fn(GLuint),
    pub(super) disable_vertex_attrib_array: unsafe extern "C" fn(GLuint),
    pub(super) vertex_attrib_pointer:
        unsafe extern "C" fn(GLuint, GLint, GLenum, GLboolean, GLsizei, *const c_void),
    pub(super) draw_arrays: unsafe extern "C" fn(GLenum, GLint, GLsizei),
    pub(super) gen_textures: unsafe extern "C" fn(GLsizei, *mut GLuint),
    pub(super) delete_textures: unsafe extern "C" fn(GLsizei, *const GLuint),
    pub(super) bind_texture: unsafe extern "C" fn(GLenum, GLuint),
    pub(super) active_texture: unsafe extern "C" fn(GLenum),
    pub(super) tex_parameteri: unsafe extern "C" fn(GLenum, GLenum, GLint),
    pub(super) tex_image_2d: unsafe extern "C" fn(
        GLenum,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLint,
        GLenum,
        GLenum,
        *const c_void,
    ),
    pub(super) tex_sub_image_2d: unsafe extern "C" fn(
        GLenum,
        GLint,
        GLint,
        GLint,
        GLsizei,
        GLsizei,
        GLenum,
        GLenum,
        *const c_void,
    ),
    pub(super) pixel_storei: unsafe extern "C" fn(GLenum, GLint),
    pub(super) copy_tex_sub_image_2d:
        unsafe extern "C" fn(GLenum, GLint, GLint, GLint, GLint, GLint, GLsizei, GLsizei),
    pub(super) gen_framebuffers: unsafe extern "C" fn(GLsizei, *mut GLuint),
    pub(super) delete_framebuffers: unsafe extern "C" fn(GLsizei, *const GLuint),
    pub(super) bind_framebuffer: unsafe extern "C" fn(GLenum, GLuint),
    pub(super) framebuffer_texture_2d: unsafe extern "C" fn(GLenum, GLenum, GLenum, GLuint, GLint),
    pub(super) check_framebuffer_status: unsafe extern "C" fn(GLenum) -> GLenum,
    #[allow(dead_code)]
    pub(super) finish: unsafe extern "C" fn(),
}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Result<T, GpuRenderError> {
    const { assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>()) };
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return Err(GpuRenderError::Load(format!(
            "missing GLES symbol {}",
            name.to_string_lossy()
        )));
    }
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

impl GlesApi {
    pub fn load() -> Result<Self, GpuRenderError> {
        Self::load_from_library(c"libGLESv2.so.2")
    }

    fn load_from_library(lib_name: &CStr) -> Result<Self, GpuRenderError> {
        let handle = unsafe { libc::dlopen(lib_name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if handle.is_null() {
            return Err(GpuRenderError::Load(format!(
                "unable to dlopen {}",
                lib_name.to_string_lossy()
            )));
        }
        let result = (|| -> Result<Self, GpuRenderError> {
            unsafe {
                Ok(Self {
                    handle,
                    viewport: load_sym(handle, c"glViewport")?,
                    scissor: load_sym(handle, c"glScissor")?,
                    enable: load_sym(handle, c"glEnable")?,
                    disable: load_sym(handle, c"glDisable")?,
                    blend_func: load_sym(handle, c"glBlendFunc")?,
                    blend_color: load_sym(handle, c"glBlendColor")?,
                    clear_color: load_sym(handle, c"glClearColor")?,
                    clear: load_sym(handle, c"glClear")?,
                    get_error: load_sym(handle, c"glGetError")?,
                    get_string: load_sym(handle, c"glGetString")?,
                    create_shader: load_sym(handle, c"glCreateShader")?,
                    shader_source: load_sym(handle, c"glShaderSource")?,
                    compile_shader: load_sym(handle, c"glCompileShader")?,
                    get_shaderiv: load_sym(handle, c"glGetShaderiv")?,
                    get_shader_info_log: load_sym(handle, c"glGetShaderInfoLog")?,
                    delete_shader: load_sym(handle, c"glDeleteShader")?,
                    create_program: load_sym(handle, c"glCreateProgram")?,
                    attach_shader: load_sym(handle, c"glAttachShader")?,
                    link_program: load_sym(handle, c"glLinkProgram")?,
                    get_programiv: load_sym(handle, c"glGetProgramiv")?,
                    get_program_info_log: load_sym(handle, c"glGetProgramInfoLog")?,
                    delete_program: load_sym(handle, c"glDeleteProgram")?,
                    use_program: load_sym(handle, c"glUseProgram")?,
                    get_attrib_location: load_sym(handle, c"glGetAttribLocation")?,
                    get_uniform_location: load_sym(handle, c"glGetUniformLocation")?,
                    uniform1i: load_sym(handle, c"glUniform1i")?,
                    uniform1f: load_sym(handle, c"glUniform1f")?,
                    uniform2f: load_sym(handle, c"glUniform2f")?,
                    uniform4f: load_sym(handle, c"glUniform4f")?,
                    uniform4fv: load_sym(handle, c"glUniform4fv")?,
                    enable_vertex_attrib_array: load_sym(handle, c"glEnableVertexAttribArray")?,
                    disable_vertex_attrib_array: load_sym(handle, c"glDisableVertexAttribArray")?,
                    vertex_attrib_pointer: load_sym(handle, c"glVertexAttribPointer")?,
                    draw_arrays: load_sym(handle, c"glDrawArrays")?,
                    gen_textures: load_sym(handle, c"glGenTextures")?,
                    delete_textures: load_sym(handle, c"glDeleteTextures")?,
                    bind_texture: load_sym(handle, c"glBindTexture")?,
                    active_texture: load_sym(handle, c"glActiveTexture")?,
                    tex_parameteri: load_sym(handle, c"glTexParameteri")?,
                    tex_image_2d: load_sym(handle, c"glTexImage2D")?,
                    tex_sub_image_2d: load_sym(handle, c"glTexSubImage2D")?,
                    pixel_storei: load_sym(handle, c"glPixelStorei")?,
                    copy_tex_sub_image_2d: load_sym(handle, c"glCopyTexSubImage2D")?,
                    gen_framebuffers: load_sym(handle, c"glGenFramebuffers")?,
                    delete_framebuffers: load_sym(handle, c"glDeleteFramebuffers")?,
                    bind_framebuffer: load_sym(handle, c"glBindFramebuffer")?,
                    framebuffer_texture_2d: load_sym(handle, c"glFramebufferTexture2D")?,
                    check_framebuffer_status: load_sym(handle, c"glCheckFramebufferStatus")?,
                    finish: load_sym(handle, c"glFinish")?,
                })
            }
        })();
        if result.is_err() {
            unsafe {
                libc::dlclose(handle);
            }
        }
        result
    }

    pub(super) fn clear_errors(&self) {
        for _ in 0..8 {
            if unsafe { (self.get_error)() } == GL_NO_ERROR {
                break;
            }
        }
    }

    pub fn get_string_lossy(&self, name: GLenum) -> Option<String> {
        let ptr = unsafe { (self.get_string)(name) };
        if ptr.is_null() {
            return None;
        }
        Some(
            unsafe { CStr::from_ptr(ptr.cast::<c_char>()) }
                .to_string_lossy()
                .into_owned(),
        )
    }

    pub fn compile_shader(&self, kind: GLenum, source: &str) -> Result<GLuint, GpuRenderError> {
        let c_src =
            CString::new(source).map_err(|e| GpuRenderError::ShaderCompile(e.to_string()))?;
        let shader = unsafe { (self.create_shader)(kind) };
        if shader == 0 {
            return Err(GpuRenderError::ShaderCompile(
                "glCreateShader returned 0".to_owned(),
            ));
        }
        let ptr = c_src.as_ptr();
        unsafe {
            (self.shader_source)(shader, 1, &ptr, std::ptr::null());
            (self.compile_shader)(shader);
        }
        let mut status: GLint = 0;
        unsafe {
            (self.get_shaderiv)(shader, GL_COMPILE_STATUS, &mut status);
        }
        if status == 0 {
            let mut log_len: GLint = 0;
            unsafe {
                (self.get_shaderiv)(shader, GL_INFO_LOG_LENGTH, &mut log_len);
            }
            let cap = log_len.clamp(0, 4096) as usize;
            let mut buf = vec![0u8; cap.max(1)];
            let mut written: GLsizei = 0;
            unsafe {
                (self.get_shader_info_log)(
                    shader,
                    buf.len() as GLsizei,
                    &mut written,
                    buf.as_mut_ptr().cast::<c_char>(),
                );
                (self.delete_shader)(shader);
            }
            buf.truncate(written.max(0) as usize);
            let msg = String::from_utf8_lossy(&buf).into_owned();
            return Err(GpuRenderError::ShaderCompile(msg));
        }
        Ok(shader)
    }

    pub fn link_program(&self, vs_src: &str, fs_src: &str) -> Result<GLuint, GpuRenderError> {
        let vs = self.compile_shader(GL_VERTEX_SHADER, vs_src)?;
        let fs = match self.compile_shader(GL_FRAGMENT_SHADER, fs_src) {
            Ok(shader) => shader,
            Err(err) => {
                unsafe {
                    (self.delete_shader)(vs);
                }
                return Err(err);
            }
        };
        let prog = unsafe { (self.create_program)() };
        if prog == 0 {
            unsafe {
                (self.delete_shader)(vs);
                (self.delete_shader)(fs);
            }
            return Err(GpuRenderError::ProgramLink(
                "glCreateProgram returned 0".to_owned(),
            ));
        }
        unsafe {
            (self.attach_shader)(prog, vs);
            (self.attach_shader)(prog, fs);
            (self.link_program)(prog);
            (self.delete_shader)(vs);
            (self.delete_shader)(fs);
        }
        let mut status: GLint = 0;
        unsafe {
            (self.get_programiv)(prog, GL_LINK_STATUS, &mut status);
        }
        if status == 0 {
            let mut log_len: GLint = 0;
            unsafe {
                (self.get_programiv)(prog, GL_INFO_LOG_LENGTH, &mut log_len);
            }
            let cap = log_len.clamp(0, 4096) as usize;
            let mut buf = vec![0u8; cap.max(1)];
            let mut written: GLsizei = 0;
            unsafe {
                (self.get_program_info_log)(
                    prog,
                    buf.len() as GLsizei,
                    &mut written,
                    buf.as_mut_ptr().cast::<c_char>(),
                );
                (self.delete_program)(prog);
            }
            buf.truncate(written.max(0) as usize);
            let msg = String::from_utf8_lossy(&buf).into_owned();
            return Err(GpuRenderError::ProgramLink(msg));
        }
        Ok(prog)
    }

    pub fn attrib(&self, prog: GLuint, name: &CStr) -> GLint {
        unsafe { (self.get_attrib_location)(prog, name.as_ptr()) }
    }

    pub fn uniform(&self, prog: GLuint, name: &CStr) -> GLint {
        unsafe { (self.get_uniform_location)(prog, name.as_ptr()) }
    }
}

impl Drop for GlesApi {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                libc::dlclose(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
pub(super) mod mock {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
    use std::sync::Mutex;

    pub(crate) static TEST_GL_LOCK: Mutex<()> = Mutex::new(());
    static FAIL_GEN_TEXTURES: AtomicBool = AtomicBool::new(false);
    static FAIL_NEXT_TEXTURE_UPLOAD: AtomicBool = AtomicBool::new(false);
    static GL_ERROR: AtomicU32 = AtomicU32::new(GL_NO_ERROR);
    static NEXT_TEX_ID: AtomicU32 = AtomicU32::new(1);
    static NEXT_FBO_ID: AtomicU32 = AtomicU32::new(1);
    static BOUND_TEX: AtomicU32 = AtomicU32::new(0);
    static TEX0_UPLOADS: AtomicUsize = AtomicUsize::new(0);
    static DRAW_CALLS: AtomicUsize = AtomicUsize::new(0);
    static DELETED_TEXTURES: AtomicUsize = AtomicUsize::new(0);
    static NON_FINITE_UNIFORMS: AtomicUsize = AtomicUsize::new(0);
    static LAST_MIN_FILTER: AtomicI32 = AtomicI32::new(0);
    static LAST_MAG_FILTER: AtomicI32 = AtomicI32::new(0);

    pub(crate) fn reset(fail_gen_textures: bool) {
        FAIL_GEN_TEXTURES.store(fail_gen_textures, Ordering::SeqCst);
        FAIL_NEXT_TEXTURE_UPLOAD.store(false, Ordering::SeqCst);
        GL_ERROR.store(GL_NO_ERROR, Ordering::SeqCst);
        NEXT_TEX_ID.store(1, Ordering::SeqCst);
        NEXT_FBO_ID.store(1, Ordering::SeqCst);
        BOUND_TEX.store(0, Ordering::SeqCst);
        TEX0_UPLOADS.store(0, Ordering::SeqCst);
        DRAW_CALLS.store(0, Ordering::SeqCst);
        DELETED_TEXTURES.store(0, Ordering::SeqCst);
        NON_FINITE_UNIFORMS.store(0, Ordering::SeqCst);
        LAST_MIN_FILTER.store(0, Ordering::SeqCst);
        LAST_MAG_FILTER.store(0, Ordering::SeqCst);
    }

    pub(crate) fn fail_next_texture_upload() {
        FAIL_NEXT_TEXTURE_UPLOAD.store(true, Ordering::SeqCst);
    }

    pub(crate) fn tex0_uploads() -> usize {
        TEX0_UPLOADS.load(Ordering::SeqCst)
    }

    pub(crate) fn draw_calls() -> usize {
        DRAW_CALLS.load(Ordering::SeqCst)
    }

    pub(crate) fn deleted_textures() -> usize {
        DELETED_TEXTURES.load(Ordering::SeqCst)
    }

    pub(crate) fn non_finite_uniforms() -> usize {
        NON_FINITE_UNIFORMS.load(Ordering::SeqCst)
    }

    pub(crate) fn last_filters() -> (GLint, GLint) {
        (
            LAST_MIN_FILTER.load(Ordering::SeqCst),
            LAST_MAG_FILTER.load(Ordering::SeqCst),
        )
    }

    unsafe extern "C" fn stub_viewport(_: GLint, _: GLint, _: GLsizei, _: GLsizei) {}
    unsafe extern "C" fn stub_scissor(_: GLint, _: GLint, _: GLsizei, _: GLsizei) {}
    unsafe extern "C" fn stub_enable(_: GLenum) {}
    unsafe extern "C" fn stub_disable(_: GLenum) {}
    unsafe extern "C" fn stub_blend_func(_: GLenum, _: GLenum) {}
    unsafe extern "C" fn stub_blend_color(_: GLfloat, _: GLfloat, _: GLfloat, _: GLfloat) {}
    unsafe extern "C" fn stub_clear_color(_: GLfloat, _: GLfloat, _: GLfloat, _: GLfloat) {}
    unsafe extern "C" fn stub_clear(_: GLbitfield) {}
    unsafe extern "C" fn stub_get_error() -> GLenum {
        GL_ERROR.swap(GL_NO_ERROR, Ordering::SeqCst)
    }
    unsafe extern "C" fn stub_get_string(_: GLenum) -> *const c_uchar {
        c"mock-gles".as_ptr().cast::<c_uchar>()
    }
    unsafe extern "C" fn stub_create_shader(_: GLenum) -> GLuint {
        1
    }
    unsafe extern "C" fn stub_shader_source(
        _: GLuint,
        _: GLsizei,
        _: *const *const c_char,
        _: *const GLint,
    ) {
    }
    unsafe extern "C" fn stub_compile_shader(_: GLuint) {}
    unsafe extern "C" fn stub_get_shaderiv(_: GLuint, pname: GLenum, params: *mut GLint) {
        if !params.is_null() {
            unsafe {
                *params = if pname == GL_COMPILE_STATUS { 1 } else { 0 };
            }
        }
    }
    unsafe extern "C" fn stub_get_shader_info_log(
        _: GLuint,
        _: GLsizei,
        len: *mut GLsizei,
        _: *mut c_char,
    ) {
        if !len.is_null() {
            unsafe {
                *len = 0;
            }
        }
    }
    unsafe extern "C" fn stub_delete_shader(_: GLuint) {}
    unsafe extern "C" fn stub_create_program() -> GLuint {
        1
    }
    unsafe extern "C" fn stub_attach_shader(_: GLuint, _: GLuint) {}
    unsafe extern "C" fn stub_link_program(_: GLuint) {}
    unsafe extern "C" fn stub_get_programiv(_: GLuint, pname: GLenum, params: *mut GLint) {
        if !params.is_null() {
            unsafe {
                *params = if pname == GL_LINK_STATUS { 1 } else { 0 };
            }
        }
    }
    unsafe extern "C" fn stub_get_program_info_log(
        _: GLuint,
        _: GLsizei,
        len: *mut GLsizei,
        _: *mut c_char,
    ) {
        if !len.is_null() {
            unsafe {
                *len = 0;
            }
        }
    }
    unsafe extern "C" fn stub_delete_program(_: GLuint) {}
    unsafe extern "C" fn stub_use_program(_: GLuint) {}
    unsafe extern "C" fn stub_get_attrib_location(_: GLuint, _: *const c_char) -> GLint {
        0
    }
    unsafe extern "C" fn stub_get_uniform_location(_: GLuint, _: *const c_char) -> GLint {
        0
    }
    unsafe extern "C" fn stub_uniform1i(_: GLint, _: GLint) {}
    unsafe extern "C" fn stub_uniform1f(_: GLint, v0: GLfloat) {
        if !v0.is_finite() {
            NON_FINITE_UNIFORMS.fetch_add(1, Ordering::SeqCst);
        }
    }
    unsafe extern "C" fn stub_uniform2f(_: GLint, v0: GLfloat, v1: GLfloat) {
        if !v0.is_finite() || !v1.is_finite() {
            NON_FINITE_UNIFORMS.fetch_add(1, Ordering::SeqCst);
        }
    }
    unsafe extern "C" fn stub_uniform4f(
        _: GLint,
        v0: GLfloat,
        v1: GLfloat,
        v2: GLfloat,
        v3: GLfloat,
    ) {
        if !v0.is_finite() || !v1.is_finite() || !v2.is_finite() || !v3.is_finite() {
            NON_FINITE_UNIFORMS.fetch_add(1, Ordering::SeqCst);
        }
    }
    unsafe extern "C" fn stub_uniform4fv(_: GLint, count: GLsizei, ptr: *const GLfloat) {
        if !ptr.is_null() && count > 0 {
            let slice = unsafe { std::slice::from_raw_parts(ptr, count as usize * 4) };
            if slice.iter().any(|v| !v.is_finite()) {
                NON_FINITE_UNIFORMS.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    unsafe extern "C" fn stub_enable_vertex_attrib_array(_: GLuint) {}
    unsafe extern "C" fn stub_disable_vertex_attrib_array(_: GLuint) {}
    unsafe extern "C" fn stub_vertex_attrib_pointer(
        _: GLuint,
        _: GLint,
        _: GLenum,
        _: GLboolean,
        _: GLsizei,
        _: *const c_void,
    ) {
    }
    unsafe extern "C" fn stub_draw_arrays(_: GLenum, _: GLint, _: GLsizei) {
        DRAW_CALLS.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn stub_gen_textures(n: GLsizei, out: *mut GLuint) {
        if out.is_null() || n <= 0 {
            return;
        }
        let fail = FAIL_GEN_TEXTURES.load(Ordering::SeqCst);
        for i in 0..n as usize {
            let id = if fail {
                0
            } else {
                NEXT_TEX_ID.fetch_add(1, Ordering::SeqCst)
            };
            unsafe {
                *out.add(i) = id;
            }
        }
    }
    unsafe extern "C" fn stub_delete_textures(n: GLsizei, ids: *const GLuint) {
        if !ids.is_null() && n > 0 {
            DELETED_TEXTURES.fetch_add(n as usize, Ordering::SeqCst);
        }
    }
    unsafe extern "C" fn stub_bind_texture(_: GLenum, tex: GLuint) {
        BOUND_TEX.store(tex, Ordering::SeqCst);
    }
    unsafe extern "C" fn stub_active_texture(_: GLenum) {}
    unsafe extern "C" fn stub_tex_parameteri(_: GLenum, pname: GLenum, param: GLint) {
        if pname == GL_TEXTURE_MIN_FILTER {
            LAST_MIN_FILTER.store(param, Ordering::SeqCst);
        } else if pname == GL_TEXTURE_MAG_FILTER {
            LAST_MAG_FILTER.store(param, Ordering::SeqCst);
        }
    }
    fn record_texture_upload() {
        if BOUND_TEX.load(Ordering::SeqCst) == 0 {
            TEX0_UPLOADS.fetch_add(1, Ordering::SeqCst);
        }
        if FAIL_NEXT_TEXTURE_UPLOAD.swap(false, Ordering::SeqCst) {
            GL_ERROR.store(0x0505, Ordering::SeqCst);
        }
    }

    unsafe extern "C" fn stub_tex_image_2d(
        _: GLenum,
        _: GLint,
        _: GLint,
        _: GLsizei,
        _: GLsizei,
        _: GLint,
        _: GLenum,
        _: GLenum,
        _: *const c_void,
    ) {
        record_texture_upload();
    }
    unsafe extern "C" fn stub_tex_sub_image_2d(
        _: GLenum,
        _: GLint,
        _: GLint,
        _: GLint,
        _: GLsizei,
        _: GLsizei,
        _: GLenum,
        _: GLenum,
        _: *const c_void,
    ) {
        record_texture_upload();
    }
    unsafe extern "C" fn stub_pixel_storei(_: GLenum, _: GLint) {}
    unsafe extern "C" fn stub_copy_tex_sub_image_2d(
        _: GLenum,
        _: GLint,
        _: GLint,
        _: GLint,
        _: GLint,
        _: GLint,
        _: GLsizei,
        _: GLsizei,
    ) {
    }
    unsafe extern "C" fn stub_gen_framebuffers(n: GLsizei, out: *mut GLuint) {
        if out.is_null() || n <= 0 {
            return;
        }
        for i in 0..n as usize {
            unsafe {
                *out.add(i) = NEXT_FBO_ID.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    unsafe extern "C" fn stub_delete_framebuffers(_: GLsizei, _: *const GLuint) {}
    unsafe extern "C" fn stub_bind_framebuffer(_: GLenum, _: GLuint) {}
    unsafe extern "C" fn stub_framebuffer_texture_2d(
        _: GLenum,
        _: GLenum,
        _: GLenum,
        _: GLuint,
        _: GLint,
    ) {
    }
    unsafe extern "C" fn stub_check_framebuffer_status(_: GLenum) -> GLenum {
        GL_FRAMEBUFFER_COMPLETE
    }
    unsafe extern "C" fn stub_finish() {}

    pub(crate) fn api() -> GlesApi {
        GlesApi {
            handle: std::ptr::null_mut(),
            viewport: stub_viewport,
            scissor: stub_scissor,
            enable: stub_enable,
            disable: stub_disable,
            blend_func: stub_blend_func,
            blend_color: stub_blend_color,
            clear_color: stub_clear_color,
            clear: stub_clear,
            get_error: stub_get_error,
            get_string: stub_get_string,
            create_shader: stub_create_shader,
            shader_source: stub_shader_source,
            compile_shader: stub_compile_shader,
            get_shaderiv: stub_get_shaderiv,
            get_shader_info_log: stub_get_shader_info_log,
            delete_shader: stub_delete_shader,
            create_program: stub_create_program,
            attach_shader: stub_attach_shader,
            link_program: stub_link_program,
            get_programiv: stub_get_programiv,
            get_program_info_log: stub_get_program_info_log,
            delete_program: stub_delete_program,
            use_program: stub_use_program,
            get_attrib_location: stub_get_attrib_location,
            get_uniform_location: stub_get_uniform_location,
            uniform1i: stub_uniform1i,
            uniform1f: stub_uniform1f,
            uniform2f: stub_uniform2f,
            uniform4f: stub_uniform4f,
            uniform4fv: stub_uniform4fv,
            enable_vertex_attrib_array: stub_enable_vertex_attrib_array,
            disable_vertex_attrib_array: stub_disable_vertex_attrib_array,
            vertex_attrib_pointer: stub_vertex_attrib_pointer,
            draw_arrays: stub_draw_arrays,
            gen_textures: stub_gen_textures,
            delete_textures: stub_delete_textures,
            bind_texture: stub_bind_texture,
            active_texture: stub_active_texture,
            tex_parameteri: stub_tex_parameteri,
            tex_image_2d: stub_tex_image_2d,
            tex_sub_image_2d: stub_tex_sub_image_2d,
            pixel_storei: stub_pixel_storei,
            copy_tex_sub_image_2d: stub_copy_tex_sub_image_2d,
            gen_framebuffers: stub_gen_framebuffers,
            delete_framebuffers: stub_delete_framebuffers,
            bind_framebuffer: stub_bind_framebuffer,
            framebuffer_texture_2d: stub_framebuffer_texture_2d,
            check_framebuffer_status: stub_check_framebuffer_status,
            finish: stub_finish,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_from_library_closes_handle_on_missing_symbol_and_missing_library() {
        assert!(GlesApi::load_from_library(c"libkaze_nonexistent_gles.so.0").is_err());
        let err = match GlesApi::load_from_library(c"libc.so.6") {
            Ok(_) => panic!("libc should not export GLES symbols"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("missing GLES symbol"));
    }
}
