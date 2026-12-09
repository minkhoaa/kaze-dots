use super::polkit_agent::ConversationEvent;
use kaze_security::SecureBuffer;
use std::{
    ffi::{c_char, c_int, c_ulong, c_void, CStr, CString},
    ptr::NonNull,
    sync::{mpsc as std_mpsc, Arc, OnceLock},
};
use tokio::sync::{mpsc, oneshot};

type Pointer = *mut c_void;
type Callback = unsafe extern "C" fn();

type VoidFn = unsafe extern "C" fn(Pointer);

macro_rules! api {
    ($($name:ident: $ty:ty),* $(,)?) => {
        struct Api { _library: Library, $($name: $ty,)* }
        impl Api {
            fn load() -> Option<Self> {
                let library = Library(NonNull::new(unsafe { libc::dlopen(c"libpolkit-agent-1.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) })?);
                $(let $name = unsafe { libc::dlsym(library.0.as_ptr(), concat!(stringify!($name), "\0").as_ptr().cast()) };
                if $name.is_null() { return None; }
                let $name = unsafe { std::mem::transmute::<Pointer, $ty>($name) };)*
                Some(Self { _library: library, $($name,)* })
            }
        }
    };
}

struct Library(NonNull<c_void>);
unsafe impl Send for Library {}
unsafe impl Sync for Library {}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            libc::dlclose(self.0.as_ptr());
        }
    }
}

api! {
    g_main_context_new: unsafe extern "C" fn() -> Pointer,
    g_main_context_unref: VoidFn,
    g_main_context_push_thread_default: VoidFn,
    g_main_context_pop_thread_default: VoidFn,
    g_main_context_wakeup: VoidFn,
    g_main_context_iteration: unsafe extern "C" fn(Pointer, c_int) -> c_int,
    g_object_unref: VoidFn,
    g_signal_connect_data: unsafe extern "C" fn(Pointer, *const c_char, Callback, Pointer, Option<Callback>, c_int) -> c_ulong,
    g_signal_handler_disconnect: unsafe extern "C" fn(Pointer, c_ulong),
    polkit_unix_user_new: unsafe extern "C" fn(c_int) -> Pointer,
    polkit_agent_session_new: unsafe extern "C" fn(Pointer, *const c_char) -> Pointer,
    polkit_agent_session_initiate: VoidFn,
    polkit_agent_session_response: unsafe extern "C" fn(Pointer, *const c_char),
    polkit_agent_session_cancel: VoidFn,
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(Api::load).as_ref()
}

struct Context {
    pointer: NonNull<c_void>,
    api: &'static Api,
}
unsafe impl Send for Context {}
unsafe impl Sync for Context {}
impl Drop for Context {
    fn drop(&mut self) {
        unsafe { (self.api.g_main_context_unref)(self.pointer.as_ptr()) };
    }
}

struct Object(Pointer, &'static Api);
impl Drop for Object {
    fn drop(&mut self) {
        unsafe { (self.1.g_object_unref)(self.0) };
    }
}

struct CallbackState {
    events: mpsc::Sender<ConversationEvent>,
    completed: Option<bool>,
    failed: bool,
    awaiting_answer: bool,
}

unsafe extern "C" fn completed(_session: Pointer, success: c_int, data: Pointer) {
    if data.is_null() {
        return;
    }
    unsafe { &mut *data.cast::<CallbackState>() }.completed = Some(success != 0);
}

unsafe extern "C" fn request(_session: Pointer, text: *const c_char, echo: c_int, data: Pointer) {
    if data.is_null() {
        return;
    }
    let state = unsafe { &mut *data.cast::<CallbackState>() };
    let text = if text.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    };
    state.awaiting_answer = true;
    state.failed |= state
        .events
        .try_send(ConversationEvent::Prompt {
            text,
            echo: echo != 0,
        })
        .is_err();
}

unsafe extern "C" fn info(_session: Pointer, text: *const c_char, data: Pointer) {
    message(text, data, false);
}

unsafe extern "C" fn error(_session: Pointer, text: *const c_char, data: Pointer) {
    message(text, data, true);
}

fn message(text: *const c_char, data: Pointer, error: bool) {
    if data.is_null() {
        return;
    }
    let state = unsafe { &mut *data.cast::<CallbackState>() };
    let text = if text.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    };
    let _result = state
        .events
        .try_send(ConversationEvent::Message { text, error });
}

