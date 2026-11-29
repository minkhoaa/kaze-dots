use crate::pulse_native::AudioCmd;
use calloop::channel::Sender as CalloopSender;
use kaze_core::{PrivacyState, SystemEvent};
use std::collections::{BTreeSet, HashMap};
use std::env;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::unix::AsyncFd;

const PW_CORE_ID: u32 = 0;
const PW_REGISTRY_ID: u32 = 2;

const PW_CORE_METHOD_HELLO: u8 = 1;
const PW_CORE_METHOD_PONG: u8 = 3;
const PW_CORE_METHOD_GET_REGISTRY: u8 = 5;
const PW_CORE_METHOD_DESTROY: u8 = 7;

const PW_CORE_EVENT_PING: u8 = 2;
const PW_CORE_EVENT_ERROR: u8 = 3;
const PW_CORE_EVENT_REMOVE_ID: u8 = 4;
const PW_REGISTRY_METHOD_BIND: u8 = 1;
const PW_REGISTRY_EVENT_GLOBAL: u8 = 0;
const PW_REGISTRY_EVENT_GLOBAL_REMOVE: u8 = 1;
const PW_NODE_EVENT_INFO: u8 = 0;
const PW_NODE_CHANGE_MASK_STATE: i64 = 1 << 2;
const PW_NODE_STATE_RUNNING: i32 = 3;
const NODE_INTERFACE: &str = "PipeWire:Interface:Node";

const SPA_TYPE_NONE: u32 = 1;
const SPA_TYPE_BOOL: u32 = 2;
const SPA_TYPE_ID: u32 = 3;
const SPA_TYPE_INT: u32 = 4;
const SPA_TYPE_LONG: u32 = 5;
const SPA_TYPE_FLOAT: u32 = 6;
const SPA_TYPE_DOUBLE: u32 = 7;
const SPA_TYPE_STRING: u32 = 8;
const SPA_TYPE_BYTES: u32 = 9;
const SPA_TYPE_RECTANGLE: u32 = 10;
const SPA_TYPE_FRACTION: u32 = 11;
const SPA_TYPE_BITMAP: u32 = 12;
const SPA_TYPE_ARRAY: u32 = 13;
const SPA_TYPE_STRUCT: u32 = 14;
const SPA_TYPE_OBJECT: u32 = 15;
const SPA_TYPE_POD: u32 = 17;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PodVal {
    None,
    Bool(bool),
    Int(i32),
    Long(i64),
    String(String),
    Struct(Vec<PodVal>),
    Other,
}

fn align8(n: usize) -> usize {
    (n + 7) & !7
}

