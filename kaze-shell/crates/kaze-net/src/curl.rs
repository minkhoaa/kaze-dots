use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::ptr::{self, NonNull};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use libc::{c_char, c_int, c_long, c_short, c_void, pollfd};

const OK: c_int = 0;
const CURL_GLOBAL_DEFAULT: c_long = 3;
pub(crate) const OPERATION_TIMED_OUT: c_int = 28;
pub(crate) const BAD_FUNCTION_ARGUMENT: c_int = 43;
const UNKNOWN_OPTION: c_int = 48;
const MULTI_BAD_SOCKET: c_int = 5;
const MESSAGE_DONE: c_int = 1;
const SOCKET_TIMEOUT: c_int = -1;
const SELECT_IN: c_int = 1;
const SELECT_OUT: c_int = 2;
const SELECT_ERR: c_int = 4;
const PROTOCOL_HTTP_HTTPS: c_long = 3;

pub(crate) const TIMEOUT: c_int = 13;
pub(crate) const FAIL_ON_ERROR: c_int = 45;
pub(crate) const POST: c_int = 47;
pub(crate) const FOLLOW_LOCATION: c_int = 52;
pub(crate) const SSL_VERIFY_PEER: c_int = 64;
pub(crate) const FRESH_CONNECT: c_int = 74;
pub(crate) const FORBID_REUSE: c_int = 75;
pub(crate) const CONNECT_TIMEOUT: c_int = 78;
pub(crate) const SSL_VERIFY_HOST: c_int = 81;
const NO_SIGNAL: c_int = 99;
pub(crate) const UNRESTRICTED_AUTH: c_int = 105;
pub(crate) const HTTP_AUTH: c_int = 107;
const PROTOCOLS: c_int = 181;
const REDIR_PROTOCOLS: c_int = 182;
const QUICK_EXIT: c_int = 322;
pub(crate) const NO_BODY: c_int = 44;

const WRITE_DATA: c_int = 10001;
pub(crate) const URL: c_int = 10002;
const POST_FIELDS: c_int = 10015;
const USER_AGENT: c_int = 10018;
const HTTP_HEADER: c_int = 10023;
pub(crate) const SSL_CERT: c_int = 10025;
const HEADER_DATA: c_int = 10029;
pub(crate) const CUSTOM_REQUEST: c_int = 10036;
pub(crate) const CA_INFO: c_int = 10065;
pub(crate) const SSL_KEY: c_int = 10087;
pub(crate) const USERNAME: c_int = 10173;
pub(crate) const PASSWORD: c_int = 10174;
const WRITE_FUNCTION: c_int = 20011;
const HEADER_FUNCTION: c_int = 20079;
const MAX_FILE_SIZE_LARGE: c_int = 30117;
const POST_FIELD_SIZE_LARGE: c_int = 30120;
const EFFECTIVE_URL: c_int = 0x100001;
const RESPONSE_CODE: c_int = 0x200002;

const MULTI_SOCKET_FUNCTION: c_int = 20001;
const MULTI_SOCKET_DATA: c_int = 10002;
const MULTI_TIMER_FUNCTION: c_int = 20004;
const MULTI_TIMER_DATA: c_int = 10005;

#[repr(C)]
pub(crate) struct RawEasy {
    opaque: [u8; 0],
}

#[repr(C)]
struct RawMulti {
    opaque: [u8; 0],
}

#[repr(C)]
struct RawList {
    opaque: [u8; 0],
}

#[repr(C)]
union MessageData {
    pointer: *mut c_void,
    result: c_int,
}

#[repr(C)]
struct Message {
    kind: c_int,
    easy: *mut RawEasy,
    data: MessageData,
}

pub(crate) type Handle = NonNull<RawEasy>;
pub(crate) type Code = c_int;
type WriteCallback = unsafe extern "C" fn(*mut c_char, usize, usize, *mut c_void) -> usize;
type SocketCallback =
    unsafe extern "C" fn(*mut RawEasy, c_int, c_int, *mut c_void, *mut c_void) -> c_int;
type TimerCallback = unsafe extern "C" fn(*mut RawMulti, c_long, *mut c_void) -> c_int;

