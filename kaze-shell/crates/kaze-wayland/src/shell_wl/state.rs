use std::{
    collections::HashMap,
    ffi::CString,
    os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use wayland_client::{
    protocol::{
        wl_buffer::WlBuffer, wl_region::WlRegion, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
    Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::{
    ext::{
        background_effect::v1::client::{
            ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
            ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
        },
        foreign_toplevel_list::v1::client::{
            ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
            ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        },
        idle_notify::v1::client::{
            ext_idle_notification_v1::{self, ExtIdleNotificationV1},
            ext_idle_notifier_v1::ExtIdleNotifierV1,
        },
        image_capture_source::v1::client::{
            ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
            ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
        },
        image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1,
        session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    },
    wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::{
    foreign_toplevel::v1::client::{
        zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
    },
    gamma_control::v1::client::{
        zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1,
        zwlr_gamma_control_v1::{self, ZwlrGammaControlV1},
    },
    layer_shell::v1::client::{
        zwlr_layer_shell_v1::ZwlrLayerShellV1, zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    },
    output_management::v1::client::{
        zwlr_output_head_v1::ZwlrOutputHeadV1, zwlr_output_manager_v1::ZwlrOutputManagerV1,
        zwlr_output_mode_v1::ZwlrOutputModeV1,
    },
    output_power_management::v1::client::{
        zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
        zwlr_output_power_v1::ZwlrOutputPowerV1,
    },
    screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use super::{
    background_effect_globals::BackgroundEffectGlobals,
    capture_globals::{ImageCaptureGlobals, ScreencopyGlobals},
    clipboard_globals::{
        ext::{
            ext_data_control_offer_v1::ExtDataControlOfferV1,
            ext_data_control_source_v1::ExtDataControlSourceV1,
        },
        wlr::{
            zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
            zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
        },
        ClipboardGlobals, ExtDevice, ExtManager, WlrDevice, WlrManager,
    },
    clipboard_poll_source::ClipboardPollSource,
    clipboard_service::ClipboardService,
    clipboard_thumbnailer::ClipboardThumbnailer,
    ext_foreign_toplevels::WaylandExtForeignToplevels,
    foreign_toplevels::ForeignToplevels,
    hyprland::focus_grab_service::{FocusGrabService, GrabEvents},
    layer_shell::LayerShell,
    layer_surface::{LayerEvents, LayerSurface},
    output_management_globals::OutputManagementGlobals,
    output_power_globals::OutputPowerGlobals,
    output_probe::{OutputProbe, ProbeEvents},
    protocols::focus_grab::{
        hyprland_focus_grab_manager_v1::HyprlandFocusGrabManagerV1,
        hyprland_focus_grab_v1::HyprlandFocusGrabV1,
    },
    shell_globals::ShellGlobals,
    virtual_keyboard_service::{Manager, VirtualKeyboardService},
    wayland_protocol_policy::CompositorKind,
    wayland_toplevels::WaylandToplevels,
};
use crate::core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection};

#[derive(Default)]
pub struct ShellState {
    pub workspaces: super::workspace_protocols::WorkspaceProtocols,
    pub focus_grab: FocusGrabService,
    pub layers: LayerShell,
    pub foreign_toplevels: ForeignToplevels,
    pub clipboard: ClipboardService,
    pub clipboard_thumbnailer: ClipboardThumbnailer,
    pub clipboard_globals: ClipboardGlobals,
    pub virtual_keyboard: VirtualKeyboardService,
    pub output_management: OutputManagementGlobals,
    pub output_power: OutputPowerGlobals,
    pub background_effects: BackgroundEffectGlobals,
    pub screencopy: ScreencopyGlobals,
    pub image_capture: ImageCaptureGlobals,
    pub globals: ShellGlobals,
    pub gamma_controls: HashMap<u32, (ZwlrGammaControlV1, u32)>,
    pub gamma_target_kelvin: Option<i32>,
    pub idle_watches: HashMap<u64, ExtIdleNotificationV1>,
    pub idle_events: Vec<(u64, bool)>,
}

impl Drop for ShellState {
    fn drop(&mut self) {
        for (_, (ctrl, _)) in self.gamma_controls.drain() {
            if ctrl.is_alive() {
                ctrl.destroy();
            }
        }
        for (_, watch) in self.idle_watches.drain() {
            if watch.is_alive() {
                watch.destroy();
            }
        }
    }
}

pub struct ShellWayland {
    pub state: ShellState,
    queue: EventQueue<ShellState>,
    clipboard_poll: ClipboardPollSource,
    registry_id: wayland_client::backend::ObjectId,
    compositor: CompositorKind,
    output_snapshot_dirty: bool,
    applied_output_revision: u64,
}

impl ShellWayland {
    pub fn new(core: &WaylandConnection, compositor: CompositorKind) -> Option<Self> {
        if core.purpose() != ConnectionPurpose::Primary {
            return None;
        }
        Some(Self {
            state: ShellState::default(),
            queue: core.live_connection()?.new_event_queue(),
            clipboard_poll: ClipboardPollSource::default(),
            registry_id: core.registry()?.id(),
            compositor,
            output_snapshot_dirty: true,
            applied_output_revision: core.output_revision(),
        })
    }

    pub fn queue_handle(&self) -> QueueHandle<ShellState> {
        self.queue.handle()
    }

    pub fn synchronize(&mut self, core: &mut WaylandConnection) {
        let Some(registry) = core
            .registry()
            .filter(|proxy| proxy.is_alive() && proxy.id() == self.registry_id)
        else {
            return;
        };
        let globals = core.advertised_globals();
        let queue = self.queue.handle();
        let state = &mut self.state;
        if !matches!(
            self.compositor,
            CompositorKind::Hyprland | CompositorKind::Sway | CompositorKind::Niri
        ) {
            state.workspaces.synchronize(core, &queue);
        }
        state.focus_grab.bind(registry, globals, &queue);
        state.layers.globals.bind(registry, globals, &queue);
        state
            .foreign_toplevels
            .bind(registry, globals, &queue, self.compositor);
        state.clipboard_globals.bind(registry, globals, &queue);
        state.output_management.bind(registry, globals, &queue);
        state.output_power.bind(registry, globals, &queue);
        state.background_effects.bind(registry, globals, &queue);
        state.screencopy.bind(registry, globals, &queue);
        state.image_capture.bind(registry, globals, &queue);
        state.globals.bind(registry, globals, &queue);
        if let Some(seat) = &core.live_globals().seat {
            state.clipboard_globals.bind_services(
                &mut state.clipboard,
                &mut state.virtual_keyboard,
                seat,
                &queue,
            );
        } else {
            state.clipboard.cleanup();
            state.virtual_keyboard.cleanup();
        }
        if self.output_snapshot_dirty || self.applied_output_revision != core.output_revision() {
            state.output_management.apply(core);
            self.applied_output_revision = core.output_revision();
            self.output_snapshot_dirty = false;
        }
    }

    pub fn dispatch_pending(&mut self) -> Result<usize, DispatchError> {
        let old_serial = self.state.output_management.serial();
        let count = self.queue.dispatch_pending(&mut self.state)?;
        self.output_snapshot_dirty |= self.state.output_management.serial() != old_serial;
        Ok(count)
    }

    pub fn clipboard_deadline(&self) -> Option<Instant> {
        self.clipboard_poll.deadline(&self.state.clipboard)
    }
    pub fn append_clipboard_fds(&mut self, fds: &mut Vec<libc::pollfd>) -> usize {
        let start = self.clipboard_poll.append_fds(&self.state.clipboard, fds);
        fds.extend(
            self.state
                .clipboard_thumbnailer
                .pending_fds()
                .map(|fd| libc::pollfd {
                    fd: fd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                }),
        );
        start
    }
    pub fn dispatch_clipboard(&mut self, fds: &[libc::pollfd], start: usize, now: Instant) -> bool {
        self.clipboard_poll
            .dispatch(&mut self.state.clipboard, fds, start, now);
        self.state
            .clipboard
            .adopt_orphan(&self.state.clipboard_globals, &self.queue_handle());
        self.state.clipboard_thumbnailer.dispatch_ready()
    }

    pub fn has_gamma_control(&self) -> bool {
        self.state
            .globals
            .gamma_control_manager
            .as_ref()
            .is_some_and(Proxy::is_alive)
    }

    pub fn set_gamma_kelvin(&mut self, core: &WaylandConnection, kelvin: Option<i32>) -> bool {
        self.state.gamma_target_kelvin = kelvin;
        let Some(kelvin) = kelvin else {
            for (_, (ctrl, _)) in self.state.gamma_controls.drain() {
                if ctrl.is_alive() {
                    ctrl.destroy();
                }
            }
            if let Some(conn) = core.live_connection() {
                let _ = conn.flush();
            }
            return true;
        };
        let Some(manager) = self
            .state
            .globals
            .gamma_control_manager
            .as_ref()
            .filter(|m| m.is_alive())
            .cloned()
        else {
            return false;
        };
        let qh = self.queue.handle();
        let mut live_ids = Vec::new();
        for out in core.outputs() {
            let Some(wl_out) = core.live_output(out.id).filter(|o| o.is_alive()) else {
                continue;
            };
            live_ids.push(out.name);
            if self
                .state
                .gamma_controls
                .get(&out.name)
                .is_some_and(|(ctrl, _)| !ctrl.is_alive())
            {
                self.state.gamma_controls.remove(&out.name);
            }
            let entry = self
                .state
                .gamma_controls
                .entry(out.name)
                .or_insert_with(|| (manager.get_gamma_control(wl_out, &qh, out.name), 0));
            if entry.1 > 0 && entry.0.is_alive() {
                let _ = upload_gamma_ramp(&entry.0, entry.1, kelvin);
            }
        }
        self.state.gamma_controls.retain(|id, (ctrl, _)| {
            let keep = live_ids.contains(id);
            if !keep && ctrl.is_alive() {
                ctrl.destroy();
            }
            keep
        });
        if let Some(conn) = core.live_connection() {
            let _ = conn.flush();
        }
        true
    }

    pub fn set_output_power(&mut self, core: &WaylandConnection, on: bool) -> bool {
        let outputs: Vec<_> = core
            .outputs()
            .iter()
            .filter_map(|o| core.live_output(o.id))
            .collect();
        let ok = self
            .state
            .output_power
            .set_mode(outputs, on, &self.queue.handle());
        if let Some(conn) = core.live_connection() {
            let _ = conn.flush();
        }
        ok
    }

    pub fn arm_idle_watch(
        &mut self,
        core: &WaylandConnection,
        tag: u64,
        timeout_ms: u32,
        input_only: bool,
    ) -> bool {
        self.disarm_idle_watch(tag);
        let Some(seat) = core.live_globals().seat.as_ref() else {
            return false;
        };
        let qh = self.queue.handle();
        let Some(watch) = self
            .state
            .globals
            .create_idle_notification(timeout_ms, seat, input_only, &qh, tag)
        else {
            return false;
        };
        self.state.idle_watches.insert(tag, watch);
        if let Some(conn) = core.live_connection() {
            let _ = conn.flush();
        }
        true
    }

    pub fn disarm_idle_watch(&mut self, tag: u64) {
        if let Some(watch) = self.state.idle_watches.remove(&tag) {
            if watch.is_alive() {
                watch.destroy();
            }
        }
    }

    pub fn drain_idle_events(&mut self) -> Vec<(u64, bool)> {
        std::mem::take(&mut self.state.idle_events)
    }
}

const MAX_GAMMA_SIZE: u32 = 65_536;

fn sanitize_gamma_size(size: u32) -> u32 {
    if size > 0 && size <= MAX_GAMMA_SIZE {
        size
    } else {
        0
    }
}

fn build_gamma_ramp_bytes(size: u32, kelvin: i32) -> Option<Vec<u8>> {
    if sanitize_gamma_size(size) == 0 {
        return None;
    }
    let temp = f64::from(kelvin.clamp(1000, 10000)) / 100.0;
    let (r, g, b) = if temp <= 66.0 {
        let g = ((99.470_802_586_1 * temp.ln() - 161.119_568_166_1) / 255.0).clamp(0.0, 1.0);
        let b = if temp <= 19.0 {
            0.0
        } else {
            ((138.517_731_223_1 * (temp - 10.0).ln() - 305.044_792_730_7) / 255.0).clamp(0.0, 1.0)
        };
        (1.0, g, b)
    } else {
        let r = (329.698_727_446 * (temp - 60.0).powf(-0.133_204_759_2) / 255.0).clamp(0.0, 1.0);
        let g = (288.122_169_528_3 * (temp - 60.0).powf(-0.075_514_849_2) / 255.0).clamp(0.0, 1.0);
        (r, g, 1.0)
    };
    let count = size as usize;
    let mut ramp = vec![0u16; count * 3];
    let scale = if size > 1 {
        65535.0 / f64::from(size - 1)
    } else {
        65535.0
    };
    for i in 0..count {
        let base = i as f64 * scale;
        ramp[i] = (r * base).clamp(0.0, 65535.0) as u16;
        ramp[count + i] = (g * base).clamp(0.0, 65535.0) as u16;
        ramp[2 * count + i] = (b * base).clamp(0.0, 65535.0) as u16;
    }
    Some(ramp.iter().flat_map(|v| v.to_ne_bytes()).collect())
}

fn upload_gamma_ramp(control: &ZwlrGammaControlV1, size: u32, kelvin: i32) -> bool {
    let Some(bytes) = build_gamma_ramp_bytes(size, kelvin) else {
        return false;
    };
    let Ok(name) = CString::new("kaze-gamma") else {
        return false;
    };
    let raw_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if raw_fd < 0 {
        return false;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    if unsafe { libc::ftruncate(fd.as_raw_fd(), bytes.len() as libc::off_t) } < 0 {
        return false;
    }
    let mut written = 0usize;
    while written < bytes.len() {
        let n = unsafe {
            libc::write(
                fd.as_raw_fd(),
                bytes[written..].as_ptr().cast(),
                bytes.len() - written,
            )
        };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return false;
        }
        if n == 0 {
            return false;
        }
        written += n as usize;
    }
    unsafe {
        libc::lseek(fd.as_raw_fd(), 0, libc::SEEK_SET);
    }
    control.set_gamma(fd.as_fd());
    true
}

impl Dispatch<ZwlrGammaControlV1, u32> for ShellState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrGammaControlV1,
        event: zwlr_gamma_control_v1::Event,
        output_name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_gamma_control_v1::Event::GammaSize { size } => {
                if let Some((ctrl, stored_size)) = state.gamma_controls.get_mut(output_name) {
                    if ctrl.id() == proxy.id() {
                        let valid_size = sanitize_gamma_size(size);
                        *stored_size = valid_size;
                        if valid_size > 0 {
                            if let Some(kelvin) = state.gamma_target_kelvin {
                                let _ = upload_gamma_ramp(ctrl, valid_size, kelvin);
                            }
                        }
                    }
                }
            }
            zwlr_gamma_control_v1::Event::Failed => {
                if state
                    .gamma_controls
                    .get(output_name)
                    .is_some_and(|(ctrl, _)| ctrl.id() == proxy.id())
                {
                    state.gamma_controls.remove(output_name);
                }
                if proxy.is_alive() {
                    proxy.destroy();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, u64> for ShellState {
    fn event(
        state: &mut Self,
        proxy: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        tag: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .idle_watches
            .get(tag)
            .is_some_and(|watch| watch.id() == proxy.id())
        {
            return;
        }
        match event {
            ext_idle_notification_v1::Event::Idled => {
                state.idle_events.push((*tag, true));
            }
            ext_idle_notification_v1::Event::Resumed => {
                state.idle_events.push((*tag, false));
            }
            _ => {}
        }
    }
}

impl AsMut<ClipboardService> for ShellState {
    fn as_mut(&mut self) -> &mut ClipboardService {
        &mut self.clipboard
    }
}
impl AsMut<WaylandToplevels> for ShellState {
    fn as_mut(&mut self) -> &mut WaylandToplevels {
        &mut self.foreign_toplevels.wlr
    }
}
impl AsMut<WaylandExtForeignToplevels> for ShellState {
    fn as_mut(&mut self) -> &mut WaylandExtForeignToplevels {
        &mut self.foreign_toplevels.ext
    }
}
impl AsMut<OutputManagementGlobals> for ShellState {
    fn as_mut(&mut self) -> &mut OutputManagementGlobals {
        &mut self.output_management
    }
}

wayland_client::delegate_dispatch!(ShellState: [HyprlandFocusGrabManagerV1: ()] => FocusGrabService);
wayland_client::delegate_dispatch!(ShellState: [HyprlandFocusGrabV1: Arc<GrabEvents>] => FocusGrabService);
wayland_client::delegate_dispatch!(ShellState: [ZwlrLayerSurfaceV1: Arc<LayerEvents>] => LayerSurface);
wayland_client::delegate_dispatch!(ShellState: [WlSurface: Arc<ProbeEvents>] => OutputProbe);
wayland_client::delegate_dispatch!(ShellState: [ExtBackgroundEffectManagerV1: Arc<AtomicBool>] => BackgroundEffectGlobals);
wayland_client::delegate_dispatch!(ShellState: [ZwlrOutputManagerV1: ()] => OutputManagementGlobals);
wayland_client::delegate_dispatch!(ShellState: [ZwlrOutputHeadV1: ()] => OutputManagementGlobals);
wayland_client::delegate_dispatch!(ShellState: [ZwlrOutputModeV1: ()] => OutputManagementGlobals);
wayland_client::delegate_dispatch!(ShellState: [ZwlrOutputPowerV1: ()] => OutputPowerGlobals);
wayland_client::delegate_dispatch!(ShellState: [ZwlrForeignToplevelManagerV1: ()] => WaylandToplevels);
wayland_client::delegate_dispatch!(ShellState: [ZwlrForeignToplevelHandleV1: ()] => WaylandToplevels);
wayland_client::delegate_dispatch!(ShellState: [ExtForeignToplevelListV1: ()] => WaylandExtForeignToplevels);
wayland_client::delegate_dispatch!(ShellState: [ExtForeignToplevelHandleV1: ()] => WaylandExtForeignToplevels);
wayland_client::delegate_dispatch!(ShellState: [ExtDevice: ()] => ClipboardService);
wayland_client::delegate_dispatch!(ShellState: [WlrDevice: ()] => ClipboardService);
wayland_client::delegate_dispatch!(ShellState: [ExtDataControlOfferV1: ()] => ClipboardService);
wayland_client::delegate_dispatch!(ShellState: [ZwlrDataControlOfferV1: ()] => ClipboardService);
wayland_client::delegate_dispatch!(ShellState: [ExtDataControlSourceV1: ()] => ClipboardService);
wayland_client::delegate_dispatch!(ShellState: [ZwlrDataControlSourceV1: ()] => ClipboardService);

macro_rules! ignore_events { ($($proxy:ty),+ $(,)?) => { $(wayland_client::delegate_noop!(ShellState: ignore $proxy);)+ }; }

ignore_events!(
    ZwlrLayerShellV1,
    WlBuffer,
    WlShmPool,
    WlRegion,
    ExtBackgroundEffectSurfaceV1,
    ZwlrOutputPowerManagerV1,
    ExtManager,
    WlrManager,
    Manager,
    ZwpVirtualKeyboardV1,
    ExtIdleNotifierV1,
    ZwpIdleInhibitManagerV1,
    ExtSessionLockManagerV1,
    ZwlrGammaControlManagerV1,
    ZwlrScreencopyManagerV1,
    ExtImageCopyCaptureManagerV1,
    ExtForeignToplevelImageCaptureSourceManagerV1,
    ExtOutputImageCaptureSourceManagerV1
);

#[cfg(test)]
mod tests {
    use super::{build_gamma_ramp_bytes, sanitize_gamma_size, MAX_GAMMA_SIZE};

    #[test]
    fn gamma_ramp_builder_enforces_size_bounds() {
        assert_eq!(sanitize_gamma_size(0), 0);
        assert_eq!(sanitize_gamma_size(MAX_GAMMA_SIZE + 1), 0);
        assert_eq!(sanitize_gamma_size(u32::MAX), 0);
        assert_eq!(sanitize_gamma_size(256), 256);
        assert!(build_gamma_ramp_bytes(0, 6500).is_none());
        assert!(build_gamma_ramp_bytes(MAX_GAMMA_SIZE + 1, 6500).is_none());
        assert!(build_gamma_ramp_bytes(u32::MAX, 6500).is_none());

        let ramp = build_gamma_ramp_bytes(256, 4500).expect("valid ramp");
        assert_eq!(ramp.len(), 256 * 3 * 2);
        let max_ramp = build_gamma_ramp_bytes(MAX_GAMMA_SIZE, 6500).expect("max valid ramp");
        assert_eq!(max_ramp.len(), (MAX_GAMMA_SIZE as usize) * 3 * 2);
    }

    #[test]
    fn shell_state_drop_destroys_live_gamma_controls_and_idle_watches() {
        use crate::{
            core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection},
            shell_wl::{state::ShellWayland, wayland_protocol_policy::CompositorKind},
        };
        use std::{
            io::{Read, Write},
            os::unix::net::UnixStream,
            time::Duration,
        };
        use wayland_client::Connection;
        fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_ne_bytes)
        }
        fn read_req(peer: &mut UnixStream) -> Option<(u32, u16, Vec<u8>)> {
            let mut header = [0; 8];
            match peer.read_exact(&mut header) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return None,
                Err(e) => panic!("unexpected wire read error: {e}"),
            }
            let mut h = words(&header);
            let sender = h.next().expect("sender");
            let size_op = h.next().expect("size_op");
            let mut body = vec![0; (size_op >> 16) as usize - 8];
            peer.read_exact(&mut body).expect("body");
            Some((sender, size_op as u16, body))
        }
        fn send_event(peer: &mut UnixStream, obj: u32, op: u16, args: &[u8]) {
            peer.write_all(&obj.to_ne_bytes()).expect("obj");
            let hdr = ((args.len() as u32 + 8) << 16) | u32::from(op);
            peer.write_all(&hdr.to_ne_bytes()).expect("hdr");
            peer.write_all(args).expect("args");
        }
        fn announce(peer: &mut UnixStream, reg: u32, name: u32, iface: &str, ver: u32) {
            let len = iface.len() + 1;
            let mut data = name.to_ne_bytes().to_vec();
            data.extend_from_slice(&(len as u32).to_ne_bytes());
            data.extend_from_slice(iface.as_bytes());
            data.resize(8 + len.next_multiple_of(4), 0);
            data.extend_from_slice(&ver.to_ne_bytes());
            send_event(peer, reg, 0, &data);
        }

        let (client, mut peer) = UnixStream::pair().expect("socket pair");
        peer.set_read_timeout(Some(Duration::from_millis(200)))
            .expect("timeout");
        let conn = Connection::from_socket(client).expect("wayland conn");
        let mut core = WaylandConnection::from_connection(conn.clone(), ConnectionPurpose::Primary);
        let mut shell = ShellWayland::new(&core, CompositorKind::Hyprland).expect("shell");
        conn.flush().expect("flush");
        let (_, _, body) = read_req(&mut peer).expect("get_registry");
        let reg = words(&body).next().expect("reg id");
        announce(&mut peer, reg, 1, "wl_seat", 7);
        announce(&mut peer, reg, 2, "wl_output", 4);
        announce(&mut peer, reg, 3, "zwlr_gamma_control_manager_v1", 1);
        announce(&mut peer, reg, 4, "ext_idle_notifier_v1", 1);
        conn.prepare_read().expect("prep").read().expect("read");
        core.dispatch_pending().expect("core dispatch");
        shell.synchronize(&mut core);
        assert!(shell.set_gamma_kelvin(&core, Some(4500)));
        assert!(shell.arm_idle_watch(&core, 77, 1000, false));
        conn.flush().expect("flush requests");
        peer.set_nonblocking(true).expect("nonblocking");
        let mut gamma_id = None;
        let mut watch_id = None;
        let mut gamma_mgr = None;
        let mut idle_mgr = None;
        while let Some((sender, op, body)) = read_req(&mut peer) {
            if sender == reg && op == 0 {
                let name = words(&body).next().expect("gname");
                let new_id = words(&body).last().expect("new_id");
                if name == 3 {
                    gamma_mgr = Some(new_id);
                } else if name == 4 {
                    idle_mgr = Some(new_id);
                }
            } else if Some(sender) == gamma_mgr && op == 0 {
                gamma_id = words(&body).next();
            } else if Some(sender) == idle_mgr && op == 1 {
                watch_id = words(&body).next();
            }
        }
        let gamma_id = gamma_id.expect("gamma control id");
        let watch_id = watch_id.expect("idle watch id");

        drop(shell);
        conn.flush().expect("flush drop");
        let mut destroyed_gamma = false;
        let mut destroyed_watch = false;
        while let Some((sender, op, _)) = read_req(&mut peer) {
            if sender == gamma_id && op == 1 {
                destroyed_gamma = true;
            }
            if sender == watch_id && op == 0 {
                destroyed_watch = true;
            }
        }
        assert!(destroyed_gamma);
        assert!(destroyed_watch);
    }
}
