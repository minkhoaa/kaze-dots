use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TimerStatusSnapshot {
    pub state: String,
    pub remaining_secs: u64,
    pub total_secs: u64,
    pub label: String,
    pub dnd_managed: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UiStatusSnapshot {
    pub bar_visible: bool,
    pub panel_open: bool,
    pub active_panel_id: Option<String>,
    pub locked: bool,
    pub workspace_alerts: Vec<String>,
    pub bluetooth_available: bool,
    pub bluetooth_powered: bool,
    pub bluetooth_connected: usize,
    pub wifi_enabled: bool,
    pub network_connected: bool,
    pub network_ssid: String,
    pub network_kind: String,
    pub audio_volume: u8,
    pub audio_muted: bool,
    pub mic_volume: u8,
    pub mic_muted: bool,
    pub nightlight_active: bool,
    pub nightlight_forced: bool,
    pub nightlight_kelvin: Option<i32>,
    pub resolved_theme_mode: String,
    pub render_telemetry: kaze_shell_wayland::RenderTelemetry,
    pub animating_surfaces: usize,
    pub wallpaper_path: String,
    pub outputs: Vec<String>,
    pub active_workspace_id: i32,
    pub workspaces: Vec<(i32, String, bool, usize)>,
    pub windows: Vec<(String, String, String, String, bool)>,
    pub active_window_address: String,
    pub compositor_detected: String,
    pub compositor_socket_connected: bool,
    pub effective_font_scale_milli: u32,
    pub last_settings_target: Option<String>,
    pub layout_preset: String,
    pub display_status: Option<(String, String)>,
    pub island_activities: BTreeMap<String, String>,
    pub timer_status: TimerStatusSnapshot,
    pub clipboard_paused: bool,
}

#[derive(Clone, Debug)]
pub enum ClipboardRequest {
    Copy(String),
    Text,
    Clear,
}

pub trait UiSurfaceHost: Send + Sync {
    fn dispatch_action(&self, action: &str) -> Result<(), String>;
    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String>;
    fn reconcile_output_surfaces(&self, _outputs: &[String]) -> Result<(), String> {
        Ok(())
    }
    fn show_osd(&self, _kind: &str) -> Result<(), String> {
        Ok(())
    }
    fn show_panel(&self, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn request_lock(&self) -> Result<(), String> {
        self.dispatch_action("session lock")
    }
    fn set_lockscreen(&self, _active: bool) -> Result<(), String> {
        Ok(())
    }
    fn request_region_geom(&self) -> Result<std::sync::mpsc::Receiver<String>, String> {
        Err("region geometry selection unavailable".to_owned())
    }
    fn clipboard_request(&self, request: ClipboardRequest) -> Result<String, String> {
        match request {
            ClipboardRequest::Text => Ok(self
                .owned_clipboard_selection()
                .flatten()
                .unwrap_or_default()),
            ClipboardRequest::Clear => self
                .dispatch_action("clipboard-clear")
                .map(|_| String::new()),
            ClipboardRequest::Copy(_) => Err("clipboard publication unavailable".into()),
        }
    }
    fn owned_clipboard_selection(&self) -> Option<Option<String>> {
        None
    }
    fn clipboard_history_texts(&self) -> Vec<(String, bool)> {
        Vec::new()
    }
}

impl<T: UiSurfaceHost + ?Sized> crate::application_events::ShellActionHost for T {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        UiSurfaceHost::dispatch_action(self, action)
    }
}

#[derive(Default)]
pub struct NullUiSurfaceHost;

impl UiSurfaceHost for NullUiSurfaceHost {
    fn dispatch_action(&self, _action: &str) -> Result<(), String> {
        Ok(())
    }

    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
        Ok(UiStatusSnapshot::default())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HotCornerLayer {
    pub output: String,
    pub enabled: bool,
}

pub fn reconcile_output_surfaces(
    host: &dyn UiSurfaceHost,
    outputs: &[String],
) -> Result<(), String> {
    host.reconcile_output_surfaces(outputs)
}
