#![deny(clippy::unwrap_used)]

mod i3;
mod niri;
mod umbriel;
mod wire;

pub use kaze_core::compositor::{
    CompositorCapabilities as Capabilities, CompositorKind as Kind, WmAction,
};
use kaze_core::theme::PaletteColors;
use kaze_core::{LayoutPreset, MonitorState, WindowGeometry, WorkspaceState};
use std::env;
use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub monitors: Vec<MonitorState>,
    pub workspaces: Vec<WorkspaceState>,
    pub active_workspace_id: i32,
    pub focused_monitor: Option<String>,
    pub windows: Vec<WindowGeometry>,
    pub active_window: Option<String>,
}

#[derive(Debug)]
pub enum Update {
    Snapshot(Box<Snapshot>),
    Resync,
    Windows,
    WindowGeometrySettling,
    Workspace(i32, String),
    FocusedMonitor(String, Option<i32>),
    KeyboardLayout(String),
    DeviceKeyboardLayout { keyboard: String, layout: String },
    LockKeysChanged,
    ShiftKey { right: bool, pressed: bool },
    Overview(bool),
    Screencast(bool),
    ConfigReloaded,
}

pub trait EventStream: AsFd {
    /// `None` signals EOF. Never block the caller waiting for another packet.
    fn read_events(&mut self) -> io::Result<Option<Vec<Update>>>;
}

pub trait CompositorBackend {
    fn kind(&self) -> Kind;
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn connect(&self) -> Result<Option<Box<dyn EventStream>>, String> {
        Ok(None)
    }
    fn snapshot(&self) -> Result<Option<Snapshot>, String> {
        Ok(None)
    }
    /// Read current native output modes for a capture, where advertised.
    fn capture_monitors(&self) -> Result<Vec<MonitorState>, String> {
        Ok(Vec::new())
    }
    fn windows(&self, _monitors: &[MonitorState]) -> Result<Option<Vec<WindowGeometry>>, String> {
        Ok(None)
    }
    fn active_window(&self) -> Option<String> {
        None
    }
    /// Keyboard names and active layouts, with the primary keyboard first.
    fn keyboard_layouts(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    fn lock_keys(&self) -> Option<(bool, bool)> {
        None
    }
    fn perform(&self, _action: &WmAction, _workspaces: &[WorkspaceState]) -> Result<bool, String> {
        Ok(false)
    }
    fn output_power(&self, _on: bool) -> Result<bool, String> {
        Ok(false)
    }
    fn apply_layout(&self, _preset: LayoutPreset) -> Result<(), String> {
        Ok(())
    }
    fn layer_blur_enabled(&self) -> bool {
        false
    }
    fn theme_borders(&self, _colors: &PaletteColors) {}
    fn hide_on_share(&self, _rules: &[String], _active: bool) {}
}

pub fn detect(overridden: Option<Kind>) -> Kind {
    let value = |key: &str| env::var(key).ok().filter(|s| !s.is_empty());
    overridden.unwrap_or_else(|| detect_from(&value))
}

fn detect_from(value: &impl Fn(&str) -> Option<String>) -> Kind {
    let desktop = value("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let desktop_kind = desktop.split(':').find_map(|name| match name {
        "hyprland" => Some(Kind::Hyprland),
        "niri" => Some(Kind::Niri),
        "sway" => Some(Kind::Sway),
        "scroll" => Some(Kind::Scroll),
        "labwc" => Some(Kind::Labwc),
        "mango" | "mangowc" => Some(Kind::Mango),
        "dwl" => Some(Kind::Dwl),
        "umbriel" => Some(Kind::Umbriel),
        _ => None,
    });
    let sway = value("SWAYSOCK").map(|sock| {
        if desktop_kind == Some(Kind::Scroll)
            || Path::new(&sock)
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"scroll-ipc"))
        {
            Kind::Scroll
        } else {
            Kind::Sway
        }
    });
    let signals = [
        value("HYPRLAND_INSTANCE_SIGNATURE").map(|_| Kind::Hyprland),
        value("NIRI_SOCKET").map(|_| Kind::Niri),
        value("SCROLLSOCK").map(|_| Kind::Scroll),
        sway,
        value("LABWC_PID").map(|_| Kind::Labwc),
        value("UMBRIEL_SOCKET").map(|_| Kind::Umbriel),
    ];
    // A matching desktop and socket take priority over inherited sockets from a parent session.
    desktop_kind
        .filter(|kind| signals.contains(&Some(*kind)))
        .or_else(|| signals.into_iter().flatten().next())
        .or(desktop_kind)
        .unwrap_or_default()
}

