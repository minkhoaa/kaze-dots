use crate::pipewire_error::PipeWireError;
use libc::{c_char, c_int, c_void};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::mem::MaybeUninit;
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
    if queue.is_null() {
        return;
    }
    unsafe {
        if let Some(kind) = string(kind) {
            if let Ok(mut guard) = (*queue).try_borrow_mut() {
                guard.push(Event::Global(id, kind, dict(props)));
            }
        }
    }
}

unsafe extern "C" fn removed(queue: *mut Queue, id: u32) {
    if queue.is_null() {
        return;
    }
    if let Ok(mut guard) = unsafe { (*queue).try_borrow_mut() } {
        guard.push(Event::Remove(id));
    }
}

unsafe extern "C" fn info(queue: *mut Queue, id: u32, props: *const Dict, _state: i32) {
    if queue.is_null() {
        return;
    }
    if let Ok(mut guard) = unsafe { (*queue).try_borrow_mut() } {
        guard.push(Event::Info(id, unsafe { dict(props) }));
    }
}

unsafe extern "C" fn volume(queue: *mut Queue, id: u32, props: *const Volume) {
    if queue.is_null() {
        return;
    }
    let Some(props) = (unsafe { props.as_ref() }).copied() else {
        return;
    };
    if let Ok(mut guard) = unsafe { (*queue).try_borrow_mut() } {
        guard.push(Event::Volume(id, props));
    }
}

unsafe extern "C" fn route(
    queue: *mut Queue,
    id: u32,
    device: bool,
    current: bool,
    props: *const RawRoute,
) {
    if queue.is_null() {
        return;
    }
    if let Ok(mut guard) = unsafe { (*queue).try_borrow_mut() } {
        guard.push(Event::Route(id, device, current, unsafe {
            props.as_ref().copied()
        }));
    }
}

unsafe extern "C" fn property(
    queue: *mut Queue,
    id: u32,
    key: *const c_char,
    value: *const c_char,
) {
    if queue.is_null() {
        return;
    }
    if let Ok(mut guard) = unsafe { (*queue).try_borrow_mut() } {
        guard.push(Event::Metadata(id, unsafe { string(key) }, unsafe {
            string(value)
        }));
    }
}

unsafe extern "C" fn ready(queue: *mut Queue) {
    if queue.is_null() {
        return;
    }
    if let Ok(mut guard) = unsafe { (*queue).try_borrow_mut() } {
        guard.push(Event::Ready);
    }
}

unsafe extern "C" fn error(queue: *mut Queue, id: u32, code: i32, message: *const c_char) {
    if queue.is_null() {
        return;
    }
    let message = unsafe { string(message) }.unwrap_or_else(|| format!("native error {code}"));
    if let Ok(mut guard) = unsafe { (*queue).try_borrow_mut() } {
        guard.push(Event::Error(id, code, message));
    }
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
    queue: NonNull<Queue>,
}

impl Context {
    pub fn connect() -> Result<Rc<Self>, PipeWireError> {
        let queue = NonNull::from(Box::leak(Box::<Queue>::default()));
        let mut error = 0;
        let native = unsafe {
            nt_media_new(
                ptr::from_ref(&CALLBACKS).cast(),
                queue.as_ptr().cast(),
                &mut error,
            )
        };
        let Some(native) = NonNull::new(native) else {
            unsafe { drop(Box::from_raw(queue.as_ptr())) };
            return Err(PipeWireError::native("connect", error));
        };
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
        let events = unsafe { self.queue.as_ref() }
            .try_borrow_mut()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        Ok(events)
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
        unsafe {
            nt_media_free(self.native.as_ptr());
            drop(Box::from_raw(self.queue.as_ptr()));
        }
    }
}

