use std::ffi::{CStr, CString};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::LazyLock;
use std::thread;

use kaze_core::core::log::Logger;
use libc::{c_char, c_int, c_uint, c_void};

const LOG: Logger<'_> = Logger::new("url-open");
const SESSION_BUS: c_int = 2;
const SHOW_ITEMS_TIMEOUT_MS: c_int = 5000;
const TOKEN_KEY: &CStr = c"kaze-activation-token";
const ACTIVATION_ENV: [&CStr; 2] = [c"XDG_ACTIVATION_TOKEN", c"DESKTOP_STARTUP_ID"];

type GType = usize;
type InitFn = unsafe extern "C" fn(*mut c_void, *mut c_void);
type DestroyFn = unsafe extern "C" fn(*mut c_void);
type ContextGetter = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_char;

#[repr(C)]
struct TypeQuery {
    type_id: GType,
    name: *const c_char,
    class_size: c_uint,
    instance_size: c_uint,
}

#[repr(C)]
struct LaunchHooks {
    get_display: Option<ContextGetter>,
    get_startup_notify_id: Option<ContextGetter>,
}

#[repr(C)]
struct GError {
    domain: c_uint,
    code: c_int,
    message: *const c_char,
}

#[link(name = "gio-2.0")]
extern "C" {
    fn g_app_launch_context_get_type() -> GType;
    fn g_app_launch_context_setenv(context: *mut c_void, name: *const c_char, value: *const c_char);
    fn g_app_launch_context_unsetenv(context: *mut c_void, name: *const c_char);
    fn g_app_info_launch_default_for_uri(
        uri: *const c_char,
        context: *mut c_void,
        error: *mut *mut GError,
    ) -> c_int;
    fn g_bus_get_sync(
        bus_type: c_int,
        cancellable: *mut c_void,
        error: *mut *mut GError,
    ) -> *mut c_void;
    fn g_dbus_connection_call_sync(
        connection: *mut c_void,
        bus_name: *const c_char,
        object_path: *const c_char,
        interface_name: *const c_char,
        method_name: *const c_char,
        parameters: *mut c_void,
        reply_type: *const c_void,
        flags: c_int,
        timeout_msec: c_int,
        cancellable: *mut c_void,
        error: *mut *mut GError,
    ) -> *mut c_void;

    #[cfg(test)]
    fn g_app_launch_context_get_startup_notify_id(
        context: *mut c_void,
        info: *mut c_void,
        files: *mut c_void,
    ) -> *mut c_char;

    #[cfg(test)]
    fn g_app_info_create_from_commandline(
        command: *const c_char,
        app_name: *const c_char,
        flags: c_int,
        error: *mut *mut GError,
    ) -> *mut c_void;
}

#[link(name = "gobject-2.0")]
extern "C" {
    fn g_object_get_type() -> GType;
    fn g_type_query(type_id: GType, query: *mut TypeQuery);
    fn g_type_register_static_simple(
        parent: GType,
        name: *const c_char,
        class_size: c_uint,
        class_init: Option<InitFn>,
        instance_size: c_uint,
        instance_init: Option<InitFn>,
        flags: c_uint,
    ) -> GType;
    fn g_object_new(object_type: GType, first_property: *const c_char, ...) -> *mut c_void;
    fn g_object_unref(object: *mut c_void);
    fn g_object_set_data_full(
        object: *mut c_void,
        key: *const c_char,
        data: *mut c_void,
        destroy: Option<DestroyFn>,
    );
    fn g_object_get_data(object: *mut c_void, key: *const c_char) -> *mut c_void;
}

#[link(name = "glib-2.0")]
extern "C" {
    fn g_strdup(string: *const c_char) -> *mut c_char;
    fn g_free(data: *mut c_void);
    fn g_error_free(error: *mut GError);
    fn g_filename_to_uri(
        path: *const c_char,
        host: *const c_char,
        error: *mut *mut GError,
    ) -> *mut c_char;
    fn g_variant_new(format: *const c_char, ...) -> *mut c_void;
    fn g_variant_unref(variant: *mut c_void);
}

