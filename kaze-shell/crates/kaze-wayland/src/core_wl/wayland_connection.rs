use std::any::{Any, TypeId};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use kaze_core::core::process_fds::describe_open_file_descriptors;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use wayland_client::protocol::{
    wl_compositor::WlCompositor, wl_output::WlOutput, wl_seat::WlSeat, wl_shm::WlShm,
    wl_subcompositor::WlSubcompositor,
};
use wayland_client::{Connection, Proxy};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;

use crate::core_wl::output_scale::{
    detect_scale_from_dimensions, logical_to_physical_ceil, resolve_configured_scale_numerator,
    SCALE_NUMERATOR_BASE,
};
use crate::core_wl::wayland_extension::{AdvertisedGlobal, WaylandExtension};
use crate::core_wl::wayland_seat::{InputSource, LockKeysState, PointerEvent, WaylandSeat};

mod live;
use live::Wire;
pub use live::{LiveGlobals, RoleEvent, SurfaceEvent, TextInputEvent};

pub const COMPOSITOR_VERSION: u32 = 4;
pub const SEAT_VERSION: u32 = 8;
pub const SHM_VERSION: u32 = 1;
pub const SUBCOMPOSITOR_VERSION: u32 = 1;
pub const XDG_OUTPUT_MANAGER_VERSION: u32 = 3;
pub const XDG_WM_BASE_VERSION: u32 = 6;
pub const CURSOR_SHAPE_MANAGER_VERSION: u32 = 1;
pub const XDG_ACTIVATION_VERSION: u32 = 1;
pub const FRACTIONAL_SCALE_MANAGER_VERSION: u32 = 1;
pub const VIEWPORTER_VERSION: u32 = 1;
pub const OUTPUT_VERSION: u32 = 4;
pub const TEXT_INPUT_MANAGER_VERSION: u32 = 2;
pub const WL_OUTPUT_MODE_CURRENT: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SurfaceId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OutputId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SeatId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct XdgOutputId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectionPurpose {
    #[default]
    Primary,
    Sibling,
}

