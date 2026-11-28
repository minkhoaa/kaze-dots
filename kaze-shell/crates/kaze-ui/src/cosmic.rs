use super::{Group, UiState, Workspace, WorkspaceHandle};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::State;

mod protocol {
    use ::wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/cosmic-workspace-unstable-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/cosmic-workspace-unstable-v1.xml");
}
use protocol::zcosmic_workspace_group_handle_v1::{
    self as group, ZcosmicWorkspaceGroupHandleV1 as CosmicGroup,
};
pub(super) use protocol::{
    zcosmic_workspace_handle_v1::{self as workspace, ZcosmicWorkspaceHandleV1 as CosmicWorkspace},
    zcosmic_workspace_manager_v1::{self as manager, ZcosmicWorkspaceManagerV1 as CosmicManager},
};

impl Dispatch<CosmicManager, ()> for UiState {
    fn event(
        state: &mut Self,
        _: &CosmicManager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::WorkspaceGroup { workspace_group } => {
                state
                    .wm
                    .groups
                    .insert(workspace_group.id(), Group::default());
            }
            manager::Event::Done => state.notify_wm(),
            manager::Event::Finished => {
                state.wm.cosmic = None;
                state.wm.workspaces.clear();
                state.wm.groups.clear();
                state.notify_wm();
            }
        }
    }
    wayland_client::event_created_child!(UiState, CosmicManager, [manager::EVT_WORKSPACE_GROUP_OPCODE => (CosmicGroup, ())]);
}

impl Dispatch<CosmicGroup, ()> for UiState {
    fn event(
        state: &mut Self,
        proxy: &CosmicGroup,
        event: group::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(group) = state.wm.groups.get_mut(&proxy.id()) else {
            return;
        };
        match event {
            group::Event::OutputEnter { output } if !group.outputs.contains(&output) => {
                group.outputs.push(output)
            }
            group::Event::OutputLeave { output } => group.outputs.retain(|known| known != &output),
            group::Event::Workspace { workspace } => {
                group.workspaces.insert(workspace.id());
                state.wm.workspaces.insert(
                    workspace.id(),
                    Workspace {
                        handle: WorkspaceHandle::Cosmic(workspace),
                        name: String::new(),
                        coordinate: None,
                        flags: State::empty(),
                        activate: false,
                    },
                );
            }
            group::Event::Remove => {
                state.wm.groups.remove(&proxy.id());
                proxy.destroy();
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(UiState, CosmicGroup, [group::EVT_WORKSPACE_OPCODE => (CosmicWorkspace, ())]);
}

impl Dispatch<CosmicWorkspace, ()> for UiState {
    fn event(
        state: &mut Self,
        proxy: &CosmicWorkspace,
        event: workspace::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(ws) = state.wm.workspaces.get_mut(&proxy.id()) else {
            return;
        };
        match event {
            workspace::Event::Name { name } => ws.name = name,
            workspace::Event::Coordinates { coordinates } => {
                ws.coordinate = coordinates
                    .get(..4)
                    .and_then(|word| word.try_into().ok())
                    .map(u32::from_ne_bytes)
            }
            workspace::Event::State { state } => ws.flags = decode_flags(&state),
            workspace::Event::Capabilities { capabilities } => {
                ws.activate = capabilities
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|word| u32::from_ne_bytes(*word) == 1)
            }
            workspace::Event::Remove => {
                state.wm.workspaces.remove(&proxy.id());
                for group in state.wm.groups.values_mut() {
                    group.workspaces.remove(&proxy.id());
                }
                proxy.destroy();
            }
        }
    }
}

fn decode_flags(bytes: &[u8]) -> State {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .fold(State::empty(), |state, word| {
            state
                | match u32::from_ne_bytes(*word) {
                    0 => State::Active,
                    1 => State::Urgent,
                    2 => State::Hidden,
                    _ => State::empty(),
                }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_legacy_workspace_word_array_not_bitmask() {
        assert_eq!(
            decode_flags(&[0_u32.to_ne_bytes(), 2_u32.to_ne_bytes()].concat()),
            State::Active | State::Hidden
        );
    }
}