#[link(name = "curl")]
extern "C" {
    fn curl_global_init(flags: c_long) -> Code;
    fn curl_easy_init() -> *mut RawEasy;
    fn curl_easy_cleanup(easy: *mut RawEasy);
    fn curl_easy_setopt(easy: *mut RawEasy, option: c_int, ...) -> Code;
    fn curl_easy_getinfo(easy: *mut RawEasy, info: c_int, ...) -> Code;
    fn curl_easy_strerror(code: Code) -> *const c_char;
    fn curl_slist_append(list: *mut RawList, value: *const c_char) -> *mut RawList;
    fn curl_slist_free_all(list: *mut RawList);
    fn curl_multi_init() -> *mut RawMulti;
    fn curl_multi_cleanup(multi: *mut RawMulti) -> Code;
    fn curl_multi_setopt(multi: *mut RawMulti, option: c_int, ...) -> Code;
    fn curl_multi_add_handle(multi: *mut RawMulti, easy: *mut RawEasy) -> Code;
    fn curl_multi_remove_handle(multi: *mut RawMulti, easy: *mut RawEasy) -> Code;
    fn curl_multi_socket_action(
        multi: *mut RawMulti,
        socket: c_int,
        ready: c_int,
        running: *mut c_int,
    ) -> Code;
    fn curl_multi_info_read(multi: *mut RawMulti, queued: *mut c_int) -> *mut Message;
    fn curl_multi_strerror(code: Code) -> *const c_char;
}

fn checked(code: Code) -> Result<(), Code> {
    if code == OK {
        Ok(())
    } else {
        Err(code)
    }
}

pub(crate) fn easy_error(code: Code) -> &'static CStr {
    unsafe { CStr::from_ptr(curl_easy_strerror(code)) }
}

pub(crate) fn multi_error(code: Code) -> &'static CStr {
    unsafe { CStr::from_ptr(curl_multi_strerror(code)) }
}

pub(crate) struct Stable<T>(NonNull<T>);

impl<T> Stable<T> {
    pub(crate) fn new(value: T) -> Self {
        Self(NonNull::from(Box::leak(Box::new(value))))
    }

    pub(crate) fn as_ptr(&self) -> *mut T {
        self.0.as_ptr()
    }

    pub(crate) fn get(&self) -> &T {
        unsafe { self.0.as_ref() }
    }

    pub(crate) fn get_mut(&mut self) -> &mut T {
        unsafe { self.0.as_mut() }
    }

    pub(crate) fn into_inner(self) -> T {
        let pointer = self.as_ptr();
        std::mem::forget(self);
        unsafe { *Box::from_raw(pointer) }
    }
}

impl<T> Drop for Stable<T> {
    fn drop(&mut self) {
        unsafe { drop(Box::from_raw(self.as_ptr())) };
    }
}

pub(crate) struct Easy {
    handle: Handle,
    headers: *mut RawList,
    upload: Vec<u8>,
}