#[derive(Debug, Error)]
pub enum WaylandError {
    #[error("sibling Wayland connections require a bounded primary connection")]
    SiblingRequiresBoundedConnect,
    #[error("bounded connection is only available for sibling connections")]
    BoundedConnectRequiresSibling,
    #[error("primary Wayland connection is unavailable")]
    PrimaryUnavailable,
    #[error("failed to connect to Wayland display: {0}")]
    ConnectFailed(String),
    #[error("Wayland connection timed out: {0}")]
    TimedOut(String),
    #[error("Wayland poll failed: {0}")]
    PollFailed(String),
    #[error("Wayland dispatch failed: {0}")]
    DispatchFailed(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaylandOutput {
    pub id: OutputId,
    pub name: u32,
    pub interface_name: String,
    pub connector_name: String,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial_number: String,
    pub physical_width_mm: i32,
    pub physical_height_mm: i32,
    pub version: u32,
    pub scale: i32,
    pub width: i32,
    pub height: i32,
    pub logical_width: i32,
    pub logical_height: i32,
    pub logical_x: i32,
    pub logical_y: i32,
    pub transform: i32,
    pub head_transform: Option<i32>,
    pub xdg_output_id: Option<XdgOutputId>,
    pub done: bool,
    pub head_scale_factor: f64,
    pub configured_scale_numerator: i32,
}

impl WaylandOutput {
    pub fn new(id: OutputId, name: u32, version: u32) -> Self {
        Self {
            id,
            name,
            interface_name: WlOutput::interface().name.to_owned(),
            connector_name: String::new(),
            description: String::new(),
            make: String::new(),
            model: String::new(),
            serial_number: String::new(),
            physical_width_mm: 0,
            physical_height_mm: 0,
            version,
            scale: 1,
            width: 0,
            height: 0,
            logical_width: 0,
            logical_height: 0,
            logical_x: 0,
            logical_y: 0,
            transform: 0,
            head_transform: None,
            xdg_output_id: None,
            done: false,
            head_scale_factor: 0.0,
            configured_scale_numerator: SCALE_NUMERATOR_BASE,
        }
    }

    pub fn configured_scale(&self) -> f32 {
        self.configured_scale_numerator as f32 / SCALE_NUMERATOR_BASE as f32
    }

    pub fn effective_transform(&self) -> i32 {
        self.head_transform.unwrap_or(self.transform)
    }

    pub fn effective_logical_width(&self) -> i32 {
        if self.logical_width > 0 {
            return self.logical_width;
        }
        if self.width <= 0 || self.scale <= 0 {
            return 0;
        }
        (self.width / self.scale).max(1)
    }

    pub fn effective_logical_height(&self) -> i32 {
        if self.logical_height > 0 {
            return self.logical_height;
        }
        if self.height <= 0 || self.scale <= 0 {
            return 0;
        }
        (self.height / self.scale).max(1)
    }

    pub fn to_pixels(&self, logical: f32) -> i32 {
        logical_to_physical_ceil(logical, self.configured_scale_numerator)
    }

    pub fn effective_pixel_width(&self) -> i32 {
        self.to_pixels(self.effective_logical_width() as f32)
    }

    pub fn effective_pixel_height(&self) -> i32 {
        self.to_pixels(self.effective_logical_height() as f32)
    }

    pub fn has_usable_geometry(&self) -> bool {
        self.effective_logical_width() > 0 && self.effective_logical_height() > 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WaylandOutputMetadata {
    pub connector_name: String,
    pub make: String,
    pub model: String,
    pub serial_number: String,
    pub scale_factor: f64,
    pub transform: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivationRequest {
    pub token: String,
    pub surface: SurfaceId,
    pub serial: u32,
    pub seat: Option<SeatId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchStatus {
    Completed,
    TimedOut,
    PollFailed,
    ConnectionFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchResult {
    pub status: DispatchStatus,
    pub failed_role: Option<String>,
    pub error: String,
}

impl DispatchResult {
    pub fn completed() -> Self {
        Self {
            status: DispatchStatus::Completed,
            failed_role: None,
            error: String::new(),
        }
    }
}

pub struct DispatchTarget<'a> {
    pub connection: &'a Connection,
    pub role: &'a str,
}

fn unique_dispatch_targets<'a>(
    targets: &'a [DispatchTarget<'a>],
) -> Vec<(RawFd, &'a DispatchTarget<'a>)> {
    let mut seen = HashSet::new();
    let mut unique: Vec<_> = targets
        .iter()
        .map(|target| (target.connection.as_fd().as_raw_fd(), target))
        .filter(|(fd, _)| seen.insert(*fd))
        .collect();
    unique.sort_by_key(|(fd, _)| *fd);
    unique
}

pub fn dispatch_until(
    targets: &[DispatchTarget<'_>],
    deadline: Instant,
    mut completed: impl FnMut() -> bool,
) -> DispatchResult {
    if targets.is_empty() {
        return if completed() {
            DispatchResult::completed()
        } else {
            DispatchResult {
                status: DispatchStatus::PollFailed,
                failed_role: None,
                error: "no Wayland connections available for event dispatch".to_owned(),
            }
        };
    }

    let unique_targets = unique_dispatch_targets(targets);
    'wait: loop {
        if completed() {
            return DispatchResult::completed();
        }
        if Instant::now() >= deadline {
            break;
        }
        let mut guards = Vec::with_capacity(unique_targets.len());
        let mut poll_fds = Vec::with_capacity(unique_targets.len());

        for &(fd, target) in &unique_targets {
            let mut events = libc::POLLIN;
            if let Err(err) = target.connection.flush() {
                let raw = match &err {
                    wayland_client::backend::WaylandError::Io(io_err) => io_err.raw_os_error(),
                    wayland_client::backend::WaylandError::Protocol(_) => Some(libc::EPROTO),
                };
                if raw == Some(libc::EAGAIN) {
                    events |= libc::POLLOUT;
                } else if raw != Some(libc::EPIPE) {
                    return DispatchResult {
                        status: DispatchStatus::ConnectionFailed,
                        failed_role: Some(target.role.to_owned()),
                        error: format!("Wayland flush failed on {}: {err}", target.role),
                    };
                }
            }
            let Some(guard) = target.connection.prepare_read() else {
                drop(guards);
                for target in targets {
                    if let Err(err) = target.connection.backend().dispatch_inner_queue() {
                        return DispatchResult {
                            status: DispatchStatus::ConnectionFailed,
                            failed_role: Some(target.role.to_owned()),
                            error: format!("Wayland dispatch failed on {}: {err}", target.role),
                        };
                    }
                }
                continue 'wait;
            };
            guards.push(guard);
            poll_fds.push(libc::pollfd {
                fd,
                events,
                revents: 0,
            });
        }

        let ready = loop {
            let now = Instant::now();
            if now >= deadline {
                break 0;
            }
            let remaining_ms = deadline
                .saturating_duration_since(now)
                .as_millis()
                .clamp(1, i32::MAX as u128) as i32;
            let rc = unsafe {
                libc::poll(
                    poll_fds.as_mut_ptr(),
                    poll_fds.len() as libc::nfds_t,
                    remaining_ms,
                )
            };
            if rc >= 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                break rc;
            }
        };

        if ready == 0 {
            break;
        }
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            drop(guards);
            return DispatchResult {
                status: DispatchStatus::PollFailed,
                failed_role: None,
                error: format!("Wayland poll failed: {err}"),
            };
        }

        let mut read_indices = Vec::new();
        for (idx, guard) in guards.into_iter().enumerate() {
            let role = unique_targets[idx].1.role;
            let revents = poll_fds[idx].revents;
            if (revents & libc::POLLIN) != 0 {
                if let Err(err) = guard.read_without_dispatch() {
                    return DispatchResult {
                        status: DispatchStatus::ConnectionFailed,
                        failed_role: Some(role.to_owned()),
                        error: format!("Wayland read failed on {role}: {err}"),
                    };
                }
                read_indices.push(idx);
            }
            if (revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                return DispatchResult {
                    status: DispatchStatus::ConnectionFailed,
                    failed_role: Some(role.to_owned()),
                    error: format!("Wayland connection failed during event wait on {role}"),
                };
            }
        }
        for idx in read_indices {
            let target = unique_targets[idx].1;
            if let Err(err) = target.connection.backend().dispatch_inner_queue() {
                return DispatchResult {
                    status: DispatchStatus::ConnectionFailed,
                    failed_role: Some(target.role.to_owned()),
                    error: format!("Wayland dispatch failed on {}: {err}", target.role),
                };
            }
        }
    }

    DispatchResult {
        status: DispatchStatus::TimedOut,
        failed_role: None,
        error: "Wayland event wait timed out".to_owned(),
    }
}

fn validate_wayland_peer(
    peer: &libc::sockaddr_un,
    peer_len: libc::socklen_t,
) -> Result<(), WaylandError> {
    if (peer_len as usize) > std::mem::size_of_val(peer) {
        return Err(WaylandError::ConnectFailed(
            "truncated Wayland peer address".to_owned(),
        ));
    }
    let path_offset = std::mem::offset_of!(libc::sockaddr_un, sun_path) as libc::socklen_t;
    if i32::from(peer.sun_family) != libc::AF_UNIX || peer_len <= path_offset {
        return Err(WaylandError::ConnectFailed(
            "primary Wayland connection has no reconnectable endpoint".to_owned(),
        ));
    }
    Ok(())
}

pub fn connect_sibling_socket(
    primary_fd: RawFd,
    deadline: Instant,
) -> Result<UnixStream, WaylandError> {
    let mut peer: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    let mut peer_len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    let rc = unsafe {
        libc::getpeername(
            primary_fd,
            (&mut peer as *mut libc::sockaddr_un).cast::<libc::sockaddr>(),
            &mut peer_len,
        )
    };
    if rc < 0 {
        return Err(WaylandError::ConnectFailed(format!(
            "failed to identify the primary Wayland endpoint: {}",
            std::io::Error::last_os_error()
        )));
    }
    validate_wayland_peer(&peer, peer_len)?;

    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(WaylandError::ConnectFailed(format!(
            "failed to create a Wayland sibling socket: {}",
            std::io::Error::last_os_error()
        )));
    }
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };

