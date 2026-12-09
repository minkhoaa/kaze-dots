use std::fs::File;
use std::io;
use std::mem::{size_of, size_of_val, zeroed};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::{ffi::OsStrExt, fs::FileExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const HELLO: u32 = 1;
const REQUEST: u32 = 2;
const BUFFER: u32 = 1;
const FRAME: u32 = 2;
const MAX_MESSAGES_PER_DISPATCH: usize = 16;
const MAX_FDS_PER_MESSAGE: usize = 4;

static NEXT_CONNECTION_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub struct PixelFrame<'a> {
    pub pixels: &'a [u8],
    pub width: u32,
    pub height: u32,
}

struct Buffer {
    file: File,
    width: u32,
    height: u32,
    bytes: usize,
}

struct Connection {
    socket: OwnedFd,
    id: u64,
}

#[repr(C)]
struct Control {
    header: libc::cmsghdr,
    fds: [RawFd; MAX_FDS_PER_MESSAGE],
}

pub struct PixelStreamClient {
    path: PathBuf,
    connection: Option<Connection>,
    retry_at: Instant,
    buffers: [Option<Buffer>; Self::MAX_BUFFERS],
    frame_buffer: Option<usize>,
    pixels: Vec<u8>,
    requested: bool,
    on_change: Option<Box<dyn FnMut()>>,
}

impl Default for PixelStreamClient {
    fn default() -> Self {
        Self::new()
    }
}

impl PixelStreamClient {
    pub const PROTOCOL_VERSION: u32 = 1;
    pub const MAX_BUFFERS: usize = 4;
    pub const MAX_DIMENSION: u32 = 4096;
    pub const MAX_PIXELS: usize = 4096 * 1024;
    pub const RETRY_INTERVAL: Duration = Duration::from_secs(1);

    pub fn new() -> Self {
        Self {
            path: PathBuf::new(),
            connection: None,
            retry_at: Instant::now(),
            buffers: Default::default(),
            frame_buffer: None,
            pixels: Vec::new(),
            requested: false,
            on_change: None,
        }
    }

    pub fn set_change_callback(&mut self, callback: impl FnMut() + 'static) {
        self.on_change = Some(Box::new(callback));
    }

