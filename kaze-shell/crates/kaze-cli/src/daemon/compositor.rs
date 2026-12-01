use super::Daemon;
use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, Mode, PostAction};
use kaze_core::{DockHideMode, MonitorState, SystemEvent, WindowGeometry};
use kaze_hypr::{HyprClient, ReconnectBackoff};
use kaze_wm::{Capabilities, CompositorBackend, Kind, Snapshot, Update, WmAction};
use std::collections::HashMap;
use std::time::Duration;

pub(super) const DOCK_SETTLE_TIMERS: [(&str, u64); 2] =
    [("wm:dock-settle-start", 150), ("wm:dock-settle-end", 850)];

pub(super) struct WmRuntime {
    pub backend: Box<dyn CompositorBackend>,
    pub connected: bool,
    reconnecting: bool,
    backoff: ReconnectBackoff,
    native: Option<Snapshot>,
    keyboard_layouts: HashMap<String, String>,
    shift_keys: [Option<bool>; 2],
}

impl WmRuntime {
    pub fn new(kind: Kind) -> Self {
        let backend = if kind == Kind::Hyprland {
            HyprClient::from_env()
                .map(|client| Box::new(client) as Box<dyn CompositorBackend>)
                .unwrap_or_else(|_| kaze_wm::backend(kind))
        } else {
            kaze_wm::backend(kind)
        };
        Self {
            backend,
            connected: false,
            reconnecting: false,
            backoff: ReconnectBackoff::default(),
            native: None,
            keyboard_layouts: HashMap::new(),
            shift_keys: [None; 2],
        }
    }

    pub fn pointer_shift(&self) -> Option<bool> {
        self.shift_keys
            .into_iter()
            .flatten()
            .reduce(|left, right| left || right)
    }
}

fn track_layout(
    layouts: &mut HashMap<String, String>,
    keyboard: String,
    layout: String,
    current: &str,
) -> Option<String> {
    if layout.is_empty() {
        return None;
    }
    let previous = layouts.insert(keyboard, layout.clone());
    (previous.as_deref().unwrap_or(current) != layout).then_some(layout)
}

impl Daemon {
    pub(super) fn connect_compositor(&mut self) {
        let mut stream = match self.wm.backend.connect() {
            Ok(Some(stream)) => stream,
            Ok(None) => {
                self.sync_compositor();
                return;
            }
            Err(_) => {
                self.schedule_compositor_reconnect();
                return;
            }
        };
        let initial = match stream.read_events() {
            Ok(Some(events)) => events,
            _ => {
                self.schedule_compositor_reconnect();
                return;
            }
        };
        let source = Generic::new(stream, Interest::READ, Mode::Level);
        match self.loop_handle.insert_source(source, |_, stream, daemon| {
            // SAFETY: only read the registered fd; do not replace or close it here.
            let stream = unsafe { stream.get_mut() };
            match stream.read_events() {
                Ok(Some(events)) => {
                    daemon.process_wm_updates(events);
                    Ok(PostAction::Continue)
                }
                _ => {
                    daemon.compositor_disconnected();
                    Ok(PostAction::Remove)
                }
            }
        }) {
            Ok(_) => {
                self.wm.connected = true;
                self.wm.backoff.reset();
                self.refresh_compositor_blur();
                self.dispatch_system_event(SystemEvent::CompositorConnectionChanged {
                    connected: true,
                });
                self.refresh_compositor();
                self.sync_wm_keyboard(true);
                self.process_wm_updates(initial);
            }
            Err(_) => self.schedule_compositor_reconnect(),
        }
    }

    fn compositor_disconnected(&mut self) {
        self.wm.connected = false;
        self.update_compositor_blur(false);
        self.wm.native = None;
        self.wm.shift_keys = [None; 2];
        for (id, _) in DOCK_SETTLE_TIMERS {
            self.cancel_named_timer(id);
        }
        if self.wm.backend.capabilities().overview_events {
            self.set_overview_backdrop(false);
        }
        self.sync_compositor();
        self.dispatch_system_event(SystemEvent::CompositorConnectionChanged { connected: false });
        self.schedule_compositor_reconnect();
    }