    let mut pending = false;
    loop {
        let rc = unsafe {
            libc::connect(
                owned.as_raw_fd(),
                (&peer as *const libc::sockaddr_un).cast::<libc::sockaddr>(),
                peer_len,
            )
        };
        if rc == 0 {
            break;
        }
        let err = std::io::Error::last_os_error();
        match err.raw_os_error() {
            Some(libc::EISCONN) => break,
            Some(libc::EINPROGRESS | libc::EINTR | libc::EALREADY) => {
                pending = true;
                break;
            }
            Some(libc::EAGAIN) => {
                let now = Instant::now();
                if now >= deadline {
                    return Err(WaylandError::TimedOut(
                        "Wayland sibling socket connection timed out".to_owned(),
                    ));
                }
                let remaining = deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(1, 10) as i32;
                let wait_rc = unsafe { libc::poll(std::ptr::null_mut(), 0, remaining) };
                if wait_rc < 0
                    && std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR)
                {
                    return Err(WaylandError::PollFailed(
                        std::io::Error::last_os_error().to_string(),
                    ));
                }
            }
            _ => {
                return Err(WaylandError::ConnectFailed(format!(
                    "failed to connect sibling socket: {err}"
                )));
            }
        }
    }

    if pending {
        let mut pfd = libc::pollfd {
            fd: owned.as_raw_fd(),
            events: libc::POLLOUT,
            revents: 0,
        };
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(WaylandError::TimedOut(
                    "Wayland sibling socket connection timed out".to_owned(),
                ));
            }
            let timeout = deadline
                .saturating_duration_since(now)
                .as_millis()
                .clamp(1, i32::MAX as u128) as i32;
            let ready = unsafe { libc::poll(&mut pfd, 1, timeout) };
            if ready > 0 {
                break;
            }
            if ready == 0 {
                return Err(WaylandError::TimedOut(
                    "Wayland sibling socket connection timed out".to_owned(),
                ));
            }
            if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                return Err(WaylandError::PollFailed(
                    std::io::Error::last_os_error().to_string(),
                ));
            }
        }

        let mut so_err: libc::c_int = 0;
        let mut so_len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        let opt_rc = unsafe {
            libc::getsockopt(
                owned.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                (&mut so_err as *mut libc::c_int).cast::<libc::c_void>(),
                &mut so_len,
            )
        };
        if opt_rc < 0 {
            return Err(WaylandError::ConnectFailed(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        if so_err != 0 {
            return Err(WaylandError::ConnectFailed(
                std::io::Error::from_raw_os_error(so_err).to_string(),
            ));
        }
    }

    Ok(UnixStream::from(owned))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreGlobals {
    pub compositor: Option<u32>,
    pub seat: Option<u32>,
    pub shm: Option<u32>,
    pub subcompositor: Option<u32>,
    pub xdg_output_manager: Option<u32>,
    pub xdg_wm_base: Option<u32>,
    pub cursor_shape_manager: Option<u32>,
    pub xdg_activation: Option<u32>,
    pub fractional_scale_manager: Option<u32>,
    pub viewporter: Option<u32>,
    pub text_input_manager: Option<u32>,
}

pub type ChangeCallback = Box<dyn FnMut()>;
pub type OutputLifecycleCallback = Box<dyn FnMut(OutputId)>;
pub type OutputMetadataSource = Box<dyn Fn() -> Vec<WaylandOutputMetadata>>;

trait StoredExtension: WaylandExtension {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: WaylandExtension + 'static> StoredExtension for T {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub struct WaylandConnection {
    purpose: ConnectionPurpose,
    live_connection: Option<Connection>,
    flush_pending: Cell<bool>,
    wire: Wire,
    queue: Option<wayland_client::EventQueue<Self>>,
    connected: bool,
    globals: CoreGlobals,
    next_id: u64,
    outputs: Vec<WaylandOutput>,
    output_change_callback: Option<ChangeCallback>,
    output_revision: u64,
    output_added_callback: Option<OutputLifecycleCallback>,
    output_removed_callback: Option<OutputLifecycleCallback>,
    output_metadata_source: Option<OutputMetadataSource>,
    surface_output_map: HashMap<SurfaceId, OutputId>,
    surface_outputs: HashMap<SurfaceId, Vec<OutputId>>,
    last_pointer_output: Option<OutputId>,
    last_pointer_output_at: Option<Instant>,
    seat: WaylandSeat,
    advertised_globals: Vec<AdvertisedGlobal>,
    extensions: Vec<(TypeId, Box<dyn StoredExtension>)>,
    activation_requests: Vec<ActivationRequest>,
    next_activation_token: u64,
    popup_grab_host_active: bool,
}

impl Default for WaylandConnection {
    fn default() -> Self {
        Self::new(ConnectionPurpose::Primary)
    }
}

impl WaylandConnection {
    pub fn new(purpose: ConnectionPurpose) -> Self {
        Self {
            purpose,
            live_connection: None,
            flush_pending: Cell::new(false),
            wire: Wire::default(),
            queue: None,
            connected: false,
            globals: CoreGlobals::default(),
            next_id: 1,
            outputs: Vec::new(),
            output_change_callback: None,
            output_revision: 0,
            output_added_callback: None,
            output_removed_callback: None,
            output_metadata_source: None,
            surface_output_map: HashMap::new(),
            surface_outputs: HashMap::new(),
            last_pointer_output: None,
            last_pointer_output_at: None,
            seat: WaylandSeat::new(),
            advertised_globals: Vec::new(),
            extensions: Vec::new(),
            activation_requests: Vec::new(),
            next_activation_token: 1,
            popup_grab_host_active: false,
        }
    }

    pub fn connect(&mut self) -> Result<(), WaylandError> {
        if self.connected {
            return Ok(());
        }
        if self.purpose != ConnectionPurpose::Primary {
            return Err(WaylandError::SiblingRequiresBoundedConnect);
        }
        let conn = Connection::connect_to_env()
            .map_err(|err| WaylandError::ConnectFailed(err.to_string()))?;
        self.install_connection(conn);
        Ok(())
    }

    pub fn connect_until(
        &mut self,
        deadline: Instant,
        event_connection: Option<&WaylandConnection>,
    ) -> Result<(), WaylandError> {
        if self.connected {
            return Ok(());
        }
        if self.purpose != ConnectionPurpose::Sibling {
            return Err(WaylandError::BoundedConnectRequiresSibling);
        }
        let Some(primary) = event_connection else {
            return Err(WaylandError::PrimaryUnavailable);
        };
        let Some(primary_conn) = &primary.live_connection else {
            return Err(WaylandError::PrimaryUnavailable);
        };
        let stream = connect_sibling_socket(primary_conn.as_fd().as_raw_fd(), deadline)?;
        let conn = Connection::from_socket(stream)
            .map_err(|err| WaylandError::ConnectFailed(err.to_string()))?;
        self.install_connection(conn);
        Ok(())
    }

    pub fn mark_connected_for_testing(&mut self) {
        self.connected = true;
    }

    pub fn allocate_surface_id(&mut self) -> SurfaceId {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        SurfaceId(id)
    }

    pub fn allocate_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    pub fn purpose(&self) -> ConnectionPurpose {
        self.purpose
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn live_connection(&self) -> Option<&Connection> {
        self.live_connection.as_ref()
    }

    pub fn needs_flush(&self) -> bool {
        self.flush_pending.get()
    }

    pub fn flush_nonblocking(&self) -> Result<(), String> {
        let Some(conn) = self.live_connection.as_ref() else {
            return Ok(());
        };
        let pending = match conn.flush() {
            Ok(()) => false,
            Err(wayland_client::backend::WaylandError::Io(io_err))
                if matches!(
                    io_err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) =>
            {
                true
            }
            Err(error) => return Err(error.to_string()),
        };
        self.flush_pending.set(pending);
        Ok(())
    }

    pub fn read_events_nonblocking(&self) -> Result<(), String> {
        let Some(conn) = self.live_connection.as_ref() else {
            return Ok(());
        };
        if let Some(guard) = conn.prepare_read() {
            match guard.read() {
                Ok(_) => Ok(()),
                Err(wayland_client::backend::WaylandError::Io(io_err))
                    if matches!(
                        io_err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    Ok(())
                }
                Err(error) => Err(error.to_string()),
            }
        } else {
            Ok(())
        }
    }

    pub fn poll_fd(&self) -> Option<RawFd> {
        self.live_connection
            .as_ref()
            .map(|conn| conn.as_fd().as_raw_fd())
    }

    pub fn globals(&self) -> &CoreGlobals {
        &self.globals
    }

    pub fn has_compositor(&self) -> bool {
        self.globals.compositor.is_some()
    }

    pub fn has_shm(&self) -> bool {
        self.globals.shm.is_some()
    }

    pub fn has_subcompositor(&self) -> bool {
        self.globals.subcompositor.is_some()
    }

    pub fn has_xdg_output_manager(&self) -> bool {
        self.globals.xdg_output_manager.is_some()
    }

    pub fn has_xdg_shell(&self) -> bool {
        self.globals.xdg_wm_base.is_some()
    }

    pub fn has_xdg_activation(&self) -> bool {
        self.globals.xdg_activation.is_some()
    }

    pub fn has_fractional_scale(&self) -> bool {
        self.globals.fractional_scale_manager.is_some() && self.globals.viewporter.is_some()
    }

    pub fn has_viewporter(&self) -> bool {
        self.globals.viewporter.is_some()
    }

    pub fn has_cursor_shape_manager(&self) -> bool {
        self.globals.cursor_shape_manager.is_some()
    }

    pub fn has_text_input_manager(&self) -> bool {
        self.globals.text_input_manager.is_some()
    }

    pub fn seat_id(&self) -> Option<SeatId> {
        self.seat.seat_id()
    }

    pub fn seat(&self) -> &WaylandSeat {
        &self.seat
    }

    pub fn seat_mut(&mut self) -> &mut WaylandSeat {
        &mut self.seat
    }

    pub fn set_popup_grab_host_active(&mut self, active: bool) {
        self.popup_grab_host_active = active;
    }

    pub fn has_popup_grab_host(&self) -> bool {
        self.popup_grab_host_active
    }

    pub fn set_output_change_callback(&mut self, callback: Option<ChangeCallback>) {
        self.output_change_callback = callback;
    }

    pub fn set_output_lifecycle_callbacks(
        &mut self,
        added: Option<OutputLifecycleCallback>,
        removed: Option<OutputLifecycleCallback>,
    ) {
        self.output_added_callback = added;
        self.output_removed_callback = removed;
    }

    pub fn set_output_metadata_source(&mut self, source: Option<OutputMetadataSource>) {
        self.output_metadata_source = source;
    }

    pub fn register_extension<T: WaylandExtension + 'static>(&mut self, mut ext: T) -> &mut T {
        let key = TypeId::of::<T>();
        if let Some(pos) = self.extensions.iter().position(|(t, _)| *t == key) {
            return self.extensions[pos]
                .1
                .as_any_mut()
                .downcast_mut::<T>()
                .expect("extension type matches TypeId");
        }
        let snapshot = self.advertised_globals.clone();
        for g in &snapshot {
            ext.on_global(g.name, &g.interface, g.version);
        }
        self.extensions.push((key, Box::new(ext)));
        let last = self.extensions.len() - 1;
        self.extensions[last]
            .1
            .as_any_mut()
            .downcast_mut::<T>()
            .expect("inserted extension type matches TypeId")
    }

    pub fn extension<T: WaylandExtension + Default + 'static>(&mut self) -> &mut T {
        let key = TypeId::of::<T>();
        if let Some(pos) = self.extensions.iter().position(|(t, _)| *t == key) {
            return self.extensions[pos]
                .1
                .as_any_mut()
                .downcast_mut::<T>()
                .expect("extension type matches TypeId");
        }
        self.register_extension(T::default())
    }

    pub fn get_extension<T: WaylandExtension + 'static>(&self) -> Option<&T> {
        let key = TypeId::of::<T>();
        self.extensions
            .iter()
            .find(|(t, _)| *t == key)
            .and_then(|(_, ext)| ext.as_any().downcast_ref::<T>())
    }

    pub fn get_extension_mut<T: WaylandExtension + 'static>(&mut self) -> Option<&mut T> {
        let key = TypeId::of::<T>();
        self.extensions
            .iter_mut()
            .find(|(t, _)| *t == key)
            .and_then(|(_, ext)| ext.as_any_mut().downcast_mut::<T>())
    }

    pub fn advertised_globals(&self) -> &[AdvertisedGlobal] {
        &self.advertised_globals
    }

    pub fn handle_global(&mut self, name: u32, interface: &str, version: u32) {
        self.advertised_globals.push(AdvertisedGlobal {
            name,
            interface: interface.to_owned(),
            version,
        });
        self.bind_global(name, interface, version);
        for (_, extension) in &mut self.extensions {
            extension.on_global(name, interface, version);
        }
    }

    pub fn handle_global_remove(&mut self, name: u32) {
        self.advertised_globals.retain(|g| g.name != name);
        for (_, extension) in &mut self.extensions {
            extension.on_global_remove(name);
        }

        if let Some(pos) = self.outputs.iter().position(|o| o.name == name) {
            let output = self.outputs.remove(pos);
            let affected: Vec<_> = self
                .surface_output_map
                .iter()
                .filter_map(|(&surface, &id)| (id == output.id).then_some(surface))
                .collect();
            for surface in affected {
                self.notify_surface_output_leave(surface, output.id);
            }
            self.surface_outputs.retain(|_, outputs| {
                outputs.retain(|id| *id != output.id);
                !outputs.is_empty()
            });
            if self.last_pointer_output == Some(output.id) {
                self.last_pointer_output = None;
                self.last_pointer_output_at = None;
            }
            let mut removed_cb = self.output_removed_callback.take();
            if let Some(cb) = &mut removed_cb {
                cb(output.id);
            }
            if self.output_removed_callback.is_none() {
                self.output_removed_callback = removed_cb;
            }
            self.notify_output_changed();
        }
    }

    fn bind_global(&mut self, name: u32, interface: &str, version: u32) {
        let shm_name = WlShm::interface().name;
        let output_name = WlOutput::interface().name;

        if self.purpose == ConnectionPurpose::Sibling
            && interface != shm_name
            && interface != output_name
        {
            return;
        }

        if interface == WlCompositor::interface().name {
            self.globals.compositor = Some(version.min(COMPOSITOR_VERSION));
            return;
        }
        if interface == WlSeat::interface().name {
            let bound = version.min(SEAT_VERSION);
            self.globals.seat = Some(bound);
            self.seat.bind(SeatId(u64::from(name)));
            return;
        }
        if interface == shm_name {
            self.globals.shm = Some(version.min(SHM_VERSION));
            return;
        }
        if interface == WlSubcompositor::interface().name {
            self.globals.subcompositor = Some(version.min(SUBCOMPOSITOR_VERSION));
            return;
        }
        if interface == ZxdgOutputManagerV1::interface().name {
            self.globals.xdg_output_manager = Some(version.min(XDG_OUTPUT_MANAGER_VERSION));
            return;
        }
        if interface == XdgWmBase::interface().name {
            self.globals.xdg_wm_base = Some(version.min(XDG_WM_BASE_VERSION));
            return;
        }
        if interface == WpCursorShapeManagerV1::interface().name {
            self.globals.cursor_shape_manager = Some(version.min(CURSOR_SHAPE_MANAGER_VERSION));
            self.seat.set_cursor_shape_manager(true);
            return;
        }
        if interface == XdgActivationV1::interface().name {
            self.globals.xdg_activation = Some(version.min(XDG_ACTIVATION_VERSION));
            return;
        }
        if interface == WpFractionalScaleManagerV1::interface().name {
            self.globals.fractional_scale_manager =
                Some(version.min(FRACTIONAL_SCALE_MANAGER_VERSION));
            return;
        }
        if interface == WpViewporter::interface().name {
            self.globals.viewporter = Some(version.min(VIEWPORTER_VERSION));
            return;
        }
        if interface == ZwpTextInputManagerV3::interface().name {
            self.globals.text_input_manager = Some(version.min(TEXT_INPUT_MANAGER_VERSION));
            return;
        }
        if interface == output_name {
            let bound = version.min(OUTPUT_VERSION);
            let output_id = OutputId(self.allocate_id());
            let mut out = WaylandOutput::new(output_id, name, bound);
            if self.globals.xdg_output_manager.is_some() {
                out.xdg_output_id = Some(XdgOutputId(self.allocate_id()));
            }
            self.outputs.push(out);
            let mut added_cb = self.output_added_callback.take();
            if let Some(cb) = &mut added_cb {
                cb(output_id);
            }
            if self.output_added_callback.is_none() {
                self.output_added_callback = added_cb;
            }
        }
    }

    pub fn outputs(&self) -> &[WaylandOutput] {
        &self.outputs
    }

    pub fn find_output(&self, id: OutputId) -> Option<&WaylandOutput> {
        self.outputs.iter().find(|o| o.id == id)
    }

    pub fn find_output_mut(&mut self, id: OutputId) -> Option<&mut WaylandOutput> {
        self.outputs.iter_mut().find(|o| o.id == id)
    }

    pub fn find_output_by_xdg(&self, xdg_id: XdgOutputId) -> Option<&WaylandOutput> {
        self.outputs
            .iter()
            .find(|o| o.xdg_output_id == Some(xdg_id))
    }

    pub fn find_output_by_xdg_mut(&mut self, xdg_id: XdgOutputId) -> Option<&mut WaylandOutput> {
        self.outputs
            .iter_mut()
            .find(|o| o.xdg_output_id == Some(xdg_id))
    }

    pub fn handle_output_geometry(&mut self, output_id: OutputId, transform: i32) {
        if let Some(out) = self.find_output_mut(output_id) {
            out.transform = transform;
        }
    }

    pub fn handle_output_physical_size(
        &mut self,
        output_id: OutputId,
        physical_width_mm: i32,
        physical_height_mm: i32,
    ) {
        if let Some(out) = self.find_output_mut(output_id) {
            out.physical_width_mm = physical_width_mm;
            out.physical_height_mm = physical_height_mm;
        }
    }

    pub fn handle_output_mode(&mut self, output_id: OutputId, flags: u32, width: i32, height: i32) {
        if (flags & WL_OUTPUT_MODE_CURRENT) == 0 {
            return;
        }
        if let Some(out) = self.find_output_mut(output_id) {
            out.width = width;
            out.height = height;
            Self::recompute_configured_scale(out);
        }
    }

    pub fn handle_output_scale(&mut self, output_id: OutputId, factor: i32) {
        if let Some(out) = self.find_output_mut(output_id) {
            out.scale = factor;
            Self::recompute_configured_scale(out);
        }
    }

    pub fn handle_output_name(&mut self, output_id: OutputId, connector_name: &str) {
        let already_same = self
            .find_output(output_id)
            .is_some_and(|o| o.connector_name == connector_name);
        if already_same {
            return;
        }
        if let Some(out) = self.find_output_mut(output_id) {
            out.connector_name = connector_name.to_owned();
        } else {
            return;
        }
        self.apply_output_metadata();
        if self.find_output(output_id).is_some_and(|o| o.done) {
            self.notify_output_ready(output_id);
        }
    }

    pub fn handle_output_description(&mut self, output_id: OutputId, description: &str) {
        if let Some(out) = self.find_output_mut(output_id) {
            out.description = description.to_owned();
        }
    }

    pub fn handle_output_done(&mut self, output_id: OutputId) {
        let ready = if let Some(out) = self.find_output_mut(output_id) {
            if out.xdg_output_id.is_some() && out.logical_width <= 0 {
                return;
            }
            out.done = true;
            true
        } else {
            false
        };
        if ready {
            self.notify_output_ready(output_id);
        }
    }

    pub fn handle_xdg_output_logical_position(&mut self, xdg_id: XdgOutputId, x: i32, y: i32) {
        if let Some(out) = self.find_output_by_xdg_mut(xdg_id) {
            out.logical_x = x;
            out.logical_y = y;
        }
    }

    pub fn handle_xdg_output_logical_size(&mut self, xdg_id: XdgOutputId, width: i32, height: i32) {
        if let Some(out) = self.find_output_by_xdg_mut(xdg_id) {
            out.logical_width = width;
            out.logical_height = height;
            Self::recompute_configured_scale(out);
        }
    }

    pub fn handle_xdg_output_done(&mut self, xdg_id: XdgOutputId) {
        let output_id = if let Some(out) = self.find_output_by_xdg_mut(xdg_id) {
            out.done = true;
            Some(out.id)
        } else {
            None
        };
        if let Some(id) = output_id {
            self.notify_output_ready(id);
        }
    }

    pub fn apply_output_metadata(&mut self) {
        let Some(entries) = self.output_metadata_source.as_ref().map(|src| src()) else {
            return;
        };
        self.apply_output_metadata_slice(&entries);
    }

    pub fn apply_output_metadata_slice(&mut self, entries: &[WaylandOutputMetadata]) {
        let mut changed = false;
        for info in entries {
            if info.connector_name.is_empty() {
                continue;
            }
            let Some(out) = self
                .outputs
                .iter_mut()
                .find(|o| o.connector_name == info.connector_name)
            else {
                continue;
            };
            if out.make != info.make
                || out.model != info.model
                || out.serial_number != info.serial_number
            {
                out.make = info.make.clone();
                out.model = info.model.clone();
                out.serial_number = info.serial_number.clone();
                changed = true;
            }
            out.head_scale_factor = info.scale_factor;
            if out.head_transform != info.transform {
                out.head_transform = info.transform;
                changed = true;
            }
            if Self::recompute_configured_scale(out) {
                changed = true;
            }
        }
        if changed {
            self.notify_output_changed();
        }
    }

    pub fn recompute_configured_scale(out: &mut WaylandOutput) -> bool {
        let detected = detect_scale_from_dimensions(
            out.width,
            out.height,
            out.logical_width,
            out.logical_height,
        );
        let detected_factor = if detected.available {
            detected.scale
        } else {
            0.0
        };
        let numerator =
            resolve_configured_scale_numerator(out.head_scale_factor, detected_factor, out.scale);
        if numerator == out.configured_scale_numerator {
            return false;
        }
        out.configured_scale_numerator = numerator;
        true
    }

    pub fn notify_output_ready(&mut self, _output_id: OutputId) {
        self.notify_output_changed();
    }

    pub fn output_revision(&self) -> u64 {
        self.output_revision
    }

    fn notify_output_changed(&mut self) {
        self.output_revision = self.output_revision.wrapping_add(1);
        let mut cb = self.output_change_callback.take();
        if let Some(f) = &mut cb {
            f();
        }
        if self.output_change_callback.is_none() {
            self.output_change_callback = cb;
        }
    }

    pub fn register_surface_output(&mut self, surface: SurfaceId, output: OutputId) {
        self.surface_output_map.insert(surface, output);
    }

    pub fn notify_surface_output_enter(&mut self, surface: SurfaceId, output: OutputId) {
        let list = self.surface_outputs.entry(surface).or_default();
        if !list.contains(&output) {
            list.push(output);
        }
        self.surface_output_map.insert(surface, output);
    }

    pub fn notify_surface_output_leave(&mut self, surface: SurfaceId, output: OutputId) {
        if let Some(list) = self.surface_outputs.get_mut(&surface) {
            list.retain(|&o| o != output);
            if list.is_empty() {
                self.surface_outputs.remove(&surface);
            } else if self.surface_output_map.get(&surface) == Some(&output) {
                if let Some(&last) = list.last() {
                    self.surface_output_map.insert(surface, last);
                }
            }
        }
        if self.surface_output_map.get(&surface) == Some(&output)
            && !self.surface_outputs.contains_key(&surface)
        {
            self.surface_output_map.remove(&surface);
        }
    }

    pub fn unregister_surface(&mut self, surface: SurfaceId) {
        self.seat.forget_surface(surface);
        self.surface_output_map.remove(&surface);
        self.surface_outputs.remove(&surface);
    }

    pub fn output_for_surface(&self, surface: SurfaceId) -> Option<OutputId> {
        self.surface_output_map.get(&surface).copied()
    }

    pub fn note_pointer_event_for_output(&mut self, event: &PointerEvent) {
        if let Some(surface) = event.surface {
            if let Some(output) = self.surface_output_map.get(&surface).copied() {
                self.last_pointer_output = Some(output);
                self.last_pointer_output_at = Some(Instant::now());
            }
        }
    }

    pub fn last_pointer_output(&self) -> Option<OutputId> {
        self.last_pointer_output
    }

    pub fn has_fresh_pointer_output(&self, max_age: Duration) -> bool {
        let (Some(_), Some(at)) = (self.last_pointer_output, self.last_pointer_output_at) else {
            return false;
        };
        at.elapsed() <= max_age
    }

    pub fn request_activation_token(&mut self, surface: Option<SurfaceId>) -> String {
        if !self.has_xdg_activation() || !self.connected {
            return String::new();
        }
        let request = self.next_activation_request(surface);
        self.wire_activation_request(request.clone(), surface, false);
        request
    }

    fn next_activation_request(&mut self, surface: Option<SurfaceId>) -> String {
        let id = self.next_activation_token;
        self.next_activation_token = self.next_activation_token.wrapping_add(1).max(1);
        let serial = self.seat.last_serial();
        let surf = surface.map_or(0, |s| s.0);
        format!("kaze-act-{id}-{serial}-{surf}")
    }

    pub fn activate_surface(&mut self, surface: SurfaceId) -> Option<String> {
        if !self.has_xdg_activation() || !self.connected {
            return None;
        }
        let token = self.next_activation_request(Some(surface));
        self.wire_activation_request(token.clone(), Some(surface), true);
        if self.live_connection.is_none() {
            self.activation_requests.push(ActivationRequest {
                token: token.clone(),
                surface,
                serial: self.seat.last_serial(),
                seat: self.seat.seat_id(),
            });
        }
        Some(token)
    }

    pub fn take_activation_requests(&mut self) -> Vec<ActivationRequest> {
        std::mem::take(&mut self.activation_requests)
    }

    pub fn describe_display_error(&self, operation_errno: i32) -> String {
        let errno_text = |code: i32| {
            if code == 0 {
                "none".to_owned()
            } else {
                std::io::Error::from_raw_os_error(code).to_string()
            }
        };

        if !self.connected {
            return if operation_errno != 0 {
                format!(
                    "display=null, operation_errno={operation_errno} ({})",
                    errno_text(operation_errno)
                )
            } else {
                "display=null".to_owned()
            };
        }

        let display_error = self
            .live_connection
            .as_ref()
            .and_then(|c| c.protocol_error().map(|_| libc::EPROTO))
            .unwrap_or(0);
        let mut detail = format!(
            "display_error={display_error} ({})",
            errno_text(display_error)
        );
        if operation_errno != 0 && operation_errno != display_error {
            detail.push_str(&format!(
                ", operation_errno={operation_errno} ({})",
                errno_text(operation_errno)
            ));
        }
        if matches!(display_error, libc::EMFILE | libc::ENFILE)
            || matches!(operation_errno, libc::EMFILE | libc::ENFILE)
        {
            detail.push_str(&format!(", {}", describe_open_file_descriptors(8)));
        }
        if let Some(proto) = self
            .live_connection
            .as_ref()
            .and_then(|c| c.protocol_error())
        {
            detail.push_str(&format!(
                ", protocol_error.interface={}, object_id={}, code={}",
                proto.object_interface, proto.object_id, proto.code
            ));
        }
        detail
    }

    pub fn repeat_poll_timeout_ms(&self) -> i32 {
        self.seat.repeat_poll_timeout_ms()
    }

    pub fn repeat_tick(&mut self) {
        self.seat.repeat_tick();
    }

    pub fn stop_key_repeat(&mut self) {
        self.seat.stop_key_repeat();
    }

    pub fn set_cursor_shape(&mut self, serial: u32, shape: u32) {
        self.seat.set_cursor_shape(serial, shape);
    }

    pub fn hide_cursor(&mut self, serial: u32) {
        self.seat.hide_cursor(serial);
    }

    pub fn last_pointer_surface(&self) -> Option<SurfaceId> {
        self.seat.last_pointer_surface()
    }

    pub fn last_keyboard_surface(&self) -> Option<SurfaceId> {
        self.seat.last_keyboard_surface()
    }

    pub fn keyboard_modifiers(&self) -> u32 {
        self.seat.keyboard_modifiers()
    }

    pub fn has_pointer_position(&self) -> bool {
        self.seat.has_pointer_position()
    }

    pub fn last_pointer_x(&self) -> f64 {
        self.seat.last_pointer_x()
    }

    pub fn last_pointer_y(&self) -> f64 {
        self.seat.last_pointer_y()
    }

    pub fn last_input_source(&self) -> InputSource {
        self.seat.last_input_source()
    }

    pub fn current_keyboard_layout_name(&self) -> String {
        self.seat.current_layout_name()
    }

    pub fn keyboard_layout_names(&self) -> Vec<String> {
        self.seat.layout_names()
    }

    pub fn keyboard_lock_keys_state(&self) -> LockKeysState {
        self.seat.lock_keys_state()
    }

    pub fn last_input_serial(&self) -> u32 {
        self.seat.last_serial()
    }

    pub fn user_idle_seconds(&self) -> f64 {
        self.seat.user_idle_seconds()
    }

    pub fn cleanup(&mut self) {
        for (_, ext) in self.extensions.iter_mut().rev() {
            ext.release_globals();
        }
        self.advertised_globals.clear();
        self.seat.cleanup();

        let outputs = std::mem::take(&mut self.outputs);
        let mut removed_cb = self.output_removed_callback.take();
        if let Some(cb) = &mut removed_cb {
            for out in outputs {
                cb(out.id);
            }
        }

        self.globals = CoreGlobals::default();
        self.surface_output_map.clear();
        self.surface_outputs.clear();
        self.last_pointer_output = None;
        self.last_pointer_output_at = None;
        self.activation_requests.clear();
        self.popup_grab_host_active = false;
        self.output_added_callback = None;
        self.output_removed_callback = None;
        self.wire = Wire::default();
        self.queue = None;
        self.live_connection = None;
        self.flush_pending.set(false);
        self.connected = false;
    }
}

