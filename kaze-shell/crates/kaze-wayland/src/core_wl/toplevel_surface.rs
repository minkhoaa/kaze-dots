use wayland_protocols::xdg::shell::client::xdg_toplevel::State as XdgToplevelState;

use crate::core_wl::surface::Surface;
use crate::core_wl::wayland_connection::{OutputId, SeatId, SurfaceId, WaylandConnection};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct XdgSurfaceId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct XdgToplevelId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToplevelSurfaceConfig {
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub title: String,
    pub app_id: String,
}

impl Default for ToplevelSurfaceConfig {
    fn default() -> Self {
        Self {
            width: 720,
            height: 480,
            min_width: 0,
            min_height: 0,
            title: String::new(),
            app_id: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToplevelCommand {
    CreateXdgSurface(SurfaceId, XdgSurfaceId),
    CreateToplevel(XdgSurfaceId, XdgToplevelId),
    SetTitle(String),
    SetAppId(String),
    SetMinSize {
        width: i32,
        height: i32,
    },
    AckConfigure(u32),
    Move {
        seat: SeatId,
        serial: u32,
    },
    Resize {
        seat: SeatId,
        serial: u32,
        edges: u32,
    },
    SetMinimized,
    SetMaximized,
    UnsetMaximized,
    SetFullscreen,
    UnsetFullscreen,
    ShowWindowMenu {
        seat: SeatId,
        serial: u32,
        x: i32,
        y: i32,
    },
    DestroyToplevel(XdgToplevelId),
    DestroyXdgSurface(XdgSurfaceId),
}

pub type ClosedCallback = Box<dyn FnMut()>;
pub type RoleCreatedCallback = Box<dyn FnMut(XdgToplevelId)>;
pub type RoleDestroyingCallback = Box<dyn FnMut()>;

pub struct ToplevelSurface {
    surface: Surface,
    xdg_surface_id: Option<XdgSurfaceId>,
    toplevel_id: Option<XdgToplevelId>,
    closed_callback: Option<ClosedCallback>,
    role_created_callback: Option<RoleCreatedCallback>,
    role_destroying_callback: Option<RoleDestroyingCallback>,
    pending_width: u32,
    pending_height: u32,
    last_toplevel_width: i32,
    last_toplevel_height: i32,
    maximized: bool,
    fullscreen: bool,
    activated: bool,
    pending_maximized: bool,
    pending_fullscreen: bool,
    pending_activated: bool,
    commands: Vec<ToplevelCommand>,
}

impl Default for ToplevelSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl ToplevelSurface {
    pub fn new() -> Self {
        Self {
            surface: Surface::new(),
            xdg_surface_id: None,
            toplevel_id: None,
            closed_callback: None,
            role_created_callback: None,
            role_destroying_callback: None,
            pending_width: 0,
            pending_height: 0,
            last_toplevel_width: 0,
            last_toplevel_height: 0,
            maximized: false,
            fullscreen: false,
            activated: false,
            pending_maximized: false,
            pending_fullscreen: false,
            pending_activated: false,
            commands: Vec::new(),
        }
    }

    pub fn initialize(
        &mut self,
        connection: &mut WaylandConnection,
        output: Option<OutputId>,
        config: &ToplevelSurfaceConfig,
    ) -> bool {
        if self.surface.surface_id().is_some() || !connection.has_xdg_shell() {
            return false;
        }
        if !self.surface.create_wl_surface(connection) {
            return false;
        }
        let Some(surface_id) = self.surface.surface_id() else {
            return false;
        };

        let mut buffer_scale = 1;
        if let Some(out_id) = output {
            if let Some(out) = connection.find_output(out_id) {
                buffer_scale = out.scale;
            }
            connection.register_surface_output(surface_id, out_id);
        }
        self.surface.set_buffer_scale(buffer_scale);

        self.pending_width = config.width.max(1);
        self.pending_height = config.height.max(1);
        self.last_toplevel_width = 0;
        self.last_toplevel_height = 0;
        self.maximized = false;
        self.fullscreen = false;
        self.activated = false;
        self.pending_maximized = false;
        self.pending_fullscreen = false;
        self.pending_activated = false;

        let xdg_id = XdgSurfaceId(connection.allocate_id());
        let toplevel_id = XdgToplevelId(connection.allocate_id());
        self.xdg_surface_id = Some(xdg_id);
        self.toplevel_id = Some(toplevel_id);
        self.commands
            .push(ToplevelCommand::CreateXdgSurface(surface_id, xdg_id));
        self.commands
            .push(ToplevelCommand::CreateToplevel(xdg_id, toplevel_id));

        if !config.title.is_empty() {
            self.commands
                .push(ToplevelCommand::SetTitle(config.title.clone()));
        }
        if !config.app_id.is_empty() {
            self.commands
                .push(ToplevelCommand::SetAppId(config.app_id.clone()));
        }
        if config.min_width > 0 || config.min_height > 0 {
            self.commands.push(ToplevelCommand::SetMinSize {
                width: config.min_width as i32,
                height: config.min_height as i32,
            });
        }

        self.surface.set_running(true);
        let mut cb = self.role_created_callback.take();
        if let Some(f) = &mut cb {
            f(toplevel_id);
        }
        if self.role_created_callback.is_none() {
            self.role_created_callback = cb;
        }

        if !self.surface.is_running() {
            self.destroy_role_objects();
            self.surface.destroy_surface(connection);
            return false;
        }

        self.surface.commit();
        true
    }

    pub fn set_closed_callback(&mut self, callback: Option<ClosedCallback>) {
        self.closed_callback = callback;
    }

    pub fn set_role_lifecycle_callbacks(
        &mut self,
        created: Option<RoleCreatedCallback>,
        destroying: Option<RoleDestroyingCallback>,
    ) -> Result<(), &'static str> {
        if self.toplevel_id.is_some() {
            return Err("toplevel role hooks must be registered before initialization");
        }
        self.role_created_callback = created;
        self.role_destroying_callback = destroying;
        Ok(())
    }

    pub fn set_min_size(&mut self, min_width: u32, min_height: u32) {
        if self.toplevel_id.is_some() {
            self.commands.push(ToplevelCommand::SetMinSize {
                width: min_width as i32,
                height: min_height as i32,
            });
        }
    }

    pub fn begin_move(&mut self, connection: &WaylandConnection, serial: u32) {
        if let (Some(_), Some(seat)) = (self.toplevel_id, connection.seat_id()) {
            if serial != 0 {
                self.commands.push(ToplevelCommand::Move { seat, serial });
            }
        }
    }

    pub fn begin_resize(&mut self, connection: &WaylandConnection, serial: u32, edges: u32) {
        if let (Some(_), Some(seat)) = (self.toplevel_id, connection.seat_id()) {
            if serial != 0 {
                self.commands.push(ToplevelCommand::Resize {
                    seat,
                    serial,
                    edges,
                });
            }
        }
    }

    pub fn minimize(&mut self) {
        if self.toplevel_id.is_some() {
            self.commands.push(ToplevelCommand::SetMinimized);
        }
    }

    pub fn toggle_maximized(&mut self) {
        if self.toplevel_id.is_none() {
            return;
        }
        if self.maximized {
            self.commands.push(ToplevelCommand::UnsetMaximized);
        } else {
            self.commands.push(ToplevelCommand::SetMaximized);
        }
    }

    pub fn toggle_fullscreen(&mut self) {
        if self.toplevel_id.is_none() {
            return;
        }
        if self.fullscreen {
            self.commands.push(ToplevelCommand::UnsetFullscreen);
        } else {
            self.commands.push(ToplevelCommand::SetFullscreen);
        }
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        if self.toplevel_id.is_some() {
            self.commands.push(ToplevelCommand::SetTitle(title.into()));
        }
    }

    pub fn show_window_menu(
        &mut self,
        connection: &WaylandConnection,
        serial: u32,
        x: i32,
        y: i32,
    ) {
        if let (Some(_), Some(seat)) = (self.toplevel_id, connection.seat_id()) {
            if serial != 0 {
                self.commands
                    .push(ToplevelCommand::ShowWindowMenu { seat, serial, x, y });
            }
        }
    }

    pub fn close(&mut self) {
        if !self.surface.is_running() {
            return;
        }
        self.surface.set_running(false);
        let mut cb = self.closed_callback.take();
        if let Some(f) = &mut cb {
            f();
        }
        if self.closed_callback.is_none() {
            self.closed_callback = cb;
        }
    }

    pub fn handle_toplevel_configure(&mut self, width: i32, height: i32, states: &[u32]) {
        self.last_toplevel_width = width;
        self.last_toplevel_height = height;
        self.pending_maximized = states.contains(&(XdgToplevelState::Maximized as u32));
        self.pending_fullscreen = states.contains(&(XdgToplevelState::Fullscreen as u32));
        self.pending_activated = states.contains(&(XdgToplevelState::Activated as u32));
        if width > 0 {
            self.pending_width = width as u32;
        }
        if height > 0 {
            self.pending_height = height as u32;
        }
    }

    pub fn handle_xdg_surface_configure(&mut self, serial: u32) {
        self.commands.push(ToplevelCommand::AckConfigure(serial));
        let mut width = self.pending_width;
        let mut height = self.pending_height;
        if self.last_toplevel_width > 0 {
            width = self.last_toplevel_width as u32;
        }
        if self.last_toplevel_height > 0 {
            height = self.last_toplevel_height as u32;
        }
        self.maximized = self.pending_maximized;
        self.fullscreen = self.pending_fullscreen;
        self.activated = self.pending_activated;
        self.surface.on_configure(width.max(1), height.max(1));
    }

    pub fn handle_toplevel_close(&mut self) {
        self.close();
    }

    pub fn destroy(&mut self, connection: &mut WaylandConnection) {
        self.destroy_role_objects();
        self.surface.destroy_surface(connection);
    }

    fn destroy_role_objects(&mut self) {
        if let Some(id) = self.toplevel_id.take() {
            let mut cb = self.role_destroying_callback.take();
            if let Some(f) = &mut cb {
                f();
            }
            if self.role_destroying_callback.is_none() {
                self.role_destroying_callback = cb;
            }
            self.commands.push(ToplevelCommand::DestroyToplevel(id));
        }
        if let Some(id) = self.xdg_surface_id.take() {
            self.commands.push(ToplevelCommand::DestroyXdgSurface(id));
        }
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

    pub fn xdg_toplevel_id(&self) -> Option<XdgToplevelId> {
        self.toplevel_id
    }

    pub fn maximized(&self) -> bool {
        self.maximized
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn activated(&self) -> bool {
        self.activated
    }

    pub fn take_commands(&mut self) -> Vec<ToplevelCommand> {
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

    #[test]
    fn toplevel_lifecycle_states_and_commands_work() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        conn.handle_global(1, WlCompositor::interface().name, 4);
        conn.handle_global(2, XdgWmBase::interface().name, 6);
        conn.handle_global(3, WlSeat::interface().name, 8);

        let created = Rc::new(Cell::new(false));
        let destroyed = Rc::new(Cell::new(false));
        let closed = Rc::new(Cell::new(0usize));

        let mut win = ToplevelSurface::new();
        let c_flag = Rc::clone(&created);
        let d_flag = Rc::clone(&destroyed);
        assert!(win
            .set_role_lifecycle_callbacks(
                Some(Box::new(move |_| c_flag.set(true))),
                Some(Box::new(move || d_flag.set(true))),
            )
            .is_ok());
        let closed_count = Rc::clone(&closed);
        win.set_closed_callback(Some(Box::new(move || {
            closed_count.set(closed_count.get() + 1)
        })));

        let cfg = ToplevelSurfaceConfig {
            width: 800,
            height: 600,
            min_width: 320,
            min_height: 240,
            title: "Settings".to_owned(),
            app_id: "org.kaze.settings".to_owned(),
        };
        assert!(win.initialize(&mut conn, None, &cfg));
        assert!(created.get());
        assert!(win.set_role_lifecycle_callbacks(None, None).is_err());

        win.handle_toplevel_configure(
            1024,
            768,
            &[
                XdgToplevelState::Maximized as u32,
                XdgToplevelState::Activated as u32,
            ],
        );
        win.handle_xdg_surface_configure(55);
        assert!(win.maximized());
        assert!(win.activated());
        assert!(!win.fullscreen());
        assert_eq!(win.surface().width(), 1024);
        assert_eq!(win.surface().height(), 768);

        win.toggle_maximized();
        win.toggle_fullscreen();
        win.begin_move(&conn, 12);
        let cmds = win.take_commands();
        assert!(cmds.contains(&ToplevelCommand::AckConfigure(55)));
        assert!(cmds.contains(&ToplevelCommand::UnsetMaximized));
        assert!(cmds.contains(&ToplevelCommand::SetFullscreen));
        assert!(cmds
            .iter()
            .any(|c| matches!(c, ToplevelCommand::Move { serial: 12, .. })));

        win.handle_toplevel_close();
        win.handle_toplevel_close();
        assert_eq!(closed.get(), 1);

        win.destroy(&mut conn);
        assert!(destroyed.get());
    }
}