impl Easy {
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            handle: NonNull::new(unsafe { curl_easy_init() })?,
            headers: ptr::null_mut(),
            upload: Vec::new(),
        })
    }

    pub(crate) fn handle(&self) -> Handle {
        self.handle
    }

    pub(crate) fn set_common(&mut self) -> Result<(), Code> {
        let user_agent = concat!("kaze-shell/", env!("CARGO_PKG_VERSION"), "\0");
        self.set_cstr(
            USER_AGENT,
            CStr::from_bytes_with_nul(user_agent.as_bytes()).map_err(|_| BAD_FUNCTION_ARGUMENT)?,
        )?;
        self.set_long(NO_SIGNAL, 1)?;
        self.set_long(PROTOCOLS, PROTOCOL_HTTP_HTTPS)?;
        self.set_long(REDIR_PROTOCOLS, PROTOCOL_HTTP_HTTPS)?;
        match self.set_long(QUICK_EXIT, 1) {
            Err(UNKNOWN_OPTION) => Ok(()),
            result => result,
        }
    }

    pub(crate) fn set_long(&mut self, option: c_int, value: c_long) -> Result<(), Code> {
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), option, value) })
    }

    pub(crate) fn set_string(&mut self, option: c_int, value: &[u8]) -> Result<(), Code> {
        let value = CString::new(value).map_err(|_| BAD_FUNCTION_ARGUMENT)?;
        self.set_cstr(option, &value)
    }

    fn set_cstr(&mut self, option: c_int, value: &CStr) -> Result<(), Code> {
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), option, value.as_ptr()) })
    }

    pub(crate) fn set_headers(&mut self, headers: Vec<String>) -> Result<(), Code> {
        for header in headers {
            let header = CString::new(header).map_err(|_| BAD_FUNCTION_ARGUMENT)?;
            let list = unsafe { curl_slist_append(self.headers, header.as_ptr()) };
            if list.is_null() {
                return Err(27);
            }
            self.headers = list;
        }
        if !self.headers.is_null() {
            checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), HTTP_HEADER, self.headers) })?;
        }
        Ok(())
    }

    pub(crate) fn set_upload(&mut self, body: Vec<u8>) -> Result<(), Code> {
        let length = i64::try_from(body.len()).map_err(|_| BAD_FUNCTION_ARGUMENT)?;
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), POST_FIELD_SIZE_LARGE, length) })?;
        self.upload = body;
        let body = if self.upload.is_empty() {
            c"".as_ptr()
        } else {
            self.upload.as_ptr().cast()
        };
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), POST_FIELDS, body) })
    }

    pub(crate) fn set_max_size(&mut self, bytes: i64) -> Result<(), Code> {
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), MAX_FILE_SIZE_LARGE, bytes) })
    }

    pub(crate) unsafe fn set_writer(
        &mut self,
        callback: WriteCallback,
        target: *mut c_void,
    ) -> Result<(), Code> {
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), WRITE_FUNCTION, callback) })?;
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), WRITE_DATA, target) })
    }

    pub(crate) unsafe fn set_header_writer(
        &mut self,
        callback: WriteCallback,
        target: *mut c_void,
    ) -> Result<(), Code> {
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), HEADER_FUNCTION, callback) })?;
        checked(unsafe { curl_easy_setopt(self.handle.as_ptr(), HEADER_DATA, target) })
    }

    pub(crate) fn status(&self) -> u16 {
        let mut status: c_long = 0;
        unsafe {
            curl_easy_getinfo(
                self.handle.as_ptr(),
                RESPONSE_CODE,
                &mut status as *mut c_long,
            )
        };
        u16::try_from(status).unwrap_or(0)
    }

    pub(crate) fn effective_url(&self) -> String {
        let mut url: *const c_char = ptr::null();
        let result = unsafe {
            curl_easy_getinfo(
                self.handle.as_ptr(),
                EFFECTIVE_URL,
                &mut url as *mut *const c_char,
            )
        };
        if result == OK && !url.is_null() {
            unsafe { CStr::from_ptr(url) }
                .to_string_lossy()
                .into_owned()
        } else {
            String::new()
        }
    }
}

impl Drop for Easy {
    fn drop(&mut self) {
        unsafe {
            curl_easy_cleanup(self.handle.as_ptr());
            curl_slist_free_all(self.headers);
        }
    }
}

#[derive(Default)]
struct PollState {
    sockets: HashMap<c_int, c_short>,
    deadline: Option<Instant>,
}

unsafe extern "C" fn watch_socket(
    _easy: *mut RawEasy,
    socket: c_int,
    action: c_int,
    state: *mut c_void,
    _socket_data: *mut c_void,
) -> c_int {
    let state = unsafe { &mut *state.cast::<PollState>() };
    let events = match action {
        1 => libc::POLLIN,
        2 => libc::POLLOUT,
        3 => libc::POLLIN | libc::POLLOUT,
        _ => {
            state.sockets.remove(&socket);
            return 0;
        }
    };
    state.sockets.insert(socket, events);
    0
}

unsafe extern "C" fn watch_timer(
    _multi: *mut RawMulti,
    timeout: c_long,
    state: *mut c_void,
) -> c_int {
    let state = unsafe { &mut *state.cast::<PollState>() };
    state.deadline = u64::try_from(timeout)
        .ok()
        .and_then(|ms| Instant::now().checked_add(Duration::from_millis(ms)));
    0
}

