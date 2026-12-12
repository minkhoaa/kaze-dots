use crate::live_runtime::{notify_wakeup_fd, BusLease, LiveRuntime, SharedBuses};
use kaze_dbus::{
    idle::screensaver_service::ScreenSaverService,
    notification::{
        notification_dbus_host::NotificationDbusHost,
        notification_service::{ImageData, NotificationService},
    },
    tray::{
        tray_service::{
            is_passive_status, MenuEntry, MenuToggleKind as DbusMenuToggleKind,
            MenuToggleState as DbusMenuToggleState, Pixmap, TrayItemInfo,
        },
        TrayService,
    },
    zbus::zvariant::OwnedObjectPath,
};
use kaze_launcher::{
    launcher_provider::{LauncherProvider, LauncherResult},
    math_provider::MathProvider,
};
use kaze_pipewire::pipewire_poll_source::{PipeWirePollSource, PollFd, PollPlan};
use kaze_pipewire::pipewire_service::PipeWireService;
use kaze_pipewire::privacy_capture_classification::CaptureKind;
use kaze_pipewire::sound_player::{
    find_theme_sound, sound_base_dirs, SoundBuffer, ThemeSound, NOTIFICATION,
};
use kaze_shell_bar::tray_menu::{MenuToggleKind, MenuToggleState, TrayMenuItem};
use kaze_system::icon_resolver::IconResolver;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveImageData {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveTrayItem {
    pub id: String,
    pub title: String,
    pub icon_name: String,
    pub icon_theme_path: String,
    pub icon_rgba: Option<(u32, u32, Arc<Vec<u8>>)>,
    pub attention_icon_rgba: Option<(u32, u32, Arc<Vec<u8>>)>,
    pub overlay_icon_rgba: Option<(u32, u32, Arc<Vec<u8>>)>,
    pub tooltip: String,
    pub has_menu: bool,
    pub item_is_menu: bool,
    pub attention: bool,
}

#[derive(Clone, Debug)]
pub struct NotificationReply(Arc<Mutex<Option<tokio::sync::oneshot::Sender<u32>>>>);

impl PartialEq for NotificationReply {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for NotificationReply {}

impl NotificationReply {
    pub fn resolve(self, id: u32) {
        if let Some(sender) = self.0.lock().ok().and_then(|mut s| s.take()) {
            let _ = sender.send(id);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveBackendEvent {
    NotificationAdded {
        id: u32,
        reply: Option<NotificationReply>,
        app_name: String,
        summary: String,
        body: String,
        icon: String,
        icon_is_app_icon: bool,
        image: Option<LiveImageData>,
        image_bytes: Option<Arc<Vec<u8>>>,
        actions: Vec<(String, String)>,
        urgency: u8,
        transient: bool,
        resident: bool,
        category: String,
        desktop_entry: String,
        sender: String,
        timeout_ms: i32,
    },
    NotificationClosed(u32),
    ScreenSaverInhibited(bool),
    AudioChanged {
        volume: u8,
        muted: bool,
    },
    TrayChanged(Vec<String>),
    TrayItemsChanged(Vec<LiveTrayItem>, Option<String>),
    TrayMenuLoaded {
        item_id: String,
        menu_path: String,
        anchor_x: i32,
        anchor_y: i32,
        local_anchor_rect: Option<(i32, i32, i32, i32)>,
        serial: Option<u32>,
        items: Vec<TrayMenuItem>,
    },
    TraySubmenuRefreshed {
        item_id: String,
        menu_path: String,
        parent_menu_item_id: i32,
        items: Vec<TrayMenuItem>,
    },
    SecretServiceChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveTrayCommand {
    Activate {
        id: String,
        x: i32,
        y: i32,
    },
    SecondaryActivate {
        id: String,
        x: i32,
        y: i32,
    },
    Scroll {
        id: String,
        delta: i32,
        horizontal: bool,
    },
    OpenMenu {
        id: String,
        x: i32,
        y: i32,
        local_anchor_rect: Option<(i32, i32, i32, i32)>,
        serial: Option<u32>,
    },
    CloseMenu {
        item_id: String,
        menu_path: String,
    },
    AboutToShow {
        item_id: String,
        menu_path: String,
        menu_item_id: i32,
        anchor_x: i32,
        anchor_y: i32,
    },
    ClickMenuItem {
        item_id: String,
        menu_path: String,
        menu_item_id: i32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveAudioStream {
    pub id: u32,
    pub title: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveAudioDevice {
    pub id: u32,
    pub name: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveAudioSnapshot {
    pub volume: u8,
    pub muted: bool,
    pub mic_volume: u8,
    pub mic_muted: bool,
    pub output_device: Option<String>,
    pub input_device: Option<String>,
    pub sinks: Vec<LiveAudioDevice>,
    pub sources: Vec<LiveAudioDevice>,
    pub streams: Vec<LiveAudioStream>,
    pub privacy_mic: bool,
    pub privacy_camera: bool,
    pub privacy_screen: bool,
}

enum LiveNotifCommand {
    Enabled(bool),
    Close(u32, kaze_dbus::notification::CloseReason),
    Action {
        dbus_id: u32,
        action_key: String,
        reply_text: String,
        token: String,
    },
    Reply {
        dbus_id: u32,
        text: String,
        token: String,
        dismiss: bool,
    },
}

#[derive(Default)]
struct NotificationSound {
    wake: Option<Arc<OwnedFd>>,
    requested: std::cell::Cell<bool>,
    loading: Option<(String, Receiver<Option<SoundBuffer>>)>,
    theme: Option<String>,
}

fn sound_enabled(config: &kaze_config::config_types::AudioConfig, muted: bool) -> bool {
    config.enable_sounds
        && config.enable_notification_sounds
        && !muted
        && config.sound_volume.is_finite()
        && config.sound_volume > 0.0
        && !config.sound_theme.is_empty()
}

pub struct LiveBackends {
    sound: NotificationSound,
    events: Receiver<LiveBackendEvent>,
    notif_cmd_tx: Option<tokio::sync::mpsc::UnboundedSender<LiveNotifCommand>>,
    tray_cmd_tx: Option<tokio::sync::mpsc::UnboundedSender<LiveTrayCommand>>,
    runtime_handle: Option<tokio::runtime::Handle>,
    buses: Option<SharedBuses>,
    wake_read: Option<OwnedFd>,
    audio: PipeWireService,
    last_audio: (u8, bool),
    last_audio_serial: u64,
    icons: IconResolver,
    math: MathProvider,
}

impl LiveBackends {
    pub fn new() -> Self {
        let (sender, events) = mpsc::channel();
        let (notif_cmd_tx, notif_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_cmd_tx, tray_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (wake_read, wake_write) = notification_pipe();
        let wake_write = wake_write.map(Arc::new);
        thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .max_blocking_threads(2)
                .thread_keep_alive(Duration::from_millis(200))
                .enable_all()
                .build()
            else {
                return;
            };
            let buses = SharedBuses::default();
            runtime.block_on(run_dbus(
                buses,
                None,
                sender,
                notif_cmd_rx,
                tray_cmd_rx,
                wake_write,
            ));
            runtime.shutdown_timeout(Duration::from_millis(250));
        });
        Self {
            sound: NotificationSound::default(),
            events,
            notif_cmd_tx: Some(notif_cmd_tx),
            tray_cmd_tx: Some(tray_cmd_tx),
            runtime_handle: None,
            buses: None,
            wake_read,
            audio: PipeWireService::new(),
            last_audio: (0, false),
            last_audio_serial: 0,
            icons: IconResolver::new(true),
            math: MathProvider::new(),
        }
    }

    pub fn new_with_runtime(runtime: &LiveRuntime, enable_daemon: bool) -> Self {
        let (sender, events) = mpsc::channel();
        let (notif_cmd_tx, notif_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_cmd_tx, tray_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (wake_read, wake_write) = notification_pipe();
        let wake_write = wake_write.map(Arc::new);
        let buses = runtime.buses();
        let runtime_handle = runtime.handle().clone();
        runtime.handle().spawn(run_dbus(
            buses.clone(),
            Some(enable_daemon),
            sender,
            notif_cmd_rx,
            tray_cmd_rx,
            wake_write.clone(),
        ));
        Self {
            sound: NotificationSound {
                wake: wake_write,
                ..Default::default()
            },
            events,
            notif_cmd_tx: Some(notif_cmd_tx),
            tray_cmd_tx: Some(tray_cmd_tx),
            runtime_handle: Some(runtime_handle),
            buses: Some(buses),
            wake_read,
            audio: PipeWireService::new(),
            last_audio: (0, false),
            last_audio_serial: 0,
            icons: IconResolver::new(true),
            math: MathProvider::new(),
        }
    }

    pub fn set_notification_daemon(&self, enabled: bool) {
        if let Some(tx) = &self.notif_cmd_tx {
            let _ = tx.send(LiveNotifCommand::Enabled(enabled));
        }
    }

    pub fn close_notification(&self, dbus_id: u32, reason: kaze_notification::CloseReason) {
        use kaze_dbus::notification::CloseReason;
        let reason = match reason {
            kaze_notification::CloseReason::Expired => CloseReason::Expired,
            kaze_notification::CloseReason::Dismissed => CloseReason::Dismissed,
            kaze_notification::CloseReason::ClosedByCall => CloseReason::ClosedByCall,
        };
        if let Some(tx) = &self.notif_cmd_tx {
            let _ = tx.send(LiveNotifCommand::Close(dbus_id, reason));
        }
    }

    pub fn reply(&self, dbus_id: u32, text: impl Into<String>) {
        self.reply_with_token(dbus_id, text, String::new(), true);
    }

    pub fn reply_with_token(
        &self,
        dbus_id: u32,
        text: impl Into<String>,
        token: impl Into<String>,
        dismiss: bool,
    ) {
        if let Some(tx) = &self.notif_cmd_tx {
            let _ = tx.send(LiveNotifCommand::Reply {
                dbus_id,
                text: text.into(),
                token: token.into(),
                dismiss,
            });
        }
    }

    pub fn invoke_notification_action(&self, dbus_id: u32, action_key: String) {
        self.invoke_notification_action_full(dbus_id, action_key, String::new(), String::new());
    }

    pub fn invoke_notification_action_full(
        &self,
        dbus_id: u32,
        action_key: String,
        reply_text: String,
        token: String,
    ) {
        if let Some(tx) = &self.notif_cmd_tx {
            let _ = tx.send(LiveNotifCommand::Action {
                dbus_id,
                action_key,
                reply_text,
                token,
            });
        }
    }

    pub fn send_tray_command(&self, command: LiveTrayCommand) {
        if let Some(tx) = &self.tray_cmd_tx {
            let _ = tx.send(command);
        }
    }

    pub(crate) fn request_notification_sound(&self) {
        self.sound.requested.set(true);
    }

    pub(crate) fn dispatch_notification_sound(
        &mut self,
        config: &kaze_config::config_types::AudioConfig,
        runtime: &LiveRuntime,
    ) {
        if !self.sound.requested.replace(false) || !sound_enabled(config, self.audio_state().1) {
            return;
        }
        let theme = &config.sound_theme;
        if self.sound.theme.as_ref() == Some(theme) {
            self.audio.sound().set_volume(config.sound_volume);
            let _ = self.audio.play_sound(None, NOTIFICATION, Instant::now());
        } else if self.sound.loading.is_none() {
            let Some(wake) = self.sound.wake.clone() else {
                return;
            };
            let (tx, rx) = mpsc::channel();
            self.sound.loading = Some((theme.clone(), rx));
            let theme = theme.clone();
            runtime.handle().spawn_blocking(move || {
                let buffer = match find_theme_sound(&sound_base_dirs(), &theme, NOTIFICATION) {
                    ThemeSound::Found(path) => SoundBuffer::decode(&path).ok(),
                    _ => None,
                };
                if tx.send(buffer).is_ok() {
                    notify_wakeup_fd(Some(&wake));
                }
            });
        }
    }

    pub fn prepare_pipewire(&mut self, now: Instant) -> PollPlan {
        self.audio.prepare(now)
    }

    pub fn dispatch_pipewire(&mut self, now: Instant, fds: &[PollFd]) -> Option<(u8, bool)> {
        let _ = self.audio.dispatch(now, fds);
        let current = self.audio_state();
        if current != self.last_audio && (self.audio.state().default_sink.is_some() || current.1) {
            self.last_audio = current;
            Some(current)
        } else {
            None
        }
    }

    pub fn dispatch_pipewire_snapshot(
        &mut self,
        now: Instant,
        fds: &[PollFd],
    ) -> Option<LiveAudioSnapshot> {
        let result = self.audio.dispatch(now, fds);
        let serial = self.audio.change_serial();
        if result.changed || serial != self.last_audio_serial {
            self.last_audio_serial = serial;
            let snap = self.audio_snapshot();
            self.last_audio = (snap.volume, snap.muted);
            Some(snap)
        } else {
            None
        }
    }

    pub fn audio_snapshot(&self) -> LiveAudioSnapshot {
        let audio = self.audio.state();
        let privacy = self.audio.privacy_state();
        let (volume, muted) = audio
            .default_sink
            .and_then(|id| audio.sinks.iter().find(|s| s.id == id))
            .map_or((0, false), |s| {
                ((s.volume.clamp(0.0, 1.5) * 100.0).round() as u8, s.muted)
            });
        let (mic_volume, mic_muted) = audio
            .default_source
            .and_then(|id| audio.sources.iter().find(|s| s.id == id))
            .map_or((0, false), |s| {
                ((s.volume.clamp(0.0, 1.5) * 100.0).round() as u8, s.muted)
            });
        let (output_device, input_device) = self.audio_devices();
        let sinks = audio
            .sinks
            .iter()
            .map(|n| LiveAudioDevice {
                id: n.id,
                name: n.name.clone(),
                label: n.label().to_owned(),
            })
            .collect();
        let sources = audio
            .sources
            .iter()
            .map(|n| LiveAudioDevice {
                id: n.id,
                name: n.name.clone(),
                label: n.label().to_owned(),
            })
            .collect();
        let streams = audio
            .program_outputs
            .iter()
            .map(|n| {
                let title = if !n.application_name.is_empty() {
                    if n.stream_title.is_empty() || n.stream_title == n.application_name {
                        n.application_name.clone()
                    } else {
                        format!("{} - {}", n.application_name, n.stream_title)
                    }
                } else {
                    n.label().to_owned()
                };
                LiveAudioStream {
                    id: n.id,
                    title,
                    volume: n.volume.clamp(0.0, 1.5),
                    muted: n.muted,
                }
            })
            .collect();
        LiveAudioSnapshot {
            volume,
            muted,
            mic_volume,
            mic_muted,
            output_device,
            input_device,
            sinks,
            sources,
            streams,
            privacy_mic: privacy.active(CaptureKind::Microphone),
            privacy_camera: privacy.active(CaptureKind::Camera),
            privacy_screen: privacy.active(CaptureKind::Screen),
        }
    }

    pub fn cycle_output_device(&mut self) -> Result<Option<String>, String> {
        let state = self.audio.state();
        if state.sinks.len() <= 1 {
            return Ok(self.audio_devices().0);
        }
        let idx = state
            .default_sink
            .and_then(|id| state.sinks.iter().position(|s| s.id == id))
            .unwrap_or(0);
        let next = &state.sinks[(idx + 1) % state.sinks.len()];
        let next_id = next.id;
        let label = next.label().to_owned();
        self.audio
            .set_default(false, next_id)
            .map_err(|e| e.to_string())?;
        Ok(Some(label))
    }

    pub fn cycle_input_device(&mut self) -> Result<Option<String>, String> {
        let state = self.audio.state();
        if state.sources.len() <= 1 {
            return Ok(self.audio_devices().1);
        }
        let idx = state
            .default_source
            .and_then(|id| state.sources.iter().position(|s| s.id == id))
            .unwrap_or(0);
        let next = &state.sources[(idx + 1) % state.sources.len()];
        let next_id = next.id;
        let label = next.label().to_owned();
        self.audio
            .set_default(true, next_id)
            .map_err(|e| e.to_string())?;
        Ok(Some(label))
    }

    pub fn set_spectrum_listening(&mut self, active: bool) {
        if active {
            self.audio.spectrum().listen(1, 32);
        } else {
            self.audio.spectrum().unlisten(1);
        }
    }

    pub fn spectrum_values(&mut self) -> Vec<f32> {
        self.audio.spectrum().levels(1).unwrap_or_default()
    }

    pub fn privacy_captures(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let privacy = self.audio.privacy_state();
        let mut mic = Vec::new();
        let mut camera = Vec::new();
        let mut screen = Vec::new();
        for capture in &privacy.captures {
            let name = capture.app_name.trim();
            if name.is_empty() {
                continue;
            }
            let target = match capture.kind {
                CaptureKind::Microphone => &mut mic,
                CaptureKind::Camera => &mut camera,
                CaptureKind::Screen => &mut screen,
            };
            if !target.iter().any(|existing| existing == name) {
                target.push(name.to_owned());
            }
        }
        mic.sort();
        camera.sort();
        screen.sort();
        (mic, camera, screen)
    }

    pub fn set_output_device(&mut self, id: u32) -> Result<(), String> {
        self.audio.set_default(false, id).map_err(|e| e.to_string())
    }

    pub fn set_input_device(&mut self, id: u32) -> Result<(), String> {
        self.audio.set_default(true, id).map_err(|e| e.to_string())
    }

    pub fn move_program_output(
        &mut self,
        stream_id: u32,
        sink_id: Option<u32>,
    ) -> Result<(), String> {
        self.audio
            .move_program_output(stream_id, sink_id)
            .map_err(|e| e.to_string())
    }

    pub fn set_stream_volume(&mut self, id: u32, volume: f32) -> Result<(), String> {
        self.audio
            .set_volume(id, volume.clamp(0.0, 1.5), Instant::now())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn toggle_stream_mute(&mut self, id: u32) -> Result<bool, String> {
        let muted = self
            .audio
            .state()
            .program_outputs
            .iter()
            .find(|n| n.id == id)
            .map(|n| !n.muted)
            .ok_or_else(|| "Audio stream not found".to_owned())?;
        let preview = self.audio.set_muted(id, muted).map_err(|e| e.to_string())?;
        Ok(preview.muted)
    }

    pub fn audio_devices(&self) -> (Option<String>, Option<String>) {
        let audio = self.audio.state();
        let output = audio.default_sink.and_then(|id| {
            audio
                .sinks
                .iter()
                .find(|node| node.id == id)
                .map(|node| node.label().to_owned())
        });
        let input = audio.default_source.and_then(|id| {
            audio
                .sources
                .iter()
                .find(|node| node.id == id)
                .map(|node| node.label().to_owned())
        });
        (output, input)
    }

    pub fn audio_state(&self) -> (u8, bool) {
        let audio = self.audio.state();
        let Some(id) = audio.default_sink else {
            return (0, false);
        };
        audio
            .sinks
            .iter()
            .find(|sink| sink.id == id)
            .map_or((0, false), |sink| {
                (
                    (sink.volume.clamp(0.0, 1.5) * 100.0).round() as u8,
                    sink.muted,
                )
            })
    }

    pub fn set_volume(&mut self, percent: u8) -> Result<u8, String> {
        self.set_volume_with_max(percent, 100)
    }

    pub fn set_volume_with_max(&mut self, percent: u8, max_percent: u8) -> Result<u8, String> {
        let cap = max_percent.clamp(100, 150);
        let id = self
            .audio
            .state()
            .default_sink
            .ok_or_else(|| "No default audio sink".to_string())?;
        let preview = self
            .audio
            .set_volume(
                id,
                f32::from(percent.min(cap)) / 100.0,
                std::time::Instant::now(),
            )
            .map_err(|error| error.to_string())?;
        Ok((preview.volume.clamp(0.0, 1.5) * 100.0).round() as u8)
    }

    pub fn toggle_mute(&mut self) -> Result<bool, String> {
        let preview = self
            .audio
            .toggle_default_mute(false)
            .map_err(|error| error.to_string())?;
        Ok(preview.muted)
    }

    pub fn set_mic_volume(&mut self, percent: u8) -> Result<u8, String> {
        let id = self
            .audio
            .state()
            .default_source
            .ok_or_else(|| "No default audio source".to_string())?;
        let preview = self
            .audio
            .set_volume(
                id,
                f32::from(percent.min(100)) / 100.0,
                std::time::Instant::now(),
            )
            .map_err(|error| error.to_string())?;
        Ok((preview.volume.clamp(0.0, 100.0) * 100.0)
            .round()
            .min(100.0) as u8)
    }

    pub fn toggle_mic_mute(&mut self) -> Result<bool, String> {
        let preview = self
            .audio
            .toggle_default_mute(true)
            .map_err(|error| error.to_string())?;
        Ok(preview.muted)
    }

    pub fn brightness_percent(&self) -> Option<u8> {
        let path = first_backlight()?;
        read_brightness(&path)
    }

    pub fn set_brightness(&mut self, percent: u8) -> Result<u8, String> {
        let path = first_backlight().ok_or_else(|| "No backlight device".to_string())?;
        let maximum = read_number(&path.join("max_brightness"))?;
        if maximum == 0 {
            return Err("Invalid maximum brightness".into());
        }
        let value = (u64::from(maximum) * u64::from(percent.min(100)) + 50) / 100;
        fs::write(path.join("brightness"), value.to_string()).map_err(|error| error.to_string())?;
        read_brightness(&path).ok_or_else(|| "Unable to read backlight brightness".into())
    }

    pub fn resolve_app_icon(&mut self, icon_name: &str) -> Option<String> {
        let path = self.icons.resolve(icon_name, 64);
        (!path.is_empty()
            && matches!(
                Path::new(&path).extension().and_then(|ext| ext.to_str()),
                Some("svg" | "png")
            ))
        .then_some(path)
    }

    pub fn set_account_avatar(&self, icon_path: String) {
        if icon_path.trim().is_empty() {
            return;
        }
        let (Some(handle), Some(buses)) = (self.runtime_handle.clone(), self.buses.clone()) else {
            return;
        };
        let username = std::env::var("USER").unwrap_or_default();
        if username.is_empty() {
            return;
        }
        handle.spawn(async move {
            let Some(bus) = buses.system().await else {
                return;
            };
            let accounts = kaze_dbus::accounts::AccountsService::new(bus);
            if let Ok(user_path) = accounts.user_path(&username).await {
                if let Err(err) = accounts.set_icon_file(user_path.as_str(), &icon_path).await {
                    eprintln!(
                        "[kaze-shell] AccountsService SetIconFile failed for '{icon_path}': {err}"
                    );
                }
            }
        });
    }

    pub fn search_launcher_extras(&mut self, query: &str) -> Vec<LauncherResult> {
        self.search_launcher_extras_with_config(
            query,
            &kaze_config::config_types::LauncherConfig::default(),
        )
    }

    pub fn search_launcher_extras_with_config(
        &mut self,
        query: &str,
        config: &kaze_config::config_types::LauncherConfig,
    ) -> Vec<LauncherResult> {
        let trimmed = query.trim();
        let common_prefix = crate::live_features::launcher_common_prefix(config);
        let calc_prefix = crate::live_features::launcher_provider_prefix_for(config, "calc");
        let expression = if let Some(rest) =
            crate::live_features::strip_launcher_prefix(trimmed, &calc_prefix)
        {
            rest
        } else if !common_prefix.is_empty() && trimmed.starts_with(common_prefix) {
            return Vec::new();
        } else if let Some(eq) = trimmed.strip_prefix('=') {
            let eq_trim = eq.trim();
            let lower = eq_trim.to_ascii_lowercase();
            if lower == "uuid"
                || lower == "epoch"
                || lower.starts_with("epoch ")
                || lower == "b64"
                || lower.starts_with("b64 ")
                || lower == "b64d"
                || lower.starts_with("b64d ")
                || lower.starts_with('#')
                || lower.starts_with("rgb(")
                || lower.starts_with("hsl(")
            {
                return Vec::new();
            }
            eq_trim
        } else if crate::live_features::launcher_provider_global_for(config, "calc") {
            trimmed
        } else {
            return Vec::new();
        };
        if expression.is_empty() {
            return Vec::new();
        }
        self.math.query(expression)
    }

    pub fn wakeup_fd(&self) -> Option<RawFd> {
        self.wake_read.as_ref().map(AsRawFd::as_raw_fd)
    }

    pub fn drain_events(&mut self) -> Vec<LiveBackendEvent> {
        if let Some(fd) = self.wakeup_fd() {
            let mut buffer = [0u8; 256];
            loop {
                let n = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
                if n == 0 {
                    self.wake_read = None;
                    break;
                }
                if n < 0 {
                    break;
                }
            }
        }
        if let Some((theme, rx)) = self.sound.loading.take() {
            match rx.try_recv() {
                Ok(Some(buffer)) => {
                    if self.audio.sound().set_notification_buffer(buffer).is_ok() {
                        self.sound.theme = Some(theme);
                        self.request_notification_sound();
                    }
                }
                Err(mpsc::TryRecvError::Empty) => self.sound.loading = Some((theme, rx)),
                _ => {}
            }
        }
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }
}

impl Default for LiveBackends {
    fn default() -> Self {
        Self::new()
    }
}

fn notification_pipe() -> (Option<OwnedFd>, Option<OwnedFd>) {
    let mut fds = [-1; 2];
    let result = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if result == 0 {
        unsafe {
            (
                Some(OwnedFd::from_raw_fd(fds[0])),
                Some(OwnedFd::from_raw_fd(fds[1])),
            )
        }
    } else {
        (None, None)
    }
}

fn signal(sender: &Sender<LiveBackendEvent>, wake: Option<&Arc<OwnedFd>>, event: LiveBackendEvent) {
    if sender.send(event).is_ok() {
        notify_wakeup_fd(wake);
    }
}

fn pixmap_to_rgba(pixmap: &Pixmap) -> Option<(u32, u32, Arc<Vec<u8>>)> {
    let w = u32::try_from(pixmap.width).ok()?;
    let h = u32::try_from(pixmap.height).ok()?;
    let rgba = pixmap.to_rgba()?;
    Some((w, h, Arc::new(rgba)))
}

fn image_data_to_live(img: &ImageData) -> Option<LiveImageData> {
    let w = usize::try_from(img.width)
        .ok()
        .filter(|&w| (1..=4096).contains(&w))?;
    let h = usize::try_from(img.height)
        .ok()
        .filter(|&h| (1..=4096).contains(&h))?;
    let channels = usize::try_from(img.channels)
        .ok()
        .filter(|&c| c == 3 || c == 4)?;
    let row_stride = usize::try_from(img.row_stride).ok()?;
    let row_bytes = w.checked_mul(channels)?;
    let last_row = h.checked_sub(1)?.checked_mul(row_stride)?;
    if row_stride < row_bytes || img.bytes.len() < last_row.checked_add(row_bytes)? {
        return None;
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &img.bytes[y * row_stride..y * row_stride + row_bytes];
        for px in row.chunks_exact(channels) {
            out.push(px[0]);
            out.push(px[1]);
            out.push(px[2]);
            out.push(if channels == 4 && img.has_alpha {
                px[3]
            } else {
                255
            });
        }
    }
    Some(LiveImageData {
        width: w as u32,
        height: h as u32,
        rgba: Arc::new(out),
    })
}

fn convert_menu_entries(entries: &[MenuEntry]) -> Vec<TrayMenuItem> {
    let mut out = Vec::new();
    for entry in entries {
        if !entry.visible {
            continue;
        }
        if entry.separator {
            out.push(TrayMenuItem::Separator);
            continue;
        }
        let clean_label = entry
            .label
            .replace("__", "\0")
            .replace('_', "")
            .replace('\0', "_");
        let children = convert_menu_entries(&entry.children);
        if clean_label.trim().is_empty() && children.is_empty() {
            continue;
        }
        let toggle_kind = match entry.toggle_kind() {
            Some(DbusMenuToggleKind::Checkmark) => MenuToggleKind::Checkmark,
            Some(DbusMenuToggleKind::Radio) => MenuToggleKind::Radio,
            None => MenuToggleKind::None,
        };
        let toggle_state = match entry.toggle_value() {
            Some(DbusMenuToggleState::On) => MenuToggleState::On,
            Some(DbusMenuToggleState::Indeterminate) => MenuToggleState::Indeterminate,
            Some(DbusMenuToggleState::Off) | None => MenuToggleState::Off,
        };
        let icon = (!entry.icon_name.is_empty()).then(|| entry.icon_name.clone());
        let mut item = if toggle_kind != MenuToggleKind::None || icon.is_some() {
            TrayMenuItem::toggle_entry(
                entry.id,
                clean_label,
                entry.enabled,
                toggle_kind,
                toggle_state,
                icon,
                children,
            )
        } else {
            TrayMenuItem::Entry {
                id: entry.id,
                label: clean_label,
                enabled: entry.enabled,
                checked: None,
                children,
            }
        };
        if !entry.icon_data.is_empty() {
            item = item.with_icon_data(entry.icon_data.clone());
        }
        out.push(item);
    }
    out
}

fn tray_item_from_info(id: String, info: TrayItemInfo) -> LiveTrayItem {
    let title = if !info.title.trim().is_empty() {
        info.title.trim().to_owned()
    } else if !info.item_name.trim().is_empty() {
        info.item_name.trim().to_owned()
    } else if !info.process_name.trim().is_empty() {
        info.process_name.trim().to_owned()
    } else {
        id.clone()
    };
    let attention = info.status.eq_ignore_ascii_case("NeedsAttention");
    let icon_name = if attention && !info.attention_icon_name.is_empty() {
        info.attention_icon_name.clone()
    } else if !info.icon_name.is_empty() {
        info.icon_name.clone()
    } else {
        title.to_ascii_lowercase()
    };
    let tooltip = title.clone();
    LiveTrayItem {
        id,
        title,
        icon_name,
        icon_theme_path: info.icon_theme_path,
        icon_rgba: info.icon.as_ref().and_then(pixmap_to_rgba),
        attention_icon_rgba: info.attention_icon.as_ref().and_then(pixmap_to_rgba),
        overlay_icon_rgba: info.overlay_icon.as_ref().and_then(pixmap_to_rgba),
        tooltip,
        has_menu: info.menu.is_some() || info.item_is_menu,
        item_is_menu: info.item_is_menu,
        attention,
    }
}

const TRAY_RPC_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_LIVE_TRAY_ITEMS: usize = 64;

fn fallback_tray_item(id: String) -> LiveTrayItem {
    LiveTrayItem {
        id: id.clone(),
        title: id.clone(),
        icon_name: id.clone(),
        icon_theme_path: String::new(),
        icon_rgba: None,
        attention_icon_rgba: None,
        overlay_icon_rgba: None,
        tooltip: id,
        has_menu: true,
        item_is_menu: false,
        attention: false,
    }
}

async fn fetch_tray_items(service: &Arc<TrayService>, ids: Vec<String>) -> LiveBackendEvent {
    let mut join_set = tokio::task::JoinSet::new();
    for (index, id) in ids.into_iter().take(MAX_LIVE_TRAY_ITEMS).enumerate() {
        let svc = Arc::clone(service);
        join_set.spawn(async move {
            if let Ok(item) = svc.item(&id) {
                if let Ok(Ok(info)) = tokio::time::timeout(TRAY_RPC_TIMEOUT, item.info()).await {
                    let method = kaze_dbus::tray::fcitx_status::resolve_input_method(
                        std::slice::from_ref(&info),
                    )
                    .map(str::to_owned);
                    return (
                        index,
                        (!is_passive_status(&info)).then(|| tray_item_from_info(id, info)),
                        method,
                    );
                }
            }
            (index, Some(fallback_tray_item(id)), None)
        });
    }
    let mut results = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(item) = res {
            results.push(item);
        }
    }
    results.sort_by_key(|(index, _, _)| *index);
    let method = results.iter_mut().find_map(|(_, _, method)| method.take());
    LiveBackendEvent::TrayItemsChanged(
        results
            .into_iter()
            .filter_map(|(_, item, _)| item)
            .collect(),
        method,
    )
}

struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);

impl AbortOnDrop {
    fn clear(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }

    fn replace(&mut self, handle: tokio::task::JoinHandle<()>) {
        self.clear();
        self.0 = Some(handle);
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.clear();
    }
}

struct TrayMenuOpenRequest<'a> {
    id: &'a str,
    x: i32,
    y: i32,
    local_anchor_rect: Option<(i32, i32, i32, i32)>,
    serial: Option<u32>,
    prefetched_menu: Option<OwnedObjectPath>,
}

async fn open_tray_dbus_menu(
    service: &Arc<TrayService>,
    sender: &Sender<LiveBackendEvent>,
    wake: Option<&Arc<OwnedFd>>,
    req: TrayMenuOpenRequest<'_>,
) -> Option<(String, String, i32, i32, OwnedObjectPath)> {
    let item = service.item(req.id).ok()?;
    let menu_path = match req.prefetched_menu {
        Some(path) => path,
        None => {
            let info = tokio::time::timeout(TRAY_RPC_TIMEOUT, item.info())
                .await
                .ok()?
                .ok()?;
            info.menu?
        }
    };
    let path_str = menu_path.as_str().to_owned();
    let menu = item.menu(menu_path.clone());
    let _ = tokio::time::timeout(TRAY_RPC_TIMEOUT, menu.opened(0, 0)).await;
    let (_, root) = tokio::time::timeout(TRAY_RPC_TIMEOUT, menu.layout_with_retry(0, 4))
        .await
        .ok()?
        .ok()?;
    let items = convert_menu_entries(&root.children);
    if items.is_empty() {
        return None;
    }
    signal(
        sender,
        wake,
        LiveBackendEvent::TrayMenuLoaded {
            item_id: req.id.to_owned(),
            menu_path: path_str.clone(),
            anchor_x: req.x,
            anchor_y: req.y,
            local_anchor_rect: req.local_anchor_rect,
            serial: req.serial,
            items,
        },
    );
    Some((req.id.to_owned(), path_str, req.x, req.y, menu_path))
}

fn sync_tray_item_watchers(
    service: &Arc<TrayService>,
    ids: &[String],
    watchers: &mut HashMap<String, tokio::task::JoinHandle<()>>,
    watcher_notify: &Arc<tokio::sync::Notify>,
) {
    let active_set: HashSet<&str> = ids
        .iter()
        .take(MAX_LIVE_TRAY_ITEMS)
        .map(String::as_str)
        .collect();
    watchers.retain(|id, handle| {
        if active_set.contains(id.as_str()) {
            true
        } else {
            handle.abort();
            false
        }
    });
    for id in ids.iter().take(MAX_LIVE_TRAY_ITEMS) {
        if watchers.contains_key(id) {
            continue;
        }
        let service_item = Arc::clone(service);
        let id_owned = id.clone();
        let notify = Arc::clone(watcher_notify);
        let handle = tokio::spawn(async move {
            use kaze_dbus::zbus::export::futures_core::Stream;
            use std::future::poll_fn;
            let Ok(item) = service_item.item(&id_owned) else {
                return;
            };
            let Ok(Ok(stream)) = tokio::time::timeout(TRAY_RPC_TIMEOUT, item.changes()).await
            else {
                return;
            };
            let mut stream = std::pin::pin!(stream);
            while poll_fn(|ctx| stream.as_mut().poll_next(ctx))
                .await
                .is_some()
            {
                notify.notify_one();
            }
        });
        watchers.insert(id.clone(), handle);
    }
}

enum DbusSessionExit {
    BusLost,
    Shutdown,
}

#[derive(Clone, PartialEq, Eq)]
struct NotifSnapshot {
    app_name: String,
    summary: String,
    body: String,
    icon: String,
    icon_is_app_icon: bool,
    raw_image: Option<Arc<ImageData>>,
    image: Option<LiveImageData>,
    image_bytes: Option<Arc<Vec<u8>>>,
    actions: Vec<(String, String)>,
    urgency: u8,
    transient: bool,
    resident: bool,
    category: String,
    desktop_entry: String,
    sender: String,
    timeout_ms: i32,
}

#[allow(clippy::too_many_arguments)]
fn spawn_tray_menu_watch(
    service: &Arc<TrayService>,
    sender: &Sender<LiveBackendEvent>,
    wake: Option<&Arc<OwnedFd>>,
    id: String,
    path_str: String,
    x: i32,
    y: i32,
    menu_path: OwnedObjectPath,
) -> tokio::task::JoinHandle<()> {
    let svc = Arc::clone(service);
    let snd = sender.clone();
    let w = wake.cloned();
    tokio::spawn(async move {
        use kaze_dbus::zbus::export::futures_core::Stream;
        use std::future::poll_fn;
        let Ok(item) = svc.item(&id) else {
            return;
        };
        let menu = item.menu(menu_path);
        let Ok(Ok(stream)) = tokio::time::timeout(TRAY_RPC_TIMEOUT, menu.changes()).await else {
            return;
        };
        let mut stream = std::pin::pin!(stream);
        while poll_fn(|ctx| stream.as_mut().poll_next(ctx))
            .await
            .is_some()
        {
            if let Ok(Ok((_, root))) =
                tokio::time::timeout(TRAY_RPC_TIMEOUT, menu.layout_with_retry(0, 4)).await
            {
                let items = convert_menu_entries(&root.children);
                if !items.is_empty() {
                    signal(
                        &snd,
                        w.as_ref(),
                        LiveBackendEvent::TrayMenuLoaded {
                            item_id: id.clone(),
                            menu_path: path_str.clone(),
                            anchor_x: x,
                            anchor_y: y,
                            local_anchor_rect: None,
                            serial: None,
                            items,
                        },
                    );
                }
            }
        }
    })
}

async fn handle_tray_command(
    service_cmd: &Arc<TrayService>,
    cmd_sender: &Sender<LiveBackendEvent>,
    cmd_wake: Option<&Arc<OwnedFd>>,
    menu_watch: &mut AbortOnDrop,
    command: LiveTrayCommand,
) {
    match command {
        LiveTrayCommand::Activate { id, x, y } => {
            if let Ok(item) = service_cmd.item(&id) {
                let info = tokio::time::timeout(TRAY_RPC_TIMEOUT, item.info())
                    .await
                    .ok()
                    .and_then(Result::ok);
                let is_menu = info.as_ref().is_some_and(|info| info.item_is_menu);
                let prefetched_menu = info.and_then(|info| info.menu);
                if is_menu
                    || !matches!(
                        tokio::time::timeout(TRAY_RPC_TIMEOUT, item.activate(x, y)).await,
                        Ok(Ok(()))
                    )
                {
                    if let Some((mid, pstr, ax, ay, mpath)) = open_tray_dbus_menu(
                        service_cmd,
                        cmd_sender,
                        cmd_wake,
                        TrayMenuOpenRequest {
                            id: &id,
                            x,
                            y,
                            local_anchor_rect: None,
                            serial: None,
                            prefetched_menu,
                        },
                    )
                    .await
                    {
                        menu_watch.replace(spawn_tray_menu_watch(
                            service_cmd,
                            cmd_sender,
                            cmd_wake,
                            mid,
                            pstr,
                            ax,
                            ay,
                            mpath,
                        ));
                    } else {
                        let _ =
                            tokio::time::timeout(TRAY_RPC_TIMEOUT, item.context_menu(x, y)).await;
                    }
                }
            }
        }
        LiveTrayCommand::SecondaryActivate { id, x, y } => {
            if let Ok(item) = service_cmd.item(&id) {
                let _ = tokio::time::timeout(TRAY_RPC_TIMEOUT, item.secondary_activate(x, y)).await;
            }
        }
        LiveTrayCommand::Scroll {
            id,
            delta,
            horizontal,
        } => {
            if let Ok(item) = service_cmd.item(&id) {
                let _ =
                    tokio::time::timeout(TRAY_RPC_TIMEOUT, item.scroll(delta, horizontal)).await;
            }
        }
        LiveTrayCommand::OpenMenu {
            id,
            x,
            y,
            local_anchor_rect,
            serial,
        } => {
            menu_watch.clear();
            if let Some((mid, pstr, ax, ay, mpath)) = open_tray_dbus_menu(
                service_cmd,
                cmd_sender,
                cmd_wake,
                TrayMenuOpenRequest {
                    id: &id,
                    x,
                    y,
                    local_anchor_rect,
                    serial,
                    prefetched_menu: None,
                },
            )
            .await
            {
                menu_watch.replace(spawn_tray_menu_watch(
                    service_cmd,
                    cmd_sender,
                    cmd_wake,
                    mid,
                    pstr,
                    ax,
                    ay,
                    mpath,
                ));
            } else if let Ok(item) = service_cmd.item(&id) {
                let _ = tokio::time::timeout(TRAY_RPC_TIMEOUT, item.context_menu(x, y)).await;
            }
        }
        LiveTrayCommand::CloseMenu { item_id, menu_path } => {
            menu_watch.clear();
            if let (Ok(item), Ok(path)) = (
                service_cmd.item(&item_id),
                OwnedObjectPath::try_from(menu_path),
            ) {
                let _ = tokio::time::timeout(TRAY_RPC_TIMEOUT, item.menu(path).closed(0, 0)).await;
            }
        }
        LiveTrayCommand::AboutToShow {
            item_id,
            menu_path,
            menu_item_id,
            anchor_x,
            anchor_y,
        } => {
            if let (Ok(item), Ok(path)) = (
                service_cmd.item(&item_id),
                OwnedObjectPath::try_from(menu_path.clone()),
            ) {
                let menu = item.menu(path);
                if matches!(
                    tokio::time::timeout(TRAY_RPC_TIMEOUT, menu.about_to_show(menu_item_id)).await,
                    Ok(Ok(true))
                ) {
                    if let Ok(Ok((_, root))) = tokio::time::timeout(
                        TRAY_RPC_TIMEOUT,
                        menu.layout_with_retry(menu_item_id, 4),
                    )
                    .await
                    {
                        let items = convert_menu_entries(&root.children);
                        if !items.is_empty() {
                            if menu_item_id == 0 {
                                signal(
                                    cmd_sender,
                                    cmd_wake,
                                    LiveBackendEvent::TrayMenuLoaded {
                                        item_id,
                                        menu_path,
                                        anchor_x,
                                        anchor_y,
                                        local_anchor_rect: None,
                                        serial: None,
                                        items,
                                    },
                                );
                            } else {
                                signal(
                                    cmd_sender,
                                    cmd_wake,
                                    LiveBackendEvent::TraySubmenuRefreshed {
                                        item_id,
                                        menu_path,
                                        parent_menu_item_id: menu_item_id,
                                        items,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
        LiveTrayCommand::ClickMenuItem {
            item_id,
            menu_path,
            menu_item_id,
        } => {
            if let (Ok(item), Ok(path)) = (
                service_cmd.item(&item_id),
                OwnedObjectPath::try_from(menu_path),
            ) {
                let _ = tokio::time::timeout(
                    TRAY_RPC_TIMEOUT,
                    item.menu(path).clicked(menu_item_id, 0),
                )
                .await;
            }
        }
    }
}

async fn run_dbus(
    buses: SharedBuses,
    mut daemon: Option<bool>,
    sender: Sender<LiveBackendEvent>,
    mut notif_cmd_rx: tokio::sync::mpsc::UnboundedReceiver<LiveNotifCommand>,
    mut tray_cmd_rx: tokio::sync::mpsc::UnboundedReceiver<LiveTrayCommand>,
    wake_write: Option<Arc<OwnedFd>>,
) {
    let mut session_rx = buses.subscribe_session();
    let _ = buses.session().await;
    loop {
        let current_lease = session_rx.borrow_and_update().clone();
        match current_lease {
            None => {
                tokio::select! {
                    changed = session_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                    cmd = notif_cmd_rx.recv() => match cmd {
                        Some(LiveNotifCommand::Enabled(enabled)) => daemon = Some(enabled),
                        None => break,
                        _ => {}
                    },
                    cmd = tray_cmd_rx.recv() => {
                        if cmd.is_none() {
                            break;
                        }
                    }
                }
            }
            Some(lease) => {
                let exit = run_dbus_connected(
                    &buses,
                    &mut daemon,
                    lease,
                    &mut session_rx,
                    &sender,
                    &mut notif_cmd_rx,
                    &mut tray_cmd_rx,
                    &wake_write,
                )
                .await;
                if matches!(exit, DbusSessionExit::Shutdown) {
                    break;
                }
            }
        }
    }
}

fn collection_retry_signal(member: &str) -> bool {
    matches!(member, "CollectionCreated" | "CollectionChanged")
}

async fn watch_secret_service_unlock(
    conn: kaze_dbus::zbus::Connection,
    sender: Sender<LiveBackendEvent>,
    wake_write: Option<Arc<OwnedFd>>,
) {
    use kaze_dbus::zbus::{
        export::futures_core::Stream, message::Type as MsgType, zvariant::OwnedValue, MatchRule,
        MessageStream,
    };
    use std::future::poll_fn;

    let owner_rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.interface("org.freedesktop.DBus"))
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.arg(0, "org.freedesktop.secrets"))
        .ok()
        .map(kaze_dbus::zbus::match_rule::Builder::build);
    let props_rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .sender("org.freedesktop.secrets")
        .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
        .and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.arg(0, "org.freedesktop.Secret.Collection"))
        .ok()
        .map(kaze_dbus::zbus::match_rule::Builder::build);
    let coll_rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .sender("org.freedesktop.secrets")
        .and_then(|b| b.interface("org.freedesktop.Secret.Service"))
        .ok()
        .map(kaze_dbus::zbus::match_rule::Builder::build);

    let mut owner_stream = match owner_rule {
        Some(rule) => MessageStream::for_match_rule(rule, &conn, Some(8))
            .await
            .ok(),
        None => None,
    };
    let mut props_stream = match props_rule {
        Some(rule) => MessageStream::for_match_rule(rule, &conn, Some(8))
            .await
            .ok(),
        None => None,
    };
    let mut coll_stream = match coll_rule {
        Some(rule) => MessageStream::for_match_rule(rule, &conn, Some(8))
            .await
            .ok(),
        None => None,
    };

    let probe =
        kaze_dbus::secret::SecretCollectionProbe::new(kaze_dbus::SessionBus::from_connection(conn));
    if probe.unlocked().await {
        signal(
            &sender,
            wake_write.as_ref(),
            LiveBackendEvent::SecretServiceChanged,
        );
    }
    if owner_stream.is_none() && props_stream.is_none() && coll_stream.is_none() {
        return;
    }

    loop {
        tokio::select! {
            msg = async {
                match owner_stream.as_mut() {
                    Some(stream) => {
                        let mut stream = std::pin::pin!(stream);
                        poll_fn(|cx| stream.as_mut().poll_next(cx)).await
                    }
                    None => std::future::pending().await,
                }
            }, if owner_stream.is_some() => {
                match msg {
                    Some(Ok(msg)) => {
                        if let Ok((_, _, new_owner)) =
                            msg.body().deserialize::<(String, String, String)>()
                        {
                            if !new_owner.is_empty() {
                                signal(
                                    &sender,
                                    wake_write.as_ref(),
                                    LiveBackendEvent::SecretServiceChanged,
                                );
                            }
                        }
                    }
                    Some(Err(_)) | None => {
                        owner_stream = None;
                    }
                }
            }
            msg = async {
                match props_stream.as_mut() {
                    Some(stream) => {
                        let mut stream = std::pin::pin!(stream);
                        poll_fn(|cx| stream.as_mut().poll_next(cx)).await
                    }
                    None => std::future::pending().await,
                }
            }, if props_stream.is_some() => {
                match msg {
                    Some(Ok(msg)) => {
                        if let Ok((_, mut changed, _)) = msg.body().deserialize::<(
                            String,
                            HashMap<String, OwnedValue>,
                            Vec<String>,
                        )>() {
                            if changed
                                .remove("Locked")
                                .and_then(|v| bool::try_from(v).ok())
                                == Some(false)
                            {
                                signal(
                                    &sender,
                                    wake_write.as_ref(),
                                    LiveBackendEvent::SecretServiceChanged,
                                );
                            }
                        }
                    }
                    Some(Err(_)) | None => {
                        props_stream = None;
                    }
                }
            }
            msg = async {
                match coll_stream.as_mut() {
                    Some(stream) => {
                        let mut stream = std::pin::pin!(stream);
                        poll_fn(|cx| stream.as_mut().poll_next(cx)).await
                    }
                    None => std::future::pending().await,
                }
            }, if coll_stream.is_some() => {
                match msg {
                    Some(Ok(msg)) => {
                        if msg.header().member().is_some_and(|member| collection_retry_signal(member.as_str())) {
                            signal(&sender, wake_write.as_ref(), LiveBackendEvent::SecretServiceChanged);
                        }
                    }
                    Some(Err(_)) | None => {
                        coll_stream = None;
                    }
                }
            }
            else => break,
        }
    }
}

async fn start_notifications(
    conn: &kaze_dbus::zbus::Connection,
    daemon: Option<bool>,
    sender: &Sender<LiveBackendEvent>,
    wake: &Option<Arc<OwnedFd>>,
) -> Option<NotificationService> {
    use kaze_dbus::notification::notification_service::ManagedEvent;
    match daemon {
        Some(false) => None,
        None => NotificationService::start_on(conn.clone(), Duration::from_secs(30))
            .await
            .ok(),
        Some(true) => {
            let sender = sender.clone();
            let wake = wake.clone();
            NotificationService::start_managed(conn.clone(), move |event| {
                let event = match event {
                    ManagedEvent::Close(id) => LiveBackendEvent::NotificationClosed(id),
                    ManagedEvent::Notify(item, id, reply) => LiveBackendEvent::NotificationAdded {
                        id,
                        reply: Some(NotificationReply(Arc::new(Mutex::new(Some(reply))))),
                        app_name: item.app_name,
                        summary: item.summary,
                        body: item.body,
                        icon: if item.icon.is_empty() {
                            item.desktop_entry.clone()
                        } else {
                            item.icon
                        },
                        icon_is_app_icon: item.icon_is_app_icon,
                        image: item.image.as_deref().and_then(image_data_to_live),
                        image_bytes: item.image_bytes,
                        actions: item.actions,
                        urgency: item.urgency,
                        transient: item.transient,
                        resident: item.resident,
                        category: item.category,
                        desktop_entry: item.desktop_entry,
                        sender: item.sender,
                        timeout_ms: item.timeout_ms,
                    },
                };
                signal(&sender, wake.as_ref(), event);
            })
            .await
            .ok()
        }
    }
}

async fn monitor_inhibitors(buses: &SharedBuses, saver: &kaze_dbus::idle::ScreenSaver) {
    let mut system = buses.subscribe_system();
    let _ = buses.system().await;
    loop {
        let lease = system.borrow_and_update().clone();
        if let Some(lease) = lease {
            tokio::select! {
                _ = kaze_dbus::idle::screensaver_poll_source::monitor_logind(&lease.bus, saver) => {
                    saver.set_logind_inhibited("").await;
                    if system.changed().await.is_err() { return; }
                }
                changed = system.changed() => if changed.is_err() { return; }
            }
            saver.set_logind_inhibited("").await;
        } else if system.changed().await.is_err() {
            return;
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_dbus_connected(
    buses: &SharedBuses,
    daemon: &mut Option<bool>,
    lease: BusLease<kaze_dbus::SessionBus>,
    session_rx: &mut tokio::sync::watch::Receiver<Option<BusLease<kaze_dbus::SessionBus>>>,
    sender: &Sender<LiveBackendEvent>,
    notif_cmd_rx: &mut tokio::sync::mpsc::UnboundedReceiver<LiveNotifCommand>,
    tray_cmd_rx: &mut tokio::sync::mpsc::UnboundedReceiver<LiveTrayCommand>,
    wake_write: &Option<Arc<OwnedFd>>,
) -> DbusSessionExit {
    let bus_gen = lease.generation;
    let conn = lease.bus.connection().clone();
    let mut notifications = start_notifications(&conn, *daemon, sender, wake_write).await;
    let mut notification_events = notifications
        .as_ref()
        .filter(|_| daemon.is_none())
        .map(NotificationService::subscribe);

    let saver_service = ScreenSaverService::start_on(conn.clone()).await.ok();
    let saver = saver_service
        .as_ref()
        .map(|svc| svc.state().clone())
        .unwrap_or_default();
    let mut saver_changes = Some(saver.subscribe());
    let monitor = monitor_inhibitors(buses, &saver);
    tokio::pin!(monitor);
    let mut last_saver_inhibited = false;

    let item_watchers = Arc::new(Mutex::new(HashMap::new()));
    let watcher_notify = Arc::new(tokio::sync::Notify::new());
    let mut tray_watcher_pump: Option<tokio::task::JoinHandle<()>> = None;
    let mut tray_refresh_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut tray_cmd_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut tray_cmd_tx: Option<tokio::sync::mpsc::Sender<LiveTrayCommand>> = None;
    let had_tray_items = Arc::new(AtomicBool::new(false));

    let mut secret_watch_task: Option<tokio::task::JoinHandle<()>> = Some(tokio::spawn(
        watch_secret_service_unlock(conn.clone(), sender.clone(), wake_write.clone()),
    ));
    let tray_service = match TrayService::start_on(conn.clone()).await {
        Ok(service) => {
            let service = Arc::new(service);
            if let Ok(changes) = service.watcher_changes().await {
                let notify = Arc::clone(&watcher_notify);
                tray_watcher_pump = Some(tokio::spawn(async move {
                    use kaze_dbus::zbus::export::futures_core::Stream;
                    use std::future::poll_fn;
                    let mut changes = std::pin::pin!(changes);
                    while poll_fn(|context| changes.as_mut().poll_next(context))
                        .await
                        .is_some()
                    {
                        notify.notify_one();
                    }
                }));
            }
            let refresh_service = Arc::clone(&service);
            let refresh_watchers = Arc::clone(&item_watchers);
            let refresh_notify = Arc::clone(&watcher_notify);
            let refresh_sender = sender.clone();
            let refresh_wake = wake_write.clone();
            let refresh_had_items = Arc::clone(&had_tray_items);
            tray_refresh_task = Some(tokio::spawn(async move {
                if let Ok(Ok(items)) =
                    tokio::time::timeout(TRAY_RPC_TIMEOUT, refresh_service.registered_items()).await
                {
                    if let Ok(mut watchers) = refresh_watchers.lock() {
                        sync_tray_item_watchers(
                            &refresh_service,
                            &items,
                            &mut watchers,
                            &refresh_notify,
                        );
                    }
                    if !items.is_empty() {
                        refresh_had_items.store(true, Ordering::Release);
                        let event = fetch_tray_items(&refresh_service, items).await;
                        signal(&refresh_sender, refresh_wake.as_ref(), event);
                    }
                }
                loop {
                    refresh_notify.notified().await;
                    let Ok(Ok(items)) =
                        tokio::time::timeout(TRAY_RPC_TIMEOUT, refresh_service.registered_items())
                            .await
                    else {
                        continue;
                    };
                    if let Ok(mut watchers) = refresh_watchers.lock() {
                        sync_tray_item_watchers(
                            &refresh_service,
                            &items,
                            &mut watchers,
                            &refresh_notify,
                        );
                    }
                    refresh_had_items.store(!items.is_empty(), Ordering::Release);
                    let event = fetch_tray_items(&refresh_service, items).await;
                    signal(&refresh_sender, refresh_wake.as_ref(), event);
                }
            }));
            let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel(32);
            let cmd_service = Arc::clone(&service);
            let cmd_sender = sender.clone();
            let cmd_wake = wake_write.clone();
            tray_cmd_task = Some(tokio::spawn(async move {
                let mut menu_watch = AbortOnDrop(None);
                while let Some(cmd) = cmd_rx.recv().await {
                    handle_tray_command(
                        &cmd_service,
                        &cmd_sender,
                        cmd_wake.as_ref(),
                        &mut menu_watch,
                        cmd,
                    )
                    .await;
                }
            }));
            tray_cmd_tx = Some(cmd_tx);
            Some(service)
        }
        Err(_) => None,
    };

    let mut previous: BTreeMap<u32, NotifSnapshot> = BTreeMap::new();
    let mut exit = DbusSessionExit::BusLost;

    loop {
        if session_rx
            .borrow()
            .as_ref()
            .is_none_or(|current| current.generation != bus_gen)
        {
            break;
        }
        tokio::select! {
            () = &mut monitor => break,
            changed = session_rx.changed() => {
                match changed {
                    Ok(()) => {
                        let still_same = session_rx
                            .borrow()
                            .as_ref()
                            .is_some_and(|current| current.generation == bus_gen);
                        if !still_same {
                            break;
                        }
                    }
                    Err(_) => {
                        exit = DbusSessionExit::Shutdown;
                        break;
                    }
                }
            }
            changed = async {
                match notification_events.as_mut() {
                    Some(rx) => rx.changed().await,
                    None => std::future::pending().await,
                }
            }, if notification_events.is_some() => {
                if changed.is_err() {
                    notification_events = None;
                    continue;
                }
                let Some(ref notifications_svc) = notifications else {
                    notification_events = None;
                    continue;
                };
                let current: BTreeMap<u32, NotifSnapshot> = notifications_svc
                    .notifications()
                    .await
                    .into_iter()
                    .map(|item| {
                        let icon = if !item.icon.is_empty() {
                            item.icon
                        } else {
                            item.desktop_entry.clone()
                        };
                        let image = match (
                            previous.get(&item.id).and_then(|prev| {
                                prev.raw_image
                                    .as_ref()
                                    .zip(item.image.as_ref())
                                    .filter(|(a, b)| Arc::ptr_eq(a, b))
                                    .map(|_| prev.image.clone())
                            }),
                            item.image.as_deref(),
                        ) {
                            (Some(cached), _) => cached,
                            (None, Some(raw)) => image_data_to_live(raw),
                            (None, None) => None,
                        };
                        (
                            item.id,
                            NotifSnapshot {
                                app_name: item.app_name,
                                summary: item.summary,
                                body: item.body,
                                icon,
                                icon_is_app_icon: item.icon_is_app_icon,
                                raw_image: item.image,
                                image,
                                image_bytes: item.image_bytes,
                                actions: item.actions,
                                urgency: item.urgency,
                                transient: item.transient,
                                resident: item.resident,
                                category: item.category,
                                desktop_entry: item.desktop_entry,
                                sender: item.sender,
                                timeout_ms: item.timeout_ms,
                            },
                        )
                    })
                    .collect();
                for (id, snap) in &current {
                    let is_changed = previous.get(id).is_none_or(|prev| prev != snap);
                    if is_changed {
                        signal(
                            sender,
                            wake_write.as_ref(),
                            LiveBackendEvent::NotificationAdded {
                                id: *id,
                                reply: None,
                                app_name: snap.app_name.clone(),
                                summary: snap.summary.clone(),
                                body: snap.body.clone(),
                                icon: snap.icon.clone(),
                                icon_is_app_icon: snap.icon_is_app_icon,
                                image: snap.image.clone(),
                                image_bytes: snap.image_bytes.clone(),
                                actions: snap.actions.clone(),
                                urgency: snap.urgency,
                                transient: snap.transient,
                                resident: snap.resident,
                                category: snap.category.clone(),
                                desktop_entry: snap.desktop_entry.clone(),
                                sender: snap.sender.clone(),
                                timeout_ms: snap.timeout_ms,
                            },
                        );
                    }
                }
                for id in previous.keys().filter(|id| !current.contains_key(id)) {
                    signal(
                        sender,
                        wake_write.as_ref(),
                        LiveBackendEvent::NotificationClosed(*id),
                    );
                }
                previous = current;
            }
            changed = async {
                match saver_changes.as_mut() {
                    Some(rx) => rx.changed().await,
                    None => std::future::pending().await,
                }
            }, if saver_changes.is_some() => {
                if changed.is_err() {
                    saver_changes = None;
                    continue;
                }
                if let Some(rx) = saver_changes.as_ref() {
                    let next = *rx.borrow() > 0;
                    if last_saver_inhibited != next {
                        last_saver_inhibited = next;
                        signal(
                            sender,
                            wake_write.as_ref(),
                            LiveBackendEvent::ScreenSaverInhibited(next),
                        );
                    }
                }
            }
            cmd = notif_cmd_rx.recv() => {
                let Some(cmd) = cmd else {
                    exit = DbusSessionExit::Shutdown;
                    break;
                };
                if let LiveNotifCommand::Enabled(enabled) = cmd {
                    *daemon = Some(enabled);
                    if !enabled {
                        if let Some(service) = notifications.take() {
                            for item in service.notifications().await {
                                signal(sender, wake_write.as_ref(), LiveBackendEvent::NotificationClosed(item.id));
                            }
                            let _ = service.stop().await;
                        }
                    } else if notifications.is_none() {
                        notifications = start_notifications(&conn, *daemon, sender, wake_write).await;
                    }
                    continue;
                }
                if let Some(ref notifications_svc) = notifications {
                    match cmd {
                        LiveNotifCommand::Enabled(_) => {},
                        LiveNotifCommand::Close(id, reason) => {
                            let _ = notifications_svc
                                .close(id, reason)
                                .await;
                        }
                        LiveNotifCommand::Action {
                            dbus_id,
                            action_key,
                            reply_text,
                            token,
                        } => {
                            if !reply_text.is_empty() {
                                let _ = notifications_svc
                                    .reply(dbus_id, &reply_text, &token)
                                    .await;
                            } else {
                                let _ = notifications_svc
                                    .action(dbus_id, &action_key, &token)
                                    .await;
                            }
                        }
                        LiveNotifCommand::Reply {
                            dbus_id,
                            text,
                            token,
                            dismiss,
                        } => {
                            let _ = notifications_svc.reply(dbus_id, &text, &token).await;
                            if dismiss {
                                let _ = notifications_svc
                                    .close(dbus_id, kaze_dbus::notification::CloseReason::Dismissed)
                                    .await;
                            }
                        }
                    }
                }
            }
            cmd = tray_cmd_rx.recv() => {
                let Some(cmd) = cmd else {
                    exit = DbusSessionExit::Shutdown;
                    break;
                };
                if let Some(ref tx) = tray_cmd_tx {
                    let _ = tx.try_send(cmd);
                }
            }
        }
    }

    drop(tray_cmd_tx);
    if let Some(task) = secret_watch_task.take() {
        task.abort();
    }
    if let Some(task) = tray_cmd_task.take() {
        task.abort();
    }
    if let Some(task) = tray_refresh_task.take() {
        task.abort();
    }
    if let Some(pump) = tray_watcher_pump.take() {
        pump.abort();
    }
    if let Ok(mut watchers) = item_watchers.lock() {
        for (_, handle) in watchers.drain() {
            handle.abort();
        }
    }
    if let Some(service) = notifications {
        if daemon.is_some() {
            for item in service.notifications().await {
                signal(
                    sender,
                    wake_write.as_ref(),
                    LiveBackendEvent::NotificationClosed(item.id),
                );
            }
        }
        let _ = service.stop().await;
    }
    drop(saver_service);
    drop(tray_service);

    if matches!(exit, DbusSessionExit::BusLost) {
        for id in previous.keys() {
            signal(
                sender,
                wake_write.as_ref(),
                LiveBackendEvent::NotificationClosed(*id),
            );
        }
        if had_tray_items.load(Ordering::Acquire) {
            signal(
                sender,
                wake_write.as_ref(),
                LiveBackendEvent::TrayItemsChanged(Vec::new(), None),
            );
        }
        if last_saver_inhibited {
            signal(
                sender,
                wake_write.as_ref(),
                LiveBackendEvent::ScreenSaverInhibited(false),
            );
        }
    }
    exit
}

fn first_backlight() -> Option<std::path::PathBuf> {
    let mut devices: Vec<_> = fs::read_dir("/sys/class/backlight")
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    devices.sort();
    devices
        .into_iter()
        .find(|path| path.join("brightness").is_file() && path.join("max_brightness").is_file())
}

fn read_number(path: &Path) -> Result<u32, String> {
    fs::read_to_string(path)
        .map_err(|error| error.to_string())?
        .trim()
        .parse()
        .map_err(|error: std::num::ParseIntError| error.to_string())
}

fn read_brightness(path: &Path) -> Option<u8> {
    let current = read_number(&path.join("brightness")).ok()?;
    let maximum = read_number(&path.join("max_brightness")).ok()?;
    (maximum > 0).then(|| {
        ((u64::from(current.min(maximum)) * 100 + u64::from(maximum) / 2) / u64::from(maximum))
            as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_creation_and_unlock_are_retry_signals() {
        assert!(super::collection_retry_signal("CollectionCreated"));
        assert!(super::collection_retry_signal("CollectionChanged"));
        assert!(!super::collection_retry_signal("CollectionDeleted"));
    }

    #[tokio::test]
    async fn watcher_reconciles_an_already_unlocked_collection_after_subscribing(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use kaze_dbus::zbus::{
            self,
            export::futures_core::Stream,
            zvariant::{ObjectPath, Value},
        };
        let mut bus = RestartablePrivateBus::new_stopped()?;
        bus.start()?;
        let conn = bus.builder()?.build().await?;
        let probe = kaze_dbus::secret::SecretCollectionProbe::new(
            kaze_dbus::SessionBus::from_connection(conn.clone()),
        );
        assert!(!probe.unlocked().await);
        let server = bus
            .builder()?
            .name("org.freedesktop.secrets")?
            .build()
            .await?;
        let mut stream = zbus::MessageStream::from(&server);
        let (sender, events) = mpsc::channel();
        let watcher = tokio::spawn(watch_secret_service_unlock(conn, sender, None));
        tokio::time::timeout(Duration::from_secs(4), async {
            while let Some(Ok(msg)) =
                std::future::poll_fn(|cx| std::pin::Pin::new(&mut stream).poll_next(cx)).await
            {
                let header = msg.header();
                if header.message_type() != zbus::message::Type::MethodCall {
                    continue;
                }
                match header.member().map(|name| name.as_str()) {
                    Some("GetAll") => server.reply(&header, &kaze_dbus::Properties::new()).await?,
                    Some("OpenSession") => {
                        server
                            .reply(
                                &header,
                                &(Value::from(""), ObjectPath::try_from("/session")?),
                            )
                            .await?
                    }
                    Some("ReadAlias") => {
                        server
                            .reply(&header, &ObjectPath::try_from("/collection")?)
                            .await?
                    }
                    Some("Get") => server.reply(&header, &Value::from(false)).await?,
                    Some("Close") => {
                        server.reply(&header, &()).await?;
                        break;
                    }
                    _ => panic!("unexpected secret service request"),
                }
            }
            for signal in [false, true] {
                if signal {
                    server
                        .emit_signal(
                            None::<&str>,
                            "/org/freedesktop/secrets",
                            "org.freedesktop.Secret.Service",
                            "CollectionCreated",
                            &(ObjectPath::try_from("/collection")?,),
                        )
                        .await?;
                }
                while !matches!(
                    events.try_recv(),
                    Ok(LiveBackendEvent::SecretServiceChanged)
                ) {
                    tokio::task::yield_now().await;
                }
            }
            Ok::<_, zbus::Error>(())
        })
        .await??;
        watcher.abort();
        Ok(())
    }

    #[test]
    fn notification_sound_requires_unmuted_enabled_audio() {
        let mut cfg = kaze_config::config_types::AudioConfig::default();
        assert!(sound_enabled(&cfg, false));
        assert!(!sound_enabled(&cfg, true));
        cfg.enable_sounds = false;
        assert!(!sound_enabled(&cfg, false));
        cfg.enable_sounds = true;
        cfg.enable_notification_sounds = false;
        assert!(!sound_enabled(&cfg, false));
        cfg.enable_notification_sounds = true;
        cfg.sound_volume = 0.0;
        assert!(!sound_enabled(&cfg, false));
    }

    #[test]
    fn calculator_queries_return_results() {
        let mut backends = LiveBackends {
            sound: NotificationSound::default(),
            events: mpsc::channel().1,
            notif_cmd_tx: None,
            tray_cmd_tx: None,
            runtime_handle: None,
            buses: None,
            wake_read: notification_pipe().0,
            audio: PipeWireService::new(),
            last_audio: (0, false),
            last_audio_serial: 0,
            icons: IconResolver::new(true),
            math: MathProvider::new(),
        };
        assert_eq!(backends.search_launcher_extras("2 + 2")[0].title, "= 4");
    }

    #[test]
    fn brightness_calculation_and_wakeup_pipe_work_without_devices() {
        let dir = tempfile::tempdir().expect("brightness fixture directory");
        fs::write(dir.path().join("brightness"), "25\n").expect("brightness fixture");
        fs::write(dir.path().join("max_brightness"), "100\n").expect("maximum fixture");
        assert_eq!(read_brightness(dir.path()), Some(25));
        let (read, write) = notification_pipe();
        let (sender, receiver) = mpsc::channel();
        let read = read.expect("pipe reader");
        let write = Arc::new(write.expect("pipe writer"));
        signal(
            &sender,
            Some(&write),
            LiveBackendEvent::NotificationClosed(9),
        );
        assert_eq!(
            receiver.try_recv().ok(),
            Some(LiveBackendEvent::NotificationClosed(9))
        );
        let mut byte = [0u8; 1];
        let result = unsafe { libc::read(read.as_raw_fd(), byte.as_mut_ptr().cast(), 1) };
        assert_eq!(result, 1);
        assert_eq!(byte[0], 1);
    }

    #[tokio::test]
    async fn run_dbus_recovers_from_initial_failure_and_session_bus_drop_without_duplicates(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::{idle, notification, zbus, Properties};

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(Some(bus_daemon.address()), None, policy);
        let (sender, events) = mpsc::channel();
        let (notif_tx, notif_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_tx, tray_rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(run_dbus(
            buses.clone(),
            None,
            sender,
            notif_rx,
            tray_rx,
            None,
        ));

        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(!task.is_finished());
        assert!(buses.session_reconnect_attempts() >= 1);

        bus_daemon.start()?;
        let client1 = {
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            loop {
                if let Ok(conn) = bus_daemon.builder()?.build().await {
                    let daemon = zbus::fdo::DBusProxy::new(&conn).await?;
                    let has_notif = daemon
                        .name_has_owner(notification::NAME.try_into()?)
                        .await
                        .unwrap_or(false);
                    let has_saver = daemon
                        .name_has_owner(idle::NAME.try_into()?)
                        .await
                        .unwrap_or(false);
                    if has_notif && has_saver {
                        break conn;
                    }
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for initial D-Bus services"
                );
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        };

        let notif_proxy = zbus::Proxy::new(
            &client1,
            notification::NAME,
            notification::PATH,
            notification::NAME,
        )
        .await?;
        let first_id: u32 = notif_proxy
            .call(
                "Notify",
                &(
                    "test-app",
                    0u32,
                    "",
                    "Before drop",
                    "Body 1",
                    Vec::<String>::new(),
                    Properties::new(),
                    -1i32,
                ),
            )
            .await?;
        let saver_proxy =
            zbus::Proxy::new(&client1, idle::NAME, idle::PATHS[0], idle::NAME).await?;
        let _cookie: u32 = saver_proxy.call("Inhibit", &("test", "playback")).await?;

        let mut saw_first = false;
        let mut saw_inhibited = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while (!saw_first || !saw_inhibited) && std::time::Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                match ev {
                    LiveBackendEvent::NotificationAdded { id, summary, .. }
                        if id == first_id && summary == "Before drop" =>
                    {
                        saw_first = true;
                    }
                    LiveBackendEvent::ScreenSaverInhibited(true) => {
                        saw_inhibited = true;
                    }
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw_first);
        assert!(saw_inhibited);

        drop(notif_proxy);
        drop(saver_proxy);
        drop(client1);
        bus_daemon.stop();

        let mut saw_closed = false;
        let mut saw_uninhibited = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while (!saw_closed || !saw_uninhibited) && std::time::Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                match ev {
                    LiveBackendEvent::NotificationClosed(id) if id == first_id => {
                        saw_closed = true;
                    }
                    LiveBackendEvent::ScreenSaverInhibited(false) => {
                        saw_uninhibited = true;
                    }
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw_closed, "stale notification must close on bus drop");
        assert!(
            saw_uninhibited,
            "stale screensaver state must clear on bus drop"
        );

        bus_daemon.start()?;
        let client2 = {
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            loop {
                if let Ok(conn) = bus_daemon.builder()?.build().await {
                    let daemon = zbus::fdo::DBusProxy::new(&conn).await?;
                    if daemon
                        .name_has_owner(notification::NAME.try_into()?)
                        .await
                        .unwrap_or(false)
                    {
                        break conn;
                    }
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for reconnected NotificationService"
                );
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        };

        let notif_proxy2 = zbus::Proxy::new(
            &client2,
            notification::NAME,
            notification::PATH,
            notification::NAME,
        )
        .await?;
        let second_id: u32 = notif_proxy2
            .call(
                "Notify",
                &(
                    "test-app",
                    0u32,
                    "",
                    "After restart",
                    "Body 2",
                    Vec::<String>::new(),
                    Properties::new(),
                    -1i32,
                ),
            )
            .await?;

        let mut after_count = 0usize;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while after_count == 0 && std::time::Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                if matches!(
                    ev,
                    LiveBackendEvent::NotificationAdded { id, ref summary, .. }
                        if id == second_id && summary == "After restart"
                ) {
                    after_count += 1;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
        while let Ok(ev) = events.try_recv() {
            if matches!(
                ev,
                LiveBackendEvent::NotificationAdded { id, ref summary, .. }
                    if id == second_id && summary == "After restart"
            ) {
                after_count += 1;
            }
        }
        assert_eq!(
            after_count, 1,
            "expected exactly one notification event after reconnect"
        );

        drop(notif_tx);
        drop(tray_tx);
        tokio::time::timeout(Duration::from_secs(2), task).await??;
        Ok(())
    }

    #[tokio::test]
    async fn hung_sni_items_do_not_starve_notifications_and_activate_fallback_watches_menu(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::{notification, zbus, Properties};
        use std::sync::atomic::AtomicBool;
        use zbus::zvariant::{ObjectPath, OwnedValue, Value};

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        bus_daemon.start()?;

        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(Some(bus_daemon.address()), None, policy);
        let (event_tx, events) = mpsc::channel();
        let (notif_tx, notif_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_tx, tray_rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(run_dbus(buses, None, event_tx, notif_rx, tray_rx, None));

        let client = {
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                if let Ok(conn) = bus_daemon.builder()?.build().await {
                    let daemon = zbus::fdo::DBusProxy::new(&conn).await?;
                    let has_notif = daemon
                        .name_has_owner(notification::NAME.try_into()?)
                        .await
                        .unwrap_or(false);
                    let has_watcher = daemon
                        .name_has_owner("org.kde.StatusNotifierWatcher".try_into()?)
                        .await
                        .unwrap_or(false);
                    if has_notif && has_watcher {
                        break conn;
                    }
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for NotificationService and StatusNotifierWatcher"
                );
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        };

        let mut hung_conns = Vec::new();
        for idx in 0..3 {
            let conn = bus_daemon.builder()?.build().await?;
            let watcher = zbus::Proxy::new(
                &conn,
                "org.kde.StatusNotifierWatcher",
                "/StatusNotifierWatcher",
                "org.kde.StatusNotifierWatcher",
            )
            .await?;
            watcher
                .call::<_, _, ()>("RegisterStatusNotifierItem", &(format!("/Hung{idx}"),))
                .await?;
            hung_conns.push(conn);
        }

        let updated = Arc::new(AtomicBool::new(false));
        let healthy_conn = bus_daemon.builder()?.build().await?;
        let healthy_unique = healthy_conn
            .unique_name()
            .ok_or("missing healthy unique name")?
            .as_str()
            .to_owned();
        let healthy_id = format!("{healthy_unique}/HealthyItem");
        let healthy_task_conn = healthy_conn.clone();
        let healthy_updated = Arc::clone(&updated);
        let healthy_task = tokio::spawn(async move {
            use kaze_dbus::zbus::export::futures_core::Stream;
            use std::future::poll_fn;
            let stream = zbus::MessageStream::from(&healthy_task_conn);
            let mut stream = std::pin::pin!(stream);
            while let Some(Ok(msg)) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                if msg.header().message_type() != zbus::message::Type::MethodCall {
                    continue;
                }
                let member = msg
                    .header()
                    .member()
                    .map(|m| m.as_str().to_owned())
                    .unwrap_or_default();
                let path = msg
                    .header()
                    .path()
                    .map(|p| p.as_str().to_owned())
                    .unwrap_or_default();
                match (path.as_str(), member.as_str()) {
                    ("/HealthyItem", "GetAll") => {
                        let mut props: Properties = HashMap::new();
                        props.insert(
                            "Title".into(),
                            OwnedValue::try_from(Value::from("Healthy App")).expect("title"),
                        );
                        props.insert(
                            "Status".into(),
                            OwnedValue::try_from(Value::from("Active")).expect("status"),
                        );
                        props.insert("ItemIsMenu".into(), OwnedValue::from(true));
                        props.insert(
                            "Menu".into(),
                            OwnedValue::from(ObjectPath::try_from("/MenuBar").expect("menu path")),
                        );
                        let _ = healthy_task_conn.reply(&msg.header(), &props).await;
                    }
                    ("/MenuBar", "AboutToShow") => {
                        let _ = healthy_task_conn.reply(&msg.header(), &(false,)).await;
                    }
                    ("/MenuBar", "Event") => {
                        let _ = healthy_task_conn.reply(&msg.header(), &()).await;
                    }
                    ("/MenuBar", "GetLayout") => {
                        let is_updated = healthy_updated.load(Ordering::Acquire);
                        let label = if is_updated {
                            "Updated Label"
                        } else {
                            "Initial Label"
                        };
                        let child = (
                            1i32,
                            HashMap::from([(
                                "label".to_owned(),
                                OwnedValue::try_from(Value::from(label)).expect("label"),
                            )]),
                            Vec::<OwnedValue>::new(),
                        );
                        let child_val =
                            OwnedValue::try_from(Value::from(child)).expect("child tuple");
                        let rev = if is_updated { 2u32 } else { 1u32 };
                        let layout = (
                            rev,
                            (0i32, HashMap::<String, OwnedValue>::new(), vec![child_val]),
                        );
                        let _ = healthy_task_conn.reply(&msg.header(), &layout).await;
                    }
                    _ => {}
                }
            }
        });
        let healthy_watcher = zbus::Proxy::new(
            &healthy_conn,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        )
        .await?;
        let tray_start = Instant::now();
        healthy_watcher
            .call::<_, _, ()>("RegisterStatusNotifierItem", &("/HealthyItem",))
            .await?;

        let notif_proxy = zbus::Proxy::new(
            &client,
            notification::NAME,
            notification::PATH,
            notification::NAME,
        )
        .await?;
        let notif_start = Instant::now();
        let notif_id: u32 = notif_proxy
            .call(
                "Notify",
                &(
                    "test-app",
                    0u32,
                    "",
                    "Fast Notification",
                    "Must not block on hung SNI",
                    Vec::<String>::new(),
                    Properties::new(),
                    -1i32,
                ),
            )
            .await?;

        let mut saw_notif = false;
        let mut saw_healthy_tray = false;
        let deadline = Instant::now() + Duration::from_secs(6);
        while (!saw_notif || !saw_healthy_tray) && Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                match ev {
                    LiveBackendEvent::NotificationAdded { id, summary, .. }
                        if id == notif_id && summary == "Fast Notification" =>
                    {
                        assert!(
                            notif_start.elapsed() < Duration::from_millis(600),
                            "notification starved by hung SNI refresh: {:?}",
                            notif_start.elapsed()
                        );
                        saw_notif = true;
                    }
                    LiveBackendEvent::TrayItemsChanged(items, _)
                        if items.iter().any(|item| item.title == "Healthy App") =>
                    {
                        assert!(
                            tray_start.elapsed() < Duration::from_millis(5000),
                            "tray fetch ran sequentially instead of concurrently: {:?}",
                            tray_start.elapsed()
                        );
                        saw_healthy_tray = true;
                    }
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw_notif, "notification event missing");
        assert!(saw_healthy_tray, "healthy tray item missing");

        tray_tx.send(LiveTrayCommand::Activate {
            id: healthy_id.clone(),
            x: 10,
            y: 20,
        })?;
        let mut saw_initial_menu = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while !saw_initial_menu && Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                if let LiveBackendEvent::TrayMenuLoaded { item_id, items, .. } = ev {
                    if item_id == healthy_id
                        && items.iter().any(|entry| {
                            matches!(entry, TrayMenuItem::Entry { label, .. } if label == "Initial Label")
                        })
                    {
                        saw_initial_menu = true;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw_initial_menu, "Activate fallback menu did not open");

        updated.store(true, Ordering::Release);
        tokio::time::sleep(Duration::from_millis(80)).await;
        healthy_conn
            .emit_signal(
                None::<zbus::names::BusName<'_>>,
                "/MenuBar",
                "com.canonical.dbusmenu",
                "LayoutUpdated",
                &(2u32, 0i32),
            )
            .await?;

        let mut saw_updated_menu = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while !saw_updated_menu && Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                if let LiveBackendEvent::TrayMenuLoaded { item_id, items, .. } = ev {
                    if item_id == healthy_id
                        && items.iter().any(|entry| {
                            matches!(entry, TrayMenuItem::Entry { label, .. } if label == "Updated Label")
                        })
                    {
                        saw_updated_menu = true;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            saw_updated_menu,
            "Activate fallback did not wire spawn_tray_menu_watch"
        );

        healthy_task.abort();
        drop(notif_tx);
        drop(tray_tx);
        drop(hung_conns);
        drop(healthy_conn);
        tokio::time::timeout(Duration::from_secs(2), task).await??;
        Ok(())
    }

    #[tokio::test]
    async fn notification_enable_daemon_gates_ownership_and_managed_identity_across_toggles_and_reconnect(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::{idle, notification, zbus, Properties};

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        bus_daemon.start()?;
        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(Some(bus_daemon.address()), None, policy);
        let (sender, events) = mpsc::channel();
        let (notif_tx, notif_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_tx, tray_rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(run_dbus(
            buses.clone(),
            Some(false),
            sender,
            notif_rx,
            tray_rx,
            None,
        ));

        let client = bus_daemon.builder()?.build().await?;
        let dbus = zbus::fdo::DBusProxy::new(&client).await?;
        let deadline = Instant::now() + Duration::from_secs(4);
        while !dbus
            .name_has_owner(idle::NAME.try_into()?)
            .await
            .unwrap_or(false)
        {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for ScreenSaver"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            !dbus
                .name_has_owner(notification::NAME.try_into()?)
                .await
                .unwrap_or(true),
            "notification daemon must not own D-Bus name when disabled"
        );

        let _ = notif_tx.send(LiveNotifCommand::Enabled(true));
        let deadline = Instant::now() + Duration::from_secs(4);
        while !dbus
            .name_has_owner(notification::NAME.try_into()?)
            .await
            .unwrap_or(false)
        {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for notification enable"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let proxy = zbus::Proxy::new(
            &client,
            notification::NAME,
            notification::PATH,
            notification::NAME,
        )
        .await?;
        let notify_once = |proxy: zbus::Proxy<'static>| async move {
            proxy
                .call::<_, _, u32>(
                    "Notify",
                    &(
                        "app",
                        0u32,
                        "",
                        "Dup",
                        "Body",
                        Vec::<String>::new(),
                        Properties::new(),
                        5000i32,
                    ),
                )
                .await
        };
        let first_call = tokio::spawn(notify_once(proxy.clone()));
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut resolved = false;
        while !resolved && Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                if let LiveBackendEvent::NotificationAdded {
                    reply: Some(reply), ..
                } = ev
                {
                    reply.resolve(42);
                    resolved = true;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(resolved);
        assert_eq!(first_call.await??, 42);

        let second_call = tokio::spawn(notify_once(proxy.clone()));
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut resolved_dup = false;
        while !resolved_dup && Instant::now() < deadline {
            while let Ok(ev) = events.try_recv() {
                if let LiveBackendEvent::NotificationAdded {
                    reply: Some(reply), ..
                } = ev
                {
                    reply.resolve(42);
                    resolved_dup = true;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(resolved_dup);
        assert_eq!(second_call.await??, 42);

        let listed: Vec<Properties> = proxy.call("GetNotifications", &()).await?;
        assert_eq!(listed.len(), 1);

        let _ = notif_tx.send(LiveNotifCommand::Enabled(false));
        let deadline = Instant::now() + Duration::from_secs(4);
        while dbus
            .name_has_owner(notification::NAME.try_into()?)
            .await
            .unwrap_or(true)
        {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for notification release"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        drop(proxy);
        drop(dbus);
        drop(client);
        bus_daemon.stop();
        tokio::time::sleep(Duration::from_millis(80)).await;
        bus_daemon.start()?;

        let client2 = bus_daemon.builder()?.build().await?;
        let dbus2 = zbus::fdo::DBusProxy::new(&client2).await?;
        let deadline = Instant::now() + Duration::from_secs(4);
        while !dbus2
            .name_has_owner(idle::NAME.try_into()?)
            .await
            .unwrap_or(false)
        {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for ScreenSaver reconnect"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            !dbus2
                .name_has_owner(notification::NAME.try_into()?)
                .await
                .unwrap_or(true),
            "notification daemon must stay unowned across reconnect when disabled"
        );

        drop(notif_tx);
        drop(tray_tx);
        drop(dbus2);
        drop(client2);
        tokio::time::timeout(Duration::from_secs(2), task).await??;
        Ok(())
    }

    #[tokio::test]
    async fn logind_block_inhibited_forwards_external_idle_inhibitors(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::zbus::export::futures_core::Stream;
        use kaze_dbus::zbus::zvariant::{OwnedValue, Value};
        use kaze_dbus::{zbus, Properties};
        use std::future::poll_fn;

        let mut session_bus = RestartablePrivateBus::new_stopped()?;
        let mut system_bus = RestartablePrivateBus::new_stopped()?;
        session_bus.start()?;
        system_bus.start()?;

        let state = Arc::new(Mutex::new("idle".to_owned()));
        let logind_conn = system_bus
            .builder()?
            .name("org.freedesktop.login1")?
            .build()
            .await?;
        let responder_conn = logind_conn.clone();
        let responder_state = Arc::clone(&state);
        let responder = tokio::spawn(async move {
            let stream = zbus::MessageStream::from(&responder_conn);
            let mut stream = std::pin::pin!(stream);
            while let Some(Ok(msg)) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                if msg.header().message_type() != zbus::message::Type::MethodCall {
                    continue;
                }
                let member = msg
                    .header()
                    .member()
                    .map(|m| m.as_str().to_owned())
                    .unwrap_or_default();
                let path = msg
                    .header()
                    .path()
                    .map(|p| p.as_str().to_owned())
                    .unwrap_or_default();
                if path == "/org/freedesktop/login1" && member == "Get" {
                    let current = responder_state
                        .lock()
                        .map(|guard| guard.clone())
                        .unwrap_or_default();
                    let val = OwnedValue::try_from(Value::from(current)).expect("value");
                    let _ = responder_conn.reply(&msg.header(), &val).await;
                }
            }
        });

        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(
            Some(session_bus.address()),
            Some(system_bus.address()),
            policy,
        );
        let (sender, events) = mpsc::channel();
        let (notif_tx, notif_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_tx, tray_rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(run_dbus(
            buses.clone(),
            Some(false),
            sender,
            notif_rx,
            tray_rx,
            None,
        ));

        let wait_for = |expected: bool| {
            let events = &events;
            async move {
                let deadline = Instant::now() + Duration::from_secs(4);
                loop {
                    while let Ok(ev) = events.try_recv() {
                        if ev == LiveBackendEvent::ScreenSaverInhibited(expected) {
                            return;
                        }
                    }
                    assert!(
                        Instant::now() < deadline,
                        "timed out waiting for ScreenSaverInhibited({expected})"
                    );
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        };

        wait_for(true).await;

        let emit_change = |value: &str| {
            let conn = logind_conn.clone();
            let state = Arc::clone(&state);
            let value = value.to_owned();
            async move {
                if let Ok(mut guard) = state.lock() {
                    guard.clone_from(&value);
                }
                let mut changed: Properties = HashMap::new();
                changed.insert(
                    "BlockInhibited".into(),
                    OwnedValue::try_from(Value::from(value)).expect("changed"),
                );
                conn.emit_signal(
                    None::<zbus::names::BusName<'_>>,
                    "/org/freedesktop/login1",
                    "org.freedesktop.DBus.Properties",
                    "PropertiesChanged",
                    &(
                        "org.freedesktop.login1.Manager",
                        changed,
                        Vec::<String>::new(),
                    ),
                )
                .await
            }
        };

        emit_change("sleep").await?;
        wait_for(false).await;

        emit_change("handle-lid-switch:idle").await?;
        wait_for(true).await;

        responder.abort();
        drop(notif_tx);
        drop(tray_tx);
        drop(logind_conn);
        tokio::time::timeout(Duration::from_secs(2), task).await??;
        Ok(())
    }
}
