use std::collections::BTreeMap;

use crate::compositor_detect::CompositorKind;
use crate::dwl::dwl_workspace_backend as dwl;
use crate::ext_workspace::ext_workspace_backend as ext;
use crate::kde::{kwin_active_window, kwin_workspace_backend as kde};
use crate::labwc::labwc_workspace_backend as labwc;
use crate::workspace_backend::{Workspace, WorkspaceWindow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaylandBackend {
    ExtWorkspace,
    Dwl,
    Kde,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceRequest {
    Ext([ext::Request; 2]),
    Dwl(dwl::SetTags),
    Kde(kde::Request),
}

#[derive(Default)]
pub struct WaylandWorkspaces {
    pub ext: ext::Backend,
    pub dwl: dwl::Backend,
    pub kde: kde::Backend,
    pub kwin: kwin_active_window::ActiveWindow,
    pub labwc: labwc::Backend,
    outputs: BTreeMap<u64, String>,
    dwl_available: bool,
}

impl WaylandWorkspaces {
    pub fn set_dwl_available(&mut self, available: bool) {
        self.dwl_available = available;
        if !available {
            self.dwl = dwl::Backend::default();
        }
    }

    pub fn set_output(&mut self, handle: u64, name: String) {
        self.outputs.insert(handle, name);
    }
    pub fn remove_output(&mut self, handle: u64) -> Option<u64> {
        self.outputs.remove(&handle);
        self.dwl.remove_output(handle)
    }

    pub fn backend(&self, kind: CompositorKind) -> Option<WaylandBackend> {
        use WaylandBackend::*;
        if kind == CompositorKind::Kde && self.kde.available() {
            Some(Kde)
        } else if kind == CompositorKind::Dwl && self.dwl_available {
            Some(Dwl)
        } else if self.ext.available() {
            Some(ExtWorkspace)
        } else if self.dwl_available && kind != CompositorKind::Mango {
            Some(Dwl)
        } else {
            None
        }
    }

    pub fn workspaces(&self, kind: CompositorKind, output: Option<u64>) -> Vec<Workspace> {
        match self.backend(kind) {
            Some(WaylandBackend::ExtWorkspace) => {
                let mut workspaces = self.ext.workspaces(output);
                if let Some(name) = output.and_then(|id| self.outputs.get(&id)) {
                    for ws in &mut workspaces {
                        ws.output.clone_from(name);
                    }
                }
                if kind == CompositorKind::Labwc {
                    self.labwc.apply(&mut workspaces);
                }
                workspaces
            }
            Some(WaylandBackend::Dwl) => self.dwl.workspaces(output),
            Some(WaylandBackend::Kde) => {
                let name = output
                    .and_then(|id| self.outputs.get(&id))
                    .map(String::as_str);
                let windows = self.kwin.windows(name);
                let mut workspaces = self.kde.workspaces(name);
                for ws in &mut workspaces {
                    ws.occupied = windows.iter().any(|win| win.workspace_key == ws.id);
                }
                workspaces
            }
            None => vec![],
        }
    }

    pub fn activate(
        &self,
        kind: CompositorKind,
        output: Option<u64>,
        target: &Workspace,
    ) -> Option<WorkspaceRequest> {
        match self.backend(kind)? {
            WaylandBackend::ExtWorkspace => {
                self.ext.activate(output, target).map(WorkspaceRequest::Ext)
            }
            WaylandBackend::Dwl => self.dwl.activate(output, target).map(WorkspaceRequest::Dwl),
            WaylandBackend::Kde => self
                .kde
                .activate(
                    &target.id,
                    output
                        .and_then(|id| self.outputs.get(&id))
                        .map(String::as_str),
                )
                .map(WorkspaceRequest::Kde),
        }
    }

    pub fn windows(&self, kind: CompositorKind, output: Option<u64>) -> Vec<WorkspaceWindow> {
        match kind {
            CompositorKind::Labwc => self.labwc.windows().cloned().collect(),
            CompositorKind::Kde => self.kwin.windows(
                output
                    .and_then(|id| self.outputs.get(&id))
                    .map(String::as_str),
            ),
            _ => vec![],
        }
    }

    pub fn output_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.outputs.keys().copied()
    }

    pub fn output_name(&self, id: u64) -> Option<&str> {
        self.outputs.get(&id).map(String::as_str)
    }
}