pub(crate) trait StreamData: 'static {
    fn state(&mut self, state: i32);
    fn capture(&mut self, samples: &[f32], channels: usize, rate: u32);
    fn play(&mut self, samples: &mut [MaybeUninit<f32>]) -> usize;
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
    data: NonNull<RefCell<T>>,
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
        let data = NonNull::from(Box::leak(Box::new(RefCell::new(data))));
        let mut error = 0;
        let target = spec.target.map_or(ptr::null(), CStr::as_ptr);
        let native = unsafe {
            nt_stream_new(
                context.native.as_ptr(),
                &Self::CALLBACKS,
                data.as_ptr().cast(),
                spec.target.is_some(),
                spec.name.as_ptr(),
                target,
                spec.rate,
                spec.channels,
                &mut error,
            )
        };
        let Some(native) = NonNull::new(native) else {
            unsafe { drop(Box::from_raw(data.as_ptr())) };
            return Err(PipeWireError::native("stream connect", error));
        };
        Ok(Self {
            native,
            data,
            _context: context,
        })
    }

    pub fn data(&self) -> &RefCell<T> {
        unsafe { self.data.as_ref() }
    }

    unsafe extern "C" fn state(data: *mut c_void, state: i32) {
        if data.is_null() {
            return;
        }
        if let Ok(mut guard) = unsafe { (*data.cast::<RefCell<T>>()).try_borrow_mut() } {
            guard.state(state);
        }
    }

    unsafe extern "C" fn capture(
        data: *mut c_void,
        input: *const f32,
        len: u32,
        channels: u32,
        rate: u32,
    ) {
        if data.is_null() {
            return;
        }
        let samples: &[f32] = if len == 0 {
            &[]
        } else if input.is_null()
            || !input.is_aligned()
            || (len as usize) > (isize::MAX as usize) / std::mem::size_of::<f32>()
        {
            return;
        } else {
            unsafe { std::slice::from_raw_parts(input, len as usize) }
        };
        if let Ok(mut guard) = unsafe { (*data.cast::<RefCell<T>>()).try_borrow_mut() } {
            guard.capture(samples, channels as usize, rate);
        }
    }

    unsafe extern "C" fn play(data: *mut c_void, output: *mut f32, len: u32) -> u32 {
        if data.is_null() {
            return 0;
        }
        let samples: &mut [MaybeUninit<f32>] = if len == 0 {
            &mut []
        } else if output.is_null()
            || !output.is_aligned()
            || (len as usize) > (isize::MAX as usize) / std::mem::size_of::<f32>()
        {
            return 0;
        } else {
            unsafe {
                std::slice::from_raw_parts_mut(output.cast::<MaybeUninit<f32>>(), len as usize)
            }
        };
        let Ok(mut guard) = (unsafe { (*data.cast::<RefCell<T>>()).try_borrow_mut() }) else {
            return 0;
        };
        let written = guard.play(samples);
        written.min(samples.len()) as u32
    }

    unsafe extern "C" fn drained(data: *mut c_void) {
        if data.is_null() {
            return;
        }
        if let Ok(mut guard) = unsafe { (*data.cast::<RefCell<T>>()).try_borrow_mut() } {
            guard.drained();
        }
    }
}

