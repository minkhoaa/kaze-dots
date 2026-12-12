use crate::live_runtime::{notify_wakeup_fd, BusLease, LiveRuntime, SharedBuses};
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
        Arc, Mutex,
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveMediaNetSnapshot {
    pub media_title: String,
    pub media_artist: String,
    pub media_playing: bool,
    pub media_player: String,
    pub media_players: Vec<String>,
    pub media_volumes: Vec<(String, String, f64)>,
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

#[derive(Clone, Debug, PartialEq)]
pub enum LiveMediaNetEvent {
    Snapshot(LiveMediaNetSnapshot),
    BluetoothChanged(LiveMediaNetSnapshot),
    NetworkSecretRequested {
        id: String,
        ssid: String,
        subtitle: String,
        is_enterprise: bool,
    },
    NetworkSecretCancelled,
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
        echo: bool,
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
        password: Option<SecureBuffer>,
    },
    RespondNetworkSecret {
        id: String,
        username: String,
        password: Option<SecureBuffer>,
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
    BeginPolkit {
        cookie: String,
        uid: u32,
    },
    RespondPolkit {
        cookie: String,
        uid: u32,
        password: SecureBuffer,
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
        Self::new_with_buses_and_runtime(runtime, runtime.buses())
    }

    pub(crate) fn new_with_buses_and_runtime(runtime: &LiveRuntime, buses: SharedBuses) -> Self {
        let (sender, events) = mpsc::channel();
        let (wake_read, wake_write) = pipe();
        let (commands, command_rx) = tokio_mpsc::unbounded_channel();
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
                | LiveMediaNetEvent::NetworkSecretCancelled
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

const MPRIS_RPC_TIMEOUT: Duration = Duration::from_secs(2);
const SYSTEM_RPC_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MPRIS_PLAYERS: usize = 64;
const MAX_PENDING_PROMPTS: usize = 32;
const MAX_ACCESS_POINTS: usize = 256;
const MAX_VPNS: usize = 128;
const MAX_BLUETOOTH_DEVICES: usize = 256;

fn decode_file_art_url(url: &str) -> Option<String> {
    if !url.starts_with("file://") {
        return None;
    }
    let path = kaze_dbus::mpris::mpris_art::local_art_path(url)?;
    path.is_file()
        .then(|| path.to_str().map(str::to_owned))
        .flatten()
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

struct MprisUpdate {
    players: Vec<String>,
    active: Option<PlayerState>,
    volumes: Vec<(String, String, f64)>,
}

async fn fetch_mpris(session: &SessionBus, preferred: Option<&str>) -> MprisUpdate {
    let mpris = MprisService::new(session.clone());
    let mut names = tokio::time::timeout(MPRIS_RPC_TIMEOUT, mpris.players())
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    names.truncate(MAX_MPRIS_PLAYERS);
    let mut join_set = tokio::task::JoinSet::new();
    for (index, name) in names.iter().cloned().enumerate() {
        let session_clone = session.clone();
        join_set.spawn(async move {
            let svc = MprisService::new(session_clone);
            let player = svc.player(&name)?;
            let state = tokio::time::timeout(MPRIS_RPC_TIMEOUT, player.snapshot())
                .await
                .ok()?
                .ok()?;
            Some((index, state))
        });
    }
    let mut indexed: Vec<(usize, PlayerState)> = Vec::with_capacity(names.len());
    while let Some(res) = join_set.join_next().await {
        if let Ok(Some(item)) = res {
            indexed.push(item);
        }
    }
    indexed.sort_by_key(|(index, _)| *index);
    let states: Vec<PlayerState> = indexed.into_iter().map(|(_, state)| state).collect();
    let pref_slice: Vec<String> = preferred.into_iter().map(str::to_owned).collect();
    let active = select_player(&states, &pref_slice).cloned();
    let volumes = states
        .into_iter()
        .filter_map(|p| Some((p.name, p.identity, p.volume?)))
        .collect();
    MprisUpdate {
        players: names,
        active,
        volumes,
    }
}

fn apply_mpris_snapshot(
    snapshot: &mut LiveMediaNetSnapshot,
    players: Vec<String>,
    active: Option<&PlayerState>,
) -> Option<String> {
    snapshot.media_players = players;
    if let Some(active) = active {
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

fn spawn_mpris_refresh_task(
    session: SessionBus,
    generation: u64,
    preferred: Arc<Mutex<Option<String>>>,
    notify: Arc<tokio::sync::Notify>,
    result_tx: tokio_mpsc::UnboundedSender<(u64, MprisUpdate)>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let pref = preferred.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let update = fetch_mpris(&session, pref.as_deref()).await;
            if result_tx.send((generation, update)).is_err() {
                break;
            }
            notify.notified().await;
        }
    })
}

enum MprisAction {
    Control {
        player: String,
        control: Control,
    },
    Seek {
        player: String,
        offset_us: i64,
    },
    SetPosition {
        player: String,
        track_id: Option<String>,
        target_us: i64,
        current_us: i64,
    },
    SetShuffle {
        player: String,
        shuffle: bool,
    },
    SetLoop {
        player: String,
        status: LoopStatus,
    },
}

fn spawn_mpris_cmd_task(
    session: SessionBus,
) -> (tokio_mpsc::Sender<MprisAction>, tokio::task::JoinHandle<()>) {
    let (tx, mut rx) = tokio_mpsc::channel(16);
    let handle = tokio::spawn(async move {
        let mpris = MprisService::new(session);
        while let Some(action) = rx.recv().await {
            match action {
                MprisAction::Control { player, control } => {
                    if let Some(p) = mpris.player(&player) {
                        let _ = tokio::time::timeout(MPRIS_RPC_TIMEOUT, p.control(control)).await;
                    }
                }
                MprisAction::Seek { player, offset_us } => {
                    if let Some(p) = mpris.player(&player) {
                        let _ = tokio::time::timeout(MPRIS_RPC_TIMEOUT, p.seek(offset_us)).await;
                    }
                }
                MprisAction::SetPosition {
                    player,
                    track_id,
                    target_us,
                    current_us,
                } => {
                    if let Some(p) = mpris.player(&player) {
                        let mut used_set_pos = false;
                        if let Some(tid) = track_id.as_deref() {
                            if let Ok(obj) = ObjectPath::try_from(tid) {
                                if matches!(
                                    tokio::time::timeout(
                                        MPRIS_RPC_TIMEOUT,
                                        p.set_position(&obj, target_us),
                                    )
                                    .await,
                                    Ok(Ok(()))
                                ) {
                                    used_set_pos = true;
                                }
                            }
                        }
                        if !used_set_pos {
                            let delta = target_us.saturating_sub(current_us);
                            let _ = tokio::time::timeout(MPRIS_RPC_TIMEOUT, p.seek(delta)).await;
                        }
                    }
                }
                MprisAction::SetShuffle { player, shuffle } => {
                    if let Some(p) = mpris.player(&player) {
                        let _ =
                            tokio::time::timeout(MPRIS_RPC_TIMEOUT, p.set_shuffle(shuffle)).await;
                    }
                }
                MprisAction::SetLoop { player, status } => {
                    if let Some(p) = mpris.player(&player) {
                        let _ = tokio::time::timeout(MPRIS_RPC_TIMEOUT, p.set_loop_status(status))
                            .await;
                    }
                }
            }
        }
    });
    (tx, handle)
}

async fn refresh_network(
    network: &NetworkManagerService,
    snapshot: &mut LiveMediaNetSnapshot,
    raw_aps: &mut HashMap<String, AccessPoint>,
) {
    if let Ok(Ok(net)) = tokio::time::timeout(SYSTEM_RPC_TIMEOUT, network.snapshot()).await {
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
        let mut active_wifi_device: Option<String> = None;
        let mut first_wifi_device: Option<String> = None;
        let mut by_ssid: HashMap<String, AccessPoint> = HashMap::new();
        for ap in net.access_points {
            if ap.active && active_wifi_device.is_none() {
                active_wifi_device = Some(ap.device.to_string());
            }
            if first_wifi_device.is_none() {
                first_wifi_device = Some(ap.device.to_string());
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
        if let Some(device) = active_wifi_device.or(first_wifi_device) {
            snapshot.wifi_device_path = Some(device);
        }
        let saved_ssids = tokio::time::timeout(SYSTEM_RPC_TIMEOUT, network.saved_wifi_ssids())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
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
        aps.truncate(MAX_ACCESS_POINTS);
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
    if let Ok(Ok(vpns)) = tokio::time::timeout(SYSTEM_RPC_TIMEOUT, network.vpn_connections()).await
    {
        let mut vpns: Vec<LiveVpn> = vpns
            .into_iter()
            .map(|vpn| LiveVpn {
                path: vpn.path.to_string(),
                name: vpn.name,
                active: vpn.active,
            })
            .collect();
        vpns.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.name.cmp(&b.name)));
        vpns.truncate(MAX_VPNS);
        snapshot.vpns = vpns;
    }
}

async fn refresh_modems(modems: &ModemManagerService, snapshot: &mut LiveMediaNetSnapshot) {
    if let Ok(Ok(list)) = tokio::time::timeout(SYSTEM_RPC_TIMEOUT, modems.modems()).await {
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
    if let Ok(Ok(bt)) = tokio::time::timeout(SYSTEM_RPC_TIMEOUT, bluetooth.snapshot()).await {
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
        devices.truncate(MAX_BLUETOOTH_DEVICES);
        snapshot.bluetooth_devices = devices;
    }
}

fn clear_network_snapshot(
    snapshot: &mut LiveMediaNetSnapshot,
    raw_aps: &mut HashMap<String, AccessPoint>,
) {
    snapshot.wifi_enabled = false;
    snapshot.network_connected = false;
    snapshot.network_kind = "none".to_owned();
    snapshot.network_ssid.clear();
    snapshot.network_signal = 0;
    snapshot.network_vpn = false;
    snapshot.network_details = "Disconnected".to_owned();
    snapshot.wifi_device_path = None;
    snapshot.access_points.clear();
    snapshot.vpns.clear();
    raw_aps.clear();
}

fn clear_bluetooth_snapshot(snapshot: &mut LiveMediaNetSnapshot) {
    snapshot.bluetooth_powered = false;
    snapshot.bluetooth_discoverable = false;
    snapshot.bluetooth_scanning = false;
    snapshot.bluetooth_connected = 0;
    snapshot.bluetooth_devices.clear();
    snapshot.adapter_path = None;
}

fn clear_media_snapshot(snapshot: &mut LiveMediaNetSnapshot) {
    snapshot.media_title.clear();
    snapshot.media_artist.clear();
    snapshot.media_playing = false;
    snapshot.media_player.clear();
    snapshot.media_players.clear();
    snapshot.media_volumes.clear();
    snapshot.media_art_path = None;
    snapshot.media_art_url = None;
    snapshot.media_track_id = None;
    snapshot.media_shuffle = false;
    snapshot.media_loop.clear();
    snapshot.media_position_us = 0;
    snapshot.media_length_us = 0;
}

const AGENT_STOP_TIMEOUT: Duration = Duration::from_millis(500);

const WATCHED_SYSTEM_SERVICES: [&str; 3] = [
    "org.freedesktop.PolicyKit1",
    "org.freedesktop.NetworkManager",
    "org.bluez",
];

fn sync_mpris_watchers(
    session_opt: Option<&SessionBus>,
    players: &[String],
    watchers: &mut HashMap<String, tokio::task::JoinHandle<()>>,
    refresh_notify: &Arc<tokio::sync::Notify>,
) {
    let Some(session_bus) = session_opt else {
        for (_, handle) in watchers.drain() {
            handle.abort();
        }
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
        let notify = Arc::clone(refresh_notify);
        let name_owned = name.clone();
        let mpris_bus_name = name_owned.clone();
        let handle = tokio::spawn(async move {
            if let Some(player) = mpris_clone.player(&mpris_bus_name) {
                if let Ok(Ok(stream)) =
                    tokio::time::timeout(MPRIS_RPC_TIMEOUT, player.changes()).await
                {
                    let mut stream = std::pin::pin!(stream);
                    while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
                        notify.notify_one();
                    }
                }
            }
        });
        watchers.insert(name_owned, handle);
    }
}

async fn spawn_player_changes_watcher(
    mpris: &MprisService,
    player_notify: &Arc<tokio::sync::Notify>,
) -> Option<tokio::task::JoinHandle<()>> {
    let stream = mpris.player_changes().await.ok()?;
    let notify = Arc::clone(player_notify);
    Some(tokio::spawn(async move {
        let mut stream = std::pin::pin!(stream);
        while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
            notify.notify_one();
        }
    }))
}

async fn spawn_system_owner_watchers(
    system_bus: &SystemBus,
    owner_tx: &tokio_mpsc::UnboundedSender<(String, bool, bool)>,
) -> Vec<tokio::task::JoinHandle<()>> {
    let mut tasks = Vec::new();
    if let Ok(daemon) = kaze_dbus::zbus::fdo::DBusProxy::new(system_bus.connection()).await {
        for service in WATCHED_SYSTEM_SERVICES {
            if let Ok(stream) = daemon
                .receive_name_owner_changed_with_args(&[(0, service)])
                .await
            {
                let tx = owner_tx.clone();
                let name = service.to_owned();
                tasks.push(tokio::spawn(async move {
                    let mut stream = std::pin::pin!(stream);
                    while let Some(signal) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                        if let Ok(args) = signal.args() {
                            let had_old = args
                                .old_owner
                                .as_ref()
                                .is_some_and(|owner| !owner.as_str().is_empty());
                            let has_new = args
                                .new_owner
                                .as_ref()
                                .is_some_and(|owner| !owner.as_str().is_empty());
                            let _ = tx.send((name.clone(), had_old, has_new));
                        }
                    }
                }));
            }
        }
    }
    tasks
}

struct PendingNetworkSecret {
    response: oneshot::Sender<Option<Secrets>>,
    prompt: kaze_dbus::network::vpn_auth_dialog::Prompt,
    setting: String,
}

async fn cancel_pending_network_secrets(
    pending_net_secrets: &mut HashMap<String, PendingNetworkSecret>,
    sender: &Sender<LiveMediaNetEvent>,
    fd: Option<&Arc<OwnedFd>>,
) {
    let had = !pending_net_secrets.is_empty();
    for (_, entry) in pending_net_secrets.drain() {
        let _ = entry.response.send(None);
    }
    if had {
        emit(sender, fd, LiveMediaNetEvent::NetworkSecretCancelled);
    }
}

struct PolkitConversation {
    response: tokio_mpsc::Sender<UserResponse>,
    answers: Option<(u32, tokio_mpsc::Sender<SecureBuffer>)>,
    forwarder: Option<tokio::task::JoinHandle<()>>,
}

impl PolkitConversation {
    fn new(response: tokio_mpsc::Sender<UserResponse>) -> Self {
        Self {
            response,
            answers: None,
            forwarder: None,
        }
    }

    fn begin(&mut self, uid: u32) -> Option<tokio_mpsc::Receiver<ConversationEvent>> {
        if let Some(task) = self.forwarder.take() {
            task.abort();
        }
        self.answers = None;
        let (events, event_rx) = tokio_mpsc::channel(16);
        let (answers, answer_rx) = tokio_mpsc::channel(1);
        self.response
            .try_send(UserResponse::Authenticate {
                uid,
                events,
                answers: answer_rx,
            })
            .ok()?;
        self.answers = Some((uid, answers));
        Some(event_rx)
    }

    fn answer(&self, uid: u32, password: SecureBuffer) -> bool {
        self.answers
            .as_ref()
            .is_some_and(|(active, tx)| *active == uid && tx.try_send(password).is_ok())
    }
}

impl Drop for PolkitConversation {
    fn drop(&mut self) {
        if let Some(task) = self.forwarder.take() {
            task.abort();
        }
    }
}

async fn cancel_pending_polkit(
    pending: &mut HashMap<String, PolkitConversation>,
    sender: &Sender<LiveMediaNetEvent>,
    fd: Option<&Arc<OwnedFd>>,
) {
    for (cookie, conversation) in pending.drain() {
        let _ = conversation.response.try_send(UserResponse::Cancel);
        emit(
            sender,
            fd,
            LiveMediaNetEvent::PolkitClosed {
                cookie,
                authorized: false,
            },
        );
    }
}

fn cancel_pending_bluetooth_pairing(
    pending_bt_pair: &mut Option<(String, PairingKind, oneshot::Sender<PairingResponse>)>,
    sender: &Sender<LiveMediaNetEvent>,
    fd: Option<&Arc<OwnedFd>>,
) {
    if let Some((_, _, old_tx)) = pending_bt_pair.take() {
        let _ = old_tx.send(PairingResponse::Reject);
        emit(sender, fd, LiveMediaNetEvent::BluetoothPairingCancelled);
    }
}

async fn run_async(
    buses: SharedBuses,
    sender: Sender<LiveMediaNetEvent>,
    wake: Option<Arc<OwnedFd>>,
    commands: tokio_mpsc::UnboundedReceiver<LiveMediaNetCommand>,
) {
    let mut session_rx = buses.subscribe_session();
    let mut system_rx = buses.subscribe_system();
    let _ = tokio::join!(buses.session(), buses.system());

    let mut session: Option<SessionBus> = None;
    let mut session_gen: u64 = 0;
    let mut system: Option<SystemBus> = None;
    let mut system_gen: u64 = 0;

    let mut network: Option<NetworkManagerService> = None;
    let mut modem_mgr: Option<ModemManagerService> = None;
    let mut bluetooth: Option<BluetoothService> = None;

    let mut snapshot = LiveMediaNetSnapshot::default();
    let mut raw_aps: HashMap<String, AccessPoint> = HashMap::new();
    let preferred_player = Arc::new(Mutex::new(None::<String>));
    let mut active_player_name: Option<String> = None;

    let mut mpris_watchers: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    let mpris_refresh_notify = Arc::new(tokio::sync::Notify::new());
    let (mpris_result_tx, mut mpris_result_rx) =
        tokio_mpsc::unbounded_channel::<(u64, MprisUpdate)>();
    let mut player_change_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut mpris_refresh_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut mpris_cmd_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut mpris_cmd_tx: Option<tokio_mpsc::Sender<MprisAction>> = None;

    let network_notify = Arc::new(tokio::sync::Notify::new());
    let mut network_change_task: Option<tokio::task::JoinHandle<()>> = None;
    let bluetooth_notify = Arc::new(tokio::sync::Notify::new());
    let mut bluetooth_change_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut system_owner_tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();

    let mut network_agent: Option<(NetworkSecretAgent, tokio_mpsc::Receiver<SecretRequest>)> = None;
    let mut bluetooth_agent: Option<(BluetoothAgent, tokio_mpsc::Receiver<PairingEvent>)> = None;
    let mut pending_net_secrets: HashMap<String, PendingNetworkSecret> = HashMap::new();
    let (net_secret_closed_tx, mut net_secret_closed_rx) =
        tokio_mpsc::unbounded_channel::<String>();
    let mut pending_bt_pair: Option<(String, PairingKind, oneshot::Sender<PairingResponse>)> = None;
    let mut secret_seq = 0u64;
    let mut pair_seq = 0u64;
    let (bt_resume_tx, mut bt_resume_rx) = tokio_mpsc::unbounded_channel::<()>();
    let mut polkit_enabled = true;
    let mut authentication: Option<(PolkitAgent, tokio_mpsc::Receiver<AuthenticationRequest>)> =
        None;
    let mut pending = HashMap::<String, PolkitConversation>::new();
    let (closed_tx, mut closed_rx) = tokio_mpsc::unbounded_channel::<(String, bool)>();
    let (owner_tx, mut owner_rx) = tokio_mpsc::unbounded_channel::<(String, bool, bool)>();

    let mut cookie_id = 0u64;
    let mut commands = commands;
    let fd = wake.as_ref();

    let initial_session: Option<BusLease<SessionBus>> = session_rx.borrow_and_update().clone();
    if let Some(lease) = initial_session {
        session_gen = lease.generation;
        session = Some(lease.bus.clone());
        let svc = MprisService::new(lease.bus.clone());
        player_change_task = spawn_player_changes_watcher(&svc, &mpris_refresh_notify).await;
        mpris_refresh_task = Some(spawn_mpris_refresh_task(
            lease.bus.clone(),
            session_gen,
            Arc::clone(&preferred_player),
            Arc::clone(&mpris_refresh_notify),
            mpris_result_tx.clone(),
        ));
        let (tx, handle) = spawn_mpris_cmd_task(lease.bus);
        mpris_cmd_tx = Some(tx);
        mpris_cmd_task = Some(handle);
    }

    let initial_system: Option<BusLease<SystemBus>> = system_rx.borrow_and_update().clone();
    if let Some(lease) = initial_system {
        system_gen = lease.generation;
        system = Some(lease.bus.clone());
        let net_svc = NetworkManagerService::new(lease.bus.clone());
        let mod_svc = ModemManagerService::new(lease.bus.clone());
        let bt_svc = BluetoothService::new(lease.bus.clone());
        system_owner_tasks = spawn_system_owner_watchers(&lease.bus, &owner_tx).await;
        if let Some(session_bus) = &session {
            network_agent = start_network_secret_agent(&lease.bus, session_bus).await;
        }
        bluetooth_agent = start_bluetooth_agent(&lease.bus).await;
        if polkit_enabled {
            authentication = polkit(&lease.bus).await;
        }
        network_change_task = spawn_network_watcher(&net_svc, &network_notify).await;
        bluetooth_change_task = spawn_bluetooth_watcher(&bt_svc, &bluetooth_notify).await;
        refresh_network(&net_svc, &mut snapshot, &mut raw_aps).await;
        refresh_modems(&mod_svc, &mut snapshot).await;
        refresh_bluetooth(&bt_svc, &mut snapshot).await;
        network = Some(net_svc);
        modem_mgr = Some(mod_svc);
        bluetooth = Some(bt_svc);
    }

    emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));

    loop {
        tokio::select! {
            changed = session_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let next = session_rx.borrow_and_update().clone();
                let next_gen = next.as_ref().map_or(0, |l| l.generation);
                if next_gen == session_gen && next.is_some() == session.is_some() {
                    continue;
                }
                if let Some(task) = player_change_task.take() {
                    task.abort();
                }
                if let Some(task) = mpris_refresh_task.take() {
                    task.abort();
                }
                mpris_cmd_tx = None;
                if let Some(task) = mpris_cmd_task.take() {
                    task.abort();
                }
                for (_, handle) in mpris_watchers.drain() {
                    handle.abort();
                }
                while mpris_result_rx.try_recv().is_ok() {}
                active_player_name = None;
                clear_media_snapshot(&mut snapshot);
                cancel_pending_network_secrets(&mut pending_net_secrets, &sender, fd).await;
                if let Some((agent, _)) = network_agent.take() {
                    let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
                }
                session = None;
                session_gen = 0;
                if let Some(lease) = next {
                    session_gen = lease.generation;
                    session = Some(lease.bus.clone());
                    let svc = MprisService::new(lease.bus.clone());
                    player_change_task =
                        spawn_player_changes_watcher(&svc, &mpris_refresh_notify).await;
                    mpris_refresh_task = Some(spawn_mpris_refresh_task(
                        lease.bus.clone(),
                        session_gen,
                        Arc::clone(&preferred_player),
                        Arc::clone(&mpris_refresh_notify),
                        mpris_result_tx.clone(),
                    ));
                    let (tx, handle) = spawn_mpris_cmd_task(lease.bus.clone());
                    mpris_cmd_tx = Some(tx);
                    mpris_cmd_task = Some(handle);
                    if let Some(system_bus) = &system {
                        network_agent = start_network_secret_agent(system_bus, &lease.bus).await;
                    }
                }
                emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
            }
            changed = system_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let next = system_rx.borrow_and_update().clone();
                let next_gen = next.as_ref().map_or(0, |l| l.generation);
                if next_gen == system_gen && next.is_some() == system.is_some() {
                    continue;
                }
                if let Some(task) = network_change_task.take() {
                    task.abort();
                }
                if let Some(task) = bluetooth_change_task.take() {
                    task.abort();
                }
                for task in system_owner_tasks.drain(..) {
                    task.abort();
                }
                while owner_rx.try_recv().is_ok() {}
                while bt_resume_rx.try_recv().is_ok() {}
                cancel_pending_polkit(&mut pending, &sender, fd).await;
                if let Some((agent, _)) = authentication.take() {
                    let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
                }
                cancel_pending_network_secrets(&mut pending_net_secrets, &sender, fd).await;
                if let Some((agent, _)) = network_agent.take() {
                    let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
                }
                cancel_pending_bluetooth_pairing(&mut pending_bt_pair, &sender, fd);
                if let Some((agent, _)) = bluetooth_agent.take() {
                    let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
                }
                network = None;
                modem_mgr = None;
                bluetooth = None;
                clear_network_snapshot(&mut snapshot, &mut raw_aps);
                snapshot.modems.clear();
                clear_bluetooth_snapshot(&mut snapshot);
                system = None;
                system_gen = 0;
                if let Some(lease) = next {
                    system_gen = lease.generation;
                    system = Some(lease.bus.clone());
                    let net_svc = NetworkManagerService::new(lease.bus.clone());
                    let mod_svc = ModemManagerService::new(lease.bus.clone());
                    let bt_svc = BluetoothService::new(lease.bus.clone());
                    system_owner_tasks = spawn_system_owner_watchers(&lease.bus, &owner_tx).await;
                    if let Some(session_bus) = &session {
                        network_agent = start_network_secret_agent(&lease.bus, session_bus).await;
                    }
                    bluetooth_agent = start_bluetooth_agent(&lease.bus).await;
                    if polkit_enabled {
                        authentication = polkit(&lease.bus).await;
                    }
                    network_change_task = spawn_network_watcher(&net_svc, &network_notify).await;
                    bluetooth_change_task = spawn_bluetooth_watcher(&bt_svc, &bluetooth_notify).await;
                    refresh_network(&net_svc, &mut snapshot, &mut raw_aps).await;
                    refresh_modems(&mod_svc, &mut snapshot).await;
                    refresh_bluetooth(&bt_svc, &mut snapshot).await;
                    network = Some(net_svc);
                    modem_mgr = Some(mod_svc);
                    bluetooth = Some(bt_svc);
                }
                emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                emit(
                    &sender,
                    fd,
                    LiveMediaNetEvent::BluetoothChanged(snapshot.clone()),
                );
            }
            command = commands.recv() => {
                let Some(command) = command else { break };
                match command {
                    LiveMediaNetCommand::MediaPlay
                    | LiveMediaNetCommand::MediaPause
                    | LiveMediaNetCommand::MediaPlayPause
                    | LiveMediaNetCommand::MediaStop
                    | LiveMediaNetCommand::MediaNext
                    | LiveMediaNetCommand::MediaPrev => {
                        if let Some(tx) = &mpris_cmd_tx {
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
                            if let Some(player) = target {
                                let _ = tx.try_send(MprisAction::Control { player, control });
                            }
                        }
                    }
                    LiveMediaNetCommand::MediaSelectPlayer(name) => {
                        *preferred_player.lock().unwrap_or_else(|e| e.into_inner()) = Some(name);
                        if mpris_refresh_task.is_some() {
                            mpris_refresh_notify.notify_one();
                        }
                    }
                    LiveMediaNetCommand::MediaPlayerControl { player, action } => {
                        if let Some(tx) = &mpris_cmd_tx {
                            let target = player
                                .or_else(|| active_player_name.clone())
                                .or_else(|| snapshot.media_players.first().cloned());
                            if let Some(player) = target {
                                let ctrl = match action.as_str() {
                                    "play" => Some(Control::Play),
                                    "pause" => Some(Control::Pause),
                                    "play-pause" | "toggle" => Some(Control::PlayPause),
                                    "stop" => Some(Control::Stop),
                                    "next" => Some(Control::Next),
                                    "prev" | "previous" => Some(Control::Previous),
                                    _ => None,
                                };
                                if let Some(control) = ctrl {
                                    let _ = tx.try_send(MprisAction::Control { player, control });
                                }
                            }
                        }
                    }
                    LiveMediaNetCommand::MediaSeekUs(offset_us) => {
                        if let (Some(tx), Some(player)) =
                            (&mpris_cmd_tx, active_player_name.clone())
                        {
                            let _ = tx.try_send(MprisAction::Seek { player, offset_us });
                        }
                    }
                    LiveMediaNetCommand::MediaSetPositionUs(target_us) => {
                        if let (Some(tx), Some(player)) =
                            (&mpris_cmd_tx, active_player_name.clone())
                        {
                            let _ = tx.try_send(MprisAction::SetPosition {
                                player,
                                track_id: snapshot.media_track_id.clone(),
                                target_us,
                                current_us: snapshot.media_position_us,
                            });
                        }
                    }
                    LiveMediaNetCommand::MediaToggleShuffle => {
                        if let (Some(tx), Some(player)) =
                            (&mpris_cmd_tx, active_player_name.clone())
                        {
                            let _ = tx.try_send(MprisAction::SetShuffle {
                                player,
                                shuffle: !snapshot.media_shuffle,
                            });
                        }
                    }
                    LiveMediaNetCommand::MediaCycleLoop => {
                        if let (Some(tx), Some(player)) =
                            (&mpris_cmd_tx, active_player_name.clone())
                        {
                            let status = match snapshot.media_loop.as_str() {
                                "None" => LoopStatus::Playlist,
                                "Playlist" => LoopStatus::Track,
                                _ => LoopStatus::None,
                            };
                            let _ = tx.try_send(MprisAction::SetLoop { player, status });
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
                                    if let Some(pass) = password {
                                        let creds = EnterpriseCredentials {
                                            eap: EapMethod::Peap,
                                            phase2: Phase2Auth::MsChapV2,
                                            identity: username.unwrap_or_default(),
                                            anonymous_identity: String::new(),
                                            password: pass,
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
                                    let cred = match &password {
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
                        if let Some(entry) = pending_net_secrets.remove(&id) {
                            if let Some(pass) = password {
                                let mut secrets = Secrets::new();
                                if entry.setting == "802-1x" {
                                    if !username.is_empty() {
                                        secrets.insert(
                                            "identity".to_owned(),
                                            SecureBuffer::from_bytes(username.as_bytes()),
                                        );
                                    }
                                    secrets.insert("password".to_owned(), pass);
                                } else if entry.setting == "vpn" {
                                    let key = entry
                                        .prompt
                                        .fields
                                        .first()
                                        .map(|f| f.key.clone())
                                        .unwrap_or_else(|| "password".to_owned());
                                    secrets.insert(key, pass);
                                } else {
                                    secrets.insert("psk".to_owned(), pass);
                                }
                                let _ = entry.response.send(Some(secrets));
                            } else {
                                let _ = entry.response.send(None);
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
                        mut response,
                    } => {
                        if pending_bt_pair
                            .as_ref()
                            .is_some_and(|(pid, _, _)| *pid == id)
                        {
                            if let Some((_, kind, tx)) = pending_bt_pair.take() {
                                let reply = if !accepted {
                                    SecureBuffer::zeroize_string(&mut response);
                                    PairingResponse::Reject
                                } else {
                                    match kind {
                                        PairingKind::PinCode => PairingResponse::Pin(response),
                                        PairingKind::Passkey => {
                                            let parsed = response.trim().parse::<u32>();
                                            SecureBuffer::zeroize_string(&mut response);
                                            match parsed {
                                                Ok(passkey) if passkey <= 999_999 => {
                                                    PairingResponse::Passkey(passkey)
                                                }
                                                _ => PairingResponse::Reject,
                                            }
                                        }
                                        _ => {
                                            SecureBuffer::zeroize_string(&mut response);
                                            PairingResponse::Accept
                                        }
                                    }
                                };
                                let _ = tx.send(reply);
                            }
                        } else {
                            SecureBuffer::zeroize_string(&mut response);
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
                        if !pending.get(&cookie).is_some_and(|c| c.answer(uid, password)) {
                            emit(&sender, fd, LiveMediaNetEvent::PolkitAttemptFailed { cookie, error: "Authentication prompt is no longer active".into() });
                        }
                    }
                    LiveMediaNetCommand::BeginPolkit { cookie, uid } => {
                        if let Some(conversation) = pending.get_mut(&cookie) {
                            let Some(mut event_rx) = conversation.begin(uid) else {
                                emit(&sender, fd, LiveMediaNetEvent::PolkitAttemptFailed { cookie, error: "Authentication unavailable".into() });
                                continue;
                            };
                            let sender_clone = sender.clone();
                            let cookie_clone = cookie.clone();
                            let wake_clone = wake.clone();
                            conversation.forwarder = Some(tokio::spawn(async move {
                                let mut last_error = String::new();
                                while let Some(ev) = event_rx.recv().await {
                                    match ev {
                                        ConversationEvent::Prompt { text, echo } => {
                                            emit(
                                                &sender_clone,
                                                wake_clone.as_ref(),
                                                LiveMediaNetEvent::PolkitPrompt {
                                                    cookie: cookie_clone.clone(),
                                                    prompt: text,
                                                    echo,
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
                            }));
                        }
                    }
                    LiveMediaNetCommand::CancelPolkit { cookie } => {
                        if let Some(conversation) = pending.remove(&cookie) {
                            let _ = conversation.response.try_send(UserResponse::Cancel);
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
                            } else {
                                cancel_pending_polkit(&mut pending, &sender, fd).await;
                                if let Some((agent, _)) = authentication.take() {
                                    let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop())
                                        .await;
                                }
                            }
                        }
                    }
                }
            }
            mpris_res = mpris_result_rx.recv() => {
                if let Some((gen, update)) = mpris_res {
                    if gen == session_gen {
                        snapshot.media_volumes = update.volumes;
                        active_player_name = apply_mpris_snapshot(&mut snapshot, update.players, update.active.as_ref());
                        sync_mpris_watchers(
                            session.as_ref(),
                            &snapshot.media_players,
                            &mut mpris_watchers,
                            &mpris_refresh_notify,
                        );
                        emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                    }
                }
            }
            closed_id = net_secret_closed_rx.recv() => {
                if let Some(id) = closed_id {
                    if pending_net_secrets.remove(&id).is_some() {
                        emit(&sender, fd, LiveMediaNetEvent::NetworkSecretCancelled);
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
                        pending_net_secrets.retain(|_, entry| !entry.response.is_closed());
                        if pending_net_secrets.len() >= MAX_PENDING_PROMPTS {
                            let _ = req.response.send(None);
                            continue;
                        }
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
                        let closed = req.closed;
                        pending_net_secrets.insert(
                            id.clone(),
                            PendingNetworkSecret {
                                response: req.response,
                                prompt: req.prompt,
                                setting,
                            },
                        );
                        let closed_tx_clone = net_secret_closed_tx.clone();
                        let closed_id = id.clone();
                        tokio::spawn(async move {
                            let _ = closed.await;
                            let _ = closed_tx_clone.send(closed_id);
                        });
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
                    None => {
                        cancel_pending_network_secrets(&mut pending_net_secrets, &sender, fd).await;
                        network_agent = None;
                    }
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
                    None => {
                        cancel_pending_bluetooth_pairing(&mut pending_bt_pair, &sender, fd);
                        bluetooth_agent = None;
                    }
                }
            }
            _ = network_notify.notified(), if network_change_task.is_some() => {
                if let Some(network) = &network {
                    refresh_network(network, &mut snapshot, &mut raw_aps).await;
                    if let Some(modem_mgr) = &modem_mgr {
                        refresh_modems(modem_mgr, &mut snapshot).await;
                    }
                    emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                }
            }
            _ = bluetooth_notify.notified(), if bluetooth_change_task.is_some() => {
                if let Some(bluetooth) = &bluetooth {
                    refresh_bluetooth(bluetooth, &mut snapshot).await;
                    emit(&sender, fd, LiveMediaNetEvent::BluetoothChanged(snapshot.clone()));
                }
            }
            owner_ev = owner_rx.recv() => {
                if let Some((service, had_old_owner, has_owner)) = owner_ev {
                    match service.as_str() {
                        "org.freedesktop.PolicyKit1" => {
                            if !had_old_owner && has_owner && authentication.is_some() {
                                continue;
                            }
                            cancel_pending_polkit(&mut pending, &sender, fd).await;
                            if let Some((agent, _)) = authentication.take() {
                                let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
                            }
                            if has_owner && polkit_enabled {
                                if let Some(system_bus) = &system {
                                    authentication = polkit(system_bus).await;
                                }
                            }
                        }
                        "org.freedesktop.NetworkManager" => {
                            let keep_existing_agent = !had_old_owner && has_owner && network_agent.is_some();
                            if let Some(task) = network_change_task.take() {
                                task.abort();
                            }
                            if !keep_existing_agent {
                                cancel_pending_network_secrets(&mut pending_net_secrets, &sender, fd).await;
                                if let Some((agent, _)) = network_agent.take() {
                                    let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
                                }
                            }
                            if has_owner {
                                if let Some(network) = &network {
                                    network_change_task =
                                        spawn_network_watcher(network, &network_notify).await;
                                }
                                if !keep_existing_agent {
                                    if let (Some(session_bus), Some(system_bus)) = (&session, &system) {
                                        network_agent =
                                            start_network_secret_agent(system_bus, session_bus).await;
                                    }
                                }
                                if let Some(network) = &network {
                                    refresh_network(network, &mut snapshot, &mut raw_aps).await;
                                }
                            } else {
                                clear_network_snapshot(&mut snapshot, &mut raw_aps);
                            }
                            emit(&sender, fd, LiveMediaNetEvent::Snapshot(snapshot.clone()));
                        }
                        "org.bluez" => {
                            let keep_existing_agent = !had_old_owner && has_owner && bluetooth_agent.is_some();
                            if let Some(task) = bluetooth_change_task.take() {
                                task.abort();
                            }
                            if !keep_existing_agent {
                                cancel_pending_bluetooth_pairing(&mut pending_bt_pair, &sender, fd);
                                if let Some((agent, _)) = bluetooth_agent.take() {
                                    let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
                                }
                            }
                            if has_owner {
                                if let Some(bluetooth) = &bluetooth {
                                    bluetooth_change_task =
                                        spawn_bluetooth_watcher(bluetooth, &bluetooth_notify).await;
                                }
                                if !keep_existing_agent {
                                    if let Some(system_bus) = &system {
                                        bluetooth_agent = start_bluetooth_agent(system_bus).await;
                                    }
                                }
                                if let Some(bluetooth) = &bluetooth {
                                    refresh_bluetooth(bluetooth, &mut snapshot).await;
                                }
                            } else {
                                clear_bluetooth_snapshot(&mut snapshot);
                            }
                            emit(
                                &sender,
                                fd,
                                LiveMediaNetEvent::BluetoothChanged(snapshot.clone()),
                            );
                        }
                        _ => {}
                    }
                }
            }
            closed = closed_rx.recv() => {
                if let Some((cookie, authorized)) = closed {
                    if pending.remove(&cookie).is_some() {
                        emit(&sender, fd, LiveMediaNetEvent::PolkitClosed { cookie, authorized });
                    }
                }
            }
            request = async { match authentication.as_mut() { Some((_, receiver)) => receiver.recv().await, None => std::future::pending().await } } => {
                match request {
                    Some(request) => {
                        pending.retain(|_, c| !c.response.is_closed());
                        if pending.len() >= MAX_PENDING_PROMPTS {
                            let _ = request.response.try_send(UserResponse::Cancel);
                            continue;
                        }
                        cookie_id = cookie_id.wrapping_add(1);
                        let cookie = cookie_id.to_string();
                        let identities = request.users.clone();
                        pending.insert(cookie.clone(), PolkitConversation::new(request.response));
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
                        cancel_pending_polkit(&mut pending, &sender, fd).await;
                        authentication = None;
                    }
                }
            }
        }
    }
    if let Some(task) = player_change_task {
        task.abort();
    }
    if let Some(task) = mpris_refresh_task {
        task.abort();
    }
    drop(mpris_cmd_tx);
    if let Some(task) = mpris_cmd_task {
        task.abort();
    }
    if let Some(task) = network_change_task {
        task.abort();
    }
    if let Some(task) = bluetooth_change_task {
        task.abort();
    }
    for task in system_owner_tasks {
        task.abort();
    }
    for (_, handle) in mpris_watchers.drain() {
        handle.abort();
    }
    cancel_pending_polkit(&mut pending, &sender, fd).await;
    cancel_pending_network_secrets(&mut pending_net_secrets, &sender, fd).await;
    cancel_pending_bluetooth_pairing(&mut pending_bt_pair, &sender, fd);
    if let Some((agent, _)) = authentication.take() {
        let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
    }
    if let Some((agent, _)) = bluetooth_agent.take() {
        let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
    }
    if let Some((agent, _)) = network_agent.take() {
        let _ = tokio::time::timeout(AGENT_STOP_TIMEOUT, agent.stop()).await;
    }
}

fn is_absent_dbus_service_error(error: &kaze_dbus::zbus::Error) -> bool {
    let text = error.to_string();
    text.contains("NameHasNoOwner") || text.contains("ServiceUnknown")
}

async fn spawn_network_watcher(
    network: &NetworkManagerService,
    network_notify: &Arc<tokio::sync::Notify>,
) -> Option<tokio::task::JoinHandle<()>> {
    let stream = network.changes().await.ok()?;
    let notify = Arc::clone(network_notify);
    Some(tokio::spawn(async move {
        let mut stream = std::pin::pin!(stream);
        while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
            notify.notify_one();
        }
    }))
}

async fn spawn_bluetooth_watcher(
    bluetooth: &BluetoothService,
    bluetooth_notify: &Arc<tokio::sync::Notify>,
) -> Option<tokio::task::JoinHandle<()>> {
    let stream = bluetooth.changes().await.ok()?;
    let notify = Arc::clone(bluetooth_notify);
    Some(tokio::spawn(async move {
        let mut stream = std::pin::pin!(stream);
        while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
            notify.notify_one();
        }
    }))
}

async fn start_network_secret_agent(
    system: &SystemBus,
    session: &SessionBus,
) -> Option<(NetworkSecretAgent, tokio_mpsc::Receiver<SecretRequest>)> {
    match NetworkSecretAgent::start_on(system.connection().clone(), session.clone()).await {
        Ok(agent) => Some(agent),
        Err(error) => {
            if !is_absent_dbus_service_error(&error) {
                eprintln!("kaze-shell: NetworkSecretAgent registration failed: {error}");
            }
            None
        }
    }
}

async fn start_bluetooth_agent(
    system: &SystemBus,
) -> Option<(BluetoothAgent, tokio_mpsc::Receiver<PairingEvent>)> {
    match BluetoothAgent::start_on(system.connection().clone(), true).await {
        Ok(agent) => Some(agent),
        Err(error) => {
            if !is_absent_dbus_service_error(&error) {
                eprintln!("kaze-shell: BluetoothAgent registration failed: {error}");
            }
            None
        }
    }
}

fn is_polkit_already_exists_error(error: &kaze_dbus::zbus::Error) -> bool {
    matches!(
        error,
        kaze_dbus::zbus::Error::MethodError(name, _, _)
            if name.as_str().ends_with(".AlreadyExists")
    ) || error
        .to_string()
        .to_ascii_lowercase()
        .contains("already exists")
}

async fn polkit_with_subject(
    system: &SystemBus,
    subject: AgentSubject,
    uid: u32,
) -> Option<(PolkitAgent, tokio_mpsc::Receiver<AuthenticationRequest>)> {
    let try_user_fallback = matches!(subject, AgentSubject::Session(_));
    match PolkitAgent::start_on(system.connection().clone(), subject, "C").await {
        Ok(agent) => Some(agent),
        Err(error) => {
            if try_user_fallback
                && !is_absent_dbus_service_error(&error)
                && !is_polkit_already_exists_error(&error)
            {
                if let Ok(agent) =
                    PolkitAgent::start_on(system.connection().clone(), AgentSubject::User(uid), "C")
                        .await
                {
                    return Some(agent);
                }
            }
            if !is_absent_dbus_service_error(&error) {
                eprintln!("kaze-shell: PolkitAgent registration failed: {error}");
            }
            None
        }
    }
}

async fn polkit(
    system: &SystemBus,
) -> Option<(PolkitAgent, tokio_mpsc::Receiver<AuthenticationRequest>)> {
    let subject = match AgentSubject::current(system.clone()).await {
        Ok(subject) => subject,
        Err(error) => {
            if !is_absent_dbus_service_error(&error) {
                eprintln!("kaze-shell: PolkitAgent subject lookup failed: {error}");
            }
            return None;
        }
    };
    polkit_with_subject(system, subject, unsafe { libc::getuid() }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polkit_successive_prompts_share_an_attempt() {
        let (tx, mut rx) = tokio_mpsc::channel(2);
        let mut conversation = PolkitConversation::new(tx);
        let mut prompts = conversation.begin(42).expect("start");
        let UserResponse::Authenticate {
            events,
            mut answers,
            ..
        } = rx.try_recv().expect("attempt")
        else {
            panic!("cancelled")
        };
        for echo in [false, true] {
            assert!(events
                .try_send(ConversationEvent::Prompt {
                    text: "Challenge".into(),
                    echo
                })
                .is_ok());
            assert!(
                matches!(prompts.try_recv(), Ok(ConversationEvent::Prompt { echo: value, .. }) if value == echo)
            );
            assert!(conversation.answer(42, SecureBuffer::from_bytes(b"answer")));
            assert_eq!(answers.try_recv().expect("response").bytes(), b"answer");
        }
        assert!(rx.try_recv().is_err());
        drop(conversation);
        assert!(answers.is_closed());
    }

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

    #[test]
    fn clearing_network_and_bluetooth_snapshots_resets_stale_state() {
        let mut snap = LiveMediaNetSnapshot {
            wifi_enabled: true,
            network_connected: true,
            network_kind: "wifi".to_owned(),
            network_ssid: "Office".to_owned(),
            network_signal: 80,
            network_vpn: true,
            network_details: "Office 10.0.0.2".to_owned(),
            wifi_device_path: Some("/org/freedesktop/NetworkManager/Devices/1".to_owned()),
            access_points: vec![LiveAccessPoint {
                id: "/ap/1".to_owned(),
                ssid: "Office".to_owned(),
                signal: 80,
                secure: true,
                saved: true,
                enterprise: false,
                connected: true,
                device_path: "/dev/1".to_owned(),
            }],
            vpns: vec![LiveVpn {
                path: "/vpn/1".to_owned(),
                name: "Corp".to_owned(),
                active: true,
            }],
            bluetooth_powered: true,
            bluetooth_discoverable: true,
            bluetooth_scanning: true,
            bluetooth_connected: 2,
            bluetooth_devices: vec![LiveBluetoothDevice {
                path: "/bt/1".to_owned(),
                name: "Headphones".to_owned(),
                glyph: "bt".to_owned(),
                paired: true,
                connected: true,
                trusted: true,
                battery: Some(90),
            }],
            adapter_path: Some("/org/bluez/hci0".to_owned()),
            ..LiveMediaNetSnapshot::default()
        };
        let mut raw_aps = HashMap::new();
        clear_network_snapshot(&mut snap, &mut raw_aps);
        assert!(!snap.wifi_enabled);
        assert!(!snap.network_connected);
        assert_eq!(snap.network_kind, "none");
        assert!(snap.network_ssid.is_empty());
        assert_eq!(snap.network_signal, 0);
        assert!(!snap.network_vpn);
        assert!(snap.wifi_device_path.is_none());
        assert!(snap.access_points.is_empty());
        assert!(snap.vpns.is_empty());

        clear_bluetooth_snapshot(&mut snap);
        assert!(!snap.bluetooth_powered);
        assert!(!snap.bluetooth_discoverable);
        assert!(!snap.bluetooth_scanning);
        assert_eq!(snap.bluetooth_connected, 0);
        assert!(snap.bluetooth_devices.is_empty());
        assert!(snap.adapter_path.is_none());

        snap.media_title = "Track".to_owned();
        snap.media_artist = "Artist".to_owned();
        snap.media_playing = true;
        snap.media_player = "org.mpris.MediaPlayer2.test".to_owned();
        snap.media_players = vec![snap.media_player.clone()];
        snap.media_position_us = 1000;
        snap.media_length_us = 5000;
        clear_media_snapshot(&mut snap);
        assert!(snap.media_title.is_empty());
        assert!(snap.media_artist.is_empty());
        assert!(!snap.media_playing);
        assert!(snap.media_player.is_empty());
        assert!(snap.media_players.is_empty());
        assert_eq!(snap.media_position_us, 0);
        assert_eq!(snap.media_length_us, 0);
    }

    #[tokio::test]
    async fn media_net_recovers_from_system_bus_drop_and_reregisters_bluetooth_agent_once(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::zbus;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Instant;

        async fn spawn_mock_bluez(
            bus_daemon: &RestartablePrivateBus,
            registrations: Arc<AtomicUsize>,
        ) -> Result<(zbus::Connection, tokio::task::JoinHandle<()>), Box<dyn std::error::Error>>
        {
            let conn = bus_daemon.builder()?.name("org.bluez")?.build().await?;
            let task_conn = conn.clone();
            let handle = tokio::spawn(async move {
                let stream = zbus::MessageStream::from(&task_conn);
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
                    match member.as_str() {
                        "RegisterAgent" => {
                            registrations.fetch_add(1, Ordering::SeqCst);
                            let _ = task_conn.reply(&msg.header(), &()).await;
                        }
                        "RequestDefaultAgent" | "UnregisterAgent" => {
                            let _ = task_conn.reply(&msg.header(), &()).await;
                        }
                        "GetManagedObjects" => {
                            let mut adapter_props = kaze_dbus::Properties::new();
                            if let Ok(v) = zbus::zvariant::OwnedValue::try_from(
                                zbus::zvariant::Value::from(true),
                            ) {
                                adapter_props.insert("Powered".to_owned(), v);
                            }
                            if let Ok(v) = zbus::zvariant::OwnedValue::try_from(
                                zbus::zvariant::Value::from(false),
                            ) {
                                adapter_props.insert("Discoverable".to_owned(), v);
                            }
                            if let Ok(v) = zbus::zvariant::OwnedValue::try_from(
                                zbus::zvariant::Value::from(false),
                            ) {
                                adapter_props.insert("Discovering".to_owned(), v);
                            }
                            let mut ifaces: HashMap<String, kaze_dbus::Properties> = HashMap::new();
                            ifaces.insert("org.bluez.Adapter1".to_owned(), adapter_props);
                            let mut objects: HashMap<
                                zbus::zvariant::OwnedObjectPath,
                                HashMap<String, kaze_dbus::Properties>,
                            > = HashMap::new();
                            if let Ok(path) =
                                zbus::zvariant::OwnedObjectPath::try_from("/org/bluez/hci0")
                            {
                                objects.insert(path, ifaces);
                            }
                            let _ = task_conn.reply(&msg.header(), &objects).await;
                        }
                        _ => {}
                    }
                }
            });
            Ok((conn, handle))
        }

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(None, Some(bus_daemon.address()), policy);
        let rt = LiveRuntime::new().map_err(std::io::Error::other)?;
        let mut media_net = LiveMediaNet::new_with_buses_and_runtime(&rt, buses.clone());

        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(buses.system_reconnect_attempts() >= 1);

        bus_daemon.start()?;
        let reg1 = Arc::new(AtomicUsize::new(0));
        let (mock1, mock1_task) = spawn_mock_bluez(&bus_daemon, Arc::clone(&reg1)).await?;

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let _ = media_net.drain_events();
            if media_net.snapshot().bluetooth_powered && reg1.load(Ordering::SeqCst) >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(media_net.snapshot().bluetooth_powered);
        assert_eq!(
            media_net.snapshot().adapter_path.as_deref(),
            Some("/org/bluez/hci0")
        );
        assert_eq!(reg1.load(Ordering::SeqCst), 1);

        mock1_task.abort();
        drop(mock1);
        bus_daemon.stop();

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let _ = media_net.drain_events();
            if !media_net.snapshot().bluetooth_powered
                && media_net.snapshot().adapter_path.is_none()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(!media_net.snapshot().bluetooth_powered);
        assert_eq!(media_net.snapshot().adapter_path, None);

        bus_daemon.start()?;
        let reg2 = Arc::new(AtomicUsize::new(0));
        let (_mock2, mock2_task) = spawn_mock_bluez(&bus_daemon, Arc::clone(&reg2)).await?;

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let _ = media_net.drain_events();
            if media_net.snapshot().bluetooth_powered && reg2.load(Ordering::SeqCst) >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
        let _ = media_net.drain_events();
        assert!(media_net.snapshot().bluetooth_powered);
        assert_eq!(
            media_net.snapshot().adapter_path.as_deref(),
            Some("/org/bluez/hci0")
        );
        assert_eq!(
            reg2.load(Ordering::SeqCst),
            1,
            "expected exactly one BluetoothAgent registration after bus reconnect"
        );
        mock2_task.abort();
        Ok(())
    }

    #[tokio::test]
    async fn media_net_polkit_disable_and_bus_drop_cancel_active_prompt_and_reregister_once(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::zbus;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Mutex;
        use std::time::Instant;

        async fn spawn_mock_polkit_and_logind(
            bus_daemon: &RestartablePrivateBus,
            regs: Arc<AtomicUsize>,
            unregs: Arc<AtomicUsize>,
            agent_sender: Arc<Mutex<Option<String>>>,
        ) -> Result<
            (
                zbus::Connection,
                zbus::Connection,
                tokio::task::JoinHandle<()>,
                tokio::task::JoinHandle<()>,
            ),
            Box<dyn std::error::Error>,
        > {
            let logind_conn = bus_daemon
                .builder()?
                .name("org.freedesktop.login1")?
                .build()
                .await?;
            let logind_task_conn = logind_conn.clone();
            let logind_task = tokio::spawn(async move {
                let stream = zbus::MessageStream::from(&logind_task_conn);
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
                    if member == "GetSessionByPID" {
                        let _ = logind_task_conn
                            .reply_error(
                                &msg.header(),
                                "org.freedesktop.login1.NoSessionForPID",
                                &"PID 535707 does not belong to any known session",
                            )
                            .await;
                    } else if member == "GetUser" {
                        let _ = logind_task_conn
                            .reply_error(
                                &msg.header(),
                                "org.freedesktop.login1.NoSuchUser",
                                &"No user known",
                            )
                            .await;
                    }
                }
            });

            let pk_conn = bus_daemon
                .builder()?
                .name("org.freedesktop.PolicyKit1")?
                .build()
                .await?;
            let pk_task_conn = pk_conn.clone();
            let pk_task = tokio::spawn(async move {
                let stream = zbus::MessageStream::from(&pk_task_conn);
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
                    match member.as_str() {
                        "RegisterAuthenticationAgent" => {
                            if let Some(sender) = msg.header().sender() {
                                if let Ok(mut slot) = agent_sender.lock() {
                                    *slot = Some(sender.as_str().to_owned());
                                }
                            }
                            regs.fetch_add(1, Ordering::SeqCst);
                            let _ = pk_task_conn.reply(&msg.header(), &()).await;
                        }
                        "UnregisterAuthenticationAgent" => {
                            unregs.fetch_add(1, Ordering::SeqCst);
                            let _ = pk_task_conn.reply(&msg.header(), &()).await;
                        }
                        _ => {}
                    }
                }
            });
            Ok((logind_conn, pk_conn, logind_task, pk_task))
        }

        fn spawn_begin_auth(
            pk_conn: zbus::Connection,
            dest: String,
            cookie: &'static str,
        ) -> tokio::task::JoinHandle<zbus::Result<()>> {
            tokio::spawn(async move {
                let proxy = zbus::Proxy::new(
                    &pk_conn,
                    dest.as_str(),
                    "/org/kaze_shell/PolkitAuthenticationAgent",
                    "org.freedesktop.PolicyKit1.AuthenticationAgent",
                )
                .await?;
                let mut props = kaze_dbus::Properties::new();
                let uid_val =
                    zbus::zvariant::OwnedValue::try_from(zbus::zvariant::Value::from(unsafe {
                        libc::geteuid()
                    }))
                    .map_err(|err| zbus::Error::Failure(err.to_string()))?;
                props.insert("uid".to_owned(), uid_val);
                let identities = vec![("unix-user".to_owned(), props)];
                let details: HashMap<String, String> = HashMap::new();
                proxy
                    .call(
                        "BeginAuthentication",
                        &(
                            "org.kaze.test.action",
                            "Authenticate for test",
                            "dialog-password",
                            details,
                            cookie,
                            identities,
                        ),
                    )
                    .await
            })
        }

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        bus_daemon.start()?;
        let regs1 = Arc::new(AtomicUsize::new(0));
        let unregs1 = Arc::new(AtomicUsize::new(0));
        let sender1 = Arc::new(Mutex::new(None));
        let (logind1, pk1, logind1_task, pk1_task) = spawn_mock_polkit_and_logind(
            &bus_daemon,
            Arc::clone(&regs1),
            Arc::clone(&unregs1),
            Arc::clone(&sender1),
        )
        .await?;

        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(None, Some(bus_daemon.address()), policy);
        let rt = LiveRuntime::new().map_err(std::io::Error::other)?;
        let mut media_net = LiveMediaNet::new_with_buses_and_runtime(&rt, buses);

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && regs1.load(Ordering::SeqCst) == 0 {
            let _ = media_net.drain_events();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(regs1.load(Ordering::SeqCst), 1);
        let agent_dest = sender1
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .expect("registered polkit agent unique name");

        let auth_call1 = spawn_begin_auth(pk1.clone(), agent_dest.clone(), "cookie-disable");
        let mut requested_cookie = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && requested_cookie.is_none() {
            for ev in media_net.drain_events() {
                if let LiveMediaNetEvent::PolkitRequested { cookie, .. } = ev {
                    requested_cookie = Some(cookie);
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let cookie1 = requested_cookie.expect("PolkitRequested received");

        media_net.send_command(LiveMediaNetCommand::SetPolkitEnabled(false));
        let mut closed_cookie = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && (closed_cookie.is_none() || unregs1.load(Ordering::SeqCst) == 0)
        {
            for ev in media_net.drain_events() {
                if let LiveMediaNetEvent::PolkitClosed { cookie, authorized } = ev {
                    assert!(!authorized);
                    closed_cookie = Some(cookie);
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(closed_cookie.as_deref(), Some(cookie1.as_str()));
        assert_eq!(unregs1.load(Ordering::SeqCst), 1);
        let call1_res = tokio::time::timeout(Duration::from_secs(2), auth_call1).await??;
        assert!(call1_res.is_err());

        media_net.send_command(LiveMediaNetCommand::SetPolkitEnabled(true));
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && regs1.load(Ordering::SeqCst) < 2 {
            let _ = media_net.drain_events();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(regs1.load(Ordering::SeqCst), 2);

        let auth_call2 = spawn_begin_auth(pk1.clone(), agent_dest, "cookie-bus-drop");
        let mut requested_cookie2 = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && requested_cookie2.is_none() {
            for ev in media_net.drain_events() {
                if let LiveMediaNetEvent::PolkitRequested { cookie, .. } = ev {
                    requested_cookie2 = Some(cookie);
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let cookie2 = requested_cookie2.expect("second PolkitRequested received");

        pk1_task.abort();
        logind1_task.abort();
        auth_call2.abort();
        drop(pk1);
        drop(logind1);
        bus_daemon.stop();

        let mut drop_closed_cookie = None;
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && drop_closed_cookie.is_none() {
            for ev in media_net.drain_events() {
                if let LiveMediaNetEvent::PolkitClosed { cookie, authorized } = ev {
                    assert!(!authorized);
                    drop_closed_cookie = Some(cookie);
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(drop_closed_cookie.as_deref(), Some(cookie2.as_str()));

        bus_daemon.start()?;
        let regs2 = Arc::new(AtomicUsize::new(0));
        let unregs2 = Arc::new(AtomicUsize::new(0));
        let sender2 = Arc::new(Mutex::new(None));
        let (_logind2, _pk2, logind2_task, pk2_task) = spawn_mock_polkit_and_logind(
            &bus_daemon,
            Arc::clone(&regs2),
            Arc::clone(&unregs2),
            Arc::clone(&sender2),
        )
        .await?;

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && regs2.load(Ordering::SeqCst) == 0 {
            let _ = media_net.drain_events();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
        let _ = media_net.drain_events();
        assert_eq!(
            regs2.load(Ordering::SeqCst),
            1,
            "expected exactly one PolkitAgent registration after bus reconnect"
        );

        pk2_task.abort();
        logind2_task.abort();
        Ok(())
    }

    #[tokio::test]
    async fn polkit_session_registration_failure_falls_back_to_user_subject_unless_already_exists(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use kaze_dbus::zbus;
        use std::sync::Mutex;

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        bus_daemon.start()?;
        let client_conn = bus_daemon.builder()?.build().await?;
        let system = SystemBus::from_connection(client_conn);

        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_task = Arc::clone(&seen);
        let reject_mode = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reject_mode_task = Arc::clone(&reject_mode);
        let pk_conn = bus_daemon
            .builder()?
            .name("org.freedesktop.PolicyKit1")?
            .build()
            .await?;
        let pk_task_conn = pk_conn.clone();
        let pk_task = tokio::spawn(async move {
            let stream = zbus::MessageStream::from(&pk_task_conn);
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
                match member.as_str() {
                    "RegisterAuthenticationAgent" => {
                        let subject_kind = msg
                            .body()
                            .deserialize::<((String, kaze_dbus::Properties), String, String)>()
                            .map(|((kind, _), _, _)| kind)
                            .unwrap_or_default();
                        if let Ok(mut guard) = seen_task.lock() {
                            guard.push(subject_kind.clone());
                        }
                        if reject_mode_task.load(std::sync::atomic::Ordering::Acquire) {
                            let _ = pk_task_conn
                                .reply_error(
                                    &msg.header(),
                                    "org.freedesktop.PolicyKit1.Error.AlreadyExists",
                                    &"An authentication agent already exists for the given subject",
                                )
                                .await;
                        } else if subject_kind == "unix-session" {
                            let _ = pk_task_conn
                                .reply_error(
                                    &msg.header(),
                                    "org.freedesktop.PolicyKit1.Error.Failed",
                                    &"No such session",
                                )
                                .await;
                        } else {
                            let _ = pk_task_conn.reply(&msg.header(), &()).await;
                        }
                    }
                    "UnregisterAuthenticationAgent" => {
                        let _ = pk_task_conn.reply(&msg.header(), &()).await;
                    }
                    _ => {}
                }
            }
        });

        let fallback_agent =
            polkit_with_subject(&system, AgentSubject::Session("stale-1".into()), 1000).await;
        assert!(fallback_agent.is_some());
        if let Some((agent, _)) = fallback_agent {
            let _ = agent.stop().await;
        }
        assert_eq!(
            seen.lock().expect("seen lock").as_slice(),
            &["unix-session".to_owned(), "unix-user".to_owned()]
        );

        seen.lock().expect("seen lock").clear();
        reject_mode.store(true, std::sync::atomic::Ordering::Release);
        let no_retry =
            polkit_with_subject(&system, AgentSubject::Session("active-2".into()), 1000).await;
        assert!(no_retry.is_none());
        assert_eq!(
            seen.lock().expect("seen lock").as_slice(),
            &["unix-session".to_owned()]
        );

        pk_task.abort();
        Ok(())
    }

    #[test]
    fn decode_file_art_url_supports_localhost_and_rejects_nul() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let art = dir.path().join("cover art.png");
        std::fs::write(&art, b"png")?;
        let encoded = art.to_string_lossy().replace(' ', "%20");
        assert_eq!(
            decode_file_art_url(&format!("file://localhost{encoded}")).as_deref(),
            art.to_str()
        );
        assert_eq!(decode_file_art_url(&format!("file://{encoded}%00")), None);
        assert_eq!(decode_file_art_url("https://example.com/art.png"), None);
        Ok(())
    }

    #[tokio::test]
    async fn stale_bluetooth_pairing_response_does_not_destroy_active_prompt(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::zbus;
        use std::sync::Mutex;
        use std::time::Instant;

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        bus_daemon.start()?;
        let agent_sender: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let agent_sender_task = Arc::clone(&agent_sender);
        let bluez = bus_daemon.builder()?.name("org.bluez")?.build().await?;
        let bluez_task_conn = bluez.clone();
        let bluez_task = tokio::spawn(async move {
            let stream = zbus::MessageStream::from(&bluez_task_conn);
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
                match member.as_str() {
                    "RegisterAgent" => {
                        if let Some(sender) = msg.header().sender() {
                            if let Ok(mut guard) = agent_sender_task.lock() {
                                *guard = Some(sender.as_str().to_owned());
                            }
                        }
                        let _ = bluez_task_conn.reply(&msg.header(), &()).await;
                    }
                    "RequestDefaultAgent" | "UnregisterAgent" => {
                        let _ = bluez_task_conn.reply(&msg.header(), &()).await;
                    }
                    "GetManagedObjects" => {
                        let objects: HashMap<
                            zbus::zvariant::OwnedObjectPath,
                            HashMap<String, kaze_dbus::Properties>,
                        > = HashMap::new();
                        let _ = bluez_task_conn.reply(&msg.header(), &objects).await;
                    }
                    _ => {}
                }
            }
        });

        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(None, Some(bus_daemon.address()), policy);
        let rt = LiveRuntime::new().map_err(std::io::Error::other)?;
        let mut media_net = LiveMediaNet::new_with_buses_and_runtime(&rt, buses);

        let deadline = Instant::now() + Duration::from_secs(4);
        let dest = loop {
            let _ = media_net.drain_events();
            if let Some(sender) = agent_sender.lock().ok().and_then(|g| g.clone()) {
                break sender;
            }
            assert!(Instant::now() < deadline, "BluetoothAgent did not register");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };

        let bluez_call_conn = bluez.clone();
        let confirm_call = tokio::spawn(async move {
            let proxy = zbus::Proxy::new(
                &bluez_call_conn,
                dest.as_str(),
                "/org/kaze_shell/BluetoothAgent",
                "org.bluez.Agent1",
            )
            .await?;
            let dev =
                zbus::zvariant::ObjectPath::try_from("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF")?;
            proxy
                .call::<_, _, ()>("RequestConfirmation", &(dev, 654321u32))
                .await
        });

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut active_id = None;
        while Instant::now() < deadline && active_id.is_none() {
            for ev in media_net.drain_events() {
                if let LiveMediaNetEvent::BluetoothPairingRequested { id, .. } = ev {
                    active_id = Some(id);
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let active_id = active_id.expect("BluetoothPairingRequested received");

        media_net.send_command(LiveMediaNetCommand::RespondBluetoothPairing {
            id: "btpair:stale".to_owned(),
            accepted: false,
            response: String::new(),
        });
        tokio::time::sleep(Duration::from_millis(60)).await;
        media_net.send_command(LiveMediaNetCommand::RespondBluetoothPairing {
            id: active_id,
            accepted: true,
            response: String::new(),
        });

        let result = tokio::time::timeout(Duration::from_secs(3), confirm_call).await??;
        assert!(
            result.is_ok(),
            "stale pairing ID must not reject active prompt: {result:?}"
        );
        bluez_task.abort();
        Ok(())
    }

    #[tokio::test]
    async fn hung_mpris_does_not_starve_polkit_and_nm_cancel_emits_network_secret_cancelled(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::zbus;
        use std::time::Instant;
        use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        bus_daemon.start()?;

        let hung1 = bus_daemon
            .builder()?
            .name("org.mpris.MediaPlayer2.hung1")?
            .build()
            .await?;
        let hung2 = bus_daemon
            .builder()?
            .name("org.mpris.MediaPlayer2.hung2")?
            .build()
            .await?;
        let good = bus_daemon
            .builder()?
            .name("org.mpris.MediaPlayer2.good")?
            .build()
            .await?;
        let good_conn = good.clone();
        let good_task = tokio::spawn(async move {
            let stream = zbus::MessageStream::from(&good_conn);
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
                if member == "GetAll" {
                    let iface = msg.body().deserialize::<String>().unwrap_or_default();
                    let mut props: HashMap<String, OwnedValue> = HashMap::new();
                    if iface == "org.mpris.MediaPlayer2" {
                        props.insert(
                            "Identity".into(),
                            OwnedValue::try_from(Value::from("GoodPlayer")).expect("identity"),
                        );
                    } else if iface == "org.mpris.MediaPlayer2.Player" {
                        props.insert(
                            "PlaybackStatus".into(),
                            OwnedValue::try_from(Value::from("Playing")).expect("status"),
                        );
                        let meta: HashMap<String, OwnedValue> = HashMap::from([(
                            "xesam:title".to_owned(),
                            OwnedValue::try_from(Value::from("Good Track")).expect("title"),
                        )]);
                        props.insert("Metadata".into(), OwnedValue::from(meta));
                    }
                    let _ = good_conn.reply(&msg.header(), &props).await;
                }
            }
        });

        let logind_conn = bus_daemon
            .builder()?
            .name("org.freedesktop.login1")?
            .build()
            .await?;
        let logind_loop_conn = logind_conn.clone();
        let logind_task = tokio::spawn(async move {
            let stream = zbus::MessageStream::from(&logind_loop_conn);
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
                if member == "GetSessionByPID" {
                    let _ = logind_loop_conn
                        .reply_error(
                            &msg.header(),
                            "org.freedesktop.login1.NoSessionForPID",
                            &"No session",
                        )
                        .await;
                } else if member == "GetUser" {
                    let _ = logind_loop_conn
                        .reply_error(
                            &msg.header(),
                            "org.freedesktop.login1.NoSuchUser",
                            &"No user",
                        )
                        .await;
                }
            }
        });

        let pk_agent_sender: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let pk_sender_task = Arc::clone(&pk_agent_sender);
        let pk_conn = bus_daemon
            .builder()?
            .name("org.freedesktop.PolicyKit1")?
            .build()
            .await?;
        let pk_loop_conn = pk_conn.clone();
        let pk_task = tokio::spawn(async move {
            let stream = zbus::MessageStream::from(&pk_loop_conn);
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
                match member.as_str() {
                    "RegisterAuthenticationAgent" => {
                        if let Some(sender) = msg.header().sender() {
                            if let Ok(mut guard) = pk_sender_task.lock() {
                                *guard = Some(sender.as_str().to_owned());
                            }
                        }
                        let _ = pk_loop_conn.reply(&msg.header(), &()).await;
                    }
                    "UnregisterAuthenticationAgent" => {
                        let _ = pk_loop_conn.reply(&msg.header(), &()).await;
                    }
                    _ => {}
                }
            }
        });

        let nm_agent_sender: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let nm_sender_task = Arc::clone(&nm_agent_sender);
        let nm_conn = bus_daemon
            .builder()?
            .name("org.freedesktop.NetworkManager")?
            .build()
            .await?;
        let nm_loop_conn = nm_conn.clone();
        let nm_task = tokio::spawn(async move {
            let stream = zbus::MessageStream::from(&nm_loop_conn);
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
                match member.as_str() {
                    "RegisterWithCapabilities" => {
                        if let Some(sender) = msg.header().sender() {
                            if let Ok(mut guard) = nm_sender_task.lock() {
                                *guard = Some(sender.as_str().to_owned());
                            }
                        }
                        let _ = nm_loop_conn.reply(&msg.header(), &()).await;
                    }
                    "Unregister" => {
                        let _ = nm_loop_conn.reply(&msg.header(), &()).await;
                    }
                    _ => {
                        let _ = nm_loop_conn
                            .reply_error(
                                &msg.header(),
                                "org.freedesktop.DBus.Error.NotSupported",
                                &"mock",
                            )
                            .await;
                    }
                }
            }
        });

        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(
            Some(bus_daemon.address()),
            Some(bus_daemon.address()),
            policy,
        );
        let rt = LiveRuntime::new().map_err(std::io::Error::other)?;
        let start = Instant::now();
        let mut media_net = LiveMediaNet::new_with_buses_and_runtime(&rt, buses);

        let deadline = Instant::now() + Duration::from_secs(4);
        let (pk_dest, nm_dest) = loop {
            let _ = media_net.drain_events();
            let pk = pk_agent_sender.lock().ok().and_then(|g| g.clone());
            let nm = nm_agent_sender.lock().ok().and_then(|g| g.clone());
            if let (Some(pk), Some(nm)) = (pk, nm) {
                break (pk, nm);
            }
            assert!(
                Instant::now() < deadline,
                "PolkitAgent and NetworkSecretAgent did not register while MPRIS hung"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        };

        let pk_call_conn = pk_conn.clone();
        let pk_dest_clone = pk_dest.clone();
        let pk_auth_start = Instant::now();
        let pk_call = tokio::spawn(async move {
            let proxy = zbus::Proxy::new(
                &pk_call_conn,
                pk_dest_clone,
                "/org/kaze_shell/PolkitAuthenticationAgent",
                "org.freedesktop.PolicyKit1.AuthenticationAgent",
            )
            .await?;
            let ids = vec![(
                "unix-user".to_owned(),
                HashMap::from([("uid".to_owned(), OwnedValue::from(1000u32))]),
            )];
            proxy
                .call::<_, _, ()>(
                    "BeginAuthentication",
                    &(
                        "org.example.hungmpris",
                        "Prompt during hung MPRIS",
                        "dialog-password",
                        HashMap::<String, String>::new(),
                        "pk-cookie",
                        ids,
                    ),
                )
                .await
        });

        let mut saw_polkit = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while !saw_polkit && Instant::now() < deadline {
            for ev in media_net.drain_events() {
                if matches!(ev, LiveMediaNetEvent::PolkitRequested { .. }) {
                    assert!(
                        pk_auth_start.elapsed() < Duration::from_secs(1),
                        "Polkit prompt starved by hung MPRIS: {:?}",
                        pk_auth_start.elapsed()
                    );
                    saw_polkit = true;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw_polkit, "PolkitRequested not received");

        let pk_cancel_proxy = zbus::Proxy::new(
            &pk_conn,
            pk_dest,
            "/org/kaze_shell/PolkitAuthenticationAgent",
            "org.freedesktop.PolicyKit1.AuthenticationAgent",
        )
        .await?;
        pk_cancel_proxy
            .call::<_, _, ()>("CancelAuthentication", &("pk-cookie",))
            .await?;
        let _ = tokio::time::timeout(Duration::from_secs(2), pk_call).await?;

        let nm_call_conn = nm_conn.clone();
        let nm_dest_clone = nm_dest.clone();
        let nm_path = OwnedObjectPath::try_from("/org/freedesktop/NetworkManager/Settings/9")?;
        let nm_path_call = nm_path.clone();
        let nm_call = tokio::spawn(async move {
            let proxy = zbus::Proxy::new(
                &nm_call_conn,
                nm_dest_clone,
                "/org/freedesktop/NetworkManager/SecretAgent",
                "org.freedesktop.NetworkManager.SecretAgent",
            )
            .await?;
            let settings: kaze_dbus::network::Settings = HashMap::from([(
                "connection".into(),
                HashMap::from([
                    ("uuid".into(), OwnedValue::try_from(Value::from("u-9"))?),
                    ("id".into(), OwnedValue::try_from(Value::from("CafeWiFi"))?),
                ]),
            )]);
            proxy
                .call::<_, _, kaze_dbus::network::Settings>(
                    "GetSecrets",
                    &(
                        settings,
                        nm_path_call,
                        "802-11-wireless-security",
                        Vec::<String>::new(),
                        1u32,
                    ),
                )
                .await
        });

        let mut saw_net_req = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while !saw_net_req && Instant::now() < deadline {
            for ev in media_net.drain_events() {
                if matches!(ev, LiveMediaNetEvent::NetworkSecretRequested { .. }) {
                    saw_net_req = true;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(saw_net_req, "NetworkSecretRequested not received");

        let nm_cancel_proxy = zbus::Proxy::new(
            &nm_conn,
            nm_dest,
            "/org/freedesktop/NetworkManager/SecretAgent",
            "org.freedesktop.NetworkManager.SecretAgent",
        )
        .await?;
        nm_cancel_proxy
            .call::<_, _, ()>("CancelGetSecrets", &(nm_path, "802-11-wireless-security"))
            .await?;

        let mut saw_net_cancel = false;
        let mut saw_good_track = false;
        let deadline = Instant::now() + Duration::from_secs(4);
        while (!saw_net_cancel || !saw_good_track) && Instant::now() < deadline {
            for ev in media_net.drain_events() {
                match ev {
                    LiveMediaNetEvent::NetworkSecretCancelled => {
                        saw_net_cancel = true;
                    }
                    LiveMediaNetEvent::Snapshot(snap) if snap.media_title == "Good Track" => {
                        assert!(
                            start.elapsed() < Duration::from_millis(3800),
                            "MPRIS refresh took too long: {:?}",
                            start.elapsed()
                        );
                        saw_good_track = true;
                    }
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            saw_net_cancel,
            "CancelGetSecrets must emit NetworkSecretCancelled"
        );
        assert!(
            saw_good_track,
            "healthy MPRIS player snapshot must succeed concurrently alongside hung players"
        );
        let _ = tokio::time::timeout(Duration::from_secs(2), nm_call).await?;

        good_task.abort();
        logind_task.abort();
        pk_task.abort();
        nm_task.abort();
        drop(logind_conn);
        drop(hung1);
        drop(hung2);
        drop(good);
        Ok(())
    }
}
