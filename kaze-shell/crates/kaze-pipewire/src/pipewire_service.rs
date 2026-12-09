use crate::audio_media_class::{
    is_tracked_node_class, normalize_audio_media_class, PLAYBACK, SINK, SOURCE,
};
use crate::audio_route_selection::{
    active_audio_device_route, audio_node_route_available, Availability, Direction, Route,
};
use crate::direct_camera::CameraWatch;
use crate::pipewire_context::{Context, Event, Props, RawRoute, Volume};
use crate::pipewire_error::{classify_error, ErrorDisposition, PipeWireError};
use crate::pipewire_poll_source::{Backoff, PipeWirePollSource, PollFd, PollPlan};
use crate::pipewire_spectrum_poll_source::SpectrumPollSource;
use crate::privacy_capture_classification::{
    classify_capture, is_privacy_audio_capture_consumer, AudioConsumer, CaptureKind,
};
use crate::privacy_filter::{PrivacyFilter, RegexError};
use crate::sound_player::SoundPlayer;
use crate::wireplumber_mixer::{MixerValue, WirePlumberMixer};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::rc::Rc;
use std::time::{Duration, Instant};

const VOLUME_LIMIT: f32 = 1.5;
const VOLUME_EPSILON: f32 = 0.0001;
const WRITE_GUARD: Duration = Duration::from_millis(400);
const WRITE_EPSILON: f32 = 0.02;
const HOLD_WINDOW: Duration = Duration::from_millis(800);
const HOLD_INTERVAL: Duration = Duration::from_millis(50);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

pub fn cubic_to_display(cubic: f32) -> f32 {
    cubic.max(0.).cbrt()
}
pub fn display_to_cubic(display: f32) -> f32 {
    let gain = display.max(0.);
    gain * gain * gain
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioNode {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub media_class: String,
    pub application_name: String,
    pub application_id: String,
    pub application_binary: String,
    pub stream_title: String,
    pub icon_name: String,
    pub channel_count: u32,
    pub volume: f32,
    pub muted: bool,
    pub available: bool,
    pub is_default: bool,
    pub route_pinned: bool,
    pub route_sink_id: Option<u32>,
}

impl AudioNode {
    pub fn label(&self) -> &str {
        if self.description.is_empty() {
            &self.name
        } else {
            &self.description
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioState {
    pub connected: bool,
    pub sinks: Vec<AudioNode>,
    pub sources: Vec<AudioNode>,
    pub program_outputs: Vec<AudioNode>,
    pub default_sink: Option<u32>,
    pub default_source: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PrivacyCapture {
    pub kind: CaptureKind,
    pub app_name: String,
    pub node_id: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrivacyState {
    pub captures: Vec<PrivacyCapture>,
}

impl PrivacyState {
    pub fn active(&self, kind: CaptureKind) -> bool {
        self.captures.iter().any(|capture| capture.kind == kind)
    }
}

fn get<'a>(props: &'a Props, key: &str) -> &'a str {
    props.get(key).map_or("", String::as_str)
}
fn truthy(value: &str) -> bool {
    matches!(value, "1" | "true")
}
fn first<'a>(values: &[&'a str]) -> &'a str {
    values
        .iter()
        .copied()
        .find(|value| !value.is_empty())
        .unwrap_or("")
}

fn route_from_raw(raw: RawRoute) -> Route {
    Route {
        index: raw.index,
        device: raw.device,
        direction: if raw.direction == 0 {
            Direction::Input
        } else {
            Direction::Output
        },
        availability: match raw.available {
            1 => Availability::No,
            2 => Availability::Yes,
            _ => Availability::Unknown,
        },
        priority: raw.priority,
        muted: raw.volume.present & 2 != 0 && raw.volume.mute != 0,
    }
}

#[derive(Default)]
struct Routes {
    active: Vec<Route>,
}

impl Routes {
    fn update(&mut self, route: Option<RawRoute>) {
        let Some(route) = route.map(route_from_raw) else {
            self.active.clear();
            return;
        };
        if let Some(old) = self.active.iter_mut().find(|r| {
            r.index == route.index && r.device == route.device && r.direction == route.direction
        }) {
            *old = route;
        } else {
            self.active.push(route);
        }
    }
}

fn volume_properties(props: &Props) -> (Option<f32>, Option<bool>) {
    let volume = ["channelmix.volume", "volume"].into_iter().find_map(|key| {
        get(props, key)
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0., VOLUME_LIMIT))
    });
    let mute = ["channelmix.mute", "mute"]
        .into_iter()
        .find_map(|key| match get(props, key) {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        });
    (volume, mute)
}

struct Node {
    props: Props,
    observed: bool,
    routes: Routes,
    channels: u32,
    volume: f32,
    soft_muted: bool,
    monitor_muted: bool,
    mixer: Option<MixerValue>,
    written: Option<(Instant, f32)>,
}

impl Node {
    fn new(props: Props, now: Instant) -> Self {
        let volume = volume_properties(&props);
        let channels = get(&props, "audio.channels")
            .parse::<u32>()
            .ok()
            .filter(|c| (1..=64).contains(c))
            .unwrap_or(2);
        let mut node = Self {
            props,
            observed: false,
            routes: Routes::default(),
            channels,
            volume: 1.,
            soft_muted: false,
            monitor_muted: false,
            mixer: None,
            written: None,
        };
        node.apply_property_volume(volume, now);
        node
    }

