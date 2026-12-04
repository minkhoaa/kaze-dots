use kaze_dbus::zbus::export::futures_core::Stream;
use kaze_dbus::{
    bluetooth::bluetooth_service::BluetoothService,
    mpris::mpris_service::{Control, MprisService, PlaybackStatus},
    network::network_manager_service::NetworkManagerService,
    polkit::{
        polkit_agent::{AuthenticationRequest, PolkitAgent, UserResponse},
        polkit_session_support::AgentSubject,
    },
    session_bus::SessionBus,
    system_bus::SystemBus,
    zbus::connection::Builder,
};
use kaze_security::SecureBuffer;
use std::{
    future::poll_fn,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    pin::Pin,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
use tokio::sync::mpsc as tokio_mpsc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveMediaNetSnapshot {
    pub media_title: String,
    pub media_artist: String,
    pub media_playing: bool,
    pub wifi_enabled: bool,
    pub bluetooth_powered: bool,
    pub bluetooth_connected: usize,
    pub adapter_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveMediaNetEvent {
    Snapshot(LiveMediaNetSnapshot),
    BluetoothChanged(LiveMediaNetSnapshot),
    PolkitRequested {
        cookie: String,
        message: String,
        identities: Vec<u32>,
    },
}

pub enum LiveMediaNetCommand {
    MediaPlay,
    MediaPause,
    MediaPlayPause,
    MediaStop,
    MediaNext,
    MediaPrev,
    SetWifiEnabled(bool),
    SetBluetoothPowered(bool),
    RespondPolkit {
        cookie: String,
        uid: u32,
        password: String,
    },
    CancelPolkit {
        cookie: String,
    },
}

pub struct LiveMediaNet {
    events: Receiver<LiveMediaNetEvent>,
    wake_read: Option<OwnedFd>,
    commands: tokio_mpsc::UnboundedSender<LiveMediaNetCommand>,
    snapshot: LiveMediaNetSnapshot,
}

impl LiveMediaNet {
    pub fn new() -> Self {
        Self::start(true)
    }

    pub fn new_headless() -> Self {
        Self::start(false)
    }

    fn start(enabled: bool) -> Self {
        let (sender, events) = mpsc::channel();
        let (wake_read, wake_write) = pipe();
        let (commands, command_rx) = tokio_mpsc::unbounded_channel();
        if enabled {
            thread::spawn(move || run(sender, wake_write, command_rx));
        }
        Self {
            events,
            wake_read,
            commands,
            snapshot: LiveMediaNetSnapshot::default(),
        }
    }

    pub fn wakeup_fd(&self) -> Option<RawFd> {
        self.wake_read.as_ref().map(AsRawFd::as_raw_fd)
    }

    pub fn drain_events(&mut self) -> Vec<LiveMediaNetEvent> {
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
        let events: Vec<_> = self.events.try_iter().collect();
        for event in &events {
            match event {
                LiveMediaNetEvent::Snapshot(snapshot)
                | LiveMediaNetEvent::BluetoothChanged(snapshot) => self.snapshot = snapshot.clone(),
                LiveMediaNetEvent::PolkitRequested { .. } => {}
            }
        }
        events
    }

    pub fn send_command(&self, cmd: LiveMediaNetCommand) {
        let _ = self.commands.send(cmd);
    }

    pub fn snapshot(&self) -> &LiveMediaNetSnapshot {
        &self.snapshot
    }
}

impl Default for LiveMediaNet {
    fn default() -> Self {
        Self::new()
    }
}

fn pipe() -> (Option<OwnedFd>, Option<OwnedFd>) {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } != 0 {
        return (None, None);
    }
    unsafe {
        (
            Some(OwnedFd::from_raw_fd(fds[0])),
            Some(OwnedFd::from_raw_fd(fds[1])),
        )
    }
}

fn emit(sender: &Sender<LiveMediaNetEvent>, fd: Option<RawFd>, event: LiveMediaNetEvent) {
    if sender.send(event).is_ok() {
        if let Some(fd) = fd {
            let byte = [1u8];
            unsafe { libc::write(fd, byte.as_ptr().cast(), byte.len()) };
        }
    }
}

async fn next_item<T, S: Stream<Item = T> + ?Sized>(stream: &mut Option<Pin<Box<S>>>) -> Option<T> {
    match stream.as_mut() {
        Some(stream) => poll_fn(|cx| stream.as_mut().poll_next(cx)).await,
        None => std::future::pending().await,
    }
}

fn run(
    sender: Sender<LiveMediaNetEvent>,
    wake: Option<OwnedFd>,
    commands: tokio_mpsc::UnboundedReceiver<LiveMediaNetCommand>,
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let fd = wake.as_ref().map(AsRawFd::as_raw_fd);
    runtime.block_on(async move {
        let _wake = wake;
        let session = SessionBus::connect().await.ok();
        let system = SystemBus::connect().await.ok();
        if session.is_none() && system.is_none() {
            return;
        }
        let mpris = session.map(MprisService::new);
        let network = system.as_ref().cloned().map(NetworkManagerService::new);
        let bluetooth = system.as_ref().cloned().map(BluetoothService::new);
        let mut snapshot = LiveMediaNetSnapshot::default();
        if let Some(mpris) = &mpris {
            let players = mpris.players().await.unwrap_or_default();
            if let Some(name) = players.first() {
                if let Some(player) = mpris.player(name) {
                    if let Ok(state) = player.snapshot().await {
                        snapshot.media_title = state.track.title;
                        snapshot.media_artist = state.track.artists.join(", ");
                        snapshot.media_playing = state.status == PlaybackStatus::Playing;
                    }
                }
            }
        }
        if let Some(network) = &network {
            if let Ok(devices) = network.devices().await {
                snapshot.wifi_enabled = !devices.is_empty();
            }
        }
        if let Some(bluetooth) = &bluetooth {
            if let Ok(bt) = bluetooth.snapshot().await {
                snapshot.bluetooth_powered = bt.adapters.iter().any(|a| a.powered);
                snapshot.bluetooth_connected = bt.devices.iter().filter(|d| d.connected).count();
                snapshot.adapter_path = bt
                    .adapters
                    .iter()
                    .find(|a| a.powered)
                    .or_else(|| bt.adapters.first())
                    .map(|a| a.path.to_string());
            }
        }
        emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
        let mut player_changes = match &mpris {
            Some(mpris) => mpris.player_changes().await.ok().map(Box::pin),
            None => None,
        };
        let mut bluetooth_changes = match &bluetooth {
            Some(bluetooth) => bluetooth.changes().await.ok().map(Box::pin),
            None => None,
        };
        let mut authentication = match &system {
            Some(system) => polkit(system).await,
            None => None,
        };
        let mut pending =
            std::collections::HashMap::<String, tokio::sync::oneshot::Sender<UserResponse>>::new();
        let mut cookie_id = 0u64;
        let mut commands = commands;
        loop {
            tokio::select! {
                command = commands.recv() => {
                    let Some(command) = command else { break };
                    match command {
                        LiveMediaNetCommand::MediaPlay
                        | LiveMediaNetCommand::MediaPause
                        | LiveMediaNetCommand::MediaPlayPause
                        | LiveMediaNetCommand::MediaStop
                        | LiveMediaNetCommand::MediaNext
                        | LiveMediaNetCommand::MediaPrev => {
                            if let Some(mpris) = &mpris {
                                let control = match command {
                                    LiveMediaNetCommand::MediaPlay => Control::Play,
                                    LiveMediaNetCommand::MediaPause => Control::Pause,
                                    LiveMediaNetCommand::MediaPlayPause => Control::PlayPause,
                                    LiveMediaNetCommand::MediaStop => Control::Stop,
                                    LiveMediaNetCommand::MediaNext => Control::Next,
                                    _ => Control::Previous,
                                };
                                if let Some(name) = mpris.players().await.unwrap_or_default().first().cloned() {
                                    if let Some(player) = mpris.player(&name) {
                                        let _ = player.control(control).await;
                                    }
                                }
                            }
                        }
                        LiveMediaNetCommand::SetWifiEnabled(value) => {
                            if let Some(system) = system.clone() {
                                tokio::spawn(async move {
                                    let _ = NetworkManagerService::new(system)
                                        .set_wireless_enabled(value)
                                        .await;
                                });
                            }
                        }
                        LiveMediaNetCommand::SetBluetoothPowered(value) => {
                            if let (Some(system), Some(path)) =
                                (system.clone(), snapshot.adapter_path.clone())
                            {
                                tokio::spawn(async move {
                                    let _ = BluetoothService::new(system)
                                        .set_powered(&path, value)
                                        .await;
                                });
                            }
                        }
                        LiveMediaNetCommand::RespondPolkit { cookie, uid, password } => if let Some(response) = pending.remove(&cookie) {
                            let (events, mut event_rx) = tokio_mpsc::channel(8);
                            let (answers, answer_rx) = tokio_mpsc::channel(1);
                            let _ = answers.send(SecureBuffer::from_bytes(password.as_bytes())).await;
                            let _ = response.send(UserResponse::Authenticate { uid, events, answers: answer_rx });
                            tokio::spawn(async move {
                                let _keep_answers = answers;
                                while event_rx.recv().await.is_some() {}
                            });
                        },
                        LiveMediaNetCommand::CancelPolkit { cookie } => if let Some(response) = pending.remove(&cookie) {
                            let _ = response.send(UserResponse::Cancel);
                        },
                    }
                }
                change = next_item(&mut player_changes) => {
                    if change.is_none() {
                        player_changes = None;
                    } else if let Some(mpris) = &mpris {
                        let names = mpris.players().await.unwrap_or_default();
                        if let Some(name) = names.first() {
                            if let Some(player) = mpris.player(name) {
                                if let Ok(state) = player.snapshot().await {
                                    snapshot.media_title = state.track.title;
                                    snapshot.media_artist = state.track.artists.join(", ");
                                    snapshot.media_playing = state.status == PlaybackStatus::Playing;
                                }
                            }
                        } else {
                            snapshot.media_title.clear();
                            snapshot.media_artist.clear();
                            snapshot.media_playing = false;
                        }
                        emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                    }
                }
                change = next_item(&mut bluetooth_changes) => {
                    if change.is_none() {
                        bluetooth_changes = None;
                    } else if let Some(bluetooth) = &bluetooth {
                        if let Ok(bt) = bluetooth.snapshot().await {
                            snapshot.bluetooth_powered = bt.adapters.iter().any(|a| a.powered);
                            snapshot.bluetooth_connected = bt.devices.iter().filter(|d| d.connected).count();
                            snapshot.adapter_path = bt
                                .adapters
                                .iter()
                                .find(|a| a.powered)
                                .or_else(|| bt.adapters.first())
                                .map(|a| a.path.to_string());
                            emit(&sender, fd, LiveMediaNetEvent::BluetoothChanged(snapshot.clone()));
                        }
                    }
                }
                request = async { match authentication.as_mut() { Some((_, receiver)) => receiver.recv().await, None => std::future::pending().await } } => {
                    match request {
                        Some(request) => {
                            cookie_id = cookie_id.wrapping_add(1);
                            let cookie = cookie_id.to_string();
                            let identities = request.users.clone();
                            pending.insert(cookie.clone(), request.response);
                            emit(&sender, fd, LiveMediaNetEvent::PolkitRequested { cookie, message: request.message, identities });
                        }
                        None => {
                            authentication = None;
                        }
                    }
                }
            }
        }
    });
}

async fn polkit(
    system: &SystemBus,
) -> Option<(PolkitAgent, tokio_mpsc::Receiver<AuthenticationRequest>)> {
    let builder = Builder::address("unix:path=/run/dbus/system_bus_socket").ok()?;
    let subject = AgentSubject::current(system.clone()).await.ok()?;
    PolkitAgent::start(builder, subject, "C").await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_media_net_accepts_commands_and_wakeup_pipe_signals() {
        let mut service = LiveMediaNet::new_headless();
        service.send_command(LiveMediaNetCommand::MediaPlayPause);
        service.send_command(LiveMediaNetCommand::SetWifiEnabled(true));
        service.send_command(LiveMediaNetCommand::SetBluetoothPowered(false));
        assert!(service.drain_events().is_empty());
        assert_eq!(service.snapshot(), &LiveMediaNetSnapshot::default());

        let (read, write) = pipe();
        let (tx, rx) = mpsc::channel();
        let snap = LiveMediaNetSnapshot {
            media_title: "Song".into(),
            media_artist: "Artist".into(),
            media_playing: true,
            wifi_enabled: true,
            bluetooth_powered: true,
            bluetooth_connected: 1,
            adapter_path: Some("/org/bluez/hci0".into()),
        };
        emit(
            &tx,
            write.as_ref().map(AsRawFd::as_raw_fd),
            LiveMediaNetEvent::Snapshot(snap.clone()),
        );
        let mut bridged = LiveMediaNet {
            events: rx,
            wake_read: read,
            commands: tokio_mpsc::unbounded_channel().0,
            snapshot: LiveMediaNetSnapshot::default(),
        };
        let events = bridged.drain_events();
        assert_eq!(events, vec![LiveMediaNetEvent::Snapshot(snap.clone())]);
        assert_eq!(bridged.snapshot(), &snap);
    }
}
