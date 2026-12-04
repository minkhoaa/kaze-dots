use std::{
    os::fd::AsRawFd,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use wayland_client::{
    protocol::{
        wl_buffer::WlBuffer, wl_region::WlRegion, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
    DispatchError, EventQueue, Proxy, QueueHandle,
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
        idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1,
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
    gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1,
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