impl Drop for WaylandConnection {
    fn drop(&mut self) {
        self.cleanup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct OrderExt {
        log: Rc<RefCell<Vec<String>>>,
        tag: String,
    }

    impl WaylandExtension for OrderExt {
        fn on_global(&mut self, name: u32, interface: &str, version: u32) {
            self.log
                .borrow_mut()
                .push(format!("{}:global:{name}:{interface}:{version}", self.tag));
        }

        fn on_global_remove(&mut self, name: u32) {
            self.log
                .borrow_mut()
                .push(format!("{}:remove:{name}", self.tag));
        }

        fn release_globals(&mut self) {
            self.log.borrow_mut().push(format!("{}:release", self.tag));
        }
    }

    struct SecondExt(OrderExt);

    impl WaylandExtension for SecondExt {
        fn on_global(&mut self, name: u32, interface: &str, version: u32) {
            self.0.on_global(name, interface, version);
        }

        fn on_global_remove(&mut self, name: u32) {
            self.0.on_global_remove(name);
        }

        fn release_globals(&mut self) {
            self.0.release_globals();
        }
    }

    #[test]
    fn binds_core_globals_replays_to_extensions_and_releases_in_reverse() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        conn.mark_connected_for_testing();
        conn.handle_global(1, WlCompositor::interface().name, 6);
        conn.handle_global(2, WlSeat::interface().name, 9);
        conn.handle_global(3, WpFractionalScaleManagerV1::interface().name, 1);
        conn.handle_global(4, WpViewporter::interface().name, 1);
        conn.handle_global(5, XdgActivationV1::interface().name, 1);
        conn.handle_global(6, WpCursorShapeManagerV1::interface().name, 1);

        assert_eq!(conn.globals().compositor, Some(COMPOSITOR_VERSION));
        assert_eq!(conn.globals().seat, Some(SEAT_VERSION));
        assert!(conn.has_fractional_scale());
        assert!(conn.has_xdg_activation());

        conn.register_extension(OrderExt {
            log: Rc::clone(&log),
            tag: "first".to_owned(),
        });
        conn.register_extension(SecondExt(OrderExt {
            log: Rc::clone(&log),
            tag: "second".to_owned(),
        }));
        conn.handle_global_remove(5);

        let token = conn.activate_surface(SurfaceId(99));
        assert!(token.is_some());
        assert_eq!(conn.take_activation_requests().len(), 1);

        conn.cleanup();
        let entries = log.borrow();
        let releases: Vec<_> = entries
            .iter()
            .filter(|e| e.ends_with(":release"))
            .cloned()
            .collect();
        assert_eq!(releases, vec!["second:release", "first:release"]);
    }

