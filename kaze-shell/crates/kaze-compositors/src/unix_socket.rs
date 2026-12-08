use std::io::{self, Read, Write};
use std::mem::{offset_of, size_of, zeroed};
use std::net::Shutdown;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::{ffi::OsStrExt, net::UnixStream};
use std::path::Path;

pub const READABLE: i16 = libc::POLLIN;
pub const WRITABLE: i16 = libc::POLLOUT;
pub const DISCONNECTED: i16 = libc::POLLHUP | libc::POLLERR | libc::POLLNVAL;
pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;

pub fn connect(path: &Path) -> io::Result<UnixStream> {
    let bytes = path.as_os_str().as_bytes();
    let mut address: libc::sockaddr_un = unsafe { zeroed() };
    if bytes.is_empty() || bytes.contains(&0) || bytes.len() >= address.sun_path.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Unix socket path",
        ));
    }
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (dst, src) in address.sun_path.iter_mut().zip(bytes) {
        *dst = *src as libc::c_char;
    }
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let len = (offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1) as libc::socklen_t;
    loop {
        let rc = unsafe {
            libc::connect(
                fd.as_raw_fd(),
                (&address as *const libc::sockaddr_un).cast(),
                len,
            )
        };
        if rc == 0 {
            break;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
    Ok(fd.into())
}

pub fn socket_error(fd: BorrowedFd<'_>) -> io::Result<()> {
    let mut value: libc::c_int = 0;
    let mut len = size_of::<libc::c_int>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_ERROR,
            (&mut value as *mut libc::c_int).cast(),
            &mut len,
        )
    };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else if value != 0 {
        Err(io::Error::from_raw_os_error(value))
    } else {
        Ok(())
    }
}

pub(crate) fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "compositor IPC message too large",
    )
}

pub(crate) fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub struct Socket {
    stream: UnixStream,
    pending_write: Vec<u8>,
    offset: usize,
    read: Vec<u8>,
    eof: bool,
    half_close: bool,
}

impl Socket {
    pub fn connect(path: &Path) -> io::Result<Self> {
        Self::from_stream(connect(path)?)
    }

    pub fn from_stream(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            pending_write: Vec::new(),
            offset: 0,
            read: Vec::new(),
            eof: false,
            half_close: false,
        })
    }

    pub fn queue(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.pending_write.len().saturating_add(bytes.len()) > MAX_MESSAGE {
            return Err(too_large());
        }
        self.pending_write.extend_from_slice(bytes);
        Ok(())
    }

    pub fn finish_writing(&mut self) {
        self.half_close = true;
    }

    pub fn interests(&self) -> i16 {
        READABLE
            | if self.offset < self.pending_write.len() || self.half_close {
                WRITABLE
            } else {
                0
            }
    }

    pub fn eof(&self) -> bool {
        self.eof
    }

    pub fn buffer(&mut self) -> &mut Vec<u8> {
        &mut self.read
    }

    pub fn dispatch(&mut self, ready: i16) -> io::Result<()> {
        if ready & libc::POLLNVAL != 0 {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        }
        if ready & libc::POLLERR != 0 {
            socket_error(self.as_fd())?;
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        if ready & WRITABLE != 0 {
            while self.offset < self.pending_write.len() {
                match self.stream.write(&self.pending_write[self.offset..]) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => self.offset += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => return Err(e),
                }
            }
            if self.offset == self.pending_write.len() {
                self.pending_write.clear();
                self.offset = 0;
                if self.half_close {
                    self.stream.shutdown(Shutdown::Write)?;
                    self.half_close = false;
                }
            }
        }
        if ready & (READABLE | libc::POLLHUP) != 0 {
            let mut buf = [0; 8192];
            for _ in 0..32 {
                match self.stream.read(&mut buf) {
                    Ok(0) => {
                        self.eof = true;
                        break;
                    }
                    Ok(n) => {
                        if self.read.len() + n > MAX_MESSAGE {
                            return Err(too_large());
                        }
                        self.read.extend_from_slice(&buf[..n]);
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }
}

impl AsFd for Socket {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}