unsafe fn type_query(type_id: GType) -> TypeQuery {
    let mut query = MaybeUninit::<TypeQuery>::zeroed();
    unsafe {
        g_type_query(type_id, query.as_mut_ptr());
        query.assume_init()
    }
}

unsafe extern "C" fn startup_notify_id(
    context: *mut c_void,
    _info: *mut c_void,
    _files: *mut c_void,
) -> *mut c_char {
    unsafe { g_strdup(g_object_get_data(context, TOKEN_KEY.as_ptr()).cast()) }
}

unsafe extern "C" fn launch_class_init(class: *mut c_void, _class_data: *mut c_void) {
    unsafe {
        let parent_size = type_query(g_object_get_type()).class_size as usize;
        let hooks = class.cast::<u8>().add(parent_size).cast::<LaunchHooks>();
        ptr::addr_of_mut!((*hooks).get_startup_notify_id).write(Some(startup_notify_id));
    }
}

static LAUNCH_CONTEXT_TYPE: LazyLock<GType> = LazyLock::new(|| unsafe {
    let parent = type_query(g_app_launch_context_get_type());
    g_type_register_static_simple(
        parent.type_id,
        c"KazeShellLaunchContext".as_ptr(),
        parent.class_size,
        Some(launch_class_init),
        parent.instance_size,
        None,
        0,
    )
});

struct Object(*mut c_void);

impl Drop for Object {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.0) };
    }
}

fn create_context(token: &CStr) -> Object {
    unsafe {
        let context = Object(g_object_new(*LAUNCH_CONTEXT_TYPE, ptr::null()));
        if !token.to_bytes().is_empty() {
            g_object_set_data_full(
                context.0,
                TOKEN_KEY.as_ptr(),
                g_strdup(token.as_ptr()).cast(),
                Some(g_free),
            );
        }
        for name in ACTIVATION_ENV {
            if token.to_bytes().is_empty() {
                g_app_launch_context_unsetenv(context.0, name.as_ptr());
            } else {
                g_app_launch_context_setenv(context.0, name.as_ptr(), token.as_ptr());
            }
        }
        context
    }
}

fn take_error(error: *mut GError) -> Option<(c_uint, c_int)> {
    let details = unsafe { error.as_ref() }.map(|error| (error.domain, error.code));
    if details.is_some() {
        unsafe { g_error_free(error) };
    }
    details
}

fn launch_default_for_uri(uri: &CStr, token: &CStr) {
    let context = create_context(token);
    let mut error = ptr::null_mut();
    let ok = unsafe { g_app_info_launch_default_for_uri(uri.as_ptr(), context.0, &mut error) } != 0;
    let details = take_error(error);
    if !ok {
        LOG.warn(format_args!("default URI handler failed: {details:?}"));
    }
}

fn file_uri(path: &Path) -> Option<CString> {
    if !path.is_absolute() {
        return None;
    }
    let filename = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut error = ptr::null_mut();
    let uri = unsafe { g_filename_to_uri(filename.as_ptr(), ptr::null(), &mut error) };
    let details = take_error(error);
    if uri.is_null() {
        LOG.warn(format_args!("could not construct file URI: {details:?}"));
        return None;
    }
    let owned = unsafe { CStr::from_ptr(uri) }.to_owned();
    unsafe { g_free(uri.cast()) };
    Some(owned)
}

fn show_item_in_file_manager(uri: &CStr, token: &CStr) -> bool {
    let mut error = ptr::null_mut();
    let bus = unsafe { g_bus_get_sync(SESSION_BUS, ptr::null_mut(), &mut error) };
    if bus.is_null() {
        let details = take_error(error);
        LOG.debug(format_args!("session bus unavailable: {details:?}"));
        return false;
    }
    let bus = Object(bus);
    let uris = [uri.as_ptr(), ptr::null()];
    let reply = unsafe {
        let parameters = g_variant_new(c"(^ass)".as_ptr(), uris.as_ptr(), token.as_ptr());
        g_dbus_connection_call_sync(
            bus.0,
            c"org.freedesktop.FileManager1".as_ptr(),
            c"/org/freedesktop/FileManager1".as_ptr(),
            c"org.freedesktop.FileManager1".as_ptr(),
            c"ShowItems".as_ptr(),
            parameters,
            ptr::null(),
            0,
            SHOW_ITEMS_TIMEOUT_MS,
            ptr::null_mut(),
            &mut error,
        )
    };
    if reply.is_null() {
        let details = take_error(error);
        LOG.debug(format_args!("FileManager1.ShowItems failed: {details:?}"));
        false
    } else {
        unsafe { g_variant_unref(reply) };
        true
    }
}