    #[test]
    fn sibling_connection_binds_only_shm_and_output() {
        let mut sibling = WaylandConnection::new(ConnectionPurpose::Sibling);
        sibling.handle_global(1, WlCompositor::interface().name, 4);
        sibling.handle_global(2, WlShm::interface().name, 1);
        sibling.handle_global(3, WlOutput::interface().name, 4);

        assert!(!sibling.has_compositor());
        assert!(sibling.has_shm());
        assert_eq!(sibling.outputs().len(), 1);
        assert!(matches!(
            sibling.connect(),
            Err(WaylandError::SiblingRequiresBoundedConnect)
        ));
    }

    #[test]
    fn output_metadata_scale_and_surface_tracking_work() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        conn.handle_global(1, ZxdgOutputManagerV1::interface().name, 3);
        conn.handle_global(2, WlOutput::interface().name, 4);

        let out_id = conn.outputs()[0].id;
        let xdg_id = conn.outputs()[0].xdg_output_id.expect("xdg output");
        conn.handle_output_mode(out_id, WL_OUTPUT_MODE_CURRENT, 3840, 2160);
        conn.handle_output_scale(out_id, 2);
        conn.handle_xdg_output_logical_size(xdg_id, 2560, 1440);
        conn.handle_output_name(out_id, "DP-1");
        conn.handle_xdg_output_done(xdg_id);

