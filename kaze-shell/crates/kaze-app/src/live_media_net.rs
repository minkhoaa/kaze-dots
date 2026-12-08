use crate::live_runtime::{notify_wakeup_fd, LiveRuntime, SharedBuses};
use kaze_dbus::zbus::export::futures_core::Stream;
use kaze_dbus::{
    bluetooth::{
        bluetooth_agent::{BluetoothAgent, PairingEvent, PairingKind, PairingResponse},
        bluetooth_service::BluetoothService,
    },
    modem::modem_manager_service::ModemManagerService,
    mpris::mpris_service::{
        select_player, Control, LoopStatus, MprisService, PlaybackStatus, PlayerState,
    },
    network::{
        enterprise_credentials::{EapMethod, EnterpriseCredentials, Phase2Auth},
        network_manager_service::{NetworkManagerService, WifiCredential},
        network_secret_agent::{NetworkSecretAgent, SecretRequest},
        network_secret_keyring::Secrets,
        network_types::{AccessPoint, Connectivity},
    },
    polkit::{
        polkit_agent::{AuthenticationRequest, ConversationEvent, PolkitAgent, UserResponse},
        polkit_session_support::AgentSubject,
    },
    session_bus::SessionBus,
    system_bus::SystemBus,
    zbus::zvariant::ObjectPath,
};
use kaze_security::SecureBuffer;
use std::{
    collections::{HashMap, HashSet},
    future::poll_fn,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::Duration,
};
use tokio::sync::{mpsc as tokio_mpsc, oneshot};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveAccessPoint {
    pub id: String,
    pub ssid: String,
    pub signal: u8,
    pub secure: bool,
    pub saved: bool,
    pub enterprise: bool,
    pub connected: bool,
    pub device_path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveVpn {
    pub path: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveBluetoothDevice {
    pub path: String,
    pub name: String,
    pub glyph: String,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveModem {
    pub id: String,
    pub name: String,
    pub operator: String,
    pub signal: u8,
    pub enabled: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveMediaNetSnapshot {
    pub media_title: String,
    pub media_artist: String,
    pub media_playing: bool,
    pub media_player: String,
    pub media_players: Vec<String>,
    pub media_art_path: Option<String>,
    pub media_art_url: Option<String>,
    pub media_track_id: Option<String>,
    pub media_shuffle: bool,
    pub media_loop: String,
    pub media_position_us: i64,
    pub media_length_us: i64,
    pub wifi_enabled: bool,
    pub network_connected: bool,
    pub network_kind: String,
    pub network_ssid: String,
    pub network_signal: u8,
    pub network_vpn: bool,
    pub network_details: String,
    pub wifi_device_path: Option<String>,
    pub access_points: Vec<LiveAccessPoint>,
    pub vpns: Vec<LiveVpn>,
    pub modems: Vec<LiveModem>,
    pub bluetooth_powered: bool,
    pub bluetooth_discoverable: bool,
    pub bluetooth_scanning: bool,
    pub bluetooth_connected: usize,
    pub bluetooth_devices: Vec<LiveBluetoothDevice>,
    pub adapter_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveMediaNetEvent {
    Snapshot(LiveMediaNetSnapshot),
    BluetoothChanged(LiveMediaNetSnapshot),
    NetworkSecretRequested {
        id: String,
        ssid: String,
        subtitle: String,
        is_enterprise: bool,
    },
    WifiConnectFailed {
        ap_path: String,
        ssid: String,
        error: String,
        needs_password: bool,
        is_enterprise: bool,
    },
    BluetoothPairingRequested {
        id: String,
        device: String,
        device_name: String,
        kind: u8,
        pin: String,
    },
    BluetoothPairingCancelled,
    PolkitRequested {
        cookie: String,
        action: String,
        message: String,
        icon: String,
        identities: Vec<u32>,
    },
    PolkitPrompt {
        cookie: String,
        prompt: String,
    },
    PolkitAttemptFailed {
        cookie: String,
        error: String,
    },
    PolkitClosed {
        cookie: String,
        authorized: bool,
    },
}

pub enum LiveMediaNetCommand {
    MediaPlay,
    MediaPause,
    MediaPlayPause,
    MediaStop,
    MediaNext,
    MediaPrev,
    MediaSelectPlayer(String),
    MediaSeekUs(i64),
    MediaSetPositionUs(i64),
    MediaPlayerControl {
        player: Option<String>,
        action: String,
    },
    MediaToggleShuffle,
    MediaCycleLoop,
    SetWifiEnabled(bool),
    WifiScan,
    WifiConnect {
        ap_path: String,
        username: Option<String>,
        password: Option<String>,
    },
    RespondNetworkSecret {
        id: String,
        username: String,
        password: Option<String>,
    },
    WifiDisconnect,
    WifiForget {
        ssid: String,
    },
    VpnToggle {
        path: String,
        active: bool,
    },
    ToggleModem {
        path: String,
        enabled: bool,
    },
    SetBluetoothPowered(bool),
    SetBluetoothDiscoverable(bool),
    SetBluetoothDiscovery(bool),
    BluetoothConnect(String),
    BluetoothDisconnect(String),
    BluetoothPair(String),
    BluetoothTrust {
        path: String,
        trusted: bool,
    },
    BluetoothRemove(String),
    RespondBluetoothPairing {
        id: String,
        accepted: bool,
        response: String,
    },
    RefreshBluetoothAfterResume,
    RespondPolkit {
        cookie: String,
        uid: u32,
        password: String,
    },
    CancelPolkit {
        cookie: String,
    },
    SetPolkitEnabled(bool),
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

    pub fn new_with_runtime(runtime: &LiveRuntime) -> Self {
        let (sender, events) = mpsc::channel();
        let (wake_read, wake_write) = pipe();
        let (commands, command_rx) = tokio_mpsc::unbounded_channel();
        let buses = runtime.buses();
        runtime.handle().spawn(run_async(
            buses,
            sender,
            wake_write.map(Arc::new),
            command_rx,
        ));
        Self {
            events,
            wake_read,
            commands,
            snapshot: LiveMediaNetSnapshot::default(),
        }
    }

    pub fn new_headless() -> Self {
        Self::start(false)
    }

    fn start(enabled: bool) -> Self {
        let (sender, events) = mpsc::channel();
        let (wake_read, wake_write) = pipe();
        let (commands, command_rx) = tokio_mpsc::unbounded_channel();
        if enabled {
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
                runtime.block_on(run_async(
                    buses,
                    sender,
                    wake_write.map(Arc::new),
                    command_rx,
                ));
                runtime.shutdown_timeout(Duration::from_millis(250));
            });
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
                LiveMediaNetEvent::PolkitRequested { .. }
                | LiveMediaNetEvent::PolkitPrompt { .. }
                | LiveMediaNetEvent::PolkitAttemptFailed { .. }
                | LiveMediaNetEvent::PolkitClosed { .. }
                | LiveMediaNetEvent::NetworkSecretRequested { .. }
                | LiveMediaNetEvent::WifiConnectFailed { .. }
                | LiveMediaNetEvent::BluetoothPairingRequested { .. }
                | LiveMediaNetEvent::BluetoothPairingCancelled => {}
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

fn emit(sender: &Sender<LiveMediaNetEvent>, wake: Option<&Arc<OwnedFd>>, event: LiveMediaNetEvent) {
    if sender.send(event).is_ok() {
        notify_wakeup_fd(wake);
    }
}

fn decode_file_art_url(url: &str) -> Option<String> {
    let raw = url.strip_prefix("file://")?;
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8(out).ok()?;
    std::path::Path::new(&path).is_file().then_some(path)
}

fn bt_device_glyph(icon: &str) -> String {
    match icon {
        "audio-headphones" | "audio-headset" => "headphones".to_owned(),
        "audio-card" | "audio-speakers" => "volume-high".to_owned(),
        "input-keyboard" => "keyboard".to_owned(),
        "input-mouse" => "mouse".to_owned(),
        "input-gaming" => "device-gamepad".to_owned(),
        "phone" => "device-mobile".to_owned(),
        "computer" => "device-laptop".to_owned(),
        _ => "bluetooth".to_owned(),
    }
}

async fn refresh_mpris(
    mpris: &MprisService,
    preferred: Option<&str>,
    snapshot: &mut LiveMediaNetSnapshot,
) -> Option<String> {
    let names = mpris.players().await.unwrap_or_default();
    snapshot.media_players = names.clone();
    let mut states: Vec<PlayerState> = Vec::with_capacity(names.len());
    for name in &names {
        if let Some(player) = mpris.player(name) {
            if let Ok(state) = player.snapshot().await {
                states.push(state);
            }
        }
    }
    let pref_slice: Vec<String> = preferred.into_iter().map(str::to_owned).collect();
    if let Some(active) = select_player(&states, &pref_slice) {
        snapshot.media_player = active.name.clone();
        snapshot.media_title = active.track.title.clone();
        snapshot.media_artist = active.track.artists.join(", ");
        snapshot.media_playing = active.status == PlaybackStatus::Playing;
        snapshot.media_art_path = decode_file_art_url(&active.track.art_url);
        snapshot.media_art_url = if active.track.art_url.starts_with("http://")
            || active.track.art_url.starts_with("https://")
        {
            Some(active.track.art_url.clone())
        } else {
            None
        };
        snapshot.media_track_id = active.track.id.as_ref().map(|p| p.as_str().to_owned());
        snapshot.media_shuffle = active.shuffle.unwrap_or(false);
        snapshot.media_loop = active.loop_status.clone().unwrap_or_default();
        snapshot.media_position_us = active.position_us.unwrap_or(0);
        snapshot.media_length_us = active.track.length_us.unwrap_or(0);
        Some(active.name.clone())
    } else {
        snapshot.media_player.clear();
        snapshot.media_title.clear();
        snapshot.media_artist.clear();
        snapshot.media_playing = false;
        snapshot.media_art_path = None;
        snapshot.media_art_url = None;
        snapshot.media_track_id = None;
        snapshot.media_shuffle = false;
        snapshot.media_loop.clear();
        snapshot.media_position_us = 0;
        snapshot.media_length_us = 0;
        None
    }
}

async fn refresh_network(
    network: &NetworkManagerService,
    snapshot: &mut LiveMediaNetSnapshot,
    raw_aps: &mut HashMap<String, AccessPoint>,
) {
    if let Ok(net) = network.snapshot().await {
        snapshot.wifi_enabled = net.state.wireless_enabled;
        snapshot.network_connected = net.state.connected;
        snapshot.network_kind = match net.state.kind {
            Connectivity::Wireless => "wifi".to_owned(),
            Connectivity::Wired => "wired".to_owned(),
            Connectivity::Cellular => "cellular".to_owned(),
            Connectivity::None | Connectivity::Unknown => "none".to_owned(),
        };
        snapshot.network_ssid = String::from_utf8_lossy(&net.state.ssid).into_owned();
        snapshot.network_signal = net.state.signal_strength;
        snapshot.network_vpn = net.state.vpn_active || net.state.vpn_connected;
        snapshot.network_details = if !net.state.connected {
            if net.state.wireless_enabled {
                "Disconnected".to_owned()
            } else {
                "Wi-Fi off".to_owned()
            }
        } else if !snapshot.network_ssid.is_empty() {
            match net.state.ipv4 {
                Some(ip) => format!("{}  {}", snapshot.network_ssid, ip),
                None => snapshot.network_ssid.clone(),
            }
        } else if !net.state.interface_name.is_empty() {
            match net.state.ipv4 {
                Some(ip) => format!("{}  {}", net.state.interface_name, ip),
                None => net.state.interface_name.clone(),
            }
        } else {
            "Connected".to_owned()
        };
        raw_aps.clear();
        let mut by_ssid: HashMap<String, AccessPoint> = HashMap::new();
        for ap in net.access_points {
            if snapshot.wifi_device_path.is_none() {
                snapshot.wifi_device_path = Some(ap.device.to_string());
            }
            let ssid = ap.label();
            if ssid.trim().is_empty() {
                continue;
            }
            let replace = match by_ssid.get(&ssid) {
                None => true,
                Some(existing) => {
                    (ap.active && !existing.active)
                        || (ap.active == existing.active && ap.strength > existing.strength)
                }
            };
            if replace {
                by_ssid.insert(ssid, ap);
            }
        }
        let saved_ssids = network.saved_wifi_ssids().await.unwrap_or_default();
        let mut aps: Vec<AccessPoint> = by_ssid.into_values().collect();
        aps.sort_by(|a, b| {
            let a_saved = saved_ssids.contains(&a.ssid);
            let b_saved = saved_ssids.contains(&b.ssid);
            b.active
                .cmp(&a.active)
                .then_with(|| b_saved.cmp(&a_saved))
                .then_with(|| b.strength.cmp(&a.strength))
                .then_with(|| a.label().cmp(&b.label()))
        });
        snapshot.access_points = aps
            .into_iter()
            .map(|ap| {
                let id = ap.path.to_string();
                let saved = saved_ssids.contains(&ap.ssid);
                let enterprise = ap.key_management.enterprise();
                let item = LiveAccessPoint {
                    id: id.clone(),
                    ssid: ap.label(),
                    signal: ap.strength,
                    secure: ap.requires_credentials(),
                    saved,
                    enterprise,
                    connected: ap.active,
                    device_path: ap.device.to_string(),
                };
                raw_aps.insert(id, ap);
                item
            })
            .collect();
    }
    if let Ok(vpns) = network.vpn_connections().await {
        snapshot.vpns = vpns
            .into_iter()
            .map(|vpn| LiveVpn {
                path: vpn.path.to_string(),
                name: vpn.name,
                active: vpn.active,
            })
            .collect();
    }
}

async fn refresh_modems(modems: &ModemManagerService, snapshot: &mut LiveMediaNetSnapshot) {
    if let Ok(list) = modems.modems().await {
        snapshot.modems = list
            .into_iter()
            .map(|m| {
                let enabled = m.enabled();
                let connected = m.connected();
                LiveModem {
                    id: m.path.as_str().to_owned(),
                    name: if m.name.is_empty() {
                        "Cellular Modem".to_owned()
                    } else {
                        m.name
                    },
                    operator: m.operator,
                    signal: m.signal_quality.min(100) as u8,
                    enabled,
                    connected,
                }
            })
            .collect();
    }
}

async fn refresh_bluetooth(bluetooth: &BluetoothService, snapshot: &mut LiveMediaNetSnapshot) {
    if let Ok(bt) = bluetooth.snapshot().await {
        let active_adapter = bt
            .adapters
            .iter()
            .find(|a| a.powered)
            .or_else(|| bt.adapters.first());
        snapshot.bluetooth_powered = bt.adapters.iter().any(|a| a.powered);
        snapshot.bluetooth_discoverable = active_adapter.is_some_and(|a| a.discoverable);
        snapshot.bluetooth_scanning = active_adapter.is_some_and(|a| a.discovering);
        snapshot.bluetooth_connected = bt.devices.iter().filter(|d| d.connected).count();
        snapshot.adapter_path = active_adapter.map(|a| a.path.to_string());
        let mut devices: Vec<LiveBluetoothDevice> = bt
            .devices
            .into_iter()
            .filter(|d| !d.alias.is_empty() || !d.name.is_empty())
            .map(|d| LiveBluetoothDevice {
                path: d.path.to_string(),
                name: if d.alias.is_empty() { d.name } else { d.alias },
                glyph: bt_device_glyph(&d.icon),
                paired: d.paired,
                connected: d.connected,
                trusted: d.trusted,
                battery: d.battery,
            })
            .collect();
        devices.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| b.paired.cmp(&a.paired))
                .then_with(|| a.name.cmp(&b.name))
        });
        snapshot.bluetooth_devices = devices;
    }
}

async fn run_async(
    buses: SharedBuses,
    sender: Sender<LiveMediaNetEvent>,
    wake: Option<Arc<OwnedFd>>,
    commands: tokio_mpsc::UnboundedReceiver<LiveMediaNetCommand>,
) {
    let session = buses.session().await;
    let system = buses.system().await;
    if session.is_none() && system.is_none() {
        return;
    }
    let mpris = session.as_ref().cloned().map(MprisService::new);
    let network = system.as_ref().cloned().map(NetworkManagerService::new);
    let modem_mgr = system.as_ref().cloned().map(ModemManagerService::new);
    let bluetooth = system.as_ref().cloned().map(BluetoothService::new);
    let mut snapshot = LiveMediaNetSnapshot::default();
    let mut raw_aps: HashMap<String, AccessPoint> = HashMap::new();
    let mut preferred_player: Option<String> = None;
    let mut active_player_name: Option<String> = None;
    let (mpris_tx, mut mpris_rx) = tokio_mpsc::unbounded_channel::<()>();
    let mut mpris_watchers: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    let sync_mpris_watchers = |session_opt: Option<&SessionBus>,
                               players: &[String],
                               watchers: &mut HashMap<String, tokio::task::JoinHandle<()>>,
                               tx: &tokio_mpsc::UnboundedSender<()>| {
        let Some(session_bus) = session_opt else {
            return;
        };
        let active: HashSet<&str> = players.iter().map(String::as_str).collect();
        watchers.retain(|name, handle| {
            if active.contains(name.as_str()) {
                true
            } else {
                handle.abort();
                false
            }
        });
        for name in players {
            if watchers.contains_key(name) {
                continue;
            }
            let mpris_clone = MprisService::new(session_bus.clone());
            let tx = tx.clone();
            let name_owned = name.clone();
            let mpris_bus_name = name_owned.clone();
            let handle = tokio::spawn(async move {
                if let Some(player) = mpris_clone.player(&mpris_bus_name) {
                    if let Ok(stream) = player.changes().await {
                        let mut stream = std::pin::pin!(stream);
                        while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
                            let _ = tx.send(());
                        }
                    }
                }
            });
            watchers.insert(name_owned, handle);
        }
    };
    if let Some(mpris) = &mpris {
        active_player_name = refresh_mpris(mpris, preferred_player.as_deref(), &mut snapshot).await;
        sync_mpris_watchers(
            session.as_ref(),
            &snapshot.media_players,
            &mut mpris_watchers,
            &mpris_tx,
        );
    }
    if let Some(network) = &network {
        refresh_network(network, &mut snapshot, &mut raw_aps).await;
    }
    if let Some(modem_mgr) = &modem_mgr {
        refresh_modems(modem_mgr, &mut snapshot).await;
    }
    if let Some(bluetooth) = &bluetooth {
        refresh_bluetooth(bluetooth, &mut snapshot).await;
    }
    emit(
        &sender,
        wake.as_ref(),
        LiveMediaNetEvent::Snapshot(snapshot.clone()),
    );
    let mut pump_tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    let player_notify = Arc::new(tokio::sync::Notify::new());
    let has_player_changes = if let Some(mpris) = &mpris {
        if let Ok(stream) = mpris.player_changes().await {
            let notify = Arc::clone(&player_notify);
            pump_tasks.push(tokio::spawn(async move {
                let mut stream = std::pin::pin!(stream);
                while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
                    notify.notify_one();
                }
            }));
            true
        } else {
            false
        }
    } else {
        false
    };
    let network_notify = Arc::new(tokio::sync::Notify::new());
    if let Some(network) = &network {
        if let Ok(stream) = network.changes().await {
            let notify = Arc::clone(&network_notify);
            pump_tasks.push(tokio::spawn(async move {
                let mut stream = std::pin::pin!(stream);
                while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
                    notify.notify_one();
                }
            }));
        }
    }
    let bluetooth_notify = Arc::new(tokio::sync::Notify::new());
    let has_bluetooth_changes = if let Some(bluetooth) = &bluetooth {
        if let Ok(stream) = bluetooth.changes().await {
            let notify = Arc::clone(&bluetooth_notify);
            pump_tasks.push(tokio::spawn(async move {
                let mut stream = std::pin::pin!(stream);
                while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
                    notify.notify_one();
                }
            }));
            true
        } else {
            false
        }
    } else {
        false
    };
    let mut network_agent = match (&session, &system) {
        (Some(session_bus), Some(system_bus)) => {
            NetworkSecretAgent::start_on(system_bus.connection().clone(), session_bus.clone())
                .await
                .ok()
        }
        _ => None,
    };
    let mut bluetooth_agent = match &system {
        Some(system_bus) => BluetoothAgent::start_on(system_bus.connection().clone(), true)
            .await
            .ok(),
        None => None,
    };
    let mut pending_net_secrets: HashMap<String, (SecretRequest, String)> = HashMap::new();
    let mut pending_bt_pair: Option<(String, PairingKind, oneshot::Sender<PairingResponse>)> = None;
    let mut secret_seq = 0u64;
    let mut pair_seq = 0u64;
    let (bt_resume_tx, mut bt_resume_rx) = tokio_mpsc::unbounded_channel::<()>();
    let mut polkit_enabled = true;
    let mut authentication = match &system {
        Some(system) => polkit(system).await,
        None => None,
    };
    let mut pending = HashMap::<String, tokio_mpsc::Sender<UserResponse>>::new();
    let (closed_tx, mut closed_rx) = tokio_mpsc::unbounded_channel::<(String, bool)>();
    let mut cookie_id = 0u64;
    let mut commands = commands;
    let fd = wake.as_ref();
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
                            let target = active_player_name
                                .clone()
                                .or_else(|| snapshot.media_players.first().cloned());
                            if let Some(name) = target {
                                if let Some(player) = mpris.player(&name) {
                                    let _ = player.control(control).await;
                                }
                            }
                        }
                    }
                    LiveMediaNetCommand::MediaSelectPlayer(name) => {
                        preferred_player = Some(name);
                        if let Some(mpris) = &mpris {
                            active_player_name = refresh_mpris(mpris, preferred_player.as_deref(), &mut snapshot).await;
                            sync_mpris_watchers(session.as_ref(), &snapshot.media_players, &mut mpris_watchers, &mpris_tx);
                            emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                        }
                    }
                    LiveMediaNetCommand::MediaPlayerControl { player, action } => {
                        if let Some(mpris) = &mpris {
                            let target = player
                                .or_else(|| active_player_name.clone())
                                .or_else(|| snapshot.media_players.first().cloned());
                            if let Some(name) = target {
                                if let Some(p) = mpris.player(&name) {
                                    let ctrl = match action.as_str() {
                                        "play" => Some(Control::Play),
                                        "pause" => Some(Control::Pause),
                                        "play-pause" | "toggle" => Some(Control::PlayPause),
                                        "stop" => Some(Control::Stop),
                                        "next" => Some(Control::Next),
                                        "prev" | "previous" => Some(Control::Previous),
                                        _ => None,
                                    };
                                    if let Some(c) = ctrl {
                                        let _ = p.control(c).await;
                                    }
                                }
                            }
                        }
                    }
                    LiveMediaNetCommand::MediaSeekUs(offset_us) => {
                        if let (Some(mpris), Some(name)) = (&mpris, active_player_name.as_deref()) {
                            if let Some(player) = mpris.player(name) {
                                let _ = player.seek(offset_us).await;
                            }
                        }
                    }
                    LiveMediaNetCommand::MediaSetPositionUs(target_us) => {
                        if let (Some(mpris), Some(name)) = (&mpris, active_player_name.as_deref()) {
                            if let Some(player) = mpris.player(name) {
                                let mut used_set_pos = false;
                                if let Some(tid) = snapshot.media_track_id.as_deref() {
                                    if let Ok(obj) = ObjectPath::try_from(tid) {
                                        if player.set_position(&obj, target_us).await.is_ok() {
                                            used_set_pos = true;
                                        }
                                    }
                                }
                                if !used_set_pos {
                                    let delta = target_us - snapshot.media_position_us;
                                    let _ = player.seek(delta).await;
                                }
                            }
                        }
                    }
                    LiveMediaNetCommand::MediaToggleShuffle => {
                        if let (Some(mpris), Some(name)) = (&mpris, active_player_name.as_deref()) {
                            if let Some(player) = mpris.player(name) {
                                let _ = player.set_shuffle(!snapshot.media_shuffle).await;
                            }
                        }
                    }
                    LiveMediaNetCommand::MediaCycleLoop => {
                        if let (Some(mpris), Some(name)) = (&mpris, active_player_name.as_deref()) {
                            if let Some(player) = mpris.player(name) {
                                let next = match snapshot.media_loop.as_str() {
                                    "None" => LoopStatus::Playlist,
                                    "Playlist" => LoopStatus::Track,
                                    _ => LoopStatus::None,
                                };
                                let _ = player.set_loop_status(next).await;
                            }
                        }
                    }
                    LiveMediaNetCommand::SetWifiEnabled(value) => {
                        if let Some(system) = system.clone() {
                            let notify = Arc::clone(&network_notify);
                            tokio::spawn(async move {
                                let _ = NetworkManagerService::new(system)
                                    .set_wireless_enabled(value)
                                    .await;
                                notify.notify_one();
                            });
                        }
                    }
                    LiveMediaNetCommand::WifiScan => {
                        if let (Some(system), Some(device)) =
                            (system.clone(), snapshot.wifi_device_path.clone())
                        {
                            let notify = Arc::clone(&network_notify);
                            tokio::spawn(async move {
                                let _ = NetworkManagerService::new(system)
                                    .scan(&device, Vec::new())
                                    .await;
                                notify.notify_one();
                            });
                        }
                    }
                    LiveMediaNetCommand::WifiConnect {
                        ap_path,
                        username,
                        password,
                    } => {
                        if let (Some(system), Some(ap)) =
                            (system.clone(), raw_aps.get(&ap_path).cloned())
                        {
                            let sender_clone = sender.clone();
                            let wake_clone = wake.clone();
                            let notify = Arc::clone(&network_notify);
                            tokio::spawn(async move {
                                let service = NetworkManagerService::new(system);
                                let is_enterprise = ap.key_management.enterprise();
                                let res = if is_enterprise {
                                    if let Some(pass) = password.as_deref() {
                                        let creds = EnterpriseCredentials {
                                            eap: EapMethod::Peap,
                                            phase2: Phase2Auth::MsChapV2,
                                            identity: username.unwrap_or_default(),
                                            anonymous_identity: String::new(),
                                            password: SecureBuffer::from_bytes(pass.as_bytes()),
                                            ca_certificate: String::new(),
                                            domain_suffix: String::new(),
                                        };
                                        service
                                            .connect_wifi(&ap, WifiCredential::Enterprise(&creds), true)
                                            .await
                                    } else {
                                        service
                                            .connect_wifi(&ap, WifiCredential::None, true)
                                            .await
                                    }
                                } else {
                                    let secret = password
                                        .as_deref()
                                        .map(|p| SecureBuffer::from_bytes(p.as_bytes()));
                                    let cred = match &secret {
                                        Some(buf) => WifiCredential::Personal(buf),
                                        None => WifiCredential::None,
                                    };
                                    service.connect_wifi(&ap, cred, true).await
                                };
                                if let Err(err) = res {
                                    let raw = err.to_string();
                                    let msg = raw
                                        .strip_prefix("Failure: ")
                                        .unwrap_or(&raw)
                                        .trim()
                                        .to_owned();
                                    let error = if msg.is_empty() {
                                        "Failed to connect to Wi-Fi network".to_owned()
                                    } else {
                                        msg
                                    };
                                    emit(
                                        &sender_clone,
                                        wake_clone.as_ref(),
                                        LiveMediaNetEvent::WifiConnectFailed {
                                            ap_path,
                                            ssid: ap.label(),
                                            error,
                                            needs_password: ap.requires_credentials(),
                                            is_enterprise,
                                        },
                                    );
                                }
                                notify.notify_one();
                            });
                        }
                    }
                    LiveMediaNetCommand::WifiDisconnect => {
                        if let (Some(system), Some(device)) =
                            (system.clone(), snapshot.wifi_device_path.clone())
                        {
                            let notify = Arc::clone(&network_notify);
                            tokio::spawn(async move {
                                let _ = NetworkManagerService::new(system)
                                    .disconnect(&device)
                                    .await;
                                notify.notify_one();
                            });
                        }
                    }
                    LiveMediaNetCommand::WifiForget { ssid } => {
                        if let Some(system) = system.clone() {
                            let notify = Arc::clone(&network_notify);
                            tokio::spawn(async move {
                                let service = NetworkManagerService::new(system);
                                if let Ok(paths) = service.saved_wifi_profiles(ssid.as_bytes()).await {
                                    for path in paths {
                                        let _ = service.forget(path.as_str()).await;
                                    }
                                }
                                notify.notify_one();
                            });
                        }
                    }
                    LiveMediaNetCommand::VpnToggle { path, active } => {
                        if let Some(system) = system.clone() {
                            let notify = Arc::clone(&network_notify);
                            tokio::spawn(async move {
                                let service = NetworkManagerService::new(system);
                                if active {
                                    let _ = service.deactivate(&path).await;
                                } else {
                                    let _ = service.activate(&path, "/", "/").await;
                                }
                                notify.notify_one();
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
                    LiveMediaNetCommand::SetBluetoothDiscoverable(value) => {
                        if let (Some(system), Some(path)) =
                            (system.clone(), snapshot.adapter_path.clone())
                        {
                            tokio::spawn(async move {
                                let _ = BluetoothService::new(system)
                                    .set_discoverable(&path, value)
                                    .await;
                            });
                        }
                    }
                    LiveMediaNetCommand::SetBluetoothDiscovery(value) => {
                        if let (Some(system), Some(path)) =
                            (system.clone(), snapshot.adapter_path.clone())
                        {
                            tokio::spawn(async move {
                                let _ = BluetoothService::new(system)
                                    .set_discovery(&path, value)
                                    .await;
                            });
                        }
                    }
                    LiveMediaNetCommand::BluetoothConnect(device_path) => {
                        if let Some(system) = system.clone() {
                            tokio::spawn(async move {
                                let _ = BluetoothService::new(system)
                                    .set_connected(&device_path, true)
                                    .await;
                            });
                        }
                    }
                    LiveMediaNetCommand::BluetoothDisconnect(device_path) => {
                        if let Some(system) = system.clone() {
                            tokio::spawn(async move {
                                let _ = BluetoothService::new(system)
                                    .set_connected(&device_path, false)
                                    .await;
                            });
                        }
                    }
                    LiveMediaNetCommand::BluetoothPair(device_path) => {
                        if let Some(system) = system.clone() {
                            tokio::spawn(async move {
                                let service = BluetoothService::new(system);
                                if service.pair(&device_path).await.is_ok() {
                                    let _ = service.set_trusted(&device_path, true).await;
                                    let _ = service.set_connected(&device_path, true).await;
                                }
                            });
                        }
                    }
                    LiveMediaNetCommand::BluetoothTrust { path, trusted } => {
                        if let Some(system) = system.clone() {
                            tokio::spawn(async move {
                                let _ = BluetoothService::new(system)
                                    .set_trusted(&path, trusted)
                                    .await;
                            });
                        }
                    }
                    LiveMediaNetCommand::BluetoothRemove(device_path) => {
                        if let (Some(system), Some(adapter)) =
                            (system.clone(), snapshot.adapter_path.clone())
                        {
                            tokio::spawn(async move {
                                let _ = BluetoothService::new(system)
                                    .remove(&adapter, &device_path)
                                    .await;
                            });
                        }
                    }
                    LiveMediaNetCommand::RespondNetworkSecret {
                        id,
                        username,
                        password,
                    } => {
                        if let Some((req, setting)) = pending_net_secrets.remove(&id) {
                            if let Some(pass) = password {
                                let mut secrets = Secrets::new();
                                if setting == "802-1x" {
                                    if !username.is_empty() {
                                        secrets.insert(
                                            "identity".to_owned(),
                                            SecureBuffer::from_bytes(username.as_bytes()),
                                        );
                                    }
                                    secrets.insert(
                                        "password".to_owned(),
                                        SecureBuffer::from_bytes(pass.as_bytes()),
                                    );
                                } else if setting == "vpn" {
                                    let key = req
                                        .prompt
                                        .fields
                                        .first()
                                        .map(|f| f.key.clone())
                                        .unwrap_or_else(|| "password".to_owned());
                                    secrets.insert(
                                        key,
                                        SecureBuffer::from_bytes(pass.as_bytes()),
                                    );
                                } else {
                                    secrets.insert(
                                        "psk".to_owned(),
                                        SecureBuffer::from_bytes(pass.as_bytes()),
                                    );
                                }
                                let _ = req.response.send(Some(secrets));
                            } else {
                                let _ = req.response.send(None);
                            }
                        }
                    }
                    LiveMediaNetCommand::ToggleModem { path, enabled } => {
                        if let Some(system) = system.clone() {
                            tokio::spawn(async move {
                                let _ = ModemManagerService::new(system)
                                    .set_enabled(&path, enabled)
                                    .await;
                            });
                        }
                    }
                    LiveMediaNetCommand::RespondBluetoothPairing {
                        id,
                        accepted,
                        response,
                    } => {
                        if let Some((pid, kind, tx)) = pending_bt_pair.take() {
                            if pid == id {
                                let reply = if !accepted {
                                    PairingResponse::Reject
                                } else {
                                    match kind {
                                        PairingKind::PinCode => PairingResponse::Pin(response),
                                        PairingKind::Passkey => PairingResponse::Passkey(
                                            response.trim().parse::<u32>().unwrap_or(0),
                                        ),
                                        _ => PairingResponse::Accept,
                                    }
                                };
                                let _ = tx.send(reply);
                            } else {
                                let _ = tx.send(PairingResponse::Reject);
                            }
                        }
                    }
                    LiveMediaNetCommand::RefreshBluetoothAfterResume => {
                        let tx = bt_resume_tx.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            let _ = tx.send(());
                        });
                    }
                    LiveMediaNetCommand::RespondPolkit { cookie, uid, password } => {
                        if let Some(response) = pending.get(&cookie).cloned() {
                            let (events, mut event_rx) = tokio_mpsc::channel(16);
                            let (answers, answer_rx) = tokio_mpsc::channel(2);
                            let _ = answers.send(SecureBuffer::from_bytes(password.as_bytes())).await;
                            let _ = response
                                .send(UserResponse::Authenticate {
                                    uid,
                                    events,
                                    answers: answer_rx,
                                })
                                .await;
                            let sender_clone = sender.clone();
                            let cookie_clone = cookie.clone();
                            let wake_clone = wake.clone();
                            tokio::spawn(async move {
                                let _keep_answers = answers;
                                let mut last_error = String::new();
                                while let Some(ev) = event_rx.recv().await {
                                    match ev {
                                        ConversationEvent::Prompt { text, .. } => {
                                            emit(
                                                &sender_clone,
                                                wake_clone.as_ref(),
                                                LiveMediaNetEvent::PolkitPrompt {
                                                    cookie: cookie_clone.clone(),
                                                    prompt: text,
                                                },
                                            );
                                        }
                                        ConversationEvent::Message { text, error } => {
                                            if error && !text.is_empty() {
                                                last_error = text;
                                            }
                                        }
                                        ConversationEvent::Completed { authorized } => {
                                            if !authorized {
                                                let err = if last_error.is_empty() {
                                                    "Authentication failed. Try again.".to_owned()
                                                } else {
                                                    last_error.clone()
                                                };
                                                emit(
                                                    &sender_clone,
                                                    wake_clone.as_ref(),
                                                    LiveMediaNetEvent::PolkitAttemptFailed {
                                                        cookie: cookie_clone.clone(),
                                                        error: err,
                                                    },
                                                );
                                            }
                                            break;
                                        }
                                    }
                                }
                            });
                        }
                    }
                    LiveMediaNetCommand::CancelPolkit { cookie } => {
                        if let Some(response) = pending.remove(&cookie) {
                            let _ = response.send(UserResponse::Cancel).await;
                        }
                    }
                    LiveMediaNetCommand::SetPolkitEnabled(enabled) => {
                        if enabled != polkit_enabled {
                            polkit_enabled = enabled;
                            if enabled {
                                if authentication.is_none() {
                                    if let Some(system) = &system {
                                        authentication = polkit(system).await;
                                    }
                                }
                            } else if let Some((agent, _)) = authentication.take() {
                                for (_, response) in pending.drain() {
                                    let _ = response.send(UserResponse::Cancel).await;
                                }
                                let _ = agent.stop().await;
                            }
                        }
                    }
                }
            }
            _ = player_notify.notified(), if has_player_changes => {
                if let Some(mpris) = &mpris {
                    active_player_name = refresh_mpris(mpris, preferred_player.as_deref(), &mut snapshot).await;
                    sync_mpris_watchers(session.as_ref(), &snapshot.media_players, &mut mpris_watchers, &mpris_tx);
                    emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                }
            }
            ev = mpris_rx.recv() => {
                if ev.is_some() {
                    if let Some(mpris) = &mpris {
                        active_player_name = refresh_mpris(mpris, preferred_player.as_deref(), &mut snapshot).await;
                        sync_mpris_watchers(session.as_ref(), &snapshot.media_players, &mut mpris_watchers, &mpris_tx);
                        emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                    }
                }
            }
            _ = bt_resume_rx.recv() => {
                if let Some(bluetooth) = &bluetooth {
                    refresh_bluetooth(bluetooth, &mut snapshot).await;
                    emit(&sender, fd, LiveMediaNetEvent::BluetoothChanged(snapshot.clone()));
                }
            }
            req = async { match network_agent.as_mut() { Some((_, rx)) => rx.recv().await, None => std::future::pending().await } } => {
                match req {
                    Some(req) => {
                        secret_seq = secret_seq.wrapping_add(1);
                        let id = format!("secret:{secret_seq}");
                        let ssid = if !req.ssid.is_empty() {
                            String::from_utf8_lossy(&req.ssid).into_owned()
                        } else {
                            req.name.clone()
                        };
                        let is_enterprise = req.setting == "802-1x";
                        let subtitle = req.setting.clone();
                        let setting = req.setting.clone();
                        pending_net_secrets.insert(id.clone(), (req, setting));
                        emit(
                            &sender,
                            fd,
                            LiveMediaNetEvent::NetworkSecretRequested {
                                id,
                                ssid,
                                subtitle,
                                is_enterprise,
                            },
                        );
                    }
                    None => network_agent = None,
                }
            }
            bt_ev = async { match bluetooth_agent.as_mut() { Some((_, rx)) => rx.recv().await, None => std::future::pending().await } } => {
                match bt_ev {
                    Some(PairingEvent::Prompt { device, kind, response }) => {
                        pair_seq = pair_seq.wrapping_add(1);
                        let id = format!("btpair:{pair_seq}");
                        let dev_str = device.as_str().to_owned();
                        let device_name = snapshot
                            .bluetooth_devices
                            .iter()
                            .find(|d| d.path == dev_str)
                            .map(|d| d.name.clone())
                            .unwrap_or_else(|| dev_str.clone());
                        let (kind_code, pin) = match &kind {
                            PairingKind::Confirm(p) => (0, format!("{p:06}")),
                            PairingKind::DisplayPinCode(p) => (1, p.clone()),
                            PairingKind::DisplayPasskey { passkey, .. } => (1, format!("{passkey:06}")),
                            PairingKind::PinCode => (2, String::new()),
                            PairingKind::Passkey => (3, String::new()),
                            PairingKind::Authorize | PairingKind::AuthorizeService(_) => (4, String::new()),
                        };
                        if let Some((_, _, old_tx)) = pending_bt_pair.replace((id.clone(), kind, response)) {
                            let _ = old_tx.send(PairingResponse::Reject);
                        }
                        emit(
                            &sender,
                            fd,
                            LiveMediaNetEvent::BluetoothPairingRequested {
                                id,
                                device: dev_str,
                                device_name,
                                kind: kind_code,
                                pin,
                            },
                        );
                    }
                    Some(PairingEvent::Display { device, kind }) => {
                        pair_seq = pair_seq.wrapping_add(1);
                        let id = format!("btpair:{pair_seq}");
                        let dev_str = device.as_str().to_owned();
                        let device_name = snapshot
                            .bluetooth_devices
                            .iter()
                            .find(|d| d.path == dev_str)
                            .map(|d| d.name.clone())
                            .unwrap_or_else(|| dev_str.clone());
                        let pin = match &kind {
                            PairingKind::DisplayPinCode(p) => p.clone(),
                            PairingKind::DisplayPasskey { passkey, .. } => format!("{passkey:06}"),
                            _ => String::new(),
                        };
                        emit(
                            &sender,
                            fd,
                            LiveMediaNetEvent::BluetoothPairingRequested {
                                id,
                                device: dev_str,
                                device_name,
                                kind: 1,
                                pin,
                            },
                        );
                    }
                    Some(PairingEvent::Cancelled) => {
                        if let Some((_, _, tx)) = pending_bt_pair.take() {
                            let _ = tx.send(PairingResponse::Reject);
                        }
                        emit(&sender, fd, LiveMediaNetEvent::BluetoothPairingCancelled);
                    }
                    None => bluetooth_agent = None,
                }
            }
            _ = network_notify.notified(), if network.is_some() => {
                if let Some(network) = &network {
                    refresh_network(network, &mut snapshot, &mut raw_aps).await;
                    if let Some(modem_mgr) = &modem_mgr {
                        refresh_modems(modem_mgr, &mut snapshot).await;
                    }
                    emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                }
            }
            _ = bluetooth_notify.notified(), if has_bluetooth_changes => {
                if let Some(bluetooth) = &bluetooth {
                    refresh_bluetooth(bluetooth, &mut snapshot).await;
                    emit(&sender, fd, LiveMediaNetEvent::BluetoothChanged(snapshot.clone()));
                }
            }
            closed = closed_rx.recv() => {
                if let Some((cookie, authorized)) = closed {
                    pending.remove(&cookie);
                    emit(&sender, fd, LiveMediaNetEvent::PolkitClosed { cookie, authorized });
                }
            }
            request = async { match authentication.as_mut() { Some((_, receiver)) => receiver.recv().await, None => std::future::pending().await } } => {
                match request {
                    Some(request) => {
                        cookie_id = cookie_id.wrapping_add(1);
                        let cookie = cookie_id.to_string();
                        let identities = request.users.clone();
                        pending.insert(cookie.clone(), request.response);
                        let closed_tx_clone = closed_tx.clone();
                        let closed_cookie = cookie.clone();
                        let closed_rx_req = request.closed;
                        tokio::spawn(async move {
                            let authorized = closed_rx_req.await.unwrap_or(false);
                            let _ = closed_tx_clone.send((closed_cookie, authorized));
                        });
                        emit(
                            &sender,
                            fd,
                            LiveMediaNetEvent::PolkitRequested {
                                cookie,
                                action: request.action,
                                message: request.message,
                                icon: request.icon,
                                identities,
                            },
                        );
                    }
                    None => {
                        authentication = None;
                    }
                }
            }
        }
    }
    for task in pump_tasks {
        task.abort();
    }
    for (_, handle) in mpris_watchers.drain() {
        handle.abort();
    }
    if let Some((agent, _)) = authentication.take() {
        let _ = agent.stop().await;
    }
    if let Some((agent, _)) = bluetooth_agent.take() {
        let _ = agent.stop().await;
    }
    if let Some((agent, _)) = network_agent.take() {
        let _ = agent.stop().await;
    }
}

async fn polkit(
    system: &SystemBus,
) -> Option<(PolkitAgent, tokio_mpsc::Receiver<AuthenticationRequest>)> {
    let subject = AgentSubject::current(system.clone()).await.ok()?;
    PolkitAgent::start_on(system.connection().clone(), subject, "C")
        .await
        .ok()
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
            ..LiveMediaNetSnapshot::default()
        };
        let write_arc = write.map(Arc::new);
        emit(
            &tx,
            write_arc.as_ref(),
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