pub(crate) struct Conversation {
    context: Arc<Context>,
    answers: std_mpsc::Sender<Option<SecureBuffer>>,
    pub events: mpsc::Receiver<ConversationEvent>,
    pub completed: oneshot::Receiver<bool>,
}

impl Conversation {
    pub(crate) fn start(uid: u32, cookie: String) -> Option<Self> {
        let api = api()?;
        let uid = c_int::try_from(uid).ok()?;
        let cookie = CString::new(cookie).ok()?;
        let context = Arc::new(Context {
            pointer: NonNull::new(unsafe { (api.g_main_context_new)() })?,
            api,
        });
        let (answers, incoming) = std_mpsc::channel();
        let (notify, completed) = oneshot::channel();
        let (outgoing, events) = mpsc::channel(16);
        let worker_context = context.clone();
        tokio::task::spawn_blocking(move || {
            let pointer = worker_context.pointer.as_ptr();
            unsafe { (api.g_main_context_push_thread_default)(pointer) };
            let result = run(api, pointer, uid, &cookie, outgoing, incoming);
            unsafe { (api.g_main_context_pop_thread_default)(pointer) };
            let _result = notify.send(result);
        });
        Some(Self {
            context,
            answers,
            events,
            completed,
        })
    }

    pub(crate) fn respond(&self, secret: SecureBuffer) -> bool {
        let result = self.answers.send(Some(secret)).is_ok();
        self.wake();
        result
    }

    fn wake(&self) {
        unsafe { (self.context.api.g_main_context_wakeup)(self.context.pointer.as_ptr()) };
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        let _result = self.answers.send(None);
        self.wake();
    }
}

struct SessionGuard {
    api: &'static Api,
    session: Object,
    handlers: Vec<c_ulong>,
    state: *mut CallbackState,
    initiated: bool,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        unsafe {
            for &handler in &self.handlers {
                (self.api.g_signal_handler_disconnect)(self.session.0, handler);
            }
            if self.initiated && (*self.state).completed.is_none() {
                (self.api.polkit_agent_session_cancel)(self.session.0);
            }
            drop(Box::from_raw(self.state));
        }
    }
}