    pub fn set_path(&mut self, path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        if self.path == path {
            return false;
        }
        self.disconnect(Instant::now());
        path.clone_into(&mut self.path);
        true
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn fd(&self) -> RawFd {
        self.connection
            .as_ref()
            .map_or(-1, |c| c.socket.as_raw_fd())
    }

    pub fn connected(&self) -> bool {
        self.connection.is_some()
    }

    pub(super) fn connection_id(&self) -> Option<u64> {
        self.connection.as_ref().map(|c| c.id)
    }

    pub fn retry_at(&self) -> Option<Instant> {
        (!self.connected() && !self.path.as_os_str().is_empty()).then_some(self.retry_at)
    }

    pub fn tick(&mut self, now: Instant) {
        if !self.retry_at().is_some_and(|retry| now >= retry) {
            return;
        }
        self.retry_at = now + Self::RETRY_INTERVAL;
        let Some(socket) = connect(&self.path) else {
            return;
        };
        if !send_message(&socket, HELLO, Self::PROTOCOL_VERSION)
            || !send_message(&socket, REQUEST, 0)
        {
            drop(socket);
            self.notify();
            return;
        }
        self.connection = Some(Connection {
            socket,
            id: NEXT_CONNECTION_ID.fetch_add(1, Ordering::Relaxed),
        });
        self.requested = true;
    }

    pub fn dispatch(&mut self, revents: libc::c_short) {
        if !self.connected() {
            return;
        }
        if revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
            self.lost_connection();
        } else if revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            for _ in 0..MAX_MESSAGES_PER_DISPATCH {
                if !self.read_message() {
                    break;
                }
            }
        }
    }

    pub fn frame(&self) -> Option<PixelFrame<'_>> {
        let buffer = self.buffers[self.frame_buffer?].as_ref()?;
        Some(PixelFrame {
            pixels: &self.pixels,
            width: buffer.width,
            height: buffer.height,
        })
    }

    pub fn release_frame(&mut self) {
        if self.frame_buffer.take().is_none() {
            return;
        }
        if let Some(connection) = &self.connection {
            if send_message(&connection.socket, REQUEST, 0) {
                self.requested = true;
            } else {
                self.lost_connection();
            }
        }
    }

    pub fn reconnect(&mut self) {
        if !self.path.as_os_str().is_empty() {
            self.disconnect(Instant::now());
        }
    }

    fn disconnect(&mut self, retry_at: Instant) {
        self.connection = None;
        self.buffers = Default::default();
        self.frame_buffer = None;
        self.pixels = Vec::new();
        self.requested = false;
        self.retry_at = retry_at;
    }

    fn lost_connection(&mut self) {
        self.disconnect(Instant::now() + Self::RETRY_INTERVAL);
        self.notify();
    }

    fn notify(&mut self) {
        if let Some(callback) = &mut self.on_change {
            callback();
        }
    }

    fn read_message(&mut self) -> bool {
        let mut payload = [0u8; 16];
        let mut control: Control = unsafe { zeroed() };
        let mut vector = libc::iovec {
            iov_base: payload.as_mut_ptr().cast(),
            iov_len: payload.len(),
        };
        let mut message: libc::msghdr = unsafe { zeroed() };
        message.msg_iov = &mut vector;
        message.msg_iovlen = 1;
        message.msg_control = (&raw mut control).cast();
        message.msg_controllen = size_of_val(&control);
        let count = unsafe {
            libc::recvmsg(
                self.fd(),
                &mut message,
                libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC,
            )
        };
        if count < 0 {
            if !matches!(
                io::Error::last_os_error().kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) {
                self.lost_connection();
            }
            return false;
        }

        let mut fd = None;
        let mut fd_count = 0;
        unsafe {
            let mut header = libc::CMSG_FIRSTHDR(&message);
            while !header.is_null() {
                if (*header).cmsg_level == libc::SOL_SOCKET
                    && (*header).cmsg_type == libc::SCM_RIGHTS
                {
                    let bytes = (*header)
                        .cmsg_len
                        .saturating_sub(libc::CMSG_LEN(0) as usize);
                    let data = libc::CMSG_DATA(header).cast::<RawFd>();
                    for i in 0..bytes / size_of::<RawFd>() {
                        let received = OwnedFd::from_raw_fd(data.add(i).read_unaligned());
                        fd_count += 1;
                        if fd_count == 1 {
                            fd = Some(received);
                        }
                    }
                }
                header = libc::CMSG_NXTHDR(&message, header);
            }
        }

        let word = |i: usize| u32::from_le_bytes(std::array::from_fn(|j| payload[4 * i + j]));
        let accepted = if message.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) == 0 {
            let id = word(1) as usize;
            match (count, word(0), fd_count, fd) {
                (16, BUFFER, 1, Some(fd)) => self.attach_buffer(id, word(2), word(3), fd),
                (8, FRAME, 0, None) => self.accept_frame(id),
                _ => false,
            }
        } else {
            false
        };
        if !accepted {
            self.lost_connection();
        }
        accepted
    }

    fn attach_buffer(&mut self, id: usize, width: u32, height: u32, fd: OwnedFd) -> bool {
        if id >= Self::MAX_BUFFERS
            || self.frame_buffer == Some(id)
            || width == 0
            || height == 0
            || width > Self::MAX_DIMENSION
            || height > Self::MAX_DIMENSION
        {
            return false;
        }
        let area = width as usize * height as usize;
        if area > Self::MAX_PIXELS {
            return false;
        }
        let seals = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GET_SEALS) };
        if seals < 0 || seals & libc::F_SEAL_SHRINK == 0 {
            return false;
        }
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
        if flags < 0 || flags & libc::O_PATH != 0 || flags & libc::O_ACCMODE == libc::O_WRONLY {
            return false;
        }
        let file = File::from(fd);
        let bytes = area * 4;
        if !file
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() >= bytes as u64)
        {
            return false;
        }
        self.buffers[id] = Some(Buffer {
            file,
            width,
            height,
            bytes,
        });
        true
    }

    fn accept_frame(&mut self, id: usize) -> bool {
        if !self.requested {
            return false;
        }
        let Some(buffer) = self.buffers.get(id).and_then(Option::as_ref) else {
            return false;
        };
        self.pixels.resize(buffer.bytes, 0);
        if buffer.file.read_exact_at(&mut self.pixels, 0).is_err() {
            return false;
        }
        self.requested = false;
        self.frame_buffer = Some(id);
        self.notify();
        true
    }
}

