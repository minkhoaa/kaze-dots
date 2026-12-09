use crate::pipewire_context::Volume;
use crate::pipewire_error::PipeWireError;
use crate::pipewire_poll_source::{Backoff, PipeWirePollSource, PollFd, PollPlan};
use libc::{c_char, c_int, c_void};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::ptr::{self, NonNull};
use std::time::{Duration, Instant};

const VOLUME_READY: u32 = 1;
const DEFAULT_READY: u32 = 2;
const DISCONNECTED: u32 = 4;
const READY_TIMEOUT: Duration = Duration::from_secs(5);

unsafe extern "C" {
    fn nt_mixer_new(
        changed: unsafe extern "C" fn(*mut c_void, u32),
        user: *mut c_void,
    ) -> *mut c_void;
    fn nt_mixer_free(mixer: *mut c_void);
    fn nt_mixer_poll(mixer: *mut c_void, fds: *mut *const PollFd, timeout: *mut c_int) -> c_int;
    fn nt_mixer_dispatch(mixer: *mut c_void, fds: *const PollFd, count: c_int) -> u32;
    fn nt_mixer_read(mixer: *mut c_void, id: u32, volume: *mut f32, mute: *mut bool) -> bool;
    fn nt_mixer_write(mixer: *mut c_void, id: u32, value: *const Volume) -> bool;
    fn nt_mixer_default(mixer: *mut c_void, class: *const c_char, name: *const c_char) -> bool;
}

type Changed = RefCell<BTreeSet<u32>>;

unsafe extern "C" fn changed(user: *mut c_void, id: u32) {
    if user.is_null() {
        return;
    }
    if let Ok(mut guard) = unsafe { (*user.cast::<Changed>()).try_borrow_mut() } {
        guard.insert(id);
    }
}

struct Native(NonNull<c_void>);