fn run(
    api: &'static Api,
    context: Pointer,
    uid: c_int,
    cookie: &CStr,
    events: mpsc::Sender<ConversationEvent>,
    answers: std_mpsc::Receiver<Option<SecureBuffer>>,
) -> bool {
    let identity = unsafe { (api.polkit_unix_user_new)(uid) };
    if identity.is_null() {
        return false;
    }
    let identity = Object(identity, api);
    let session = unsafe { (api.polkit_agent_session_new)(identity.0, cookie.as_ptr()) };
    if session.is_null() {
        return false;
    }
    let state_ptr = Box::into_raw(Box::new(CallbackState {
        events,
        completed: None,
        failed: false,
        awaiting_answer: false,
    }));
    let mut guard = SessionGuard {
        api,
        session: Object(session, api),
        handlers: Vec::with_capacity(4),
        state: state_ptr,
        initiated: false,
    };
    let data = state_ptr.cast();
    unsafe {
        for (signal, callback) in [
            (
                c"completed",
                std::mem::transmute::<unsafe extern "C" fn(Pointer, c_int, Pointer), Callback>(
                    completed,
                ),
            ),
            (
                c"request",
                std::mem::transmute::<
                    unsafe extern "C" fn(Pointer, *const c_char, c_int, Pointer),
                    Callback,
                >(request),
            ),
            (
                c"show-info",
                std::mem::transmute::<
                    unsafe extern "C" fn(Pointer, *const c_char, Pointer),
                    Callback,
                >(info),
            ),
            (
                c"show-error",
                std::mem::transmute::<
                    unsafe extern "C" fn(Pointer, *const c_char, Pointer),
                    Callback,
                >(error),
            ),
        ] {
            let id = (api.g_signal_connect_data)(
                guard.session.0,
                signal.as_ptr(),
                callback,
                data,
                None,
                0,
            );
            if id == 0 {
                return false;
            }
            guard.handlers.push(id);
        }
        (api.polkit_agent_session_initiate)(guard.session.0);
        guard.initiated = true;
    }
    let mut pending_answer: Option<SecureBuffer> = None;
    loop {
        let (done, failed, awaiting) = unsafe {
            let state = &*state_ptr;
            (
                state.completed.is_some(),
                state.failed,
                state.awaiting_answer,
            )
        };
        if done || failed {
            break;
        }
        if awaiting {
            if let Some(secret) = pending_answer.take() {
                if !secret.bytes().contains(&0) {
                    unsafe { (*state_ptr).awaiting_answer = false };
                    let mut terminated = SecureBuffer::new(secret.len().saturating_add(1));
                    terminated.bytes_mut()[..secret.len()].copy_from_slice(secret.bytes());
                    unsafe {
                        (api.polkit_agent_session_response)(
                            guard.session.0,
                            terminated.bytes().as_ptr().cast(),
                        )
                    };
                    continue;
                }
            }
        }
        match answers.try_recv() {
            Ok(Some(secret)) if !secret.bytes().contains(&0) => {
                if unsafe { (*state_ptr).awaiting_answer } {
                    unsafe { (*state_ptr).awaiting_answer = false };
                    let mut terminated = SecureBuffer::new(secret.len().saturating_add(1));
                    terminated.bytes_mut()[..secret.len()].copy_from_slice(secret.bytes());
                    unsafe {
                        (api.polkit_agent_session_response)(
                            guard.session.0,
                            terminated.bytes().as_ptr().cast(),
                        )
                    };
                } else {
                    pending_answer = Some(secret);
                }
            }
            Ok(Some(_)) => (),
            Ok(None) | Err(std_mpsc::TryRecvError::Disconnected) => break,
            Err(std_mpsc::TryRecvError::Empty) => {
                unsafe { (api.g_main_context_iteration)(context, 1) };
            }
        }
    }
    unsafe { (*state_ptr).completed == Some(true) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn polkit_callbacks_handle_null_pointers_safely() {
        unsafe {
            completed(ptr::null_mut(), 1, ptr::null_mut());
            request(ptr::null_mut(), ptr::null(), 0, ptr::null_mut());
            info(ptr::null_mut(), ptr::null(), ptr::null_mut());
            error(ptr::null_mut(), ptr::null(), ptr::null_mut());
        }

        let (tx, mut rx) = mpsc::channel(4);
        let mut state = CallbackState {
            events: tx,
            completed: None,
            failed: false,
            awaiting_answer: false,
        };
        let state_ptr: Pointer = (&mut state as *mut CallbackState).cast();

        unsafe {
            request(ptr::null_mut(), ptr::null(), 0, state_ptr);
            info(ptr::null_mut(), ptr::null(), state_ptr);
            error(ptr::null_mut(), ptr::null(), state_ptr);
            completed(ptr::null_mut(), 1, state_ptr);
        }

        assert!(state.awaiting_answer);
        assert!(!state.failed);
        assert_eq!(state.completed, Some(true));
        assert!(matches!(
            rx.try_recv(),
            Ok(ConversationEvent::Prompt { text, echo: false }) if text.is_empty()
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(ConversationEvent::Message { text, error: false }) if text.is_empty()
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(ConversationEvent::Message { text, error: true }) if text.is_empty()
        ));
    }
}