fn build_pw_message(id: u32, opcode: u8, seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + payload.len());
    out.extend_from_slice(&id.to_le_bytes());
    let op_sz = (u32::from(opcode) << 24) | ((payload.len() as u32) & 0x00ff_ffff);
    out.extend_from_slice(&op_sz.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn build_pod_struct(fields: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    for f in fields {
        body.extend_from_slice(f);
    }
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&SPA_TYPE_STRUCT.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn pod_int(v: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&SPA_TYPE_INT.to_le_bytes());
    out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

fn pod_string(s: &str) -> Vec<u8> {
    let len = s.len() + 1;
    let mut out = Vec::with_capacity(8 + align8(len));
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.extend_from_slice(&SPA_TYPE_STRING.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    out.resize(8 + align8(len), 0);
    out
}

pub fn build_hello_packet(seq: u32) -> Vec<u8> {
    let payload = build_pod_struct(&[pod_int(3)]);
    build_pw_message(PW_CORE_ID, PW_CORE_METHOD_HELLO, seq, &payload)
}

pub fn build_get_registry_packet(seq: u32, new_id: u32) -> Vec<u8> {
    let payload = build_pod_struct(&[pod_int(3), pod_int(new_id as i32)]);
    build_pw_message(PW_CORE_ID, PW_CORE_METHOD_GET_REGISTRY, seq, &payload)
}

pub fn build_pong_packet(seq: u32, ping_id: i32, ping_seq: i32) -> Vec<u8> {
    let payload = build_pod_struct(&[pod_int(ping_id), pod_int(ping_seq)]);
    build_pw_message(PW_CORE_ID, PW_CORE_METHOD_PONG, seq, &payload)
}

pub fn parse_pod(buf: &[u8]) -> Option<(PodVal, usize)> {
    if buf.len() < 8 {
        return None;
    }
    let size = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    let ty = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    let body_end = 8usize.checked_add(size)?;
    if buf.len() < body_end {
        return None;
    }
    let total = align8(body_end).min(buf.len());
    let body = &buf[8..body_end];
    let val = match ty {
        SPA_TYPE_NONE => PodVal::None,
        SPA_TYPE_BOOL if body.len() >= 4 => {
            PodVal::Bool(u32::from_le_bytes([body[0], body[1], body[2], body[3]]) != 0)
        }
        SPA_TYPE_INT | SPA_TYPE_ID if body.len() >= 4 => {
            PodVal::Int(i32::from_le_bytes([body[0], body[1], body[2], body[3]]))
        }
        SPA_TYPE_LONG if body.len() >= 8 => PodVal::Long(i64::from_le_bytes([
            body[0], body[1], body[2], body[3], body[4], body[5], body[6], body[7],
        ])),
        SPA_TYPE_STRING => {
            let nul = body.iter().position(|&b| b == 0).unwrap_or(body.len());
            PodVal::String(String::from_utf8_lossy(&body[..nul]).into_owned())
        }
        SPA_TYPE_STRUCT => {
            let mut fields = Vec::new();
            let mut pos = 0usize;
            while pos + 8 <= body.len() {
                let Some((item, step)) = parse_pod(&body[pos..]) else {
                    break;
                };
                fields.push(item);
                pos += step.max(8);
            }
            PodVal::Struct(fields)
        }
        SPA_TYPE_FLOAT | SPA_TYPE_DOUBLE | SPA_TYPE_BYTES | SPA_TYPE_RECTANGLE
        | SPA_TYPE_FRACTION | SPA_TYPE_BITMAP | SPA_TYPE_ARRAY | SPA_TYPE_OBJECT | SPA_TYPE_POD => {
            PodVal::Other
        }
        _ => PodVal::Other,
    };
    Some((val, total))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackedNode {
    media_class: String,
    app_name: String,
    node_name: String,
}

#[derive(Default)]
struct PipewireNodeTracker {
    nodes: HashMap<u32, TrackedNode>,
    playback: HashMap<u32, (u32, bool)>, // registry ID -> (bound client ID, running)
}

impl PipewireNodeTracker {
    fn handle_global(&mut self, pod: &PodVal) -> Option<(u32, i32)> {
        let PodVal::Struct(fields) = pod else {
            return None;
        };
        let [PodVal::Int(id), _, PodVal::String(iface), PodVal::Int(version), ..] =
            fields.as_slice()
        else {
            return None;
        };
        if iface != NODE_INTERFACE {
            return None;
        }
        // Props dict encoded as Struct([Int(n_items), String(k), String(v), ...]) in protocol-native.
        let mut media_class = String::new();
        let mut app_name = String::new();
        let mut node_name = String::new();
        if let Some(PodVal::Struct(props)) = fields.get(4) {
            let mut idx = 1usize;
            while idx + 1 < props.len() {
                if let (PodVal::String(k), PodVal::String(v)) = (&props[idx], &props[idx + 1]) {
                    match k.as_str() {
                        "media.class" => media_class = v.clone(),
                        "application.name" => app_name = v.clone(),
                        "node.name" => node_name = v.clone(),
                        _ => {}
                    }
                }
                idx += 2;
            }
        }
        if media_class.starts_with("Stream/") || media_class == "Audio/Sink" {
            let uid = *id as u32;
            self.nodes.insert(
                uid,
                TrackedNode {
                    media_class,
                    app_name,
                    node_name,
                },
            );
            return Some((uid, *version));
        }
        None
    }

    fn bind_playback(&mut self, global: u32, version: i32, id: u32, seq: u32) -> Option<Vec<u8>> {
        if self.nodes.get(&global)?.media_class != "Stream/Output/Audio"
            || self.playback.contains_key(&global)
        {
            return None;
        }
        self.playback.insert(global, (id, false));
        let pod = build_pod_struct(&[
            pod_int(global as i32),
            pod_string(NODE_INTERFACE),
            pod_int(version.min(3)),
            pod_int(id as i32),
        ]);
        Some(build_pw_message(
            PW_REGISTRY_ID,
            PW_REGISTRY_METHOD_BIND,
            seq,
            &pod,
        ))
    }

    fn handle_remove(&mut self, pod: &PodVal) -> Option<u32> {
        let PodVal::Struct(fields) = pod else {
            return None;
        };
        let Some(PodVal::Int(id)) = fields.first() else {
            return None;
        };
        let id = *id as u32;
        self.nodes.remove(&id);
        self.playback.remove(&id).map(|(bound, _)| bound)
    }

    fn handle_playback_info(&mut self, id: u32, pod: &PodVal) {
        let PodVal::Struct(fields) = pod else { return };
        let [_, _, _, PodVal::Long(mask), _, _, PodVal::Int(state), ..] = fields.as_slice() else {
            return;
        };
        if mask & PW_NODE_CHANGE_MASK_STATE != 0 {
            if let Some((_, active)) = self.playback.values_mut().find(|(bound, _)| *bound == id) {
                *active = *state == PW_NODE_STATE_RUNNING;
            }
        }
    }

    fn playback_active(&self) -> bool {
        self.playback.values().any(|(_, running)| *running)
    }

    fn compute_privacy(&self, hypr_screencast: bool, pulse_mic_apps: &[String]) -> PrivacyState {
        let mut mic: BTreeSet<String> = BTreeSet::new();
        let mut cam: BTreeSet<String> = BTreeSet::new();
        let mut share: BTreeSet<String> = BTreeSet::new();

        for app in pulse_mic_apps {
            if !is_self_app(app) {
                mic.insert(app.clone());
            }
        }

        for node in self
            .nodes
            .values()
            .filter(|node| node.media_class != "Audio/Sink")
        {
            let label = if !node.app_name.is_empty() {
                node.app_name.clone()
            } else if !node.node_name.is_empty() {
                node.node_name.clone()
            } else {
                continue;
            };
            if is_self_app(&label) {
                continue;
            }
            if node.media_class == "Stream/Input/Audio" {
                mic.insert(label);
            } else if node.media_class == "Stream/Input/Video" {
                let lower = format!("{} {}", node.app_name, node.node_name).to_ascii_lowercase();
                if lower.contains("xdg-desktop-portal")
                    || lower.contains("screencast")
                    || lower.contains("screen")
                    || lower.contains("pipewire-screen")
                {
                    share.insert(label);
                } else {
                    cam.insert(label);
                }
            }
        }

        if hypr_screencast && share.is_empty() {
            share.insert("Wayland Screencast".to_string());
        }

        PrivacyState {
            mic_apps: mic.into_iter().collect(),
            camera_apps: cam.into_iter().collect(),
            screenshare_apps: share.into_iter().collect(),
            noscreenshare_active: false,
        }
    }
}

fn is_self_app(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.contains("kaze-shell") || lower.contains("kaze-spectrum")
}

pub fn pipewire_socket_path() -> Option<PathBuf> {
    let rt = env::var("XDG_RUNTIME_DIR").ok()?;
    if rt.is_empty() {
        return None;
    }
    Some(PathBuf::from(rt).join("pipewire-0"))
}

fn recv_with_fd_drain(fd: libc::c_int, buf: &mut [u8]) -> io::Result<usize> {
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr().cast(),
        iov_len: buf.len(),
    };
    let mut cmsg_space = [0usize; 32];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cmsg_space.as_mut_ptr().cast();
    msg.msg_controllen = std::mem::size_of_val(&cmsg_space);

    // SAFETY: valid `msghdr` and non-blocking PipeWire socket FD; drains `SCM_RIGHTS` FDs safely.
    let n = unsafe { libc::recvmsg(fd, &mut msg, libc::MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }

    // Close any transferred FDs immediately so the daemon never leaks PipeWire memfds.
    // SAFETY: walking CMSG headers returned by kernel in `msg`.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let data_ptr = libc::CMSG_DATA(cmsg);
                let header_len = libc::CMSG_LEN(0) as usize;
                let data_len = ((*cmsg).cmsg_len as usize).saturating_sub(header_len);
                let n_fds = data_len / std::mem::size_of::<libc::c_int>();
                for i in 0..n_fds {
                    let mut rfd: libc::c_int = -1;
                    std::ptr::copy_nonoverlapping(
                        data_ptr.add(i * std::mem::size_of::<libc::c_int>()),
                        (&raw mut rfd).cast(),
                        std::mem::size_of::<libc::c_int>(),
                    );
                    if rfd >= 0 {
                        libc::close(rfd);
                    }
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }

    Ok(n as usize)
}

#[derive(Debug, Clone)]
pub enum PrivacyUpdate {
    HyprScreencast(bool),
    PulseMicApps(Vec<String>),
    SocketChanged,
}

#[derive(Default)]
struct Observation {
    tracker: PipewireNodeTracker,
    hypr_screencast: bool,
    pulse_mic_apps: Vec<String>,
    last_privacy: PrivacyState,
    last_playback: bool,
}

impl Observation {
    fn publish(&mut self, tx: &CalloopSender<SystemEvent>) {
        let privacy = self
            .tracker
            .compute_privacy(self.hypr_screencast, &self.pulse_mic_apps);
        if privacy != self.last_privacy {
            self.last_privacy = privacy.clone();
            let _ = tx.send(SystemEvent::PrivacyChanged(privacy));
        }
        let playback = self.tracker.playback_active();
        if playback != self.last_playback {
            self.last_playback = playback;
            let _ = tx.send(SystemEvent::NativePlaybackActive(playback));
        }
    }

    fn update(&mut self, update: PrivacyUpdate, tx: &CalloopSender<SystemEvent>) {
        match update {
            PrivacyUpdate::HyprScreencast(active) => self.hypr_screencast = active,
            PrivacyUpdate::PulseMicApps(apps) => self.pulse_mic_apps = apps,
            PrivacyUpdate::SocketChanged => return,
        }
        self.publish(tx);
    }
}

fn register_pipewire_socket(stream: tokio::net::UnixStream) -> io::Result<AsyncFd<StdUnixStream>> {
    let stream = stream.into_std()?;
    // SAFETY: AsyncFd owns the non-blocking socket, which is never closed or replaced separately.
    Ok(unsafe { AsyncFd::register(stream) }?)
}

async fn send(fd: &AsyncFd<StdUnixStream>, mut bytes: &[u8]) -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(2), async {
        while !bytes.is_empty() {
            if let Ok(n) = fd.writable().await?.try_io(|fd| fd.get_ref().write(bytes)) {
                let n = n?;
                if n == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                bytes = &bytes[n..];
            }
        }
        Ok(())
    })
    .await?
}

async fn observe_pipewire(
    fd: AsyncFd<StdUnixStream>,
    observation: &mut Observation,
    tx: &CalloopSender<SystemEvent>,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<PrivacyUpdate>,
    audio: &tokio::sync::mpsc::UnboundedSender<AudioCmd>,
    mut recovering: bool,
) -> io::Result<()> {
    send(&fd, &build_hello_packet(1)).await?;
    send(&fd, &build_get_registry_packet(2, PW_REGISTRY_ID)).await?;
    let mut seq = 3u32;
    let mut next_id = PW_REGISTRY_ID + 1;
    let mut free_ids = Vec::new();
    let mut received = Vec::with_capacity(16_384);
    let mut tmp = [0u8; 8192];
    loop {
        tokio::select! {
            upd = rx.recv() => {
                let Some(update) = upd else { return Ok(()) };
                if matches!(update, PrivacyUpdate::SocketChanged) {
                    return Err(io::ErrorKind::ConnectionReset.into());
                }
                observation.update(update, tx);
            }
            ready = fd.readable() => {
                let Ok(n) = ready?.try_io(|fd| recv_with_fd_drain(fd.as_raw_fd(), &mut tmp)) else {
                    continue;
                };
                let n = n?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                received.extend_from_slice(&tmp[..n]);
            }
        }

        let mut audio_graph_changed = false;
        while received.len() >= 16 {
            let id = u32::from_le_bytes(received[..4].try_into().expect("object id"));
            let op_size = u32::from_le_bytes(received[4..8].try_into().expect("opcode and size"));
            let end = 16 + (op_size & 0x00ff_ffff) as usize;
            if received.len() < end {
                break;
            }
            let frame = parse_pod(&received[16..end]);
            received.drain(..end);
            let Some((pod, _)) = frame else { continue };
            let opcode = (op_size >> 24) as u8;
            let tracker = &mut observation.tracker;
            let packet = match (id, opcode) {
                (PW_CORE_ID, PW_CORE_EVENT_PING) => match pod {
                    PodVal::Struct(fields) => match fields.as_slice() {
                        [PodVal::Int(id), PodVal::Int(ping_seq), ..] => {
                            Some(build_pong_packet(seq, *id, *ping_seq))
                        }
                        _ => None,
                    },
                    _ => None,
                },
                (PW_CORE_ID, PW_CORE_EVENT_ERROR) => {
                    if let PodVal::Struct(fields) = pod {
                        if matches!(fields.as_slice(), [PodVal::Int(0), _, PodVal::Int(err), ..]
                            if *err == -libc::EPIPE || *err == -libc::ECONNRESET)
                        {
                            return Err(io::ErrorKind::ConnectionReset.into());
                        }
                    }
                    None
                }
                (PW_CORE_ID, PW_CORE_EVENT_REMOVE_ID) => {
                    if let PodVal::Struct(fields) = pod {
                        if let [PodVal::Int(id)] = fields.as_slice() {
                            let id = *id as u32;
                            if (PW_REGISTRY_ID + 1..next_id).contains(&id)
                                && !free_ids.contains(&id)
                            {
                                tracker.playback.retain(|_, (bound, _)| *bound != id);
                                free_ids.push(id);
                            }
                        }
                    }
                    None
                }
                (PW_REGISTRY_ID, PW_REGISTRY_EVENT_GLOBAL) => {
                    audio_graph_changed |= std::mem::take(&mut recovering);
                    tracker.handle_global(&pod).and_then(|(global, version)| {
                        // WirePlumber can publish sinks well after the core registry is back.
                        audio_graph_changed |= tracker.nodes[&global].media_class == "Audio/Sink";
                        let id = free_ids.last().copied().unwrap_or(next_id);
                        let packet = tracker.bind_playback(global, version, id, seq)?;
                        if free_ids.pop().is_none() {
                            next_id += 1;
                        }
                        Some(packet)
                    })
                }
                (PW_REGISTRY_ID, PW_REGISTRY_EVENT_GLOBAL_REMOVE) => {
                    tracker.handle_remove(&pod).map(|bound| {
                        let payload = build_pod_struct(&[pod_int(bound as i32)]);
                        build_pw_message(PW_CORE_ID, PW_CORE_METHOD_DESTROY, seq, &payload)
                    })
                }
                (id, PW_NODE_EVENT_INFO) if id > PW_REGISTRY_ID => {
                    tracker.handle_playback_info(id, &pod);
                    None
                }
                _ => None,
            };
            if let Some(packet) = packet {
                send(&fd, &packet).await?;
                seq = seq.wrapping_add(1);
            }
        }
        if audio_graph_changed {
            // A socket-activated Pulse listener may still be serving the old subscription.
            let _ = audio.send(AudioCmd::SocketChanged { core: true });
        }
        observation.publish(tx);
    }
}

pub async fn run_privacy_task(
    event_tx: CalloopSender<SystemEvent>,
    audio_cmd: tokio::sync::mpsc::UnboundedSender<AudioCmd>,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<PrivacyUpdate>,
) {
    let path = pipewire_socket_path();
    let mut observation = Observation::default();
    let mut retry = Some(Duration::from_millis(250));
    let mut recovering = false;
    loop {
        if let Some(path) = &path {
            let connection = tokio::time::timeout(
                Duration::from_secs(2),
                tokio::net::UnixStream::connect(path),
            )
            .await;
            if let Ok(Ok(stream)) = connection {
                if let Ok(fd) = register_pipewire_socket(stream) {
                    let connected_at = tokio::time::Instant::now();
                    if observe_pipewire(
                        fd,
                        &mut observation,
                        &event_tx,
                        &mut rx,
                        &audio_cmd,
                        recovering,
                    )
                    .await
                    .is_ok()
                    {
                        return;
                    }
                    recovering = true;
                    observation.tracker = PipewireNodeTracker::default();
                    observation.publish(&event_tx);
                    // EOF triggers a bounded retry sequence, even if the socket inode survives.
                    if retry.is_none() || connected_at.elapsed() >= Duration::from_secs(4) {
                        retry = Some(Duration::from_millis(250));
                    }
                }
            }
        }
        let sleep = async {
            match retry.filter(|_| path.is_some()) {
                Some(delay) => tokio::time::sleep(delay).await,
                None => std::future::pending().await,
            }
        };
        let socket_changed = tokio::select! {
            _ = sleep => false,
            changed = async {
                while let Some(update) = rx.recv().await {
                    if matches!(update, PrivacyUpdate::SocketChanged) {
                        return true;
                    }
                    observation.update(update, &event_tx);
                }
                false
            } => {
                if rx.is_closed() { return; }
                changed
            }
        };
        retry = if socket_changed {
            Some(Duration::from_millis(250))
        } else {
            retry.and_then(|delay| {
                let next = delay * 2;
                if recovering {
                    Some(next.min(Duration::from_secs(1)))
                } else {
                    (next <= Duration::from_secs(4)).then_some(next)
                }
            })
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn native_playback_tracks_running_idle_and_removed_nodes() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixStream;

        async fn next_packet(stream: &mut UnixStream) -> (u32, u8, Vec<u8>) {
            let mut header = [0; 16];
            stream.read_exact(&mut header).await.expect("frame header");
            let id = u32::from_le_bytes(header[..4].try_into().expect("object ID"));
            let op_size = u32::from_le_bytes(header[4..8].try_into().expect("opcode and size"));
            let mut body = vec![0; (op_size & 0x00ff_ffff) as usize];
            stream.read_exact(&mut body).await.expect("frame body");
            (id, (op_size >> 24) as u8, body)
        }

        async fn playback(events: &calloop::channel::Channel<SystemEvent>) -> bool {
            loop {
                if let Ok(SystemEvent::NativePlaybackActive(active)) = events.try_recv() {
                    return active;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }

        let (client, mut server) = UnixStream::pair().expect("native socket pair");
        let fd = register_pipewire_socket(client).expect("socket readiness");
        let (tx, events) = calloop::channel::channel();
        let (_updates, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (audio, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let watcher = tokio::spawn(async move {
            observe_pipewire(fd, &mut Observation::default(), &tx, &mut rx, &audio, true).await
        });
        tokio::time::timeout(Duration::from_secs(3), async {
            assert_eq!(next_packet(&mut server).await.1, PW_CORE_METHOD_HELLO);
            assert_eq!(
                next_packet(&mut server).await.1,
                PW_CORE_METHOD_GET_REGISTRY
            );
            let props = build_pod_struct(&[
                pod_int(1),
                pod_string("media.class"),
                pod_string("Stream/Output/Audio"),
            ]);
            let global = build_pod_struct(&[
                pod_int(42),
                pod_int(0),
                pod_string(NODE_INTERFACE),
                pod_int(3),
                props,
            ]);
            server
                .write_all(&build_pw_message(
                    PW_REGISTRY_ID,
                    PW_REGISTRY_EVENT_GLOBAL,
                    0,
                    &global,
                ))
                .await
                .expect("native playback node");
            let (obj, op, body) = next_packet(&mut server).await;
            assert!(matches!(
                commands.recv().await,
                Some(AudioCmd::SocketChanged { core: true })
            ));
            assert_eq!((obj, op), (PW_REGISTRY_ID, PW_REGISTRY_METHOD_BIND));
            assert_eq!(
                parse_pod(&body).map(|(pod, _)| pod),
                Some(PodVal::Struct(vec![
                    PodVal::Int(42),
                    PodVal::String(NODE_INTERFACE.into()),
                    PodVal::Int(3),
                    PodVal::Int(3)
                ]))
            );
            assert!(events.try_recv().is_err()); // Existence of a node is not activity.

            let sink = build_pod_struct(&[
                pod_int(55),
                pod_int(0),
                pod_string(NODE_INTERFACE),
                pod_int(3),
                build_pod_struct(&[
                    pod_int(1),
                    pod_string("media.class"),
                    pod_string("Audio/Sink"),
                ]),
            ]);
            server
                .write_all(&build_pw_message(
                    PW_REGISTRY_ID,
                    PW_REGISTRY_EVENT_GLOBAL,
                    0,
                    &sink,
                ))
                .await
                .expect("WirePlumber publishes a sink after core recovery");
            assert!(matches!(
                commands.recv().await,
                Some(AudioCmd::SocketChanged { core: true })
            ));

            let mut mask = Vec::new();
            mask.extend_from_slice(&8u32.to_le_bytes());
            mask.extend_from_slice(&SPA_TYPE_LONG.to_le_bytes());
            mask.extend_from_slice(&PW_NODE_CHANGE_MASK_STATE.to_le_bytes());
            for (state, expected) in [
                (PW_NODE_STATE_RUNNING, true),
                (2, false),
                (PW_NODE_STATE_RUNNING, true),
            ] {
                let info = build_pod_struct(&[
                    pod_int(42),
                    pod_int(0),
                    pod_int(2),
                    mask.clone(),
                    pod_int(0),
                    pod_int(2),
                    pod_int(state),
                ]);
                server
                    .write_all(&build_pw_message(3, PW_NODE_EVENT_INFO, 0, &info))
                    .await
                    .expect("node state");
                assert_eq!(playback(&events).await, expected);
            }
            let remove = build_pod_struct(&[pod_int(42)]);
            server
                .write_all(&build_pw_message(
                    PW_REGISTRY_ID,
                    PW_REGISTRY_EVENT_GLOBAL_REMOVE,
                    0,
                    &remove,
                ))
                .await
                .expect("node removed");
            assert_eq!(next_packet(&mut server).await.1, PW_CORE_METHOD_DESTROY);
            assert!(!playback(&events).await);
        })
        .await
        .expect("native playback transitions");
        let core_error = build_pod_struct(&[
            pod_int(0),
            pod_int(0),
            pod_int(-libc::EPIPE),
            pod_string("connection lost"),
        ]);
        server
            .write_all(&build_pw_message(
                PW_CORE_ID,
                PW_CORE_EVENT_ERROR,
                0,
                &core_error,
            ))
            .await
            .expect("native disconnect while socket stays open");
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), watcher)
                .await
                .expect("observer detected core error")
                .expect("observer exits")
                .expect_err("disconnected")
                .kind(),
            io::ErrorKind::ConnectionReset
        );
    }

    #[test]
    fn parses_pipewire_global_node_and_excludes_kaze_shell() {
        let props = build_pod_struct(&[
            pod_int(3),
            pod_string("media.class"),
            pod_string("Stream/Input/Audio"),
            pod_string("application.name"),
            pod_string("obs-studio"),
            pod_string("node.name"),
            pod_string("obs-mic"),
        ]);
        let global = build_pod_struct(&[
            pod_int(42),
            pod_int(0),
            pod_string("PipeWire:Interface:Node"),
            pod_int(3),
            props,
        ]);
        let (pod, _) = parse_pod(&global).expect("parse pod");
        let mut tracker = PipewireNodeTracker::default();
        assert_eq!(tracker.handle_global(&pod), Some((42, 3)));
        assert!(tracker.bind_playback(42, 3, 3, 3).is_none());

        // Ensure `kaze-shell` monitor/capture streams are excluded from privacy alerts.
        let self_props = build_pod_struct(&[
            pod_int(2),
            pod_string("media.class"),
            pod_string("Stream/Input/Audio"),
            pod_string("application.name"),
            pod_string("kaze-shell"),
        ]);
        let self_global = build_pod_struct(&[
            pod_int(43),
            pod_int(0),
            pod_string("PipeWire:Interface:Node"),
            pod_int(3),
            self_props,
        ]);
        let (self_pod, _) = parse_pod(&self_global).expect("parse self pod");
        tracker.handle_global(&self_pod);

        let st = tracker.compute_privacy(false, &[]);
        assert_eq!(st.mic_apps, vec!["obs-studio".to_string()]);
    }
}
