use std::collections::{HashMap, HashSet};

use wayland_client::{
    backend::ObjectId, protocol::wl_registry::WlRegistry, Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_head_v1::{self, ZwlrOutputHeadV1 as Head},
    zwlr_output_manager_v1::{self, ZwlrOutputManagerV1 as Manager},
    zwlr_output_mode_v1::{self, ZwlrOutputModeV1 as Mode},
};

use crate::core_wl::{
    wayland_connection::{WaylandConnection, WaylandOutputMetadata},
    wayland_extension::AdvertisedGlobal,
};

#[derive(Default)]
pub struct OutputManagementGlobals {
    manager: Option<Manager>,
    heads: HashMap<ObjectId, (Head, WaylandOutputMetadata)>,
    modes: HashSet<Mode>,
    metadata: Vec<WaylandOutputMetadata>,
    serial: Option<u32>,
}

impl OutputManagementGlobals {
    pub fn bind<S: Dispatch<Manager, ()> + 'static>(
        &mut self,
        registry: &WlRegistry,
        advertised: &[AdvertisedGlobal],
        queue: &QueueHandle<S>,
    ) {
        if !self.available() {
            self.manager = super::bind(registry, advertised, queue, 3, 4);
        }
    }

    pub fn available(&self) -> bool {
        self.manager.as_ref().is_some_and(Proxy::is_alive)
    }
    pub fn metadata(&self) -> &[WaylandOutputMetadata] {
        &self.metadata
    }
    pub fn serial(&self) -> Option<u32> {
        self.serial
    }
    pub fn apply(&self, connection: &mut WaylandConnection) {
        connection.apply_output_metadata_slice(&self.metadata);
    }

    fn release_children(&mut self) {
        for mode in self
            .modes
            .drain()
            .filter(|proxy| proxy.is_alive() && proxy.version() >= 3)
        {
            mode.release();
        }
        for (head, _) in self
            .heads
            .drain()
            .map(|(_, head)| head)
            .filter(|(proxy, _)| proxy.is_alive() && proxy.version() >= 3)
        {
            head.release();
        }
        self.metadata.clear();
        self.serial = None;
    }

    pub fn release_globals(&mut self) {
        self.release_children();
        if let Some(manager) = self.manager.take().filter(Proxy::is_alive) {
            manager.stop();
        }
    }
}

impl Drop for OutputManagementGlobals {
    fn drop(&mut self) {
        self.release_globals();
    }
}

impl<S> Dispatch<Manager, (), S> for OutputManagementGlobals
where
    S: AsMut<Self> + Dispatch<Manager, ()> + Dispatch<Head, ()> + 'static,
{
    fn event(
        state: &mut S,
        manager: &Manager,
        event: zwlr_output_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        let state = state.as_mut();
        let current = state.manager.as_ref() == Some(manager);
        match event {
            zwlr_output_manager_v1::Event::Head { head } if current => {
                state
                    .heads
                    .insert(head.id(), (head, WaylandOutputMetadata::default()));
            }
            zwlr_output_manager_v1::Event::Head { head } if head.version() >= 3 => head.release(),
            zwlr_output_manager_v1::Event::Done { serial } if current => {
                state.serial = Some(serial);
                state.metadata = state.heads.values().map(|(_, data)| data.clone()).collect();
                state
                    .metadata
                    .sort_by(|a, b| a.connector_name.cmp(&b.connector_name));
            }
            zwlr_output_manager_v1::Event::Finished if current => {
                state.manager = None;
                state.release_children();
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(S, Manager, [zwlr_output_manager_v1::EVT_HEAD_OPCODE => (Head, ())]);
}

impl<S> Dispatch<Head, (), S> for OutputManagementGlobals
where
    S: AsMut<Self> + Dispatch<Head, ()> + Dispatch<Mode, ()> + 'static,
{
    fn event(
        state: &mut S,
        head: &Head,
        event: zwlr_output_head_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        use zwlr_output_head_v1::Event::*;
        let state = state.as_mut();
        if let Mode { mode } = event {
            if state.heads.contains_key(&head.id()) {
                state.modes.insert(mode);
            } else if mode.version() >= 3 {
                mode.release();
            }
        } else if let Finished = event {
            state.heads.remove(&head.id());
            if head.is_alive() && head.version() >= 3 {
                head.release();
            }
        } else if let Some((_, data)) = state.heads.get_mut(&head.id()) {
            match event {
                Name { name } => data.connector_name = name,
                Make { make } => data.make = make,
                Model { model } => data.model = model,
                SerialNumber { serial_number } => data.serial_number = serial_number,
                Scale { scale } => data.scale_factor = scale,
                Transform { transform } => data.transform = Some(u32::from(transform) as i32),
                _ => {}
            }
        }
    }
    wayland_client::event_created_child!(S, Head, [zwlr_output_head_v1::EVT_MODE_OPCODE => (Mode, ())]);
}

impl<S: AsMut<Self> + Dispatch<Mode, ()>> Dispatch<Mode, (), S> for OutputManagementGlobals {
    fn event(
        state: &mut S,
        mode: &Mode,
        event: zwlr_output_mode_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        if let zwlr_output_mode_v1::Event::Finished = event {
            state.as_mut().modes.remove(mode);
            if mode.is_alive() && mode.version() >= 3 {
                mode.release();
            }
        }
    }
}