fn connect(path: &Path) -> Option<OwnedFd> {
    let bytes = path.as_os_str().as_bytes();
    let mut address: libc::sockaddr_un = unsafe { zeroed() };
    if !path.is_absolute() || bytes.len() >= address.sun_path.len() || bytes.contains(&0) {
        return None;
    }
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (dest, src) in address.sun_path.iter_mut().zip(bytes) {
        *dest = *src as libc::c_char;
    }
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return None;
    }
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    let connected = loop {
        let rc = unsafe {
            libc::connect(
                socket.as_raw_fd(),
                (&raw const address).cast(),
                size_of_val(&address) as libc::socklen_t,
            )
        };
        if rc == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break rc;
        }
    };
    if connected != 0 {
        return None;
    }
    let mut peer: libc::ucred = unsafe { zeroed() };
    let mut len = size_of_val(&peer) as libc::socklen_t;
    let credentials = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &mut len,
        )
    };
    (credentials == 0
        && len as usize == size_of_val(&peer)
        && peer.uid == unsafe { libc::geteuid() })
    .then_some(socket)
}

fn send_message(socket: &OwnedFd, kind: u32, argument: u32) -> bool {
    let mut bytes = [0u8; 8];
    bytes[..4].copy_from_slice(&kind.to_le_bytes());
    bytes[4..].copy_from_slice(&argument.to_le_bytes());
    loop {
        let sent = unsafe {
            libc::send(
                socket.as_raw_fd(),
                bytes.as_ptr().cast(),
                bytes.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            )
        };
        if sent < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return sent == bytes.len() as isize;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::{AsFd, BorrowedFd};

    pub(crate) struct Companion {
        directory: tempfile::TempDir,
        listener: OwnedFd,
    }

    impl Companion {
        pub(crate) fn new() -> Self {
            let directory = tempfile::tempdir().expect("temporary directory");
            let path = directory.path().join("pixels.sock");
            let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
            address.sun_family = libc::AF_UNIX as libc::sa_family_t;
            let bytes = path.as_os_str().as_bytes();
            assert!(bytes.len() < address.sun_path.len());
            for (dest, src) in address.sun_path.iter_mut().zip(bytes) {
                *dest = *src as libc::c_char;
            }
            let fd = unsafe {
                libc::socket(
                    libc::AF_UNIX,
                    libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                    0,
                )
            };
            assert!(fd >= 0, "socket: {}", io::Error::last_os_error());
            let listener = unsafe { OwnedFd::from_raw_fd(fd) };
            assert_eq!(
                unsafe {
                    libc::bind(
                        listener.as_raw_fd(),
                        (&raw const address).cast(),
                        std::mem::size_of_val(&address) as libc::socklen_t,
                    )
                },
                0,
                "bind: {}",
                io::Error::last_os_error()
            );
            assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 4) }, 0);
            Self {
                directory,
                listener,
            }
        }

        pub(crate) fn path(&self) -> PathBuf {
            self.directory.path().join("pixels.sock")
        }

        pub(crate) fn accept(&self) -> OwnedFd {
            let fd = unsafe {
                libc::accept4(
                    self.listener.as_raw_fd(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                )
            };
            assert!(fd >= 0, "accept: {}", io::Error::last_os_error());
            let peer = unsafe { OwnedFd::from_raw_fd(fd) };
            assert_eq!(receive(&peer), [1, 0, 0, 0, 1, 0, 0, 0]);
            assert_eq!(receive(&peer), [2, 0, 0, 0, 0, 0, 0, 0]);
            peer
        }

        fn connect(&self) -> (PixelStreamClient, OwnedFd) {
            let mut client = PixelStreamClient::new();
            assert!(client.set_path(self.path()));
            client.tick(Instant::now());
            assert!(client.connected());
            (client, self.accept())
        }
    }

    fn receive(peer: &OwnedFd) -> [u8; 8] {
        let mut bytes = [0u8; 9];
        let count =
            unsafe { libc::recv(peer.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len(), 0) };
        assert_eq!(count, 8, "recv: {}", io::Error::last_os_error());
        std::array::from_fn(|i| bytes[i])
    }

    pub(crate) fn send(peer: &OwnedFd, words: &[u32], descriptors: &[BorrowedFd<'_>]) {
        let payload: Vec<_> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        let mut vector = libc::iovec {
            iov_base: payload.as_ptr().cast_mut().cast(),
            iov_len: payload.len(),
        };
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &mut vector;
        message.msg_iovlen = 1;
        let mut control: [libc::cmsghdr; 4] = unsafe { std::mem::zeroed() };
        if !descriptors.is_empty() {
            let fd_bytes = (descriptors.len() * size_of::<RawFd>()) as libc::c_uint;
            unsafe {
                message.msg_controllen = libc::CMSG_SPACE(fd_bytes) as usize;
                assert!(message.msg_controllen <= std::mem::size_of_val(&control));
                message.msg_control = control.as_mut_ptr().cast();
                let header = libc::CMSG_FIRSTHDR(&message);
                (*header).cmsg_level = libc::SOL_SOCKET;
                (*header).cmsg_type = libc::SCM_RIGHTS;
                (*header).cmsg_len = libc::CMSG_LEN(fd_bytes) as usize;
                let data = libc::CMSG_DATA(header).cast::<RawFd>();
                for (i, fd) in descriptors.iter().enumerate() {
                    data.add(i).write(fd.as_raw_fd());
                }
            }
        }
        let sent = unsafe { libc::sendmsg(peer.as_raw_fd(), &message, libc::MSG_NOSIGNAL) };
        assert_eq!(
            sent,
            payload.len() as isize,
            "sendmsg: {}",
            io::Error::last_os_error()
        );
    }

    pub(crate) fn memfd(bytes: &[u8], seal: bool) -> std::fs::File {
        let fd =
            unsafe { libc::memfd_create(c"pixel-stream-test".as_ptr(), libc::MFD_ALLOW_SEALING) };
        assert!(fd >= 0, "memfd: {}", io::Error::last_os_error());
        let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
        file.write_all(bytes).expect("write pixels");
        if seal {
            assert_eq!(
                unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) },
                0
            );
        }
        file
    }

    #[test]
    fn receives_rgba_frames_and_requests_only_on_release() {
        use std::cell::Cell;
        use std::os::unix::fs::FileExt;
        use std::rc::Rc;

        let (mut client, peer) = Companion::new().connect();
        let notifications = Rc::new(Cell::new(0));
        let count = Rc::clone(&notifications);
        client.set_change_callback(move || count.set(count.get() + 1));
        let pixels = memfd(&[1, 2, 3, 4, 5, 6, 7, 8], true);
        send(&peer, &[1, 3, 2, 1], &[pixels.as_fd()]);
        client.dispatch(libc::POLLIN);
        assert!(client.frame().is_none());
        assert_eq!(notifications.get(), 0);
        client.release_frame();

        send(&peer, &[2, 3], &[]);
        client.dispatch(libc::POLLIN);
        let frame = client.frame().expect("first frame");
        assert_eq!((frame.width, frame.height), (2, 1));
        assert_eq!(frame.pixels, [1, 2, 3, 4, 5, 6, 7, 8]);
        pixels
            .write_all_at(&[9, 10, 11, 12], 4)
            .expect("update shared buffer");
        assert_eq!(frame.pixels, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(notifications.get(), 1);
        let mut byte = 0u8;
        assert_eq!(
            unsafe { libc::recv(peer.as_raw_fd(), (&raw mut byte).cast(), 1, 0) },
            -1
        );
        assert_eq!(io::Error::last_os_error().kind(), io::ErrorKind::WouldBlock);
        client.release_frame();
        assert!(client.frame().is_none());
        assert_eq!(receive(&peer), [2, 0, 0, 0, 0, 0, 0, 0]);

        send(&peer, &[2, 3], &[]);
        client.dispatch(libc::POLLIN);
        assert_eq!(
            client.frame().expect("second frame").pixels,
            [1, 2, 3, 4, 9, 10, 11, 12]
        );
        assert_eq!(notifications.get(), 2);

        drop(peer);
        client.dispatch(libc::POLLHUP);
        assert!(client.frame().is_none());
        assert_eq!(notifications.get(), 3);
    }

    #[test]
    fn drops_invalid_packets_and_descriptors() {
        let companion = Companion::new();
        let valid = memfd(&[0; 4], true);
        let unsealed = memfd(&[0; 4], false);
        let short = memfd(&[0; 3], true);
        let cases: &[(&[u32], &[BorrowedFd<'_>])] = &[
            (&[1, 0, 1, 1], &[]),
            (&[1, 0, 1, 1], &[valid.as_fd(); 2]),
            (&[1, 0, 1, 1], &[valid.as_fd(); 5]),
            (&[1, 0, 1, 1, 1], &[valid.as_fd()]),
            (&[1, 0, 1], &[valid.as_fd()]),
            (&[1, 4, 1, 1], &[valid.as_fd()]),
            (&[1, 0, 0, 1], &[valid.as_fd()]),
            (&[1, 0, 4097, 1], &[valid.as_fd()]),
            (&[1, 0, 4096, 1025], &[valid.as_fd()]),
            (&[1, 0, 1, 1], &[unsealed.as_fd()]),
            (&[1, 0, 1, 1], &[short.as_fd()]),
            (&[2, 0], &[valid.as_fd()]),
            (&[2, 0], &[]),
            (&[9, 0], &[]),
        ];
        for &(words, fds) in cases {
            let (mut client, peer) = companion.connect();
            send(&peer, words, fds);
            client.dispatch(libc::POLLIN);
            assert!(
                !client.connected(),
                "accepted {words:?} with {} fds",
                fds.len()
            );
            assert!(client.frame().is_none());
            assert!(client.retry_at().is_some());
        }
    }

    #[test]
    fn closes_all_received_descriptors_when_ancillary_data_is_truncated() {
        use std::io::Read;
        use std::os::unix::net::UnixStream;

        let (mut client, peer) = Companion::new().connect();
        let (offered, mut other_end) = UnixStream::pair().expect("descriptor pair");
        other_end.set_nonblocking(true).expect("nonblocking reader");
        send(&peer, &[1, 0, 1, 1], &[offered.as_fd(); 5]);
        drop(offered);

        client.dispatch(libc::POLLIN);
        assert!(!client.connected());
        let mut byte = [0];
        assert_eq!(other_end.read(&mut byte).expect("all duplicates closed"), 0);
    }

    #[test]
    fn rejects_unsolicited_frames_and_replacement_of_a_held_buffer() {
        let companion = Companion::new();
        let file = memfd(&[1; 4], true);
        for (words, fds) in [
            (&[2, 0][..], &[][..]),
            (&[1, 0, 1, 1][..], &[file.as_fd()][..]),
        ] {
            let (mut client, peer) = companion.connect();
            send(&peer, &[1, 0, 1, 1], &[file.as_fd()]);
            send(&peer, &[2, 0], &[]);
            client.dispatch(libc::POLLIN);
            assert!(client.frame().is_some());
            send(&peer, words, fds);
            client.dispatch(libc::POLLIN);
            assert!(!client.connected());
            assert!(client.frame().is_none());
        }
    }

    #[test]
    fn bounds_dispatch_and_accepts_the_maximum_pixel_area() {
        let (mut client, peer) = Companion::new().connect();
        let file = memfd(&[], true);
        file.set_len(4096 * 1024 * 4).expect("size maximum buffer");
        for _ in 0..16 {
            send(&peer, &[1, 3, 4096, 1024], &[file.as_fd()]);
        }
        send(&peer, &[2, 3], &[]);
        client.dispatch(libc::POLLIN);
        assert!(client.connected());
        assert!(client.frame().is_none());
        client.dispatch(libc::POLLIN);
        let frame = client.frame().expect("queued frame");
        assert_eq!((frame.width, frame.height), (4096, 1024));
        assert_eq!(frame.pixels.len(), 4096 * 1024 * 4);
    }

    #[test]
    fn retries_missing_peers_and_clears_state_on_path_changes() {
        let companion = Companion::new();
        let path = companion.path();
        let missing = path.with_extension("missing");
        let mut client = PixelStreamClient::new();
        assert!(client.retry_at().is_none());
        assert!(client.set_path(&missing));
        let now = Instant::now();
        client.tick(now);
        let next = client.retry_at().expect("retry deadline");
        assert_eq!(next, now + Duration::from_secs(1));
        client.tick(now);
        assert_eq!(client.retry_at(), Some(next));

        assert!(client.set_path(&path));
        client.tick(Instant::now());
        let peer = companion.accept();
        assert!(!client.set_path(&path));
        assert!(client.connected());
        assert!(client.retry_at().is_none());
        drop(peer);
        let disconnected_at = Instant::now();
        client.dispatch(libc::POLLHUP);
        assert!(!client.connected());
        assert!(client
            .retry_at()
            .is_some_and(|when| when >= disconnected_at + Duration::from_secs(1)));
        client.reconnect();
        client.tick(Instant::now());
        let _peer = companion.accept();
        assert!(client.set_path(""));
        assert!(!client.connected());
        assert!(client.retry_at().is_none());
    }
}
