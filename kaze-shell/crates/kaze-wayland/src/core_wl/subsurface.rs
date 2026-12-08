use crate::core_wl::surface::Surface;
use crate::core_wl::wayland_connection::{OutputId, SurfaceId, WaylandConnection};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubsurfaceStacking {
    #[default]
    AboveParent,
    BelowParent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubsurfaceConfig {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub stacking: SubsurfaceStacking,
    pub desynchronized: bool,
}

impl Default for SubsurfaceConfig {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            x: 0,
            y: 0,
            stacking: SubsurfaceStacking::AboveParent,
            desynchronized: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubsurfaceCommand {
    Create {
        surface: SurfaceId,
        parent: SurfaceId,
    },
    SetPosition {
        x: i32,
        y: i32,
    },
    PlaceAbove(SurfaceId),
    PlaceBelow(SurfaceId),
    SetDesync,
    SetSync,
    CommitParent(SurfaceId),
    Destroy,
}

pub struct Subsurface {
    surface: Surface,
    config: SubsurfaceConfig,
    parent_surface: Option<SurfaceId>,
    output: Option<OutputId>,
    created: bool,
    commands: Vec<SubsurfaceCommand>,
}

impl Subsurface {
    pub fn new(config: SubsurfaceConfig) -> Self {
        Self {
            surface: Surface::new(),
            config,
            parent_surface: None,
            output: None,
            created: false,
            commands: Vec::new(),
        }
    }

    pub fn initialize(
        &mut self,
        connection: &mut WaylandConnection,
        parent_surface: SurfaceId,
        output: Option<OutputId>,
    ) -> bool {
        if !connection.has_compositor() || !connection.has_shm() || !connection.has_subcompositor()
        {
            return false;
        }
        if self.config.width == 0 || self.config.height == 0 {
            return false;
        }

        self.parent_surface = Some(parent_surface);
        self.output = output;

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

        self.created = true;
        self.commands.push(SubsurfaceCommand::Create {
            surface: surface_id,
            parent: parent_surface,
        });
        self.commands.push(SubsurfaceCommand::SetPosition {
            x: self.config.x,
            y: self.config.y,
        });
        self.apply_stacking();
        if self.config.desynchronized {
            self.commands.push(SubsurfaceCommand::SetDesync);
        } else {
            self.commands.push(SubsurfaceCommand::SetSync);
        }
        self.commands
            .push(SubsurfaceCommand::CommitParent(parent_surface));

        self.surface.set_running(true);
        self.surface
            .on_configure(self.config.width, self.config.height);
        self.commands
            .push(SubsurfaceCommand::CommitParent(parent_surface));
        true
    }

    pub fn set_position(&mut self, x: i32, y: i32) {
        if self.config.x == x && self.config.y == y {
            return;
        }
        self.config.x = x;
        self.config.y = y;
        if !self.created {
            return;
        }
        let Some(parent) = self.parent_surface else {
            return;
        };
        self.commands.push(SubsurfaceCommand::SetPosition { x, y });
        self.commands.push(SubsurfaceCommand::CommitParent(parent));
    }

    pub fn set_stacking(&mut self, stacking: SubsurfaceStacking) {
        if self.config.stacking == stacking {
            return;
        }
        self.config.stacking = stacking;
        self.apply_stacking();
        if let Some(parent) = self.parent_surface {
            if self.created {
                self.commands.push(SubsurfaceCommand::CommitParent(parent));
            }
        }
    }

    pub fn destroy(&mut self, connection: &mut WaylandConnection) {
        if self.created {
            self.created = false;
            self.commands.push(SubsurfaceCommand::Destroy);
        }
        self.surface.destroy_surface(connection);
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    pub fn surface_mut(&mut self) -> &mut Surface {
        &mut self.surface
    }

    pub fn config(&self) -> SubsurfaceConfig {
        self.config
    }

    pub fn take_commands(&mut self) -> Vec<SubsurfaceCommand> {
        std::mem::take(&mut self.commands)
    }

    fn apply_stacking(&mut self) {
        if !self.created {
            return;
        }
        let Some(parent) = self.parent_surface else {
            return;
        };
        match self.config.stacking {
            SubsurfaceStacking::BelowParent => {
                self.commands.push(SubsurfaceCommand::PlaceBelow(parent));
            }
            SubsurfaceStacking::AboveParent => {
                self.commands.push(SubsurfaceCommand::PlaceAbove(parent));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_wl::wayland_connection::ConnectionPurpose;
    use wayland_client::protocol::{
        wl_compositor::WlCompositor, wl_shm::WlShm, wl_subcompositor::WlSubcompositor,
    };
    use wayland_client::Proxy;

    #[test]
    fn subsurface_requires_globals_and_tracks_position_and_stacking() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        let mut sub = Subsurface::new(SubsurfaceConfig {
            width: 100,
            height: 40,
            x: 5,
            y: 10,
            stacking: SubsurfaceStacking::BelowParent,
            desynchronized: true,
        });
        assert!(!sub.initialize(&mut conn, SurfaceId(1), None));

        conn.handle_global(1, WlCompositor::interface().name, 4);
        conn.handle_global(2, WlShm::interface().name, 1);
        conn.handle_global(3, WlSubcompositor::interface().name, 1);
        assert!(sub.initialize(&mut conn, SurfaceId(1), None));
        assert!(sub.surface().is_running());
        assert_eq!(sub.surface().width(), 100);
        let init_cmds = sub.take_commands();
        assert!(init_cmds.contains(&SubsurfaceCommand::PlaceBelow(SurfaceId(1))));
        assert!(init_cmds.contains(&SubsurfaceCommand::SetDesync));

        sub.set_position(20, 30);
        sub.set_stacking(SubsurfaceStacking::AboveParent);
        let update_cmds = sub.take_commands();
        assert!(update_cmds.contains(&SubsurfaceCommand::SetPosition { x: 20, y: 30 }));
        assert!(update_cmds.contains(&SubsurfaceCommand::PlaceAbove(SurfaceId(1))));
        sub.destroy(&mut conn);
        assert!(!sub.surface().is_running());
    }
}