impl<T: StreamData> Drop for Stream<T> {
    fn drop(&mut self) {
        unsafe {
            nt_stream_free(self.native.as_ptr());
            drop(Box::from_raw(self.data.as_ptr()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPA_AUDIO_MAX_CHANNELS: u32 = 64;
    const SPA_TYPE_BOOL: u32 = 2;
    const SPA_TYPE_ID: u32 = 3;
    const SPA_TYPE_INT: u32 = 4;
    const SPA_TYPE_FLOAT: u32 = 6;
    const SPA_TYPE_ARRAY: u32 = 13;
    const SPA_TYPE_OBJECT: u32 = 15;
    const SPA_TYPE_OBJECT_PROPS: u32 = 0x40002;
    const SPA_TYPE_OBJECT_FORMAT: u32 = 0x40003;
    const SPA_PARAM_PROPS: u32 = 2;
    const SPA_PARAM_ENUM_FORMAT: u32 = 3;
    const SPA_AUDIO_FORMAT_F32: u32 = if cfg!(target_endian = "little") {
        0x11b
    } else {
        0x11c
    };
    const SPA_PROP_MUTE: u32 = 0x10004;
    const SPA_PROP_CHANNEL_VOLUMES: u32 = 0x10008;
    const SPA_PROP_MONITOR_MUTE: u32 = 0x1000c;

    unsafe extern "C" {
        fn nt_media_build_audio_raw_format_pod(
            buffer: *mut c_void,
            size: u32,
            rate: u32,
            channels: u32,
        ) -> c_int;
        fn nt_media_build_mixer_props_pod(
            buffer: *mut c_void,
            size: u32,
            channels: u32,
            props: *const Volume,
        ) -> c_int;
    }

    #[repr(C, align(8))]
    struct PodBuffer([u32; 512]);

    fn audio_format(buffer: &mut [u32], rate: u32, channels: u32) -> Result<&[u32], c_int> {
        let size = unsafe {
            nt_media_build_audio_raw_format_pod(
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer) as u32,
                rate,
                channels,
            )
        };
        if size < 0 {
            return Err(size);
        }
        assert_eq!(size % 8, 0);
        let pod = &buffer[..size as usize / size_of::<u32>()];
        assert_eq!(
            pod[..4],
            [
                size as u32 - 8,
                SPA_TYPE_OBJECT,
                SPA_TYPE_OBJECT_FORMAT,
                SPA_PARAM_ENUM_FORMAT
            ]
        );
        Ok(&pod[4..])
    }

    #[test]
    fn audio_format_pod_encodes_only_negotiated_fields_and_positions() {
        let mut buffer = PodBuffer([u32::MAX; 512]);
        for (rate, channels) in [(0, 0), (44_100, 1), (48_000, 2), (96_000, 6)] {
            let fields = audio_format(&mut buffer.0, rate, channels).expect("audio format POD");
            assert_eq!(fields[..6], [1, 0, 4, SPA_TYPE_ID, 1, 0]);
            assert_eq!(fields[6..12], [2, 0, 4, SPA_TYPE_ID, 1, 0]);
            assert_eq!(
                fields[12..18],
                [0x10001, 0, 4, SPA_TYPE_ID, SPA_AUDIO_FORMAT_F32, 0]
            );
            if channels == 0 {
                assert_eq!(fields.len(), 18);
                continue;
            }
            assert_eq!(fields[18..24], [0x10003, 0, 4, SPA_TYPE_INT, rate, 0]);
            assert_eq!(fields[24..30], [0x10004, 0, 4, SPA_TYPE_INT, channels, 0]);
            let positions = &fields[30..];
            match channels {
                1 => assert_eq!(
                    positions,
                    [0x10005, 0, 12, SPA_TYPE_ARRAY, 4, SPA_TYPE_ID, 2, 0]
                ),
                2 => assert_eq!(
                    positions,
                    [0x10005, 0, 16, SPA_TYPE_ARRAY, 4, SPA_TYPE_ID, 3, 4]
                ),
                _ => assert!(positions.is_empty()),
            }
        }
    }

    #[test]
    fn audio_format_pod_rejects_invalid_buffers_and_dimensions() {
        let mut buffer = PodBuffer([0; 512]);
        for words in 0..42 {
            assert_eq!(
                audio_format(&mut buffer.0[..words], 48_000, 2),
                Err(-libc::ENOMEM)
            );
        }
        assert!(audio_format(&mut buffer.0[..42], 48_000, 2).is_ok());
        assert_eq!(
            audio_format(&mut buffer.0[1..], 48_000, 2),
            Err(-libc::EINVAL)
        );
        assert_eq!(audio_format(&mut buffer.0, u32::MAX, 2), Err(-libc::EINVAL));
        assert_eq!(
            audio_format(&mut buffer.0, 48_000, SPA_AUDIO_MAX_CHANNELS + 1),
            Err(-libc::EINVAL)
        );
    }

    fn mixer_properties(buffer: &mut [u32], channels: u32, props: Volume) -> Result<&[u32], c_int> {
        let size = unsafe {
            nt_media_build_mixer_props_pod(
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer) as u32,
                channels,
                &props,
            )
        };
        if size < 0 {
            return Err(size);
        }
        assert_eq!(size % 8, 0);
        let pod = &buffer[..size as usize / size_of::<u32>()];
        assert_eq!(
            pod[..4],
            [
                size as u32 - 8,
                SPA_TYPE_OBJECT,
                SPA_TYPE_OBJECT_PROPS,
                SPA_PARAM_PROPS
            ]
        );
        Ok(&pod[4..])
    }

    #[test]
    fn mixer_pod_encodes_each_channel_and_both_mutes() {
        let mut buffer = PodBuffer([0; 512]);
        for (channels, gain, mute, monitor) in [
            (1, 0.25, 1, 0),
            (2, 0.0, 0, 1),
            (8, 1.5, 1, 1),
            (SPA_AUDIO_MAX_CHANNELS, 0.75, 0, 0),
        ] {
            let props = Volume {
                present: 7,
                gain,
                mute,
                monitor,
                ..Volume::default()
            };
            let fields = mixer_properties(&mut buffer.0, channels, props).expect("mixer POD");
            assert_eq!(
                fields[..6],
                [
                    SPA_PROP_CHANNEL_VOLUMES,
                    0,
                    8 + 4 * channels,
                    SPA_TYPE_ARRAY,
                    4,
                    SPA_TYPE_FLOAT
                ]
            );
            let end = 6 + channels as usize;
            assert_eq!(fields[6..end], vec![gain.to_bits(); channels as usize]);
            let mutes = &fields[end.next_multiple_of(2)..];
            assert_eq!(mutes[..6], [SPA_PROP_MUTE, 0, 4, SPA_TYPE_BOOL, mute, 0]);
            assert_eq!(
                mutes[6..],
                [SPA_PROP_MONITOR_MUTE, 0, 4, SPA_TYPE_BOOL, monitor, 0]
            );
        }
    }

    #[test]
    fn mixer_pod_emits_only_requested_properties() {
        let mut buffer = PodBuffer([0; 512]);
        let props = Volume {
            present: 1,
            gain: 0.5,
            ..Volume::default()
        };
        let fields = mixer_properties(&mut buffer.0, 2, props).expect("volume only");
        assert_eq!(fields.len(), 8);
        assert_eq!(fields[0], SPA_PROP_CHANNEL_VOLUMES);

        for (present, key) in [(2, SPA_PROP_MUTE), (4, SPA_PROP_MONITOR_MUTE)] {
            let props = Volume {
                present,
                gain: f32::NAN,
                mute: 1,
                monitor: 1,
                ..Volume::default()
            };
            let fields = mixer_properties(&mut buffer.0, 0, props).expect("mute only");
            assert_eq!(fields, [key, 0, 4, SPA_TYPE_BOOL, 1, 0]);
        }
    }

    #[test]
    fn mixer_pod_rejects_invalid_channels_and_gains() {
        let mut buffer = PodBuffer([0; 512]);
        for (channels, gain) in [
            (0, 0.5),
            (SPA_AUDIO_MAX_CHANNELS + 1, 0.5),
            (2, -0.1),
            (2, f32::NAN),
            (2, f32::INFINITY),
        ] {
            let props = Volume {
                present: 1,
                gain,
                ..Volume::default()
            };
            assert_eq!(
                mixer_properties(&mut buffer.0, channels, props),
                Err(-libc::EINVAL)
            );
        }
    }

    #[test]
    fn mixer_pod_rejects_short_or_misaligned_buffers() {
        let mut buffer = PodBuffer([0; 512]);
        let props = Volume {
            present: 7,
            ..Volume::default()
        };
        for words in 0..24 {
            assert_eq!(
                mixer_properties(&mut buffer.0[..words], 1, props),
                Err(-libc::ENOMEM)
            );
        }
        assert!(mixer_properties(&mut buffer.0[..24], 1, props).is_ok());
        assert_eq!(
            mixer_properties(&mut buffer.0[1..], 1, props),
            Err(-libc::EINVAL)
        );
    }

    #[derive(Default)]
    struct DummyStream {
        capture_calls: usize,
        play_calls: usize,
        overreport_play: bool,
    }

    impl StreamData for DummyStream {
        fn state(&mut self, _state: i32) {}

        fn capture(&mut self, samples: &[f32], _channels: usize, _rate: u32) {
            if samples.is_empty() {
                self.capture_calls += 1;
            }
        }

        fn play(&mut self, output: &mut [MaybeUninit<f32>]) -> usize {
            self.play_calls += 1;
            if self.overreport_play {
                output.fill(MaybeUninit::new(0.0));
                return output.len().saturating_add(128);
            }
            let Some(first) = output.first_mut() else {
                return 0;
            };
            first.write(0.25);
            1
        }

        fn drained(&mut self) {}
    }

    #[test]
    fn playback_callback_writes_only_the_reported_prefix() {
        let mut data = RefCell::new(DummyStream::default());
        let mut output = [MaybeUninit::<f32>::uninit(); 4];
        output[1].write(f32::from_bits(u32::MAX));
        let written = unsafe {
            Stream::<DummyStream>::play(
                ptr::from_mut(&mut data).cast(),
                output.as_mut_ptr().cast(),
                output.len() as u32,
            )
        };
        assert_eq!(written, 1);
        assert_eq!(unsafe { output[0].assume_init() }, 0.25);
        assert_eq!(unsafe { output[1].assume_init() }.to_bits(), u32::MAX);
    }

    #[test]
    fn native_callbacks_ignore_null_pointers_and_handle_empty_null_slices() {
        unsafe {
            global(ptr::null_mut(), 1, ptr::null(), ptr::null());
            removed(ptr::null_mut(), 1);
            info(ptr::null_mut(), 1, ptr::null(), 0);
            volume(ptr::null_mut(), 1, ptr::null());
            route(ptr::null_mut(), 1, false, false, ptr::null());
            property(ptr::null_mut(), 1, ptr::null(), ptr::null());
            ready(ptr::null_mut());
            error(ptr::null_mut(), 1, -1, ptr::null());
        }

        let mut queue: Queue = RefCell::new(Vec::new());
        let queue_ptr = &mut queue as *mut Queue;
        unsafe {
            volume(queue_ptr, 7, ptr::null());
            global(queue_ptr, 8, ptr::null(), ptr::null());
            info(queue_ptr, 9, ptr::null(), 0);
            route(queue_ptr, 10, false, true, ptr::null());
            property(queue_ptr, 11, ptr::null(), ptr::null());
            error(queue_ptr, 12, -5, ptr::null());
        }
        assert_eq!(queue.borrow().len(), 4);

        let mut stream_data = RefCell::new(DummyStream::default());
        let data_ptr = (&mut stream_data as *mut RefCell<DummyStream>).cast::<c_void>();
        unsafe {
            Stream::<DummyStream>::state(ptr::null_mut(), 0);
            Stream::<DummyStream>::drained(ptr::null_mut());
            Stream::<DummyStream>::capture(ptr::null_mut(), ptr::null(), 4, 2, 48_000);
            Stream::<DummyStream>::capture(data_ptr, ptr::null(), 4, 2, 48_000);
            Stream::<DummyStream>::capture(data_ptr, ptr::null(), 0, 2, 48_000);
            assert_eq!(
                Stream::<DummyStream>::play(ptr::null_mut(), ptr::null_mut(), 4),
                0
            );
            assert_eq!(Stream::<DummyStream>::play(data_ptr, ptr::null_mut(), 4), 0);
            assert_eq!(Stream::<DummyStream>::play(data_ptr, ptr::null_mut(), 0), 0);
        }
        assert_eq!(stream_data.borrow().capture_calls, 1);
        assert_eq!(stream_data.borrow().play_calls, 1);

        stream_data.borrow_mut().overreport_play = true;
        let mut buf = [0.0_f32; 4];
        let clamped =
            unsafe { Stream::<DummyStream>::play(data_ptr, buf.as_mut_ptr(), buf.len() as u32) };
        assert_eq!(clamped, 4);

        let mut unaligned = [0u8; 16];
        let misaligned = unsafe { unaligned.as_mut_ptr().add(1) };
        unsafe {
            Stream::<DummyStream>::capture(data_ptr, misaligned.cast::<f32>(), 1, 1, 48_000);
            assert_eq!(
                Stream::<DummyStream>::play(data_ptr, misaligned.cast::<f32>(), 1),
                0
            );
        }

        let _reentrant_queue = queue.borrow_mut();
        unsafe {
            ready(queue_ptr);
        }
        drop(_reentrant_queue);
        let _reentrant_stream = stream_data.borrow_mut();
        unsafe {
            Stream::<DummyStream>::state(data_ptr, 1);
            Stream::<DummyStream>::drained(data_ptr);
            assert_eq!(
                Stream::<DummyStream>::play(data_ptr, buf.as_mut_ptr(), buf.len() as u32),
                0
            );
        }
        drop(_reentrant_stream);

        let vol = Volume::default();
        let nan_vol = Volume {
            present: 1,
            gain: f32::NAN,
            ..Volume::default()
        };
        let mut err = 0;
        unsafe {
            assert_eq!(nt_media_fd(ptr::null_mut()), -libc::EINVAL);
            assert_eq!(nt_media_dispatch(ptr::null_mut()), -libc::EINVAL);
            assert_eq!(
                nt_media_property(ptr::null_mut(), 1, c"k".as_ptr(), ptr::null(), ptr::null()),
                -libc::EINVAL
            );
            assert_eq!(
                nt_media_mixer_props(ptr::null_mut(), 1, 2, &vol),
                -libc::EINVAL
            );
            assert_eq!(
                nt_media_mixer_props(ptr::null_mut(), 1, 2, &nan_vol),
                -libc::EINVAL
            );
            assert!(nt_media_new(ptr::null(), ptr::null_mut(), &mut err).is_null());
            assert_eq!(err, -libc::EINVAL);
            assert!(nt_stream_new(
                ptr::null_mut(),
                &Stream::<DummyStream>::CALLBACKS,
                ptr::null_mut(),
                false,
                c"test".as_ptr(),
                ptr::null(),
                48_000,
                0,
                &mut err,
            )
            .is_null());
            assert_eq!(err, -libc::EINVAL);
        }
    }
}