impl Drop for Native {
    fn drop(&mut self) {
        unsafe { nt_mixer_free(self.0.as_ptr()) };
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct MixerValue {
    pub volume: f32,
    pub muted: bool,
}

#[derive(Default)]
pub struct MixerDispatch {
    pub changed: BTreeSet<u32>,
    pub became_ready: bool,
    pub disconnected: bool,
    pub error: Option<PipeWireError>,
}

pub struct WirePlumberMixer {
    native: Option<Native>,
    changed: NonNull<Changed>,
    pending: BTreeMap<u32, Volume>,
    defaults: BTreeMap<&'static CStr, CString>,
    retry: Backoff,
    flags: u32,
    ready_deadline: Option<Instant>,
}

impl Default for WirePlumberMixer {
    fn default() -> Self {
        let changed = Box::into_raw(Box::<Changed>::default());
        Self {
            native: None,
            changed: unsafe { NonNull::new_unchecked(changed) },
            pending: BTreeMap::new(),
            defaults: BTreeMap::new(),
            retry: Backoff::default(),
            flags: 0,
            ready_deadline: None,
        }
    }
}

impl Drop for WirePlumberMixer {
    fn drop(&mut self) {
        self.native = None;
        unsafe { drop(Box::from_raw(self.changed.as_ptr())) };
    }
}

impl WirePlumberMixer {
    pub fn ready(&self) -> bool {
        self.flags & VOLUME_READY != 0
    }

    pub fn defaults_ready(&self) -> bool {
        self.flags & DEFAULT_READY != 0
    }

    pub fn read(&self, id: u32) -> Option<MixerValue> {
        let mut value = MixerValue::default();
        let native = self.native.as_ref()?.0.as_ptr();
        let read = unsafe { nt_mixer_read(native, id, &mut value.volume, &mut value.muted) };
        (read && value.volume.is_finite()).then_some(value)
    }

    pub fn set_volume(&mut self, id: u32, value: f32) -> Result<(), PipeWireError> {
        if !value.is_finite() || value.is_sign_negative() {
            return Err(PipeWireError::Argument);
        }
        let pending = self.pending.entry(id).or_default();
        pending.present |= 1;
        pending.gain = value;
        self.flush(id)
    }

    pub fn set_muted(&mut self, id: u32, muted: bool) -> Result<(), PipeWireError> {
        let pending = self.pending.entry(id).or_default();
        pending.present |= 2;
        pending.mute = u32::from(muted);
        self.flush(id)
    }

    fn flush(&mut self, id: u32) -> Result<(), PipeWireError> {
        if !self.ready() {
            return Ok(());
        }
        let Some(native) = &self.native else {
            return Err(PipeWireError::NotReady);
        };
        let Some(value) = self.pending.remove(&id) else {
            return Ok(());
        };
        if !unsafe { nt_mixer_write(native.0.as_ptr(), id, &value) } {
            return Err(PipeWireError::Node(id));
        }
        Ok(())
    }

    pub fn set_default(&mut self, input: bool, name: &str) -> Result<(), PipeWireError> {
        let class = if input {
            c"Audio/Source"
        } else {
            c"Audio/Sink"
        };
        let name = CString::new(name).map_err(|_| PipeWireError::Argument)?;
        if !self.defaults_ready() {
            self.defaults.insert(class, name);
            return Ok(());
        }
        let native = self.native.as_ref().ok_or(PipeWireError::NotReady)?;
        if unsafe { nt_mixer_default(native.0.as_ptr(), class.as_ptr(), name.as_ptr()) } {
            Ok(())
        } else {
            Err(PipeWireError::Argument)
        }
    }

    pub fn forget(&mut self, id: u32) {
        self.pending.remove(&id);
    }

    pub(crate) fn clear_queued(&mut self) {
        self.pending.clear();
        self.defaults.clear();
    }

    fn connect(&mut self, now: Instant) {
        if self.native.is_some() || !self.retry.due(now) {
            return;
        }
        let pointer = unsafe { nt_mixer_new(changed, self.changed.as_ptr().cast()) };
        self.native = NonNull::new(pointer).map(Native);
        if self.native.is_some() {
            self.retry.deadline = None;
            self.ready_deadline = Some(now + READY_TIMEOUT);
        } else {
            self.retry.schedule(now);
        }
    }
}

impl PipeWirePollSource for WirePlumberMixer {
    type Output = MixerDispatch;

    fn prepare(&mut self, now: Instant) -> PollPlan {
        self.connect(now);
        let Some(native) = &self.native else {
            return PollPlan {
                fds: vec![],
                deadline: self.retry.deadline,
            };
        };
        let mut timeout = -1;
        let mut fds = ptr::null();
        let count = unsafe { nt_mixer_poll(native.0.as_ptr(), &mut fds, &mut timeout) };
        let fds = if count > 0 && !fds.is_null() {
            unsafe { std::slice::from_raw_parts(fds, count as usize).to_vec() }
        } else {
            vec![]
        };
        let deadline = (timeout >= 0).then(|| now + Duration::from_millis(timeout as u64));
        PollPlan {
            fds,
            deadline: deadline.into_iter().chain(self.ready_deadline).min(),
        }
    }

    fn dispatch(&mut self, now: Instant, fds: &[PollFd]) -> MixerDispatch {
        let mut output = MixerDispatch::default();
        let Some(native) = self.native.as_ref().map(|handle| handle.0.as_ptr()) else {
            return output;
        };
        let before = self.flags;
        self.flags = unsafe { nt_mixer_dispatch(native, fds.as_ptr(), fds.len() as c_int) };
        if self.flags & DISCONNECTED != 0
            || self
                .ready_deadline
                .is_some_and(|deadline| now >= deadline && self.flags & 3 != 3)
        {
            self.native = None;
            if let Ok(mut guard) = unsafe { self.changed.as_ref() }.try_borrow_mut() {
                guard.clear();
            }
            self.flags = 0;
            self.ready_deadline = None;
            self.retry.schedule(now);
            output.disconnected = true;
            return output;
        }
        if self.ready() && self.defaults_ready() {
            self.ready_deadline = None;
            self.retry = Backoff::default();
        }
        output.became_ready = self.ready() && before & VOLUME_READY == 0;
        output.changed = unsafe { self.changed.as_ref() }
            .try_borrow_mut()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default();
        let flush: Vec<_> = self
            .pending
            .keys()
            .copied()
            .filter(|id| output.became_ready || output.changed.contains(id))
            .collect();
        for id in flush {
            if let Err(error) = self.flush(id) {
                output.error = Some(error);
            }
        }
        if self.defaults_ready() && before & DEFAULT_READY == 0 {
            for (class, name) in std::mem::take(&mut self.defaults) {
                let ok = unsafe { nt_mixer_default(native, class.as_ptr(), name.as_ptr()) };
                if !ok {
                    output.error = Some(PipeWireError::Argument);
                }
            }
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixer_ffi_guards_null_pointers_and_reentrant_callback() {
        unsafe {
            changed(ptr::null_mut(), 7);
            let mut fds = ptr::null();
            let mut timeout = 0;
            assert_eq!(
                nt_mixer_poll(ptr::null_mut(), &mut fds, &mut timeout),
                -libc::EINVAL
            );
            assert_eq!(nt_mixer_dispatch(ptr::null_mut(), ptr::null(), 0), 0);
            let mut vol = 0.0_f32;
            let mut mute = false;
            assert!(!nt_mixer_read(ptr::null_mut(), 1, &mut vol, &mut mute));
            let val = Volume {
                present: 1,
                gain: f32::NAN,
                ..Volume::default()
            };
            assert!(!nt_mixer_write(ptr::null_mut(), 1, &val));
            assert!(!nt_mixer_default(
                ptr::null_mut(),
                c"Audio/Sink".as_ptr(),
                c"sink".as_ptr()
            ));
        }

        let mut set: Changed = RefCell::new(BTreeSet::new());
        let ptr = (&mut set as *mut Changed).cast::<c_void>();
        unsafe { changed(ptr, 42) };
        assert!(set.borrow().contains(&42));
        let _guard = set.borrow_mut();
        unsafe { changed(ptr, 99) };
        drop(_guard);
        assert!(!set.borrow().contains(&99));
    }
}