        let out = conn.find_output(out_id).expect("output");
        assert_eq!(out.configured_scale_numerator, 180);
        assert_eq!(out.effective_pixel_width(), 3840);
        assert!(out.has_usable_geometry());

        conn.apply_output_metadata_slice(&[WaylandOutputMetadata {
            connector_name: "DP-1".to_owned(),
            make: "Acme".to_owned(),
            model: "4K".to_owned(),
            serial_number: "SN1".to_owned(),
            scale_factor: 1.25,
            transform: Some(1),
        }]);

        let out = conn.find_output(out_id).expect("output");
        assert_eq!(out.configured_scale_numerator, 150);
        assert_eq!(out.effective_transform(), 1);
        assert_eq!(out.serial_number, "SN1");

        let s = SurfaceId(7);
        conn.notify_surface_output_enter(s, out_id);
        assert_eq!(conn.output_for_surface(s), Some(out_id));
        conn.notify_surface_output_leave(s, out_id);
        assert_eq!(conn.output_for_surface(s), None);
    }

    #[test]
    fn dispatch_until_handles_completed_and_empty_targets() {
        let done = dispatch_until(&[], Instant::now(), || true);
        assert_eq!(done.status, DispatchStatus::Completed);
        let empty = dispatch_until(&[], Instant::now(), || false);
        assert_eq!(empty.status, DispatchStatus::PollFailed);
    }

    #[test]
    fn describe_display_error_includes_fd_summary_for_emfile() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        assert!(conn.describe_display_error(0).contains("display=null"));
        conn.mark_connected_for_testing();
        let msg = conn.describe_display_error(libc::EMFILE);
        assert!(msg.contains("open_fds="));
    }

    #[test]
    fn unique_dispatch_targets_keep_the_first_role_per_socket() {
        let (primary, _primary_peer) = UnixStream::pair().expect("primary socketpair");
        let (sibling, _sibling_peer) = UnixStream::pair().expect("sibling socketpair");
        let primary = Connection::from_socket(primary).expect("primary connection");
        let sibling = Connection::from_socket(sibling).expect("sibling connection");
        let primary_clone = primary.clone();
        let targets = [
            DispatchTarget {
                connection: &primary,
                role: "primary",
            },
            DispatchTarget {
                connection: &primary_clone,
                role: "duplicate",
            },
            DispatchTarget {
                connection: &sibling,
                role: "sibling",
            },
        ];
        let unique: Vec<_> = unique_dispatch_targets(&targets)
            .into_iter()
            .map(|(fd, target)| (fd, target.role))
            .collect();
        let mut expected = [
            (primary.as_fd().as_raw_fd(), "primary"),
            (sibling.as_fd().as_raw_fd(), "sibling"),
        ];
        expected.sort_by_key(|(fd, _)| *fd);
        assert_eq!(unique, expected);
    }

    #[test]
    fn validate_wayland_peer_rejects_oversized_length() {
        let peer = libc::sockaddr_un {
            sun_family: libc::AF_UNIX as libc::sa_family_t,
            sun_path: [0; 108],
        };
        let len = std::mem::size_of_val(&peer) as libc::socklen_t;
        assert!(validate_wayland_peer(&peer, len).is_ok());
        assert!(matches!(
            validate_wayland_peer(&peer, len + 1),
            Err(WaylandError::ConnectFailed(message)) if message == "truncated Wayland peer address"
        ));
    }

    #[test]
    fn blocked_flush_stays_pending_until_socket_drains() {
        let (mut client, mut peer) = UnixStream::pair().expect("socket pair");
        client.set_nonblocking(true).expect("nonblocking client");
        peer.set_nonblocking(true).expect("nonblocking peer");
        let full = std::io::copy(&mut std::io::repeat(0), &mut client).expect_err("full socket");
        assert_eq!(full.kind(), std::io::ErrorKind::WouldBlock);

        let live = Connection::from_socket(client).expect("wayland connection");
        let conn = WaylandConnection::from_connection(live, ConnectionPurpose::Primary);
        assert!(!conn.needs_flush());
        conn.flush_nonblocking().expect("blocked");
        assert!(conn.needs_flush());

        let drained = std::io::copy(&mut peer, &mut std::io::sink()).expect_err("empty socket");
        assert_eq!(drained.kind(), std::io::ErrorKind::WouldBlock);
        conn.flush_nonblocking().expect("writable");
        assert!(!conn.needs_flush());
    }

    fn send_shm_global(mut server_sock: &UnixStream) {
        use std::io::Write;

        let mut msg = Vec::new();
        msg.extend_from_slice(&2u32.to_ne_bytes());
        msg.extend_from_slice(&(28u32 << 16).to_ne_bytes());
        msg.extend_from_slice(&1u32.to_ne_bytes());
        msg.extend_from_slice(&7u32.to_ne_bytes());
        msg.extend_from_slice(b"wl_shm\0\0");
        msg.extend_from_slice(&1u32.to_ne_bytes());
        server_sock.write_all(&msg).expect("send global event");
    }

    #[test]
    fn dispatch_until_drains_the_backend_queue_before_polling() {
        let (client_sock, server_sock) = UnixStream::pair().expect("socketpair");
        let live = Connection::from_socket(client_sock).expect("wayland connection");
        let mut conn = WaylandConnection::from_connection(live.clone(), ConnectionPurpose::Primary);

        send_shm_global(&server_sock);
        live.prepare_read()
            .expect("prepare read")
            .read_without_dispatch()
            .expect("queue global event");
        assert!(live.prepare_read().is_none());

        let result = dispatch_until(
            &[DispatchTarget {
                connection: &live,
                role: "primary",
            }],
            Instant::now() + Duration::from_secs(1),
            || live.prepare_read().is_some(),
        );
        assert_eq!(result.status, DispatchStatus::Completed);
        assert!(conn.dispatch_pending().expect("dispatch queued global") >= 1);
        assert!(conn.has_shm());
    }

    #[test]
    fn read_events_nonblocking_detects_peer_disconnect_after_queued_event() {
        let (client_sock, server_sock) = UnixStream::pair().expect("socketpair");
        let live = Connection::from_socket(client_sock).expect("wayland connection");
        let mut conn = WaylandConnection::from_connection(live, ConnectionPurpose::Primary);

        send_shm_global(&server_sock);
        drop(server_sock);

        assert!(conn.read_events_nonblocking().is_ok());
        assert!(conn.dispatch_pending().expect("dispatch queued global") >= 1);
        assert!(conn.has_shm());
        assert!(conn.read_events_nonblocking().is_err());
    }
}
