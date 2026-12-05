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
    fn set_lockscreen(&self, _active: bool) -> Result<(), String> {
        Ok(())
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
