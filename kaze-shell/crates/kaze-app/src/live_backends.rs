use kaze_dbus::{
    idle::screensaver_service::ScreenSaverService,
    notification::{
        notification_dbus_host::NotificationDbusHost, notification_service::NotificationService,
    },
    tray::{tray_service::MenuEntry, TrayService},
    zbus::{
        connection::Builder,
        zvariant::{OwnedObjectPath, Value},
    },
};
use kaze_launcher::{
    launcher_provider::{LauncherProvider, LauncherResult},
    math_provider::MathProvider,
};
use kaze_pipewire::pipewire_poll_source::{PipeWirePollSource, PollFd, PollPlan};
use kaze_pipewire::pipewire_service::PipeWireService;
use kaze_shell_bar::tray_menu::TrayMenuItem;
use kaze_system::icon_resolver::IconResolver;
use std::{
    collections::BTreeMap,
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    path::Path,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveBackendEvent {
    NotificationAdded {
        id: u32,
        app_name: String,
        summary: String,
        body: String,
        actions: Vec<(String, String)>,
        urgency: u8,
        timeout_ms: i32,
    },
    NotificationClosed(u32),
    ScreenSaverInhibited(bool),
    AudioChanged {
        volume: u8,
        muted: bool,
    },
    TrayChanged(Vec<String>),
    TrayMenuLoaded {
        item_id: String,
        menu_path: String,
        anchor_x: i32,
        anchor_y: i32,
        items: Vec<TrayMenuItem>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveTrayCommand {
    Activate {
        id: String,
        x: i32,
        y: i32,
    },
    OpenMenu {
        id: String,
        x: i32,
        y: i32,
    },
    ClickMenuItem {
        item_id: String,
        menu_path: String,
        menu_item_id: i32,
    },
}

pub struct LiveBackends {
    events: Receiver<LiveBackendEvent>,
    notif_close_tx: Option<tokio::sync::mpsc::UnboundedSender<u32>>,
    tray_cmd_tx: Option<tokio::sync::mpsc::UnboundedSender<LiveTrayCommand>>,
    wake_read: Option<OwnedFd>,
    audio: PipeWireService,
    last_audio: (u8, bool),
    icons: IconResolver,
    math: MathProvider,
}

impl LiveBackends {
    pub fn new() -> Self {
        let (sender, events) = mpsc::channel();
        let (close_tx, close_rx) = tokio::sync::mpsc::unbounded_channel();
        let (tray_cmd_tx, tray_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (wake_read, wake_write) = notification_pipe();
        thread::spawn(move || run_dbus(sender, close_rx, tray_cmd_rx, wake_write));
        Self {
            events,
            notif_close_tx: Some(close_tx),
            tray_cmd_tx: Some(tray_cmd_tx),
            wake_read,
            audio: PipeWireService::new(),
            last_audio: (0, false),
            icons: IconResolver::new(true),
            math: MathProvider::new(),
        }
    }

    pub fn close_notification(&self, dbus_id: u32) {
        if let Some(tx) = &self.notif_close_tx {
            let _ = tx.send(dbus_id);
        }
    }

    pub fn send_tray_command(&self, command: LiveTrayCommand) {
        if let Some(tx) = &self.tray_cmd_tx {
            let _ = tx.send(command);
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
                    (sink.volume.clamp(0.0, 1.0) * 100.0).round() as u8,
                    sink.muted,
                )
            })
    }

    pub fn set_volume(&mut self, percent: u8) -> Result<u8, String> {
        let id = self
            .audio
            .state()
            .default_sink
            .ok_or_else(|| "No default audio sink".to_string())?;
        let preview = self
            .audio
            .set_volume(
                id,
                f32::from(percent.min(100)) / 100.0,
                std::time::Instant::now(),
            )
            .map_err(|error| error.to_string())?;
        Ok((preview.volume.clamp(0.0, 1.0) * 100.0).round() as u8)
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

    pub fn search_launcher_extras(&mut self, query: &str) -> Vec<LauncherResult> {
        let expression = query
            .trim()
            .strip_prefix('=')
            .unwrap_or(query.trim())
            .trim();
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

fn signal(sender: &Sender<LiveBackendEvent>, fd: Option<RawFd>, event: LiveBackendEvent) {
    if sender.send(event).is_ok() {
        if let Some(fd) = fd {
            let byte = [1u8];
            unsafe { libc::write(fd, byte.as_ptr().cast(), byte.len()) };
        }
    }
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
        let checked = if entry.toggle_type == "checkmark" || entry.toggle_type == "radio" {
            Some(entry.toggle_state == 1)
        } else {
            None
        };
        let children = convert_menu_entries(&entry.children);
        if clean_label.trim().is_empty() && children.is_empty() {
            continue;
        }
        out.push(TrayMenuItem::Entry {
            id: entry.id,
            label: clean_label,
            enabled: entry.enabled,
            checked,
            children,
        });
    }
    out
}

fn run_dbus(
    sender: Sender<LiveBackendEvent>,
    mut close_rx: tokio::sync::mpsc::UnboundedReceiver<u32>,
    mut tray_cmd_rx: tokio::sync::mpsc::UnboundedReceiver<LiveTrayCommand>,
    wake_write: Option<OwnedFd>,
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let fd = wake_write.as_ref().map(AsRawFd::as_raw_fd);
    runtime.block_on(async move {
        let _wake_write = wake_write;
        let notifications = match Builder::session() {
            Ok(builder) => NotificationService::start(builder, Duration::from_secs(5))
                .await
                .ok(),
            Err(_) => None,
        };
        let saver_sender = sender.clone();
        let saver_fd = fd;
        let _saver_service = match Builder::session() {
            Ok(builder) => match ScreenSaverService::start(builder).await {
                Ok(service) => {
                    let mut changes = service.state().subscribe();
                    tokio::spawn(async move {
                        let mut current = false;
                        while changes.changed().await.is_ok() {
                            let next = *changes.borrow() > 0;
                            if current != next {
                                current = next;
                                signal(
                                    &saver_sender,
                                    saver_fd,
                                    LiveBackendEvent::ScreenSaverInhibited(next),
                                );
                            }
                        }
                    });
                    Some(service)
                }
                Err(_) => None,
            },
            Err(_) => None,
        };
        let tray_sender = sender.clone();
        let tray_fd = fd;
        let _tray_service = match Builder::session() {
            Ok(builder) => match TrayService::start(builder).await {
                Ok(service) => {
                    let service = Arc::new(service);
                    if let Ok(items) = service.registered_items().await {
                        if !items.is_empty() {
                            signal(&tray_sender, tray_fd, LiveBackendEvent::TrayChanged(items));
                        }
                    }
                    let service_cmd = Arc::clone(&service);
                    let cmd_sender = tray_sender.clone();
                    tokio::spawn(async move {
                        while let Some(command) = tray_cmd_rx.recv().await {
                            match command {
                                LiveTrayCommand::Activate { id, x, y } => {
                                    if let Ok(item) = service_cmd.item(&id) {
                                        if item.activate(x, y).await.is_err() {
                                            let _ = item.context_menu(x, y).await;
                                        }
                                    }
                                }
                                LiveTrayCommand::OpenMenu { id, x, y } => {
                                    if let Ok(item) = service_cmd.item(&id) {
                                        if let Ok(info) = item.info().await {
                                            if let Some(menu_path) = info.menu {
                                                let path_str = menu_path.as_str().to_owned();
                                                let menu = item.menu(menu_path);
                                                let _ = menu.about_to_show(0).await;
                                                if let Ok((_, root)) = menu.layout(0, 4).await {
                                                    let items =
                                                        convert_menu_entries(&root.children);
                                                    if !items.is_empty() {
                                                        signal(
                                                            &cmd_sender,
                                                            tray_fd,
                                                            LiveBackendEvent::TrayMenuLoaded {
                                                                item_id: id,
                                                                menu_path: path_str,
                                                                anchor_x: x,
                                                                anchor_y: y,
                                                                items,
                                                            },
                                                        );
                                                        continue;
                                                    }
                                                }
                                            }
                                        }
                                        let _ = item.context_menu(x, y).await;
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
                                        let _ = item
                                            .menu(path)
                                            .event(menu_item_id, "clicked", Value::I32(0), 0)
                                            .await;
                                    }
                                }
                            }
                        }
                    });
                    if let Ok(changes) = service.watcher_changes().await {
                        let service_ref = Arc::clone(&service);
                        tokio::spawn(async move {
                            use kaze_dbus::zbus::export::futures_core::Stream;
                            use std::future::poll_fn;
                            let mut changes = std::pin::pin!(changes);
                            while poll_fn(|context| changes.as_mut().poll_next(context))
                                .await
                                .is_some()
                            {
                                let items =
                                    service_ref.registered_items().await.unwrap_or_default();
                                signal(&tray_sender, tray_fd, LiveBackendEvent::TrayChanged(items));
                            }
                        });
                    }
                    Some(service)
                }
                Err(_) => None,
            },
            Err(_) => None,
        };
        let Some(notifications) = notifications else {
            if _saver_service.is_some() || _tray_service.is_some() {
                std::future::pending::<()>().await;
            }
            return;
        };
        let mut notification_events = notifications.subscribe();
        type NotifRecord = (String, String, String, Vec<(String, String)>, u8, i32);
        let mut previous: BTreeMap<u32, NotifRecord> = BTreeMap::new();
        loop {
            tokio::select! {
                changed = notification_events.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let current: BTreeMap<u32, NotifRecord> = notifications
                        .notifications()
                        .await
                        .into_iter()
                        .map(|item| {
                            (
                                item.id,
                                (
                                    item.app_name,
                                    item.summary,
                                    item.body,
                                    item.actions,
                                    item.urgency,
                                    item.timeout_ms,
                                ),
                            )
                        })
                        .collect();
                    for (id, (app_name, summary, body, actions, urgency, timeout_ms)) in &current {
                        let changed = previous.get(id).is_none_or(|prev| {
                            &prev.0 != app_name
                                || &prev.1 != summary
                                || &prev.2 != body
                                || &prev.3 != actions
                                || prev.4 != *urgency
                                || prev.5 != *timeout_ms
                        });
                        if changed {
                            signal(
                                &sender,
                                fd,
                                LiveBackendEvent::NotificationAdded {
                                    id: *id,
                                    app_name: app_name.clone(),
                                    summary: summary.clone(),
                                    body: body.clone(),
                                    actions: actions.clone(),
                                    urgency: *urgency,
                                    timeout_ms: *timeout_ms,
                                },
                            );
                        }
                    }
                    for id in previous.keys().filter(|id| !current.contains_key(id)) {
                        signal(&sender, fd, LiveBackendEvent::NotificationClosed(*id));
                    }
                    previous = current;
                }
                close_id = close_rx.recv() => {
                    if let Some(id) = close_id {
                        let _ = notifications
                            .close(id, kaze_dbus::notification::CloseReason::Dismissed)
                            .await;
                    }
                }
            }
        }
    });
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
    fn calculator_queries_return_results() {
        let mut backends = LiveBackends {
            events: mpsc::channel().1,
            notif_close_tx: None,
            tray_cmd_tx: None,
            wake_read: notification_pipe().0,
            audio: PipeWireService::new(),
            last_audio: (0, false),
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
        let write = write.expect("pipe writer");
        signal(
            &sender,
            Some(write.as_raw_fd()),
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
}