    fn schedule_compositor_reconnect(&mut self) {
        if self.wm.reconnecting {
            return;
        }
        self.wm.reconnecting = true;
        let timer = Timer::from_duration(self.wm.backoff.next_delay());
        if self
            .loop_handle
            .insert_source(timer, |_, _, daemon| {
                daemon.wm.reconnecting = false;
                daemon.connect_compositor();
                TimeoutAction::Drop
            })
            .is_err()
        {
            self.wm.reconnecting = false;
        }
    }

    pub(super) fn refresh_compositor_blur(&mut self) {
        let enabled = self.state.layout_preset.hypr_geometry().blur_enabled
            && self.wm.backend.layer_blur_enabled();
        self.update_compositor_blur(enabled);
    }

    fn update_compositor_blur(&mut self, enabled: bool) {
        if self.state.compositor_blur != enabled {
            self.state.compositor_blur = enabled;
            self.state.refresh_design();
            self.dispatch_system_event(SystemEvent::ThemeChanged(self.state.theme_mode));
        }
    }

    fn refresh_compositor(&mut self) {
        if let Ok(Some(snapshot)) = self.wm.backend.snapshot() {
            self.wm.native = Some(snapshot);
        }
        self.sync_compositor();
    }

    fn sync_wm_keyboard(&mut self, initial: bool) {
        let layouts = self.wm.backend.keyboard_layouts();
        let changed = if initial {
            let primary = layouts.first().map(|(_, raw)| raw.clone());
            self.wm.keyboard_layouts = layouts.into_iter().collect();
            primary
        } else {
            layouts
                .into_iter()
                .fold(None, |changed, (keyboard, layout)| {
                    let next = track_layout(
                        &mut self.wm.keyboard_layouts,
                        keyboard,
                        layout,
                        &self.state.keyboard.layout_raw,
                    );
                    changed.or(next)
                })
        };
        self.sync_wm_lock_keys();
        if let Some(raw) = changed {
            self.wm_keyboard(raw, initial);
        }
    }

    fn sync_wm_lock_keys(&mut self) {
        if let Some((caps_lock, num_lock)) = self.wm.backend.lock_keys() {
            let keyboard = &self.state.keyboard;
            if (keyboard.caps_lock, keyboard.num_lock) != (caps_lock, num_lock) {
                self.dispatch_system_event(SystemEvent::LockKeysChanged {
                    caps_lock,
                    num_lock,
                    scroll_lock: keyboard.scroll_lock,
                });
            }
        }
    }

    fn wm_keyboard(&mut self, raw_name: String, initial: bool) {
        self.dispatch_system_event(SystemEvent::KeyboardLayoutChanged {
            raw_name,
            source: if initial {
                "compositor-initial"
            } else {
                "compositor"
            }
            .into(),
        });
    }

    pub(super) fn refresh_window_geometry(&mut self) {
        if self.wm.native.is_none() {
            self.refresh_compositor();
        } else if let Ok(Some(windows)) = self.wm.backend.windows(&self.state.monitors) {
            if let Some(native) = &mut self.wm.native {
                native.active_window = self.wm.backend.active_window();
                native.windows = windows;
            }
            self.sync_compositor();
        }
    }

    pub(super) fn dock_tracks_overlap(&self) -> bool {
        let dock = &self.state.config.dock;
        dock.enabled
            && (matches!(
                dock.hide_mode,
                DockHideMode::DodgeActive | DockHideMode::DodgeAny
            ) || (dock.smart_auto_hide && dock.hide_mode == DockHideMode::Never))
    }