pub(crate) struct Multi {
    handle: NonNull<RawMulti>,
    state: Stable<PollState>,
}

impl Multi {
    pub(crate) fn new() -> Option<Self> {
        static INITIALIZED: OnceLock<bool> = OnceLock::new();
        if !INITIALIZED.get_or_init(|| unsafe { curl_global_init(CURL_GLOBAL_DEFAULT) == OK }) {
            return None;
        }
        let multi = Self {
            handle: NonNull::new(unsafe { curl_multi_init() })?,
            state: Stable::new(PollState::default()),
        };
        let handle = multi.handle.as_ptr();
        let state = multi.state.as_ptr().cast::<c_void>();
        unsafe {
            checked(curl_multi_setopt(handle, MULTI_SOCKET_DATA, state)).ok()?;
            checked(curl_multi_setopt(handle, MULTI_TIMER_DATA, state)).ok()?;
            checked(curl_multi_setopt(
                handle,
                MULTI_SOCKET_FUNCTION,
                watch_socket as SocketCallback,
            ))
            .ok()?;
            checked(curl_multi_setopt(
                handle,
                MULTI_TIMER_FUNCTION,
                watch_timer as TimerCallback,
            ))
            .ok()?;
        }
        Some(multi)
    }

    pub(crate) fn add(&mut self, easy: Handle) -> Result<(), Code> {
        checked(unsafe { curl_multi_add_handle(self.handle.as_ptr(), easy.as_ptr()) })
    }

    pub(crate) fn remove(&mut self, easy: Handle) {
        unsafe { curl_multi_remove_handle(self.handle.as_ptr(), easy.as_ptr()) };
    }

    pub(crate) fn append_poll_fds(&self, fds: &mut Vec<pollfd>) {
        fds.extend(
            self.state
                .get()
                .sockets
                .iter()
                .map(|(&fd, &events)| pollfd {
                    fd,
                    events,
                    revents: 0,
                }),
        );
    }

    pub(crate) fn timeout_ms(&self) -> i32 {
        self.state.get().deadline.map_or(1000, |deadline| {
            let wait = deadline.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                0
            } else {
                (wait.as_millis().min(999) + 1) as i32
            }
        })
    }

    pub(crate) fn service_timer(&mut self) -> Result<(), Code> {
        if self
            .state
            .get()
            .deadline
            .is_some_and(|deadline| deadline <= Instant::now())
        {
            self.action(SOCKET_TIMEOUT, 0)?;
        }
        Ok(())
    }

    pub(crate) fn service_socket(&mut self, fd: &pollfd) -> Result<(), Code> {
        let Some(&events) = self.state.get().sockets.get(&fd.fd) else {
            return Ok(());
        };
        let mut ready = 0;
        if fd.revents & fd.events & events & libc::POLLIN != 0 {
            ready |= SELECT_IN;
        }
        if fd.revents & fd.events & events & libc::POLLOUT != 0 {
            ready |= SELECT_OUT;
        }
        if fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            ready |= SELECT_ERR;
        }
        if ready != 0 {
            self.action(fd.fd, ready)?;
        }
        Ok(())
    }

    fn action(&mut self, socket: c_int, ready: c_int) -> Result<(), Code> {
        let mut running = 0;
        match unsafe { curl_multi_socket_action(self.handle.as_ptr(), socket, ready, &mut running) }
        {
            MULTI_BAD_SOCKET => Ok(()),
            code => checked(code),
        }
    }

    pub(crate) fn next_done(&mut self) -> Option<(Handle, Code)> {
        let mut queued = 0;
        loop {
            let message =
                unsafe { curl_multi_info_read(self.handle.as_ptr(), &mut queued).as_ref() }?;
            if message.kind == MESSAGE_DONE {
                return NonNull::new(message.easy)
                    .map(|easy| (easy, unsafe { message.data.result }));
            }
        }
    }
}

impl Drop for Multi {
    fn drop(&mut self) {
        unsafe { curl_multi_cleanup(self.handle.as_ptr()) };
    }
}
