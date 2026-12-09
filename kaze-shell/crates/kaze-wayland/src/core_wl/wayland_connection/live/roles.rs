use wayland_client::protocol::wl_subsurface::WlSubsurface;
use wayland_protocols::xdg::shell::client::{
    xdg_popup::{self, XdgPopup},
    xdg_positioner::{self, XdgPositioner},
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
};

use super::*;
use crate::core_wl::{
    popup_parent_attach::XdgPopupId,
    popup_surface::{PopupCommand, PopupSurfaceConfig},
    subsurface::SubsurfaceCommand,
    toplevel_surface::{ToplevelCommand, XdgSurfaceId, XdgToplevelId},
};

#[derive(Debug)]
pub enum RoleEvent {
    XdgConfigure(SurfaceId, u32),
    ToplevelConfigure(SurfaceId, i32, i32, Vec<u32>),
    ToplevelClose(SurfaceId),
    PopupConfigure(SurfaceId, i32, i32, i32, i32),
    PopupDone(SurfaceId, XdgPopupId),
    PopupRepositioned(SurfaceId, u32),
}

#[derive(Default)]
pub(super) struct Roles {
    xdg: HashMap<XdgSurfaceId, XdgSurface>,
    top: HashMap<XdgToplevelId, XdgToplevel>,
    popup: HashMap<XdgPopupId, XdgPopup>,
    sub: HashMap<SurfaceId, WlSubsurface>,
    events: VecDeque<RoleEvent>,
}

fn missing(role: &str) -> WaylandError {
    WaylandError::DispatchFailed(format!("missing {role}"))
}