    fn process_wm_updates(&mut self, updates: Vec<Update>) {
        let mut resync = false;
        let mut windows = false;
        let mut config = false;
        let mut settling = false;
        let mut layout_change = None;
        let mut missing_layout_name = false;
        for update in updates {
            match update {
                Update::Snapshot(snapshot) => {
                    self.wm.native = Some(*snapshot);
                    self.sync_compositor();
                }
                Update::Resync => resync = true,
                Update::Windows => windows = true,
                Update::WindowGeometrySettling => settling = true,
                Update::Workspace(id, name) => {
                    windows |= self.wm.backend.kind() == Kind::Hyprland;
                    if let Some(native) = &mut self.wm.native {
                        native.active_workspace_id = id;
                        if let Some(monitor) =
                            native.monitors.iter_mut().find(|monitor| monitor.focused)
                        {
                            monitor.active_workspace_id = id;
                        }
                    }
                    self.dispatch_system_event(SystemEvent::WorkspaceChanged { id, name });
                }
                Update::FocusedMonitor(monitor, workspace_id) => {
                    if let Some(native) = &mut self.wm.native {
                        native.focused_monitor = Some(monitor.clone());
                        for item in &mut native.monitors {
                            item.focused = item.name == monitor;
                            if item.focused {
                                if let Some(id) = workspace_id.filter(|id| *id > 0) {
                                    item.active_workspace_id = id;
                                    native.active_workspace_id = id;
                                }
                            }
                        }
                    }
                    self.dispatch_system_event(SystemEvent::FocusedMonitorChanged {
                        monitor,
                        workspace_id,
                    });
                }
                Update::KeyboardLayout(raw) => {
                    if !raw.is_empty() {
                        layout_change = Some(raw);
                    }
                }
                Update::DeviceKeyboardLayout { keyboard, layout } => {
                    missing_layout_name |= layout.is_empty();
                    if let Some(changed) = track_layout(
                        &mut self.wm.keyboard_layouts,
                        keyboard,
                        layout,
                        &self.state.keyboard.layout_raw,
                    ) {
                        layout_change = Some(changed);
                    }
                }
                Update::LockKeysChanged => self.sync_wm_lock_keys(),
                Update::ShiftKey { right, pressed } => {
                    self.wm.shift_keys[usize::from(right)] = Some(pressed);
                }
                Update::Overview(open) => self.set_overview_backdrop(open),
                Update::Screencast(active) => {
                    if let Some(sys) = &self.sys {
                        sys.send(kaze_sys::SysCommand::HyprScreencastUpdate(active));
                    }
                }
                Update::ConfigReloaded => {
                    self.wm.shift_keys = [None; 2];
                    config = true;
                }
            }
        }
        if let Some(raw) = layout_change {
            self.wm_keyboard(raw, false);
        } else if config || missing_layout_name {
            self.sync_wm_keyboard(false);
        }
        if resync {
            self.refresh_compositor();
        } else if windows {
            self.refresh_window_geometry();
        }
        if settling && self.dock_tracks_overlap() {
            // Geometry IPC can arrive after socket2 reported open/float, without its own event.
            for (id, ms) in DOCK_SETTLE_TIMERS {
                self.schedule_named_timer(id.into(), Duration::from_millis(ms));
            }
        }
        if config {
            let colors = self.state.palette.for_mode(self.state.theme_mode);
            self.wm.backend.theme_borders(colors);
            if self.state.layout_preset != kaze_core::LayoutPreset::Omarchy
                || self.layout_state_file.as_ref().is_some_and(|p| p.exists())
            {
                self.push_compositor_layout(self.state.layout_preset);
            }
            self.refresh_compositor_blur();
        }
    }