    fn apply_property_volume(&mut self, (volume, mute): (Option<f32>, Option<bool>), now: Instant) {
        if self.device() {
            return;
        }
        if let Some(gain) = volume {
            self.update_gain(gain, now);
        }
        if let Some(muted) = mute {
            self.soft_muted = muted;
        }
    }

    fn update_gain(&mut self, candidate: f32, now: Instant) {
        let stale = self.written.is_some_and(|(until, volume)| {
            now < until && (volume - candidate).abs() > WRITE_EPSILON
        });
        if !stale {
            self.written = None;
            if (self.volume - candidate).abs() >= VOLUME_EPSILON {
                self.volume = candidate;
            }
        }
    }

    fn get(&self, key: &str) -> &str {
        get(&self.props, key)
    }
    fn name(&self) -> &str {
        self.get("node.name")
    }
    fn class(&self) -> &str {
        normalize_audio_media_class(self.get("media.class"))
    }
    fn device(&self) -> bool {
        matches!(self.class(), SINK | SOURCE)
    }
    fn serial(&self) -> Option<u64> {
        self.get("object.serial")
            .parse::<u64>()
            .ok()
            .filter(|serial| *serial != 0)
    }
    fn direction(&self) -> Direction {
        if self.class() == SOURCE {
            Direction::Input
        } else {
            Direction::Output
        }
    }
    fn profile(&self) -> Option<i32> {
        first(&[
            self.get("card.profile.device"),
            self.get("device.profile.device"),
        ])
        .parse()
        .ok()
    }
    fn target(&self) -> &str {
        first(&[self.get("target.object"), self.get("node.target")])
    }
    fn app_client(&self) -> Option<u32> {
        self.get("client.id").parse().ok()
    }

    fn consumer(&self) -> AudioConsumer<'_> {
        AudioConsumer {
            media_class: self.class(),
            link_group: self.get("node.link-group"),
            passive: truthy(self.get("node.passive")),
            capture_sink: truthy(self.get("stream.capture.sink")),
        }
    }

    fn gain(&self) -> f32 {
        self.mixer.map_or(self.volume, |value| value.volume)
    }

    fn update_props(&mut self, props: Volume, now: Instant) {
        if props.channels > 0 {
            self.channels = props.channels.min(64);
        }
        if props.present & 1 != 0 && props.gain.is_finite() {
            let candidate = cubic_to_display(props.gain).min(VOLUME_LIMIT);
            let stale = self.written.is_some_and(|(until, volume)| {
                now < until && (volume - candidate).abs() > WRITE_EPSILON
            });
            if !stale {
                self.written = None;
                if (self.volume - candidate).abs() >= VOLUME_EPSILON {
                    self.volume = candidate;
                }
            }
        }
        if props.present & 2 != 0 {
            self.soft_muted = props.mute != 0;
        }
        if props.present & 4 != 0 {
            self.monitor_muted = props.monitor != 0;
        }
    }
}

