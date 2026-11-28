use crate::UiState;
use kaze_core::{MonitorState, WindowGeometry, WorkspaceState};
use kaze_wm::Snapshot;
use std::collections::BTreeMap;
use wayland_client::{
    backend::ObjectId, globals::GlobalList, protocol::wl_output::WlOutput, Connection, Dispatch,
    Proxy, QueueHandle,
};

mod protocol {
    use ::wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/dwl-ipc-unstable-v2.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/dwl-ipc-unstable-v2.xml");
}
use protocol::{
    zdwl_ipc_manager_v2::{self as manager, ZdwlIpcManagerV2},
    zdwl_ipc_output_v2::{self as output, ZdwlIpcOutputV2},
};

#[derive(Default)]
pub(crate) struct Dwl {
    manager: Option<ZdwlIpcManagerV2>,
    tag_count: u32,
    outputs: BTreeMap<u32, Output>,
}
struct Output {
    handle: ZdwlIpcOutputV2,
    output: WlOutput,
    focused: bool,
    title: String,
    app_id: String,
    tags: BTreeMap<u32, (u32, u32)>,
}

impl Dwl {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<UiState>) -> Self {
        Self {
            manager: globals.bind(qh, 1..=1, ()).ok(),
            ..Self::default()
        }
    }
    pub fn is_available(&self) -> bool {
        self.manager.is_some()
    }

    pub fn add(&mut self, qh: &QueueHandle<UiState>, output: WlOutput) {
        if let Some(manager) = &self.manager {
            let id = output.id().protocol_id();
            self.outputs.entry(id).or_insert_with(|| Output {
                handle: manager.get_output(&output, qh, id),
                output,
                focused: false,
                title: String::new(),
                app_id: String::new(),
                tags: BTreeMap::new(),
            });
        }
    }
    pub fn remove(&mut self, output: &ObjectId) {
        if let Some(output) = self.outputs.remove(&output.protocol_id()) {
            output.handle.release();
        }
    }
    pub fn activate(&self, id: i32) -> bool {
        self.outputs
            .iter()
            .find_map(|(&output_id, output)| {
                let tag = (id as u32) & 31;
                (dwl_id(output_id, tag) == id && tag < self.tag_count).then_some((output, tag))
            })
            .is_some_and(|(output, tag)| {
                output.handle.set_tags(1 << tag, 0);
                true
            })
    }
    pub fn snapshot(&self, out: &mut Snapshot, name_of: impl Fn(&WlOutput) -> Option<String>) {
        for (&output_id, output) in &self.outputs {
            let Some(name) = name_of(&output.output) else {
                continue;
            };
            let mut active = 0;
            for tag in 0..self.tag_count {
                let id = dwl_id(output_id, tag);
                let (flags, clients) = output.tags.get(&tag).copied().unwrap_or_default();
                if active == 0 && flags & 1 != 0 {
                    active = id;
                }
                out.workspaces.push(WorkspaceState {
                    id,
                    name: (tag + 1).to_string(),
                    monitor: name.clone(),
                    windows: clients,
                    urgent: flags & 2 != 0,
                });
            }
            if active != 0 && (out.active_workspace_id == 0 || output.focused) {
                out.active_workspace_id = active;
            }
            out.monitors.push(MonitorState {
                name: name.clone(),
                focused: output.focused,
                active_workspace_id: active,
                ..Default::default()
            });
            if output.focused {
                out.focused_monitor = Some(name.clone());
                if !output.app_id.is_empty() || !output.title.is_empty() {
                    let address = format!("dwl:{output_id}");
                    out.active_window = Some(address.clone());
                    out.windows.push(WindowGeometry {
                        address,
                        class: output.app_id.clone(),
                        title: output.title.clone(),
                        monitor: name,
                        workspace_id: active,
                        focused: true,
                        ..Default::default()
                    });
                }
            }
        }
    }
}
fn dwl_id(output: u32, tag: u32) -> i32 {
    ((0x5000_0000 | ((output & 0x007f_ffff) << 5)) | tag) as i32
}

impl Dispatch<ZdwlIpcManagerV2, ()> for UiState {
    fn event(
        state: &mut Self,
        _: &ZdwlIpcManagerV2,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Tags { amount } = event {
            state.wm.dwl.tag_count = amount.min(32);
            state.notify_wm();
        }
    }
}
impl Dispatch<ZdwlIpcOutputV2, u32> for UiState {
    fn event(
        state: &mut Self,
        _: &ZdwlIpcOutputV2,
        event: output::Event,
        output: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.wm.dwl.outputs.get_mut(output) else {
            return;
        };
        match event {
            output::Event::Active { active } => output.focused = active != 0,
            output::Event::Tag {
                tag,
                state,
                clients,
                ..
            } if tag < 32 => {
                output.tags.insert(tag, (state, clients));
            }
            output::Event::Title { title } => output.title = title,
            output::Event::Appid { appid } => output.app_id = appid,
            output::Event::Frame => state.notify_wm(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn per_output_tags_do_not_alias() {
        use super::dwl_id;
        for tag in 0..32 {
            assert_ne!(dwl_id(1, tag), dwl_id(2, tag));
            assert_eq!(dwl_id(1, tag) as u32 & 31, tag);
        }
    }
}