fn queue(task: impl FnOnce() + Send + 'static) -> bool {
    match thread::Builder::new()
        .name(String::from("kaze-url-open"))
        .spawn(task)
    {
        Ok(_) => true,
        Err(error) => {
            LOG.warn(format_args!("could not queue URI launch: {error}"));
            false
        }
    }
}

pub fn open_in_browser(url: &str, activation_token: &str) -> bool {
    if url.trim().is_empty()
        || url.chars().any(char::is_control)
        || activation_token.chars().any(char::is_control)
    {
        return false;
    }
    let (Ok(uri), Ok(token)) = (CString::new(url), CString::new(activation_token)) else {
        return false;
    };
    queue(move || launch_default_for_uri(&uri, &token))
}

pub fn open_file(path: impl AsRef<Path>, activation_token: &str) -> bool {
    if activation_token.chars().any(char::is_control) {
        return false;
    }
    let (Some(uri), Ok(token)) = (file_uri(path.as_ref()), CString::new(activation_token)) else {
        return false;
    };
    queue(move || launch_default_for_uri(&uri, &token))
}

pub fn reveal_file(path: impl AsRef<Path>, activation_token: &str) -> bool {
    if activation_token.chars().any(char::is_control) {
        return false;
    }
    let path = path.as_ref();
    let (Some(uri), Some(parent), Ok(token)) = (
        file_uri(path),
        path.parent().and_then(file_uri),
        CString::new(activation_token),
    ) else {
        return false;
    };
    queue(move || {
        if !show_item_in_file_manager(&uri, &token) {
            LOG.debug(format_args!("opening the parent folder instead"));
            launch_default_for_uri(&parent, &token);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uri_escapes_literals_and_rejects_invalid_launch_inputs() {
        assert_eq!(
            file_uri(Path::new("/tmp/a b%#?.png")).as_deref(),
            Some(c"file:///tmp/a%20b%25%23%3F.png")
        );
        assert!(!open_file("relative.png", ""));
        assert!(!reveal_file("/", ""));
        assert!(!open_in_browser("", ""));
        assert!(!open_in_browser("   \t ", ""));
        assert!(!open_in_browser("https://example.invalid/\0", ""));
        assert!(!open_in_browser("https://example.invalid/\nfoo", ""));
        assert!(!open_in_browser("https://example.invalid/\r\n", ""));
        assert!(!open_in_browser("https://example.invalid/", "tok\n"));
        assert!(!open_file("/tmp/valid.png", "tok\r"));
        assert!(!reveal_file("/tmp/valid.png", "tok\x1b"));
    }

    #[test]
    fn activation_token_is_exposed_to_gio_portal_and_dbus_launches() {
        let app = unsafe {
            g_app_info_create_from_commandline(c"true".as_ptr(), ptr::null(), 0, ptr::null_mut())
        };
        assert!(!app.is_null());
        let app = Object(app);
        let context = create_context(c"kaze-test-token");
        let id = unsafe {
            g_app_launch_context_get_startup_notify_id(context.0, app.0, ptr::null_mut())
        };
        assert!(!id.is_null());
        let token = unsafe { CStr::from_ptr(id) }.to_owned();
        unsafe { g_free(id.cast()) };
        assert_eq!(token.as_c_str(), c"kaze-test-token");
        let next = create_context(c"");
        let id =
            unsafe { g_app_launch_context_get_startup_notify_id(next.0, app.0, ptr::null_mut()) };
        assert!(id.is_null());
    }
}