    pub(super) fn sync_compositor(&mut self) {
        let wayland = self.ui.wm_wayland_capabilities();
        let native_only = if self.wm.connected {
            self.wm.backend.capabilities()
        } else {
            Capabilities::default()
        };
        let caps = Capabilities {
            workspaces: wayland.workspaces || native_only.workspaces,
            toplevels: wayland.toplevels || native_only.toplevels,
            window_focus: wayland.window_focus || native_only.window_focus,
            window_close: wayland.window_close || native_only.window_close,
            window_minimize: wayland.window_minimize || native_only.window_minimize,
            window_preview: wayland.window_preview,
            output_management: native_only.output_management || self.ui.has_output_power(),
            ..native_only
        };
        let capabilities_changed = self.state.capabilities != caps;
        self.state.capabilities = caps;
        let kind = self.wm.backend.kind();
        let mut snapshot = if kind == Kind::Hyprland && self.wm.native.is_some() {
            self.wm.native.clone().unwrap_or_default()
        } else {
            let wl = self
                .ui
                .wm_wayland_snapshot(self.state.focused_monitor.as_deref());
            if let Some(native) = &self.wm.native {
                merge_wayland(wl, native, wayland.window_close, kind)
            } else {
                wl
            }
        };
        for (name, output) in &self.state.outputs {
            if snapshot
                .monitors
                .iter()
                .any(|monitor| monitor.name == *name && monitor.width > 0)
            {
                continue;
            }
            let new = MonitorState {
                name: name.clone(),
                width: output.width,
                height: output.height,
                scale: output.scale as f32,
                make: output.make.clone(),
                model: output.model.clone(),
                serial: output.serial.clone(),
                ..Default::default()
            };
            if let Some(monitor) = snapshot
                .monitors
                .iter_mut()
                .find(|monitor| monitor.name == *name)
            {
                *monitor = MonitorState {
                    active_workspace_id: monitor.active_workspace_id,
                    focused: monitor.focused,
                    ..new
                };
            } else {
                snapshot.monitors.push(new);
            }
        }
        if kind == Kind::Niri {
            for window in &mut snapshot.windows {
                if let Some(output) = self.state.outputs.get(&window.monitor) {
                    window.x += output.x;
                    window.y += output.y;
                }
            }
        }
        let Snapshot {
            monitors,
            workspaces,
            active_workspace_id,
            focused_monitor,
            windows,
            active_window,
        } = snapshot;
        if capabilities_changed
            || self.state.monitors != monitors
            || self.state.workspaces != workspaces
            || self.state.active_workspace_id != active_workspace_id
            || self.state.focused_monitor != focused_monitor
        {
            self.dispatch_system_event(SystemEvent::CompositorSynced {
                monitors,
                workspaces,
                active_workspace_id,
                focused_monitor,
            });
        }
        if self.state.windows != windows || self.state.active_window_address != active_window {
            let fullscreen_outputs = windows
                .iter()
                .filter(|w| w.fullscreen && !w.monitor.is_empty())
                .map(|w| w.monitor.clone())
                .collect();
            self.dispatch_system_event(SystemEvent::WindowsUpdated {
                windows,
                active_address: active_window,
                fullscreen_outputs,
            });
        }
    }

    pub(super) fn perform_wm_action(&mut self, mut action: WmAction) -> Result<bool, String> {
        if let WmAction::CycleWorkspace { output, forward } = &action {
            if self.wm.backend.kind() != Kind::Hyprland {
                let Some(id) = kaze_wm::cycle(
                    &self.state.workspaces,
                    output,
                    self.state.active_workspace_for_output(output),
                    *forward,
                ) else {
                    return Ok(false);
                };
                action = WmAction::Workspace(id);
            }
        }
        if self.ui.wm_wayland_action(&action) {
            let _ = self.wayland_conn.flush();
            return Ok(true);
        }
        if self.wm.connected {
            self.wm.backend.perform(&action, &self.state.workspaces)
        } else {
            Ok(false)
        }
    }
}