fn default_name(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    match serde_json::from_str::<serde_json::Value>(value) {
        Ok(serde_json::Value::Object(entries)) => entries
            .get("name")
            .and_then(|entry| entry.as_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
        Ok(serde_json::Value::String(name)) => (!name.is_empty()).then_some(name),
        _ if !value.starts_with(['{', '[']) => Some(value.to_owned()),
        _ => None,
    }
}

#[derive(Default)]
struct Graph {
    nodes: BTreeMap<u32, Node>,
    clients: BTreeMap<u32, Props>,
    devices: BTreeMap<u32, Routes>,
    links: BTreeMap<u32, (u32, u32)>,
    metadata: Option<u32>,
    targets: BTreeMap<u32, String>,
    sink_name: Option<String>,
    source_name: Option<String>,
}

impl Graph {
    fn event(&mut self, event: Event, now: Instant) {
        match event {
            Event::Global(id, kind, props) => match kind.as_str() {
                "Node" => {
                    self.nodes.insert(id, Node::new(props, now));
                }
                "Client" => {
                    self.clients.insert(id, props);
                }
                "Device" => {
                    self.devices.insert(id, Routes::default());
                }
                "Metadata" => self.metadata = Some(id),
                "Link" => {
                    if let (Ok(out), Ok(input)) = (
                        get(&props, "link.output.node").parse(),
                        get(&props, "link.input.node").parse(),
                    ) {
                        self.links.insert(id, (out, input));
                    }
                }
                _ => {}
            },
            Event::Remove(id) => {
                self.nodes.remove(&id);
                self.clients.remove(&id);
                self.devices.remove(&id);
                self.links.remove(&id);
                self.targets.remove(&id);
                if self.metadata == Some(id) {
                    self.metadata = None;
                    self.targets.clear();
                    self.sink_name = None;
                    self.source_name = None;
                }
            }
            Event::Info(id, props) => {
                if let Some(node) = self.nodes.get_mut(&id) {
                    let volume = volume_properties(&props);
                    node.props.extend(props);
                    node.observed = true;
                    node.apply_property_volume(volume, now);
                    if let Ok(channels @ 1..=64) = node.get("audio.channels").parse::<u32>() {
                        node.channels = channels;
                    }
                } else if let Some(client) = self.clients.get_mut(&id) {
                    client.extend(props);
                }
            }
            Event::Volume(id, volume) => {
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.update_props(volume, now);
                }
            }
            Event::Route(id, device, _current, route) => {
                if device {
                    if let Some(routes) = self.devices.get_mut(&id) {
                        routes.update(route);
                    }
                } else if let Some(node) = self.nodes.get_mut(&id) {
                    if !node.device() {
                        if let Some(route) = route.filter(|route| route.available != 1) {
                            node.update_props(
                                Volume {
                                    present: route.volume.present & 1,
                                    ..route.volume
                                },
                                now,
                            );
                        }
                    }
                    node.routes.update(route);
                }
            }
            Event::Metadata(subject, key, value) => match key.as_deref() {
                Some("default.audio.sink") if subject == 0 => {
                    self.sink_name = value.as_deref().and_then(default_name)
                }
                Some("default.audio.source") if subject == 0 => {
                    self.source_name = value.as_deref().and_then(default_name)
                }
                Some("target.object") => match value.filter(|v| !v.is_empty()) {
                    Some(value) => {
                        self.targets.insert(subject, value);
                    }
                    None => {
                        self.targets.remove(&subject);
                    }
                },
                None if subject == 0 => {
                    self.targets.clear();
                    self.sink_name = None;
                    self.source_name = None;
                }
                None => {
                    self.targets.remove(&subject);
                }
                _ => {}
            },
            Event::Ready | Event::Error(_, _, _) => {}
        }
    }

    fn target_sink(&self, target: &str) -> Option<u32> {
        let serial = target.parse::<u64>().ok().filter(|serial| *serial != 0);
        self.nodes.iter().find_map(|(&id, node)| {
            (node.class() == SINK
                && serial.map_or_else(
                    || node.name() == target,
                    |serial| node.serial() == Some(serial),
                ))
            .then_some(id)
        })
    }

    fn identity(&self, node: &Node) -> Identity {
        let client = node.app_client().and_then(|id| self.clients.get(&id));
        let client = |key: &str| client.map_or("", |p| get(p, key));
        let own_name = node.get("application.name");
        let app_name = if matches!(own_name, "" | "audio-src" | "audio-sink" | "audio-source") {
            first(&[client("application.name"), client("client.name"), own_name])
        } else {
            own_name
        };
        let inherited = |key: &str| {
            let own = node.get(key);
            if matches!(own, "" | "audio-src") {
                first(&[client(key), own])
            } else {
                own
            }
        };
        let app_id = inherited("application.id");
        let app_id = app_id.strip_suffix(".desktop").unwrap_or(app_id);
        let mut identity = Identity {
            app_name: app_name.to_owned(),
            app_id: app_id.to_owned(),
            binary: inherited("application.process.binary").to_owned(),
            title: first(&[node.get("media.title"), node.get("media.name")]).to_owned(),
            icon: first(&[
                node.get("application.icon-name"),
                node.get("media.icon-name"),
                client("application.icon-name"),
            ])
            .to_owned(),
        };
        if node.class() == PLAYBACK && node.name().starts_with("qemu-system-") {
            identity.app_name = first(&[node.target(), "QEMU"]).to_owned();
            let mut suffix = String::new();
            for ch in identity.app_name.bytes() {
                if ch.is_ascii_alphanumeric() {
                    suffix.push(ch.to_ascii_lowercase().into());
                } else if !suffix.ends_with('-') {
                    suffix.push('-');
                }
            }
            identity.app_id = format!(
                "org.qemu.vm.{}",
                first(&[suffix.trim_end_matches('-'), "qemu"])
            );
        }
        identity
    }

    fn program(&self, node: &Node, identity: &Identity) -> bool {
        let filter = node.consumer();
        node.class() == PLAYBACK
            && node.observed
            && filter.link_group.is_empty()
            && !filter.passive
            && (node.target().is_empty()
                || !first(&[&identity.app_name, &identity.app_id, &identity.binary]).is_empty())
    }

    fn device_routes(&self, node: &Node) -> Option<&Routes> {
        self.devices.get(&node.get("device.id").parse().ok()?)
    }

    fn mute(&self, node: &Node) -> bool {
        if !node.device() {
            return node.soft_muted;
        }
        let direction = node.direction();
        let node_route = active_audio_device_route(&node.routes.active, direction, None);
        let device_route = self.device_routes(node).and_then(|routes| {
            active_audio_device_route(&routes.active, direction, node.profile())
        });
        node.mixer.map_or(node.soft_muted, |mixer| mixer.muted)
            || node_route.is_some_and(|route| route.muted)
            || device_route.is_some_and(|route| route.muted)
            || (node.class() == SOURCE && node_route.is_none() && node.monitor_muted)
    }

    fn state(&self, connected: bool) -> AudioState {
        let mut state = AudioState {
            connected,
            ..AudioState::default()
        };
        for (&id, node) in &self.nodes {
            if !is_tracked_node_class(node.class()) {
                continue;
            }
            let identity = self.identity(node);
            let class = node.class();
            let is_default = match class {
                SINK => self.sink_name.as_deref(),
                SOURCE => self.source_name.as_deref(),
                _ => None,
            } == Some(node.name());
            let target = self.targets.get(&id).filter(|s| s.as_str() != "-1");
            let available = !node.device()
                || audio_node_route_available(
                    &node.routes.active,
                    self.device_routes(node)
                        .map_or(&[], |routes| routes.active.as_slice()),
                    node.direction(),
                    node.profile(),
                );
            let placement = match class {
                SINK => {
                    if is_default {
                        state.default_sink = Some(id);
                    }
                    &mut state.sinks
                }
                SOURCE => {
                    if is_default {
                        state.default_source = Some(id);
                    }
                    &mut state.sources
                }
                _ if self.program(node, &identity) => &mut state.program_outputs,
                _ => continue,
            };
            placement.push(AudioNode {
                id,
                name: node.name().to_owned(),
                description: node.get("node.description").to_owned(),
                media_class: class.to_owned(),
                application_name: identity.app_name,
                application_id: identity.app_id,
                application_binary: identity.binary,
                stream_title: identity.title,
                icon_name: identity.icon,
                channel_count: node.channels,
                volume: node.gain(),
                muted: self.mute(node),
                available,
                is_default,
                route_pinned: target.is_some(),
                route_sink_id: target.and_then(|target| self.target_sink(target)),
            });
        }
        state
    }

    fn privacy(&self, cameras: &BTreeSet<String>, filters: &[PrivacyFilter; 3]) -> PrivacyState {
        let mut captures: BTreeMap<(CaptureKind, String), u32> = BTreeMap::new();
        let mut add = |kind: CaptureKind, id: u32, node: &Node| {
            let identity = self.identity(node);
            let name = first(&[
                &identity.app_name,
                &identity.title,
                node.get("node.description"),
                node.name(),
            ]);
            if name.is_empty() {
                return;
            }
            captures
                .entry((kind, name.to_owned()))
                .and_modify(|current| *current = (*current).min(id))
                .or_insert(id);
        };
        for &(output, input) in self.links.values() {
            let source = self.nodes.get(&output);
            let dest = self.nodes.get(&input);
            for (id, node) in [(output, source), (input, dest)] {
                if let Some(node) =
                    node.filter(|node| is_privacy_audio_capture_consumer(&node.consumer()))
                {
                    add(CaptureKind::Microphone, id, node);
                }
            }
            if let (Some(source), Some(dest)) = (source, dest) {
                let title = first(&[source.get("media.title"), source.get("media.name")]);
                if let Some(kind) = classify_capture(
                    source.class(),
                    source.name(),
                    source.get("media.name"),
                    title,
                    &dest.consumer(),
                ) {
                    add(kind, input, dest);
                }
            }
        }
        for app in cameras {
            let already_reported = captures.iter().any(|((kind, name), id)| {
                *kind == CaptureKind::Camera
                    && (same_camera_app(name, app)
                        || self.nodes.get(id).is_some_and(|node| {
                            let identity = self.identity(node);
                            same_camera_app(&identity.app_name, app)
                                || same_camera_app(&identity.binary, app)
                        }))
            });
            if !already_reported {
                captures.insert((CaptureKind::Camera, app.clone()), 0);
            }
        }
        PrivacyState {
            captures: captures
                .into_iter()
                .filter_map(|((kind, app_name), node_id)| {
                    (!filters[kind as usize].matches(&app_name)).then_some(PrivacyCapture {
                        kind,
                        app_name,
                        node_id,
                    })
                })
                .collect(),
        }
    }
}