impl WaylandConnection {
    pub fn take_role_events(&mut self) -> impl Iterator<Item = RoleEvent> + '_ {
        self.wire.roles.events.drain(..)
    }
    pub fn live_popup(&self, id: XdgPopupId) -> Option<&XdgPopup> {
        self.wire.roles.popup.get(&id)
    }
    pub fn live_toplevel(&self, id: XdgToplevelId) -> Option<&XdgToplevel> {
        self.wire.roles.top.get(&id)
    }

    fn create_xdg(
        &mut self,
        surface: SurfaceId,
        xdg: XdgSurfaceId,
        queue: &QueueHandle<Self>,
    ) -> Result<(), WaylandError> {
        let proxy = self
            .wire
            .globals
            .xdg_shell
            .as_ref()
            .ok_or_else(|| missing("xdg shell"))?
            .get_xdg_surface(
                self.live_surface(surface)
                    .ok_or_else(|| missing("wl_surface"))?,
                queue,
                surface,
            );
        self.wire.roles.xdg.insert(xdg, proxy);
        Ok(())
    }

    fn live_seat(&self, id: SeatId) -> Option<&WlSeat> {
        (self.seat_id() == Some(id))
            .then_some(self.wire.globals.seat.as_ref())
            .flatten()
    }

    pub fn wire_toplevel_commands(
        &mut self,
        surface_id: SurfaceId,
        xdg_id: XdgSurfaceId,
        toplevel_id: XdgToplevelId,
        commands: impl IntoIterator<Item = ToplevelCommand>,
    ) -> Result<(), WaylandError> {
        let queue = self
            .queue_handle()
            .ok_or_else(|| missing("Wayland queue"))?;
        for command in commands {
            use ToplevelCommand::*;
            match command {
                CreateXdgSurface(surface, xdg) => self.create_xdg(surface, xdg, &queue)?,
                CreateToplevel(xdg, role) => {
                    let toplevel = self
                        .wire
                        .roles
                        .xdg
                        .get(&xdg)
                        .ok_or_else(|| missing("xdg surface"))?
                        .get_toplevel(&queue, surface_id);
                    self.wire.roles.top.insert(role, toplevel);
                }
                DestroyToplevel(id) => {
                    if let Some(p) = self.wire.roles.top.remove(&id) {
                        p.destroy();
                    }
                }
                DestroyXdgSurface(id) => {
                    if let Some(p) = self.wire.roles.xdg.remove(&id) {
                        p.destroy();
                    }
                }
                AckConfigure(serial) => self
                    .wire
                    .roles
                    .xdg
                    .get(&xdg_id)
                    .ok_or_else(|| missing("xdg surface"))?
                    .ack_configure(serial),
                command => {
                    let proxy = self
                        .wire
                        .roles
                        .top
                        .get(&toplevel_id)
                        .ok_or_else(|| missing("xdg toplevel"))?;
                    match command {
                        SetTitle(title) if !title.contains('\0') => proxy.set_title(title),
                        SetAppId(id) if !id.contains('\0') => proxy.set_app_id(id),
                        SetMinSize { width, height } => {
                            proxy.set_min_size(width.max(0), height.max(0))
                        }
                        Move { seat, serial } => {
                            if let Some(seat) = self.live_seat(seat) {
                                proxy._move(seat, serial);
                            }
                        }
                        Resize {
                            seat,
                            serial,
                            edges,
                        } => {
                            if let (Some(seat), Ok(edge)) = (
                                self.live_seat(seat),
                                xdg_toplevel::ResizeEdge::try_from(edges),
                            ) {
                                proxy.resize(seat, serial, edge);
                            }
                        }
                        SetMinimized => proxy.set_minimized(),
                        SetMaximized => proxy.set_maximized(),
                        UnsetMaximized => proxy.unset_maximized(),
                        SetFullscreen => proxy.set_fullscreen(None),
                        UnsetFullscreen => proxy.unset_fullscreen(),
                        ShowWindowMenu { seat, serial, x, y } => {
                            if let Some(seat) = self.live_seat(seat) {
                                proxy.show_window_menu(seat, serial, x, y);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    fn positioner(
        &self,
        config: PopupSurfaceConfig,
        queue: &QueueHandle<Self>,
    ) -> Result<XdgPositioner, WaylandError> {
        let positioner = self
            .wire
            .globals
            .xdg_shell
            .as_ref()
            .ok_or_else(|| missing("xdg shell"))?
            .create_positioner(queue, ());
        let dimension = |value: u32| value.clamp(1, i32::MAX as u32) as i32;
        positioner.set_size(dimension(config.width), dimension(config.height));
        positioner.set_anchor_rect(
            config.anchor_x,
            config.anchor_y,
            config.anchor_width.max(1),
            config.anchor_height.max(1),
        );
        if let Ok(anchor) = xdg_positioner::Anchor::try_from(config.anchor) {
            positioner.set_anchor(anchor);
        }
        if let Ok(gravity) = xdg_positioner::Gravity::try_from(config.gravity) {
            positioner.set_gravity(gravity);
        }
        positioner.set_constraint_adjustment(
            xdg_positioner::ConstraintAdjustment::from_bits_truncate(config.constraint_adjustment),
        );
        positioner.set_offset(config.offset_x, config.offset_y);
        if positioner.version() >= 3 {
            if config.reactive {
                positioner.set_reactive();
            }
            if config.parent_width > 0 && config.parent_height > 0 {
                positioner.set_parent_size(config.parent_width, config.parent_height);
            }
        }
        Ok(positioner)
    }

    pub fn wire_popup_commands(
        &mut self,
        surface: SurfaceId,
        xdg: XdgSurfaceId,
        commands: impl IntoIterator<Item = PopupCommand>,
        mut attach: impl FnMut(XdgPopupId, &XdgPopup),
    ) -> Result<(), WaylandError> {
        let queue = self
            .queue_handle()
            .ok_or_else(|| missing("Wayland queue"))?;
        for command in commands {
            use PopupCommand::*;
            match command {
                CreateXdgSurface(surface, xdg) => self.create_xdg(surface, xdg, &queue)?,
                CreatePopup {
                    xdg_surface,
                    parent,
                    popup,
                    config,
                } => {
                    let target = self
                        .wire
                        .roles
                        .xdg
                        .get(&xdg_surface)
                        .ok_or_else(|| missing("xdg surface"))?;
                    let parent = parent
                        .map(|id| {
                            self.wire
                                .roles
                                .xdg
                                .get(&id)
                                .ok_or_else(|| missing("xdg popup parent"))
                        })
                        .transpose()?;
                    let positioner = self.positioner(config, &queue)?;
                    let role = target.get_popup(parent, &positioner, &queue, (surface, popup));
                    positioner.destroy();
                    if parent.is_none() {
                        attach(popup, &role);
                    }
                    self.wire.roles.popup.insert(popup, role);
                }
                Grab {
                    popup,
                    seat,
                    serial,
                } => {
                    if let Some(seat) = self.live_seat(seat) {
                        self.wire
                            .roles
                            .popup
                            .get(&popup)
                            .ok_or_else(|| missing("xdg popup"))?
                            .grab(seat, serial);
                    }
                }
                Reposition {
                    popup,
                    config,
                    token,
                } => {
                    let proxy = self
                        .wire
                        .roles
                        .popup
                        .get(&popup)
                        .ok_or_else(|| missing("xdg popup"))?;
                    if proxy.version() >= 3 {
                        let positioner = self.positioner(config, &queue)?;
                        proxy.reposition(&positioner, token);
                        positioner.destroy();
                    }
                }
                AckConfigure(serial) => self
                    .wire
                    .roles
                    .xdg
                    .get(&xdg)
                    .ok_or_else(|| missing("xdg surface"))?
                    .ack_configure(serial),
                Commit(surface) => self
                    .live_surface(surface)
                    .ok_or_else(|| missing("wl_surface"))?
                    .commit(),
                DestroyPopup(id) => {
                    if let Some(p) = self.wire.roles.popup.remove(&id) {
                        p.destroy();
                    }
                }
                DestroyXdgSurface(id) => {
                    if let Some(p) = self.wire.roles.xdg.remove(&id) {
                        p.destroy();
                    }
                }
            }
        }
        Ok(())
    }

    pub fn wire_subsurface_commands(
        &mut self,
        surface: SurfaceId,
        commands: impl IntoIterator<Item = SubsurfaceCommand>,
    ) -> Result<(), WaylandError> {
        let queue = self
            .queue_handle()
            .ok_or_else(|| missing("Wayland queue"))?;
        for command in commands {
            use SubsurfaceCommand::*;
            match command {
                Create { surface, parent } => {
                    let proxy = self
                        .wire
                        .globals
                        .subcompositor
                        .as_ref()
                        .ok_or_else(|| missing("wl_subcompositor"))?
                        .get_subsurface(
                            self.live_surface(surface)
                                .ok_or_else(|| missing("wl_surface"))?,
                            self.live_surface(parent)
                                .ok_or_else(|| missing("parent wl_surface"))?,
                            &queue,
                            (),
                        );
                    self.wire.roles.sub.insert(surface, proxy);
                }
                Destroy => {
                    if let Some(proxy) = self.wire.roles.sub.remove(&surface) {
                        proxy.destroy();
                    }
                }
                CommitParent(parent) => self
                    .live_surface(parent)
                    .ok_or_else(|| missing("parent wl_surface"))?
                    .commit(),
                command => {
                    let proxy = self
                        .wire
                        .roles
                        .sub
                        .get(&surface)
                        .ok_or_else(|| missing("wl_subsurface"))?;
                    match command {
                        SetPosition { x, y } => proxy.set_position(x, y),
                        PlaceAbove(sibling) => proxy.place_above(
                            self.live_surface(sibling)
                                .ok_or_else(|| missing("sibling wl_surface"))?,
                        ),
                        PlaceBelow(sibling) => proxy.place_below(
                            self.live_surface(sibling)
                                .ok_or_else(|| missing("sibling wl_surface"))?,
                        ),
                        SetDesync => proxy.set_desync(),
                        SetSync => proxy.set_sync(),
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
}

impl Dispatch<XdgSurface, SurfaceId> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &XdgSurface,
        event: xdg_surface::Event,
        id: &SurfaceId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state.wire.roles.xdg.values().any(|active| active == proxy) {
            return;
        }
        if let xdg_surface::Event::Configure { serial } = event {
            state
                .wire
                .roles
                .events
                .push_back(RoleEvent::XdgConfigure(*id, serial));
        }
    }
}

impl Dispatch<XdgToplevel, SurfaceId> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &XdgToplevel,
        event: xdg_toplevel::Event,
        id: &SurfaceId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state.wire.roles.top.values().any(|active| active == proxy) {
            return;
        }
        let event = match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => RoleEvent::ToplevelConfigure(
                *id,
                width,
                height,
                states
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(u32::from_ne_bytes)
                    .collect(),
            ),
            xdg_toplevel::Event::Close => RoleEvent::ToplevelClose(*id),
            _ => return,
        };
        state.wire.roles.events.push_back(event);
    }
}

impl Dispatch<XdgPopup, (SurfaceId, XdgPopupId)> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &XdgPopup,
        event: xdg_popup::Event,
        id: &(SurfaceId, XdgPopupId),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.wire.roles.popup.get(&id.1) != Some(proxy) {
            return;
        }
        use xdg_popup::Event::*;
        let event = match event {
            Configure {
                x,
                y,
                width,
                height,
            } => RoleEvent::PopupConfigure(id.0, x, y, width, height),
            PopupDone => RoleEvent::PopupDone(id.0, id.1),
            Repositioned { token } => RoleEvent::PopupRepositioned(id.0, token),
            _ => return,
        };
        state.wire.roles.events.push_back(event);
    }
}

wayland_client::delegate_noop!(WaylandConnection: ignore XdgPositioner);
wayland_client::delegate_noop!(WaylandConnection: ignore WlSubsurface);