pub struct WaylandOnly(pub Kind);
impl CompositorBackend for WaylandOnly {
    fn kind(&self) -> Kind {
        self.0
    }
}

pub fn backend(kind: Kind) -> Box<dyn CompositorBackend> {
    let path = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    match kind {
        Kind::Niri => path("NIRI_SOCKET")
            .map(|path| Box::new(niri::Niri::new(path)) as Box<dyn CompositorBackend>),
        Kind::Sway | Kind::Scroll => (kind == Kind::Scroll)
            .then(|| path("SCROLLSOCK"))
            .flatten()
            .or_else(|| path("SWAYSOCK"))
            .map(|path| Box::new(i3::I3::new(path, kind)) as Box<dyn CompositorBackend>),
        Kind::Umbriel => path("UMBRIEL_SOCKET")
            .or_else(|| {
                let runtime = path("XDG_RUNTIME_DIR")?;
                let display = env::var("WAYLAND_DISPLAY").ok()?;
                let display = Path::new(&display).file_name()?.to_str()?;
                Some(runtime.join(format!("umbriel-{display}.sock")))
            })
            .map(|path| Box::new(umbriel::Umbriel(path)) as Box<dyn CompositorBackend>),
        _ => None,
    }
    .unwrap_or_else(|| Box::new(WaylandOnly(kind)))
}

pub fn cycle(
    workspaces: &[WorkspaceState],
    monitor: &str,
    active: i32,
    forward: bool,
) -> Option<i32> {
    let ids: Vec<_> = workspaces
        .iter()
        .filter(|ws| ws.monitor.is_empty() || ws.monitor == monitor)
        .map(|ws| ws.id)
        .collect();
    let at = ids.iter().position(|id| *id == active)?;
    let step = if forward { 1 } else { ids.len() - 1 };
    ids.get((at + step) % ids.len()).copied()
}

/// Width, scale and identity are filled independently from wl_output by the shell.
pub(crate) fn active_workspace(snapshot: &mut Snapshot, id: i32, name: &str, focused: bool) {
    if let Some(monitor) = snapshot.monitors.iter_mut().find(|mon| mon.name == name) {
        monitor.active_workspace_id = id;
        monitor.focused |= focused;
    } else {
        snapshot.monitors.push(MonitorState {
            name: name.into(),
            active_workspace_id: id,
            focused,
            ..Default::default()
        });
    }
    if focused || snapshot.active_workspace_id == 0 {
        snapshot.active_workspace_id = id;
    }
    if focused {
        snapshot.focused_monitor = Some(name.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detection_orders_socket_signals_then_desktop_hints() {
        let detect = |vars: &[(&str, &str)]| {
            detect_from(&|key| {
                vars.iter()
                    .find_map(|(k, v)| (*k == key).then(|| v.to_string()))
            })
        };
        for (vars, expected) in [
            (
                vec![
                    ("HYPRLAND_INSTANCE_SIGNATURE", "hypr"),
                    ("NIRI_SOCKET", "niri"),
                ],
                Kind::Hyprland,
            ),
            (
                vec![("NIRI_SOCKET", "niri"), ("SWAYSOCK", "sway")],
                Kind::Niri,
            ),
            (vec![("SWAYSOCK", "/run/scroll-ipc.1")], Kind::Scroll),
            (vec![("SWAYSOCK", "/run/sway-ipc.1")], Kind::Sway),
            (vec![("LABWC_PID", "1")], Kind::Labwc),
            (vec![("XDG_CURRENT_DESKTOP", "MangoWC")], Kind::Mango),
            (vec![("XDG_CURRENT_DESKTOP", "DWL")], Kind::Dwl),
            (vec![("XDG_CURRENT_DESKTOP", "umbriel")], Kind::Umbriel),
            (
                vec![("UMBRIEL_SOCKET", "/run/umbriel-wayland-1.sock")],
                Kind::Umbriel,
            ),
            (
                vec![
                    ("HYPRLAND_INSTANCE_SIGNATURE", "outer"),
                    ("NIRI_SOCKET", "inner"),
                    ("XDG_CURRENT_DESKTOP", "Niri"),
                ],
                Kind::Niri,
            ),
            (vec![], Kind::Generic),
        ] {
            assert_eq!(detect(&vars), expected);
        }
    }
}