fn same_camera_app(a: &str, b: &str) -> bool {
    let path_tail = |value: &str| value.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let (a, b) = (path_tail(a), path_tail(b));
    !a.is_empty()
        && !b.is_empty()
        && (a == b || (a.len() == 15 && b.starts_with(&a)) || (b.len() == 15 && a.starts_with(&b)))
}

struct Identity {
    app_name: String,
    app_id: String,
    binary: String,
    title: String,
    icon: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VolumePreview {
    pub id: u32,
    pub input: bool,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjustment {
    Raise,
    Lower,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AudioCommand {
    Set {
        input: bool,
        volume: f32,
    },
    Adjust {
        input: bool,
        direction: Adjustment,
        step: f32,
    },
    ToggleMute {
        input: bool,
    },
}

fn parse_amount(value: &str, max: f32) -> Result<f32, PipeWireError> {
    let (number, percent) = value
        .strip_suffix('%')
        .map_or((value, false), |value| (value, true));
    let amount = number
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.)
        .ok_or(PipeWireError::Argument)?;
    if !percent && number.contains('.') && amount <= 1. {
        Ok(amount)
    } else if amount <= max * 100. {
        Ok(amount / 100.)
    } else {
        Err(PipeWireError::Argument)
    }
}

impl AudioCommand {
    pub fn parse(command: &str, args: &str, max: f32) -> Option<Result<Self, PipeWireError>> {
        let input = command.starts_with("mic-");
        let mut args = args.split_whitespace();
        let value = args.next();
        let extra = args.next().is_some();
        let max = if max.is_finite() {
            max.clamp(0., VOLUME_LIMIT)
        } else {
            VOLUME_LIMIT
        };
        match command {
            "volume-set" | "mic-volume-set" => Some(
                value
                    .filter(|_| !extra)
                    .ok_or(PipeWireError::Argument)
                    .and_then(|value| parse_amount(value, max))
                    .map(|volume| Self::Set { input, volume }),
            ),
            "volume-up" | "mic-volume-up" | "volume-down" | "mic-volume-down" => {
                let direction = if command.ends_with("-up") {
                    Adjustment::Raise
                } else {
                    Adjustment::Lower
                };
                Some(if extra {
                    Err(PipeWireError::Argument)
                } else {
                    value
                        .map_or(Ok(0.05), |value| parse_amount(value, max))
                        .map(|step| Self::Adjust {
                            input,
                            direction,
                            step,
                        })
                })
            }
            "volume-mute" | "mic-mute" => Some(Ok(Self::ToggleMute { input })),
            _ => None,
        }
    }
}

struct Relative {
    id: u32,
    direction: Adjustment,
    time: Instant,
    target: f32,
}

#[derive(Default)]
pub struct ServiceDispatch {
    pub changed: bool,
    pub spectrum_changed: Vec<u64>,
    pub errors: Vec<PipeWireError>,
}

#[derive(Default)]
pub struct PipeWireService {
    context: Option<Rc<Context>>,
    mixer: WirePlumberMixer,
    spectrum: SpectrumPollSource,
    sound: SoundPlayer,
    retry: Backoff,
    connect_deadline: Option<Instant>,
    connected: bool,
    graph: Graph,
    audio: AudioState,
    privacy: PrivacyState,
    filters: [PrivacyFilter; 3],
    cameras: BTreeSet<String>,
    camera_watch: Option<CameraWatch>,
    started_camera_watch: bool,
    serial: u64,
    relative: Option<Relative>,
    prepare_errors: Vec<PipeWireError>,
    changed: bool,
}

impl PipeWireService {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn state(&self) -> &AudioState {
        &self.audio
    }
    pub fn privacy_state(&self) -> &PrivacyState {
        &self.privacy
    }
    pub fn change_serial(&self) -> u64 {
        self.serial
    }
    pub fn sound(&mut self) -> &mut SoundPlayer {
        &mut self.sound
    }
    pub fn spectrum(&mut self) -> &mut SpectrumPollSource {
        &mut self.spectrum
    }

    pub fn set_privacy_filter(
        &mut self,
        kind: CaptureKind,
        pattern: &str,
    ) -> Result<(), RegexError> {
        let result = self.filters[kind as usize].update(pattern);
        self.rebuild();
        result
    }

    pub fn set_direct_camera_apps(&mut self, apps: impl IntoIterator<Item = String>) {
        self.cameras = apps.into_iter().filter(|app| !app.is_empty()).collect();
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let audio = self.graph.state(self.connected);
        let privacy = self.graph.privacy(&self.cameras, &self.filters);
        if audio != self.audio || privacy != self.privacy {
            self.audio = audio;
            self.privacy = privacy;
            self.serial = self.serial.wrapping_add(1);
            self.changed = true;
        }
    }

    pub fn play_sound(
        &mut self,
        owner: Option<u64>,
        name: &str,
        now: Instant,
    ) -> Result<bool, PipeWireError> {
        self.sound.play(
            self.context.as_ref().filter(|_| self.connected),
            owner,
            name,
            now,
        )
    }

    fn connect(&mut self, now: Instant) {
        if self.context.is_some() || !self.retry.due(now) {
            return;
        }
        match Context::connect() {
            Ok(context) => {
                self.context = Some(context);
                self.retry.deadline = None;
                self.connect_deadline = Some(now + CONNECT_TIMEOUT);
            }
            Err(error) => {
                self.prepare_errors.push(error);
                self.retry.schedule(now);
            }
        }
    }

    fn disconnect(&mut self, now: Instant) {
        self.context = None;
        self.spectrum.disconnect();
        self.sound.disconnect();
        self.connect_deadline = None;
        self.connected = false;
        self.graph = Graph::default();
        self.mixer.clear_queued();
        self.relative = None;
        self.retry.schedule(now);
        self.rebuild();
    }

    fn default_id(&self, input: bool) -> Result<u32, PipeWireError> {
        (if input {
            self.audio.default_source
        } else {
            self.audio.default_sink
        })
        .ok_or(PipeWireError::NotReady)
    }

    fn control_node(&self, id: u32) -> Result<&Node, PipeWireError> {
        self.graph
            .nodes
            .get(&id)
            .filter(|node| node.device() || self.graph.program(node, &self.graph.identity(node)))
            .ok_or(PipeWireError::Node(id))
    }

    pub fn set_default(&mut self, input: bool, id: u32) -> Result<(), PipeWireError> {
        let node = self
            .graph
            .nodes
            .get(&id)
            .filter(|node| node.class() == if input { SOURCE } else { SINK })
            .ok_or(PipeWireError::Node(id))?;
        self.mixer.set_default(input, node.name())
    }

    pub fn set_default_volume(
        &mut self,
        input: bool,
        volume: f32,
        now: Instant,
    ) -> Result<VolumePreview, PipeWireError> {
        self.set_volume(self.default_id(input)?, volume, now)
    }

    pub fn toggle_default_mute(&mut self, input: bool) -> Result<VolumePreview, PipeWireError> {
        let id = self.default_id(input)?;
        let node = self.control_node(id)?;
        self.set_muted(id, !self.graph.mute(node))
    }

    pub fn execute(
        &mut self,
        command: AudioCommand,
        max: f32,
        now: Instant,
    ) -> Result<VolumePreview, PipeWireError> {
        if !max.is_finite() || max <= 0. {
            return Err(PipeWireError::Argument);
        }
        match command {
            AudioCommand::Set { input, volume } => {
                if !volume.is_finite() {
                    return Err(PipeWireError::Argument);
                }
                self.set_default_volume(input, volume.min(max), now)
            }
            AudioCommand::Adjust {
                input,
                direction,
                step,
            } => self.adjust_default(input, direction, step, max, now),
            AudioCommand::ToggleMute { input } => self.toggle_default_mute(input),
        }
    }

    pub fn adjust_default(
        &mut self,
        input: bool,
        direction: Adjustment,
        step: f32,
        max: f32,
        now: Instant,
    ) -> Result<VolumePreview, PipeWireError> {
        if !step.is_finite() || !max.is_finite() || step < 0. || max <= 0. {
            return Err(PipeWireError::Argument);
        }
        let id = self.default_id(input)?;
        let node = self.control_node(id)?;
        let held = self.relative.as_ref().filter(|gesture| {
            gesture.id == id
                && gesture.direction == direction
                && now.saturating_duration_since(gesture.time) <= HOLD_WINDOW
        });
        if let Some(gesture) =
            held.filter(|gesture| now.saturating_duration_since(gesture.time) < HOLD_INTERVAL)
        {
            return Ok(VolumePreview {
                id,
                input,
                volume: gesture.target,
                muted: self.graph.mute(node),
            });
        }
        let delta = if direction == Adjustment::Raise {
            step
        } else {
            -step
        };
        let volume = (held.map_or(node.gain(), |gesture| gesture.target) + delta)
            .clamp(0., max.min(VOLUME_LIMIT));
        let result = self.set_volume(id, volume, now)?;
        self.relative = Some(Relative {
            id,
            direction,
            time: now,
            target: volume,
        });
        Ok(result)
    }

    pub fn set_volume(
        &mut self,
        id: u32,
        volume: f32,
        now: Instant,
    ) -> Result<VolumePreview, PipeWireError> {
        if !volume.is_finite() {
            return Err(PipeWireError::Argument);
        }
        let volume = volume.clamp(0., VOLUME_LIMIT) + 0.;
        let node = self.control_node(id)?;
        let (device, channels) = (node.device(), node.channels);
        if device {
            self.mixer.set_volume(id, volume)?;
        } else {
            let context = self.context.as_ref().ok_or(PipeWireError::NotReady)?;
            context.set_props(
                id,
                channels,
                Volume {
                    present: 1,
                    gain: display_to_cubic(volume),
                    ..Volume::default()
                },
            )?;
        }
        if let Some(node) = self.graph.nodes.get_mut(&id) {
            node.volume = volume;
            if let Some(mixer) = &mut node.mixer {
                mixer.volume = volume;
            }
            if !device {
                node.written = Some((now + WRITE_GUARD, volume));
            }
        }
        self.rebuild();
        self.preview(id)
    }

    pub fn set_muted(&mut self, id: u32, muted: bool) -> Result<VolumePreview, PipeWireError> {
        let node = self.control_node(id)?;
        let device = node.device();
        let monitor = node.class() == SOURCE
            && active_audio_device_route(&node.routes.active, Direction::Input, None).is_none();
        let channels = node.channels;
        if device {
            self.mixer.set_muted(id, muted)?;
        }
        if !device || monitor {
            let context = self.context.as_ref().ok_or(PipeWireError::NotReady)?;
            context.set_props(
                id,
                channels,
                Volume {
                    present: if monitor { 4 } else { 2 },
                    mute: u32::from(muted),
                    monitor: u32::from(muted),
                    ..Volume::default()
                },
            )?;
        }
        if let Some(node) = self.graph.nodes.get_mut(&id) {
            node.soft_muted = muted;
            if let Some(mixer) = &mut node.mixer {
                mixer.muted = muted;
            }
            if monitor {
                node.monitor_muted = muted;
            }
        }
        self.rebuild();
        self.preview(id)
    }

    fn preview(&self, id: u32) -> Result<VolumePreview, PipeWireError> {
        let node = self.control_node(id)?;
        Ok(VolumePreview {
            id,
            input: node.class() == SOURCE,
            volume: node.gain(),
            muted: self.graph.mute(node),
        })
    }

    pub fn move_program_output(
        &mut self,
        stream: u32,
        sink: Option<u32>,
    ) -> Result<(), PipeWireError> {
        let node = self.control_node(stream)?;
        if node.class() != PLAYBACK {
            return Err(PipeWireError::Node(stream));
        }
        let serial = if let Some(id) = sink {
            Some(
                self.graph
                    .nodes
                    .get(&id)
                    .filter(|node| node.class() == SINK)
                    .and_then(Node::serial)
                    .ok_or(PipeWireError::Node(id))?,
            )
        } else {
            None
        };
        let target = serial
            .map(|id| CString::new(id.to_string()))
            .transpose()
            .map_err(|_| PipeWireError::Argument)?;
        let context = self.context.as_ref().ok_or(PipeWireError::NotReady)?;
        context.set_property(
            stream,
            c"target.object",
            target.as_deref().map(|target| (c"Spa:Id", target)),
        )?;
        context.set_property(stream, c"target.node", None)
    }

    fn synchronize_spectrum(&mut self, now: Instant) -> Result<(), PipeWireError> {
        let target = self
            .graph
            .nodes
            .iter()
            .find(|(_, node)| {
                node.class() == SINK
                    && self.graph.sink_name.as_deref() == Some(node.name())
                    && !node.name().is_empty()
            })
            .map(|(&id, node)| (id, node.name()));
        self.spectrum.sync(
            self.context.as_ref().filter(|_| self.connected),
            target,
            now,
        )
    }
}

impl PipeWirePollSource for PipeWireService {
    type Output = ServiceDispatch;

    fn prepare(&mut self, now: Instant) -> PollPlan {
        self.connect(now);
        if let Err(error) = self.synchronize_spectrum(now) {
            self.prepare_errors.push(error);
        }
        let mut plan = self.mixer.prepare(now);
        if !self.started_camera_watch {
            self.started_camera_watch = true;
            self.camera_watch = CameraWatch::new(now).ok();
        }
        if let Some(camera) = &self.camera_watch {
            plan.fds.insert(0, PollFd::readable(camera.fd()));
            if let Some(fd) = camera.scan_fd() {
                plan.fds.insert(1, PollFd::readable(fd));
            }
            plan.deadline = plan.deadline.into_iter().chain(camera.deadline()).min();
        }
        if let Some(context) = &self.context {
            let fd = context.fd();
            if fd >= 0 {
                plan.fds.insert(0, PollFd::readable(fd));
            }
        }
        plan.deadline = plan
            .deadline
            .into_iter()
            .chain(self.retry.deadline)
            .chain(self.connect_deadline)
            .chain(self.sound.deadline())
            .chain(self.spectrum.deadline(now))
            .min();
        plan
    }

    fn dispatch(&mut self, now: Instant, fds: &[PollFd]) -> ServiceDispatch {
        let mut errors = std::mem::take(&mut self.prepare_errors);
        let mut graph_changed = false;
        let mixer_fds = if let Some(context) = &self.context {
            if let Some((fd, tail)) = fds.split_first().filter(|(fd, _)| fd.fd == context.fd()) {
                if fd.revents != 0 {
                    match context.dispatch() {
                        Ok(events) => {
                            graph_changed |= !events.is_empty();
                            for event in events {
                                match event {
                                    Event::Ready => {
                                        self.connected = true;
                                        self.retry = Backoff::default();
                                        self.connect_deadline = None;
                                    }
                                    Event::Error(id, code, message) => {
                                        match classify_error(id, code) {
                                            ErrorDisposition::Reconnect => {
                                                errors.push(PipeWireError::Disconnected(message));
                                                self.disconnect(now);
                                                break;
                                            }
                                            ErrorDisposition::StaleObject => {}
                                            ErrorDisposition::Report => errors
                                                .push(PipeWireError::Server { id, code, message }),
                                        }
                                    }
                                    Event::Remove(id) => {
                                        self.graph.event(Event::Remove(id), now);
                                        self.mixer.forget(id);
                                    }
                                    event => self.graph.event(event, now),
                                }
                            }
                        }
                        Err(error) => {
                            errors.push(error);
                            self.disconnect(now);
                        }
                    }
                }
                tail
            } else {
                fds
            }
        } else {
            fds
        };
        if self
            .connect_deadline
            .is_some_and(|deadline| now >= deadline)
        {
            errors.push(PipeWireError::Disconnected(
                "initial registry sync timed out".into(),
            ));
            self.disconnect(now);
        }
        let mut mixer_fds = mixer_fds;
        if let Some(camera) = &mut self.camera_watch {
            let ready = |fd, fds: &mut &[PollFd]| {
                if let Some((entry, tail)) = fds.split_first().filter(|(entry, _)| entry.fd == fd) {
                    *fds = tail;
                    entry.revents != 0
                } else {
                    false
                }
            };
            let event = ready(camera.fd(), &mut mixer_fds);
            let scan_ready = camera.scan_fd().is_some_and(|fd| ready(fd, &mut mixer_fds));
            let result = if event { camera.events(now) } else { Ok(()) }
                .and_then(|()| camera.dispatch(now, scan_ready));
            match result {
                Ok(Some(apps)) => {
                    self.cameras = apps;
                    graph_changed = true;
                }
                Ok(None) => {}
                Err(source) => errors.push(PipeWireError::Native {
                    operation: "V4L2 camera watch",
                    source,
                }),
            }
        }
        let mixer = self.mixer.dispatch(now, mixer_fds);
        errors.extend(mixer.error);
        if graph_changed || mixer.disconnected || mixer.became_ready || !mixer.changed.is_empty() {
            for (&id, node) in self
                .graph
                .nodes
                .iter_mut()
                .filter(|(_, node)| node.device())
            {
                if mixer.disconnected {
                    graph_changed |= node.mixer.take().is_some();
                } else if mixer.became_ready
                    || mixer.changed.contains(&id)
                    || (graph_changed && node.mixer.is_none())
                {
                    if let Some(mut volume) = self.mixer.read(id) {
                        volume.volume = volume.volume.clamp(0., VOLUME_LIMIT);
                        graph_changed |= node.mixer != Some(volume);
                        node.mixer = Some(volume);
                    }
                }
            }
        }
        self.sound.tick(now);
        if let Err(error) = self.synchronize_spectrum(now) {
            errors.push(error);
        }
        if graph_changed {
            self.rebuild();
        }
        ServiceDispatch {
            changed: std::mem::take(&mut self.changed),
            spectrum_changed: self.spectrum.frame(now),
            errors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, fields: &[(&str, &str)]) -> Event {
        Event::Global(
            id,
            "Node".into(),
            fields
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        )
    }

    #[test]
    fn graph_tracks_metadata_serials_default_labels_and_mic_without_hardware() {
        let now = Instant::now();
        let mut graph = Graph::default();
        for event in [
            node(
                7,
                &[
                    ("media.class", "Audio/Sink/Virtual"),
                    ("object.serial", "400"),
                    ("node.name", "sink"),
                ],
            ),
            node(
                10,
                &[("media.class", PLAYBACK), ("application.name", "Player")],
            ),
            node(
                11,
                &[
                    ("media.class", "Stream/Input/Audio"),
                    ("application.name", "Recorder"),
                ],
            ),
            Event::Info(10, Props::new()),
            Event::Metadata(
                0,
                Some("default.audio.sink".into()),
                Some("{\"name\":\"sink\"}".into()),
            ),
            Event::Metadata(10, Some("target.object".into()), Some("400".into())),
            Event::Global(
                20,
                "Link".into(),
                Props::from([
                    ("link.output.node".into(), "99".into()),
                    ("link.input.node".into(), "11".into()),
                ]),
            ),
        ] {
            graph.event(event, now);
        }
        let state = graph.state(true);
        assert_eq!(state.default_sink, Some(7));
        assert_eq!(state.program_outputs[0].route_sink_id, Some(7));
        let filters = std::array::from_fn(|_| PrivacyFilter::default());
        assert!(graph
            .privacy(&BTreeSet::new(), &filters)
            .active(CaptureKind::Microphone));
        graph.event(Event::Remove(7), now);
        assert!(graph.state(true).program_outputs[0].route_pinned);
        assert_eq!(graph.state(true).program_outputs[0].route_sink_id, None);
        graph.event(Event::Metadata(10, Some("target.object".into()), None), now);
        assert!(!graph.state(true).program_outputs[0].route_pinned);
    }

    #[test]
    fn ignores_stale_gain_echo_and_reads_native_cubic() {
        let now = Instant::now();
        let mut node = Node::new(Props::new(), now);
        node.volume = 0.8;
        node.written = Some((now + WRITE_GUARD, 0.8));
        let stale = Volume {
            present: 1,
            gain: display_to_cubic(0.5),
            ..Volume::default()
        };
        node.update_props(stale, now);
        assert_eq!(node.volume, 0.8);
        node.update_props(stale, now + WRITE_GUARD);
        assert!((node.volume - 0.5).abs() < VOLUME_EPSILON);
    }

    #[test]
    fn execute_rejects_nan_and_normalizes_negative_zero_and_route_keys() {
        let now = Instant::now();
        let mut service = PipeWireService {
            connected: true,
            ..Default::default()
        };
        service.graph.event(
            node(
                7,
                &[
                    ("media.class", SINK),
                    ("node.name", "sink"),
                    ("object.serial", "400"),
                ],
            ),
            now,
        );
        service.graph.event(
            Event::Metadata(
                0,
                Some("default.audio.sink".into()),
                Some("{\"name\":\"sink\"}".into()),
            ),
            now,
        );
        service.rebuild();

        assert!(matches!(
            service.execute(
                AudioCommand::Set {
                    input: false,
                    volume: f32::NAN,
                },
                1.5,
                now,
            ),
            Err(PipeWireError::Argument)
        ));
        assert!(matches!(
            service.execute(
                AudioCommand::Set {
                    input: false,
                    volume: f32::INFINITY,
                },
                1.5,
                now,
            ),
            Err(PipeWireError::Argument)
        ));
        let preview = service
            .execute(
                AudioCommand::Set {
                    input: false,
                    volume: -0.0,
                },
                1.5,
                now,
            )
            .expect("negative zero normalized");
        assert_eq!(preview.volume, 0.0);
        assert!(!preview.volume.is_sign_negative());

        let mut routes = Routes::default();
        routes.update(Some(RawRoute {
            index: 1,
            device: 0,
            direction: 0,
            available: 2,
            priority: 10,
            volume: Volume::default(),
        }));
        routes.update(Some(RawRoute {
            index: 1,
            device: 0,
            direction: 1,
            available: 2,
            priority: 20,
            volume: Volume::default(),
        }));
        assert_eq!(routes.active.len(), 2);
    }
}
