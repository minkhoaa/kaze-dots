use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Mutex;

pub type DeferredCallback = Box<dyn FnOnce() + Send>;

struct State {
    pipe: Option<[OwnedFd; 2]>,
    pending: Vec<DeferredCallback>,
}

impl State {
    fn pipe(&mut self) -> io::Result<&[OwnedFd; 2]> {
        if self.pipe.is_none() {
            let mut fds = [-1; 2];
            loop {
                if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } == 0
                {
                    break;
                }
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            let pipe = fds.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
            if !self.pending.is_empty() {
                Self::signal(&pipe[1]);
            }
            self.pipe = Some(pipe);
        }
        Ok(self.pipe.as_ref().expect("initialized wake pipe"))
    }

    fn signal(writer: &OwnedFd) {
        let byte = 1u8;
        while unsafe { libc::write(writer.as_raw_fd(), (&raw const byte).cast(), 1) } < 0 {
            if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
    }
}

pub struct DeferredCall;

static STATE: Mutex<State> = Mutex::new(State {
    pipe: None,
    pending: Vec::new(),
});

impl DeferredCall {
    pub fn call_later(callback: impl FnOnce() + Send + 'static) {
        let mut state = STATE.lock().expect("deferred call lock");
        state.pending.push(Box::new(callback));
        if let Some(pipe) = &state.pipe {
            State::signal(&pipe[1]);
        } else {
            let _ = state.pipe();
        }
    }

    pub fn take_pending() -> Vec<DeferredCallback> {
        std::mem::take(&mut STATE.lock().expect("deferred call lock").pending)
    }

    pub fn wake_fd() -> RawFd {
        STATE
            .lock()
            .expect("deferred call lock")
            .pipe()
            .map_or(-1, |pipe| pipe[0].as_raw_fd())
    }

    pub fn drain_wake_fd() {
        let fd = Self::wake_fd();
        if fd < 0 {
            return;
        }
        let mut bytes = [0u8; 64];
        loop {
            let n = unsafe { libc::read(fd, bytes.as_mut_ptr().cast(), bytes.len()) };
            if n == 0 || (n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted)
            {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_wakes_main_loop_and_nested_calls_are_deferred() {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            DeferredCall::call_later(move || {
                send.send(1).expect("receiver");
                DeferredCall::call_later(move || send.send(2).expect("receiver"));
            })
        })
        .join()
        .expect("worker");
        let mut poll = super::super::poll_source::readable(DeferredCall::wake_fd());
        assert_eq!(unsafe { libc::poll(&mut poll, 1, 0) }, 1);
        DeferredCall::drain_wake_fd();
        for callback in DeferredCall::take_pending() {
            callback();
        }
        assert_eq!(receive.try_recv().expect("first call"), 1);
        assert!(receive.try_recv().is_err());
        DeferredCall::drain_wake_fd();
        for callback in DeferredCall::take_pending() {
            callback();
        }
        assert_eq!(receive.try_recv().expect("nested call"), 2);
        assert_eq!(unsafe { libc::poll(&mut poll, 1, 0) }, 0);
    }
}
