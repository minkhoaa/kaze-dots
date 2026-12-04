use crate::core_wl::popup_grab_host::PopupGrabHost;
use crate::core_wl::popup_parent_attach::{PopupParentAttach, XdgPopupId};
use crate::core_wl::surface::Surface;
use crate::core_wl::toplevel_surface::XdgSurfaceId;
use crate::core_wl::wayland_connection::{OutputId, SeatId, SurfaceId, WaylandConnection};

pub const XDG_POPUP_REPOSITION_SINCE_VERSION: u32 = 3;
pub const XDG_POSITIONER_SET_REACTIVE_SINCE_VERSION: u32 = 3;
pub const XDG_POSITIONER_SET_PARENT_SIZE_SINCE_VERSION: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupSurfaceConfig {
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_width: i32,
    pub anchor_height: i32,
    pub parent_width: i32,
    pub parent_height: i32,
    pub width: u32,
    pub height: u32,
    pub anchor: u32,
    pub gravity: u32,
    pub constraint_adjustment: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub serial: u32,
    pub grab: bool,
    pub reactive: bool,
}

impl Default for PopupSurfaceConfig {
    fn default() -> Self {
        Self {
            anchor_x: 0,
            anchor_y: 0,
            anchor_width: 1,
            anchor_height: 1,
            parent_width: 0,
            parent_height: 0,
            width: 1,
            height: 1,
            anchor: 0,
            gravity: 0,
            constraint_adjustment: 0,
            offset_x: 0,
            offset_y: 0,
            serial: 0,
            grab: true,
            reactive: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupCommand {
    CreateXdgSurface(SurfaceId, XdgSurfaceId),
    CreatePopup {
        xdg_surface: XdgSurfaceId,
        parent: Option<XdgSurfaceId>,
        popup: XdgPopupId,
        config: PopupSurfaceConfig,
    },
    Grab {
        popup: XdgPopupId,
        seat: SeatId,
        serial: u32,
    },
    Reposition {
        popup: XdgPopupId,
        config: PopupSurfaceConfig,
        token: u32,
    },
    AckConfigure(u32),
    Commit(SurfaceId),
    DestroyPopup(XdgPopupId),
    DestroyXdgSurface(XdgSurfaceId),
}

pub type DismissedCallback = Box<dyn FnOnce()>;

pub struct PopupSurface {
    surface: Surface,
    config: PopupSurfaceConfig,
    xdg_surface_id: Option<XdgSurfaceId>,
    popup_id: Option<XdgPopupId>,
    popup_version: u32,
    dismissed_callback: Option<DismissedCallback>,
    pending_width: u32,
    pending_height: u32,
    reposition_token: u32,
    configured_x: i32,
    configured_y: i32,
    enrolled_in_grab_host: bool,
    commands: Vec<PopupCommand>,
}

impl Default for PopupSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl PopupSurface {
    pub fn new() -> Self {
        Self {
            surface: Surface::new(),
            config: PopupSurfaceConfig::default(),
            xdg_surface_id: None,
            popup_id: None,
            popup_version: 0,
            dismissed_callback: None,
            pending_width: 0,
            pending_height: 0,
            reposition_token: 0,
            configured_x: 0,
            configured_y: 0,
            enrolled_in_grab_host: false,
            commands: Vec::new(),
        }
    }

    pub fn initialize(
        &mut self,
        connection: &mut WaylandConnection,
        attach_to_parent: PopupParentAttach,
        output: Option<OutputId>,
        config: PopupSurfaceConfig,
        grab_host: Option<&mut dyn PopupGrabHost>,
    ) -> bool {
        if !connection.has_xdg_shell() {
            return false;
        }
        let Some(popup_id) = self.initialize_common(connection, None, output, config) else {
            return false;
        };
        attach_to_parent(popup_id);
        self.wire_grab(connection, grab_host);
        if let Some(surface_id) = self.surface.surface_id() {
            self.commands.push(PopupCommand::Commit(surface_id));
        }
        self.surface.set_running(true);
        true
    }

    pub fn initialize_as_child(
        &mut self,
        connection: &mut WaylandConnection,
        parent_xdg_surface: XdgSurfaceId,
        output: Option<OutputId>,
        config: PopupSurfaceConfig,
        grab_host: Option<&mut dyn PopupGrabHost>,
    ) -> bool {
        if !connection.has_xdg_shell() {
            return false;
        }
        if self
            .initialize_common(connection, Some(parent_xdg_surface), output, config)
            .is_none()
        {
            return false;
        }
        self.wire_grab(connection, grab_host);
        if let Some(surface_id) = self.surface.surface_id() {
            self.commands.push(PopupCommand::Commit(surface_id));
        }
        self.surface.set_running(true);
        true
    }

    fn initialize_common(
        &mut self,
        connection: &mut WaylandConnection,
        parent: Option<XdgSurfaceId>,
        output: Option<OutputId>,
        mut config: PopupSurfaceConfig,
    ) -> Option<XdgPopupId> {
        let mut buffer_scale = 1;
        if let Some(out_id) = output {
            if let Some(out) = connection.find_output(out_id) {
                buffer_scale = out.scale;
                let num = out.configured_scale_numerator.max(1) as u32;
                self.surface.set_configured_scale_numerator(num);
            }
        }
        self.surface.set_buffer_scale(buffer_scale);

        if !self.surface.create_wl_surface(connection) {
            return None;
        }
        let surface_id = self.surface.surface_id()?;
        if let Some(out_id) = output {
            connection.register_surface_output(surface_id, out_id);
        }

        config.anchor_width = config.anchor_width.max(1);
        config.anchor_height = config.anchor_height.max(1);
        config.width = config.width.max(1);
        config.height = config.height.max(1);
        self.config = config;
        self.pending_width = config.width;
        self.pending_height = config.height;

        let xdg_id = XdgSurfaceId(connection.allocate_id());
        let popup_id = XdgPopupId(connection.allocate_id());
        self.xdg_surface_id = Some(xdg_id);
        self.popup_id = Some(popup_id);
        self.popup_version = connection.globals().xdg_wm_base.unwrap_or(1);

        self.commands
            .push(PopupCommand::CreateXdgSurface(surface_id, xdg_id));
        self.commands.push(PopupCommand::CreatePopup {
            xdg_surface: xdg_id,
            parent,
            popup: popup_id,
            config,
        });
        Some(popup_id)
    }

    fn wire_grab(
        &mut self,
        connection: &WaylandConnection,
        grab_host: Option<&mut dyn PopupGrabHost>,
    ) {
        if let (Some(host), Some(surface_id)) = (grab_host, self.surface.surface_id()) {
            host.register_popup_surface(surface_id);
            self.enrolled_in_grab_host = true;
            return;
        }
        if connection.has_popup_grab_host() {
            return;
        }
        if self.config.grab && self.config.serial != 0 {
            if let (Some(seat), Some(popup)) = (connection.seat_id(), self.popup_id) {
                self.commands.push(PopupCommand::Grab {
                    popup,
                    seat,
                    serial: self.config.serial,
                });
            }
        }
    }

    pub fn unenroll_from_grab_host(&mut self, grab_host: Option<&mut dyn PopupGrabHost>) {
        if !self.enrolled_in_grab_host {
            return;
        }
        self.enrolled_in_grab_host = false;
        if let (Some(host), Some(surface_id)) = (grab_host, self.surface.surface_id()) {
            host.unregister_popup_surface(surface_id);
        }
    }

    pub fn set_dismissed_callback(&mut self, callback: Option<DismissedCallback>) {
        self.dismissed_callback = callback;
    }

    pub fn resize(&mut self, width: u32, height: u32, commit: bool) -> bool {
        let (Some(surface_id), Some(popup_id)) = (self.surface.surface_id(), self.popup_id) else {
            return false;
        };
        let width = width.max(1);
        let height = height.max(1);
        if self.config.width == width
            && self.config.height == height
            && self.surface.width() == width
            && self.surface.height() == height
        {
            return true;
        }
        self.config.width = width;
        self.config.height = height;
        self.pending_width = width;
        self.pending_height = height;

        self.surface.on_configure(width, height);

        if self.popup_version >= XDG_POPUP_REPOSITION_SINCE_VERSION {
            self.reposition_token = self.reposition_token.wrapping_add(1);
            self.commands.push(PopupCommand::Reposition {
                popup: popup_id,
                config: self.config,
                token: self.reposition_token,
            });
        }
        if commit {
            self.commands.push(PopupCommand::Commit(surface_id));
        }
        true
    }

    pub fn reposition_anchor(&mut self, anchor_config: &PopupSurfaceConfig, commit: bool) -> bool {
        let Some(popup_id) = self.popup_id else {
            return false;
        };
        self.config.anchor_x = anchor_config.anchor_x;
        self.config.anchor_y = anchor_config.anchor_y;
        self.config.anchor_width = anchor_config.anchor_width.max(1);
        self.config.anchor_height = anchor_config.anchor_height.max(1);
        self.config.parent_width = anchor_config.parent_width;
        self.config.parent_height = anchor_config.parent_height;
        self.config.anchor = anchor_config.anchor;
        self.config.gravity = anchor_config.gravity;
        self.config.constraint_adjustment = anchor_config.constraint_adjustment;
        self.config.offset_x = anchor_config.offset_x;
        self.config.offset_y = anchor_config.offset_y;

        if self.popup_version >= XDG_POPUP_REPOSITION_SINCE_VERSION {
            self.reposition_token = self.reposition_token.wrapping_add(1);
            self.commands.push(PopupCommand::Reposition {
                popup: popup_id,
                config: self.config,
                token: self.reposition_token,
            });
        }
        if commit {
            if let Some(surface_id) = self.surface.surface_id() {
                self.commands.push(PopupCommand::Commit(surface_id));
            }
        }
        true
    }

    pub fn handle_popup_configure(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.configured_x = x;
        self.configured_y = y;
        if width > 0 {
            self.pending_width = width as u32;
        }
        if height > 0 {
            self.pending_height = height as u32;
        }
    }

    pub fn handle_xdg_surface_configure(&mut self, serial: u32) {
        self.commands.push(PopupCommand::AckConfigure(serial));
        let width = if self.pending_width == 0 {
            self.config.width
        } else {
            self.pending_width
        };
        let height = if self.pending_height == 0 {
            self.config.height
        } else {
            self.pending_height
        };
        self.surface.on_configure(width.max(1), height.max(1));
    }

    pub fn handle_popup_done(&mut self, popup_id: XdgPopupId) {
        if self.popup_id != Some(popup_id) {
            return;
        }
        self.surface.set_running(false);
        if let Some(cb) = self.dismissed_callback.take() {
            cb();
        }
    }

    pub fn destroy(
        &mut self,
        connection: &mut WaylandConnection,
        grab_host: Option<&mut dyn PopupGrabHost>,
    ) {
        self.unenroll_from_grab_host(grab_host);
        if let Some(id) = self.popup_id.take() {
            self.commands.push(PopupCommand::DestroyPopup(id));
        }
        if let Some(id) = self.xdg_surface_id.take() {
            self.commands.push(PopupCommand::DestroyXdgSurface(id));
        }
        self.surface.destroy_surface(connection);
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    pub fn surface_mut(&mut self) -> &mut Surface {
        &mut self.surface
    }

    pub fn xdg_surface_id(&self) -> Option<XdgSurfaceId> {
        self.xdg_surface_id
    }

    pub fn popup_id(&self) -> Option<XdgPopupId> {
        self.popup_id
    }

    pub fn configured_x(&self) -> i32 {
        self.configured_x
    }

    pub fn configured_y(&self) -> i32 {
        self.configured_y
    }

    pub fn enrolled_in_grab_host(&self) -> bool {
        self.enrolled_in_grab_host
    }

    pub fn reposition_token(&self) -> u32 {
        self.reposition_token
    }

    pub fn take_commands(&mut self) -> Vec<PopupCommand> {
        std::mem::take(&mut self.commands)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_wl::wayland_connection::ConnectionPurpose;
    use std::cell::Cell;
    use std::rc::Rc;
    use wayland_client::protocol::{wl_compositor::WlCompositor, wl_seat::WlSeat};
    use wayland_client::Proxy;
    use wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase;

    struct RecordingHost {
        enrolled: Vec<SurfaceId>,
    }

    impl PopupGrabHost for RecordingHost {
        fn register_popup_surface(&mut self, surface: SurfaceId) {
            self.enrolled.push(surface);
        }

        fn unregister_popup_surface(&mut self, surface: SurfaceId) {
            self.enrolled.retain(|&s| s != surface);
        }
    }

    #[test]
    fn popup_enrolls_with_grab_host_instead_of_xdg_popup_grab() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        conn.handle_global(1, WlCompositor::interface().name, 4);
        conn.handle_global(2, XdgWmBase::interface().name, 6);
        conn.handle_global(3, WlSeat::interface().name, 8);

        let mut host = RecordingHost {
            enrolled: Vec::new(),
        };
        let attached = Rc::new(Cell::new(false));
        let flag = Rc::clone(&attached);

        let mut popup = PopupSurface::new();
        let cfg = PopupSurfaceConfig {
            width: 240,
            height: 180,
            serial: 77,
            grab: true,
            ..PopupSurfaceConfig::default()
        };
        assert!(popup.initialize(
            &mut conn,
            Box::new(move |_| flag.set(true)),
            None,
            cfg,
            Some(&mut host),
        ));
        assert!(attached.get());
        assert!(popup.enrolled_in_grab_host());
        assert_eq!(host.enrolled.len(), 1);
        let cmds = popup.take_commands();
        assert!(!cmds.iter().any(|c| matches!(c, PopupCommand::Grab { .. })));

        assert!(popup.resize(300, 220, false));
        let resize_cmds = popup.take_commands();
        assert!(resize_cmds
            .iter()
            .any(|c| matches!(c, PopupCommand::Reposition { token: 1, .. })));
        assert!(!resize_cmds
            .iter()
            .any(|c| matches!(c, PopupCommand::Commit(_))));

        popup.destroy(&mut conn, Some(&mut host));
        assert!(host.enrolled.is_empty());
    }

    #[test]
    fn child_popup_uses_xdg_grab_without_host_and_fires_dismissed() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        conn.handle_global(1, WlCompositor::interface().name, 4);
        conn.handle_global(2, XdgWmBase::interface().name, 6);
        conn.handle_global(3, WlSeat::interface().name, 8);

        let dismissed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&dismissed);

        let mut child = PopupSurface::new();
        child.set_dismissed_callback(Some(Box::new(move || flag.set(true))));
        let cfg = PopupSurfaceConfig {
            width: 150,
            height: 120,
            serial: 88,
            grab: true,
            ..PopupSurfaceConfig::default()
        };
        assert!(child.initialize_as_child(&mut conn, XdgSurfaceId(1), None, cfg, None));
        let cmds = child.take_commands();
        assert!(cmds
            .iter()
            .any(|c| matches!(c, PopupCommand::Grab { serial: 88, .. })));

        child.handle_popup_configure(10, 20, 160, 130);
        child.handle_xdg_surface_configure(99);
        assert_eq!(child.configured_x(), 10);
        assert_eq!(child.configured_y(), 20);
        assert_eq!(child.surface().width(), 160);

        let pid = child.popup_id().expect("popup id");
        child.handle_popup_done(pid);
        assert!(dismissed.get());
        assert!(!child.surface().is_running());
    }
}
