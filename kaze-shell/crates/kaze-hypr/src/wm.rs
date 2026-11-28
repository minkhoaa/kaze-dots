use crate::{HyprClient, HyprEvent, HyprEventStream};
use kaze_core::theme::{render_hyprland_lua, PaletteColors};
use kaze_core::{LayoutPreset, MonitorState, WindowGeometry, WorkspaceState};
use kaze_wm::{Capabilities, CompositorBackend, EventStream, Kind, Snapshot, Update, WmAction};
use std::io;

impl CompositorBackend for HyprClient {
    fn kind(&self) -> Kind {
        Kind::Hyprland
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            workspaces: true,
            toplevels: true,
            window_focus: true,
            window_close: true,
            window_minimize: true,
            window_fullscreen: true,
            window_float: true,
            window_pin: true,
            session_exit: true,
            dynamic_layout_rules: true,
            overview_events: true,
            output_management: true,
            ..Default::default()
        }
    }
    fn connect(&self) -> Result<Option<Box<dyn EventStream>>, String> {
        self.connect_event_stream()
            .map(|stream| Some(Box::new(stream) as Box<dyn EventStream>))
            .map_err(|err| err.to_string())
    }
    fn snapshot(&self) -> Result<Option<Snapshot>, String> {
        let snap = self.snapshot().map_err(|err| err.to_string())?;
        Ok(Some(Snapshot {
            windows: self
                .clients(&snap.monitors)
                .map_err(|err| err.to_string())?,
            active_window: self.active_window_address(),
            monitors: snap.monitors,
            workspaces: snap.workspaces,
            active_workspace_id: snap.active_workspace_id,
            focused_monitor: snap.focused_monitor,
        }))
    }
    fn windows(&self, monitors: &[MonitorState]) -> Result<Option<Vec<WindowGeometry>>, String> {
        self.clients(monitors)
            .map(Some)
            .map_err(|err| err.to_string())
    }
    fn active_window(&self) -> Option<String> {
        self.active_window_address()
    }
    fn keyboard_layout(&self) -> Option<String> {
        self.active_keyboard_layout()
    }
    fn perform(&self, action: &WmAction, _: &[WorkspaceState]) -> Result<bool, String> {
        let address = |address: &str| {
            address
                .strip_prefix("0x")
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        };
        let cmd = match action {
            WmAction::Workspace(id) => {
                return self
                    .switch_workspace(*id)
                    .map(|_| true)
                    .map_err(|err| err.to_string())
            }
            WmAction::CycleWorkspace { forward: true, .. } => "workspace e+1".into(),
            WmAction::CycleWorkspace { forward: false, .. } => "workspace e-1".into(),
            WmAction::Focus(id) if address(id) => format!("focuswindow address:{id}"),
            WmAction::Close(id) if address(id) => format!("closewindow address:{id}"),
            WmAction::Minimize(id) if address(id) => {
                format!("movetoworkspacesilent special:minimized,address:{id}")
            }
            WmAction::Fullscreen => "fullscreen 1".into(),
            WmAction::Floating => "togglefloating".into(),
            WmAction::Pin => "pin".into(),
            WmAction::Exit => "exit".into(),
            _ => return Ok(false),
        };
        self.dispatch(&cmd)
            .map(|_| true)
            .map_err(|err| err.to_string())
    }
    fn output_power(&self, on: bool) -> Result<bool, String> {
        self.dispatch(if on { "dpms on" } else { "dpms off" })
            .map(|_| true)
            .map_err(|err| err.to_string())
    }
    fn apply_layout(&self, preset: LayoutPreset) -> Result<(), String> {
        self.apply_layout_geometry(&preset.hypr_geometry())
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
    fn theme_borders(&self, colors: &PaletteColors) {
        let (_, active, inactive, lua) = render_hyprland_lua(colors);
        if !self
            .eval(&lua)
            .is_ok_and(|reply| !reply.contains("unknown request") && !reply.contains("error"))
        {
            let _ = self.keyword("general:col.active_border", &active);
            let _ = self.keyword("general:col.inactive_border", &inactive);
        }
    }
    fn hide_on_share(&self, rules: &[String], active: bool) {
        self.set_privacy_noscreenshare(rules, active);
    }
}

impl EventStream for HyprEventStream {
    fn read_events(&mut self) -> io::Result<Option<Vec<Update>>> {
        let Some(events) = self.read_events()? else {
            return Ok(None);
        };
        let mut updates = Vec::new();
        let mut full = false;
        let mut windows = false;
        for event in events {
            full |= event.requires_full_resync();
            match event {
                HyprEvent::WorkspaceV2 { id, name } => updates.push(Update::Workspace(id, name)),
                HyprEvent::Workspace { name } => {
                    if let Ok(id) = name.parse::<i32>() {
                        updates.push(Update::Workspace(id, name));
                    } else {
                        full = true;
                    }
                }
                HyprEvent::FocusedMonV2 {
                    monitor,
                    workspace_id,
                } => updates.push(Update::FocusedMonitor(monitor, Some(workspace_id))),
                HyprEvent::FocusedMon {
                    monitor,
                    workspace_name,
                } => updates.push(Update::FocusedMonitor(monitor, workspace_name.parse().ok())),
                HyprEvent::WindowChanged
                | HyprEvent::Fullscreen { .. }
                | HyprEvent::ActiveWindow { .. }
                | HyprEvent::ActiveWindowV2 { .. } => windows = true,
                HyprEvent::ActiveLayout { layout, .. } => {
                    updates.push(Update::KeyboardLayout(layout))
                }
                HyprEvent::Other { kind, data } if kind == "custom" => {
                    if data == "kaze-overview:on" {
                        updates.push(Update::Overview(true));
                    }
                    if data == "kaze-overview:off" {
                        updates.push(Update::Overview(false));
                    }
                }
                HyprEvent::ConfigReloaded => updates.push(Update::ConfigReloaded),
                HyprEvent::Screencast { active, .. } => updates.push(Update::Screencast(active)),
                _ => {}
            }
        }
        if full {
            updates.insert(0, Update::Resync);
        } else if windows {
            updates.push(Update::Windows);
        }
        Ok(Some(updates))
    }
}
