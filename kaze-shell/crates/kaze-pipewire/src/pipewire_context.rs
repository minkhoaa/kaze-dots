use crate::pipewire_error::PipeWireError;
use libc::{c_char, c_int, c_void};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::os::fd::RawFd;
use std::ptr::{self, NonNull};
use std::rc::Rc;

pub(crate) type Props = BTreeMap<String, String>;

#[repr(C)]
struct Item {
    key: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct Dict {
    flags: u32,
    len: u32,
    items: *const Item,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Volume {
    pub present: u32,
    pub channels: u32,
    pub gain: f32,
    pub mute: u32,
    pub monitor: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RawRoute {
    pub index: i32,
    pub device: i32,
    pub direction: u32,
    pub available: u32,
    pub priority: i32,
    pub volume: Volume,
}

pub(crate) enum Event {
    Global(u32, String, Props),
    Remove(u32),
    Info(u32, Props),
    Volume(u32, Volume),
    Route(u32, bool, bool, Option<RawRoute>),
    Metadata(u32, Option<String>, Option<String>),
    Ready,
    Error(u32, i32, String),
}

type Queue = RefCell<Vec<Event>>;

#[repr(C)]
struct Events {
    global: unsafe extern "C" fn(*mut Queue, u32, *const c_char, *const Dict),
    removed: unsafe extern "C" fn(*mut Queue, u32),
    info: unsafe extern "C" fn(*mut Queue, u32, *const Dict, i32),
    volume: unsafe extern "C" fn(*mut Queue, u32, *const Volume),
    route: unsafe extern "C" fn(*mut Queue, u32, bool, bool, *const RawRoute),
    property: unsafe extern "C" fn(*mut Queue, u32, *const c_char, *const c_char),
    ready: unsafe extern "C" fn(*mut Queue),
    error: unsafe extern "C" fn(*mut Queue, u32, i32, *const c_char),
}

unsafe fn string(ptr: *const c_char) -> Option<String> {
    (!ptr.is_null()).then(|| unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() })
}

unsafe fn dict(raw: *const Dict) -> Props {
    unsafe {
        let Some(dict) = raw.as_ref() else {
            return Props::new();
        };
        if dict.items.is_null() || dict.len == 0 {
            return Props::new();
        }
        std::slice::from_raw_parts(dict.items, dict.len as usize)
            .iter()
            .filter_map(|item| Some((string(item.key)?, string(item.value)?)))
            .collect()
    }
}

unsafe extern "C" fn global(queue: *mut Queue, id: u32, kind: *const c_char, props: *const Dict) {
    unsafe {
        if let Some(kind) = string(kind) {
            (*queue)
                .borrow_mut()
                .push(Event::Global(id, kind, dict(props)));
        }
    }
}

unsafe extern "C" fn removed(queue: *mut Queue, id: u32) {
    unsafe { (*queue).borrow_mut().push(Event::Remove(id)) };
}

unsafe extern "C" fn info(queue: *mut Queue, id: u32, props: *const Dict, _state: i32) {
    unsafe { (*queue).borrow_mut().push(Event::Info(id, dict(props))) };
}

unsafe extern "C" fn volume(queue: *mut Queue, id: u32, props: *const Volume) {
    unsafe { (*queue).borrow_mut().push(Event::Volume(id, *props)) };
}

unsafe extern "C" fn route(
    queue: *mut Queue,
    id: u32,
    device: bool,
    current: bool,
    props: *const RawRoute,
) {
    unsafe {
        (*queue)
            .borrow_mut()
            .push(Event::Route(id, device, current, props.as_ref().copied()))
    };
}

unsafe extern "C" fn property(
    queue: *mut Queue,
    id: u32,
    key: *const c_char,
    value: *const c_char,
) {
    unsafe {
        (*queue)
            .borrow_mut()
            .push(Event::Metadata(id, string(key), string(value)))
    };
}

unsafe extern "C" fn ready(queue: *mut Queue) {
    unsafe { (*queue).borrow_mut().push(Event::Ready) };
}

unsafe extern "C" fn error(queue: *mut Queue, id: u32, code: i32, message: *const c_char) {
    let message = unsafe { string(message) }.unwrap_or_else(|| format!("native error {code}"));
    unsafe { (*queue).borrow_mut().push(Event::Error(id, code, message)) };
}

static CALLBACKS: Events = Events {
    global,
    removed,
    info,
    volume,
    route,
    property,
    ready,
    error,
};

#[repr(C)]
struct StreamEvents {
    state: unsafe extern "C" fn(*mut c_void, i32),
    capture: unsafe extern "C" fn(*mut c_void, *const f32, u32, u32, u32),
    play: unsafe extern "C" fn(*mut c_void, *mut f32, u32) -> u32,
    drained: unsafe extern "C" fn(*mut c_void),
}

unsafe extern "C" {
    fn nt_media_new(events: *const c_void, user: *mut c_void, error: *mut c_int) -> *mut c_void;
    fn nt_media_free(media: *mut c_void);
    fn nt_media_fd(media: *mut c_void) -> c_int;
    fn nt_media_dispatch(media: *mut c_void) -> c_int;
    fn nt_media_property(
        media: *mut c_void,
        id: u32,
        key: *const c_char,
        kind: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn nt_media_mixer_props(
        media: *mut c_void,
        id: u32,
        channels: u32,
        props: *const Volume,
    ) -> c_int;
    fn nt_stream_new(
        media: *mut c_void,
        events: *const StreamEvents,
        user: *mut c_void,
        capture: bool,
        name: *const c_char,
        target: *const c_char,
        rate: u32,
        channels: u32,
        error: *mut c_int,
    ) -> *mut c_void;
    fn nt_stream_free(stream: *mut c_void);
}

pub(crate) struct Context {
    native: NonNull<c_void>,
    queue: Box<Queue>,
}

impl Context {
    pub fn connect() -> Result<Rc<Self>, PipeWireError> {
        let queue = Box::<Queue>::default();
        let mut error = 0;
        let native = unsafe {
            nt_media_new(
                ptr::from_ref(&CALLBACKS).cast(),
                ptr::from_ref(queue.as_ref()).cast_mut().cast(),
                &mut error,
            )
        };
        let native = NonNull::new(native).ok_or_else(|| PipeWireError::native("connect", error))?;
        Ok(Rc::new(Self { native, queue }))
    }

    pub fn fd(&self) -> RawFd {
        unsafe { nt_media_fd(self.native.as_ptr()) }
    }

    pub fn dispatch(&self) -> Result<Vec<Event>, PipeWireError> {
        let result = unsafe { nt_media_dispatch(self.native.as_ptr()) };
        if result != -libc::EINTR {
            PipeWireError::check("dispatch", result)?;
        }
        Ok(self.queue.take())
    }

    pub fn set_property(
        &self,
        id: u32,
        key: &CStr,
        entry: Option<(&CStr, &CStr)>,
    ) -> Result<(), PipeWireError> {
        let (kind, value) = entry.map_or((ptr::null(), ptr::null()), |(kind, value)| {
            (kind.as_ptr(), value.as_ptr())
        });
        let result =
            unsafe { nt_media_property(self.native.as_ptr(), id, key.as_ptr(), kind, value) };
        PipeWireError::check("metadata set_property", result)
    }

    pub fn set_props(&self, id: u32, channels: u32, props: Volume) -> Result<(), PipeWireError> {
        let result = unsafe { nt_media_mixer_props(self.native.as_ptr(), id, channels, &props) };
        PipeWireError::check("node set_param", result)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe { nt_media_free(self.native.as_ptr()) };
    }
}

pub(crate) trait StreamData {
    fn state(&mut self, state: i32);
    fn capture(&mut self, samples: &[f32], channels: usize, rate: u32);
    fn play(&mut self, samples: &mut [f32]) -> usize;
    fn drained(&mut self);
}

pub(crate) struct StreamSpec<'a> {
    pub name: &'a CStr,
    pub target: Option<&'a CStr>,
    pub rate: u32,
    pub channels: u32,
}

pub(crate) struct Stream<T: StreamData> {
    native: NonNull<c_void>,
    data: Box<RefCell<T>>,
    _context: Rc<Context>,
}

impl<T: StreamData> Stream<T> {
    const CALLBACKS: StreamEvents = StreamEvents {
        state: Self::state,
        capture: Self::capture,
        play: Self::play,
        drained: Self::drained,
    };

    pub fn create(
        context: Rc<Context>,
        spec: StreamSpec<'_>,
        data: T,
    ) -> Result<Self, PipeWireError> {
        let data = Box::new(RefCell::new(data));
        let mut error = 0;
        let target = spec.target.map_or(ptr::null(), CStr::as_ptr);
        let native = unsafe {
            nt_stream_new(
                context.native.as_ptr(),
                &Self::CALLBACKS,
                ptr::from_ref(data.as_ref()).cast_mut().cast(),
                spec.target.is_some(),
                spec.name.as_ptr(),
                target,
                spec.rate,
                spec.channels,
                &mut error,
            )
        };
        let native =
            NonNull::new(native).ok_or_else(|| PipeWireError::native("stream connect", error))?;
        Ok(Self {
            native,
            data,
            _context: context,
        })
    }

    pub fn data(&self) -> &RefCell<T> {
        &self.data
    }

    unsafe extern "C" fn state(data: *mut c_void, state: i32) {
        unsafe { (*data.cast::<RefCell<T>>()).borrow_mut().state(state) };
    }

    unsafe extern "C" fn capture(
        data: *mut c_void,
        input: *const f32,
        len: u32,
        channels: u32,
        rate: u32,
    ) {
        unsafe {
            (*data.cast::<RefCell<T>>()).borrow_mut().capture(
                std::slice::from_raw_parts(input, len as usize),
                channels as usize,
                rate,
            )
        };
    }

    unsafe extern "C" fn play(data: *mut c_void, output: *mut f32, len: u32) -> u32 {
        unsafe {
            (*data.cast::<RefCell<T>>())
                .borrow_mut()
                .play(std::slice::from_raw_parts_mut(output, len as usize)) as u32
        }
    }

    unsafe extern "C" fn drained(data: *mut c_void) {
        unsafe { (*data.cast::<RefCell<T>>()).borrow_mut().drained() };
    }
}

impl<T: StreamData> Drop for Stream<T> {
    fn drop(&mut self) {
        unsafe { nt_stream_free(self.native.as_ptr()) };
    }
}