fn merge_wayland(
    mut wl: Snapshot,
    native: &Snapshot,
    has_foreign_manager: bool,
    kind: Kind,
) -> Snapshot {
    let prefer_workspaces = !wl.workspaces.is_empty() && wl.active_workspace_id != 0;
    if !prefer_workspaces {
        wl.workspaces.clone_from(&native.workspaces);
        wl.active_workspace_id = native.active_workspace_id;
        wl.monitors.clone_from(&native.monitors);
    } else {
        if let Some(focused) = native.focused_monitor.as_deref() {
            if let Some(monitor) = wl.monitors.iter().find(|mon| mon.name == focused) {
                wl.active_workspace_id = monitor.active_workspace_id;
            }
        }
        for workspace in &mut wl.workspaces {
            if let Some(source) = native
                .workspaces
                .iter()
                .find(|ws| same_workspace(ws, workspace))
            {
                workspace.windows = source.windows;
            }
        }
    }
    if wl.focused_monitor.is_none() {
        wl.focused_monitor.clone_from(&native.focused_monitor);
    }
    // Sway/Scroll's native IDs and tree are authoritative while IPC is connected.
    // A wlroots object ID cannot be used as an i3 con_id in RUN_COMMAND.
    if matches!(kind, Kind::Sway | Kind::Scroll) || !has_foreign_manager || wl.windows.is_empty() {
        wl.windows.clone_from(&native.windows);
        wl.active_window.clone_from(&native.active_window);
    } else {
        for window in &mut wl.windows {
            let mut matches = native.windows.iter().filter(|n| {
                n.title == window.title
                    && (n.class.eq_ignore_ascii_case(&window.class)
                        || n.initial_class.eq_ignore_ascii_case(&window.class))
            });
            if let Some(native) = matches.next().filter(|_| matches.next().is_none()) {
                let proto_address = window.address.clone();
                let monitor = if window.monitor.is_empty() {
                    native.monitor.clone()
                } else {
                    window.monitor.clone()
                };
                *window = WindowGeometry {
                    address: proto_address,
                    monitor,
                    fullscreen: window.fullscreen || native.fullscreen,
                    focused: window.focused,
                    ..native.clone()
                };
            }
        }
    }
    if prefer_workspaces {
        for window in &mut wl.windows {
            let old = native
                .workspaces
                .iter()
                .find(|ws| ws.id == window.workspace_id);
            window.workspace_id = old
                .and_then(|old| wl.workspaces.iter().find(|ws| same_workspace(old, ws)))
                .map(|ws| ws.id)
                .unwrap_or(0);
        }
    }
    wl
}

fn same_workspace(left: &kaze_core::WorkspaceState, right: &kaze_core::WorkspaceState) -> bool {
    left.name == right.name
        && (left.monitor == right.monitor || left.monitor.is_empty() || right.monitor.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_switch_is_not_lost_behind_duplicate_events_from_other_keyboards() {
        let mut layouts = HashMap::from([
            ("at".into(), "English (US)".into()),
            ("qemu".into(), "English (US)".into()),
        ]);
        let current = "English (US)";
        for (keyboard, layout, expected) in [
            ("at", current, None), // Reconfiguring us -> us,de does not change the active group.
            ("qemu", "German", Some("German")),
            ("at", current, None),
            ("qemu", "", None),
            ("qemu", "German", None),
            ("qemu", current, Some(current)),
        ] {
            assert_eq!(
                track_layout(&mut layouts, keyboard.into(), layout.into(), current).as_deref(),
                expected
            );
        }
    }

    #[test]
    fn sway_and_scroll_expose_native_targets_instead_of_foreign_handle_ids() {
        let snapshot = |id: &str| Snapshot {
            windows: vec![WindowGeometry {
                address: id.into(),
                class: "term".into(),
                title: "Terminal".into(),
                ..Default::default()
            }],
            active_window: Some(id.into()),
            ..Default::default()
        };
        for kind in [Kind::Sway, Kind::Scroll] {
            let merged = merge_wayland(snapshot("wlr:4"), &snapshot("i3:504"), true, kind);
            assert_eq!(merged.windows[0].address, "i3:504");
            assert_eq!(merged.active_window.as_deref(), Some("i3:504"));
        }
        let merged = merge_wayland(snapshot("wlr:4"), &snapshot("niri:504"), true, Kind::Niri);
        assert_eq!(merged.windows[0].address, "wlr:4");
    }
}
