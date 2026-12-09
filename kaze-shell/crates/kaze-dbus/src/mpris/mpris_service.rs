use crate::{all_properties, call, get, property, proxy, set_property, Properties, SessionBus};
use futures_util::{Stream, StreamExt};
use std::time::Instant;
use zbus::{
    fdo::DBusProxy,
    zvariant::{ObjectPath, OwnedObjectPath, Value},
    Message, Proxy,
};

const ROOT: &str = "org.mpris.MediaPlayer2";
const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";
const MAX_TRACK_TEXT_BYTES: usize = 2048;
const MAX_TRACK_ARTISTS: usize = 32;
const MAX_ARTIST_BYTES: usize = 256;

fn cap_str(value: &str, max: usize) -> String {
    if value.len() > max {
        value[..value.floor_char_boundary(max)].to_owned()
    } else {
        value.to_owned()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum PlaybackStatus {
    #[default]
    Stopped,
    Paused,
    Playing,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Track {
    pub id: Option<OwnedObjectPath>,
    pub title: String,
    pub album: String,
    pub artists: Vec<String>,
    pub art_url: String,
    pub source_url: String,
    pub length_us: Option<i64>,
}

impl Track {
    fn decode(mut metadata: Properties) -> Self {
        let artists = metadata
            .remove("xesam:artist")
            .and_then(|value| Vec::<String>::try_from(value).ok())
            .unwrap_or_default()
            .into_iter()
            .take(MAX_TRACK_ARTISTS)
            .map(|artist| cap_str(&artist, MAX_ARTIST_BYTES))
            .collect();
        let id = metadata
            .remove("mpris:trackid")
            .and_then(|value| OwnedObjectPath::try_from(value).ok());
        let text = |name| {
            cap_str(
                get::<&str>(&metadata, name).unwrap_or_default(),
                MAX_TRACK_TEXT_BYTES,
            )
        };
        let length_us = get::<i64>(&metadata, "mpris:length")
            .or_else(|| get::<u64>(&metadata, "mpris:length").and_then(|v| i64::try_from(v).ok()))
            .filter(|length| *length > 0);
        Self {
            id,
            title: text("xesam:title"),
            album: text("xesam:album"),
            artists,
            art_url: text("mpris:artUrl"),
            source_url: text("xesam:url"),
            length_us,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub name: String,
    pub identity: String,
    pub desktop_entry: String,
    pub status: PlaybackStatus,
    pub track: Track,
    pub can_control: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_seek: bool,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub volume: Option<f64>,
    pub rate: f64,
    pub shuffle: Option<bool>,
    pub loop_status: Option<String>,
    pub position_us: Option<i64>,
    pub sampled_at: Instant,
}

impl PlayerState {
    pub fn position_at(&self, time: Instant) -> Option<i64> {
        let mut position = self.position_us?;
        if self.status == PlaybackStatus::Playing {
            let elapsed = time
                .saturating_duration_since(self.sampled_at)
                .as_secs_f64();
            position = position.saturating_add((elapsed * 1_000_000.0 * self.rate) as i64);
        }
        let max_len = self.track.length_us.map_or(i64::MAX, |len| len.max(0));
        Some(position.clamp(0, max_len))
    }
}

pub fn select_player<'a>(
    players: &'a [PlayerState],
    preferred: &[String],
) -> Option<&'a PlayerState> {
    players.iter().max_by(|a, b| {
        let preference = |player: &PlayerState| {
            preferred
                .iter()
                .position(|preferred| {
                    preferred == &player.name || preferred == &player.desktop_entry
                })
                .map_or(0, |position| preferred.len() - position)
        };
        (a.status, preference(a))
            .cmp(&(b.status, preference(b)))
            .then_with(|| b.name.cmp(&a.name))
    })
}

pub struct MprisService(SessionBus);

impl MprisService {
    pub fn new(bus: SessionBus) -> Self {
        Self(bus)
    }

    pub async fn players(&self) -> zbus::Result<Vec<String>> {
        let mut players: Vec<_> = DBusProxy::new(self.0.connection())
            .await?
            .list_names()
            .await?
            .into_iter()
            .filter(|name| name.as_str().starts_with(PREFIX))
            .map(|name| name.to_string())
            .collect();
        players.sort();
        Ok(players)
    }

    pub async fn player_changes(
        &self,
    ) -> zbus::Result<impl Stream<Item = crate::session_bus_poll_source::NameChange> + use<>> {
        Ok(
            crate::session_bus_poll_source::name_changes(self.0.connection())
                .await?
                .filter(|change| {
                    futures_util::future::ready(change.name.as_str().starts_with(PREFIX))
                }),
        )
    }

    pub fn player<'a>(&self, name: &'a str) -> Option<Player<'a>> {
        name.starts_with(PREFIX).then_some(Player {
            connection: self.0.clone(),
            name,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug)]
pub enum LoopStatus {
    None,
    Track,
    Playlist,
}

pub struct Player<'a> {
    connection: SessionBus,
    name: &'a str,
}

impl Player<'_> {
    async fn target(&self, iface: &'static str) -> zbus::Result<Proxy<'_>> {
        proxy(self.connection.connection(), self.name, PATH, iface).await
    }

    pub async fn snapshot(&self) -> zbus::Result<PlayerState> {
        let target = self.target(PLAYER).await?;
        let root = self.target(ROOT).await?;
        let (properties, root) = tokio::try_join!(all_properties(&target), all_properties(&root))?;
        let sampled_at = Instant::now();
        let mut properties = properties;
        let track = properties
            .remove("Metadata")
            .and_then(|value| Properties::try_from(value).ok())
            .map(Track::decode)
            .unwrap_or_default();
        let flag = |name| get(&properties, name).unwrap_or(false);
        Ok(PlayerState {
            name: self.name.into(),
            identity: cap_str(
                get::<&str>(&root, "Identity").unwrap_or(self.name),
                MAX_ARTIST_BYTES,
            ),
            desktop_entry: cap_str(
                get::<&str>(&root, "DesktopEntry").unwrap_or_default(),
                MAX_ARTIST_BYTES,
            ),
            status: match get::<&str>(&properties, "PlaybackStatus") {
                Some("Playing") => PlaybackStatus::Playing,
                Some("Paused") => PlaybackStatus::Paused,
                _ => PlaybackStatus::Stopped,
            },
            track,
            can_control: flag("CanControl"),
            can_play: flag("CanPlay"),
            can_pause: flag("CanPause"),
            can_seek: flag("CanSeek"),
            can_go_next: flag("CanGoNext"),
            can_go_previous: flag("CanGoPrevious"),
            volume: get::<f64>(&properties, "Volume").filter(|n| n.is_finite()),
            rate: get::<f64>(&properties, "Rate")
                .filter(|n| n.is_finite() && *n != 0.0)
                .unwrap_or(1.0),
            shuffle: get(&properties, "Shuffle"),
            loop_status: get::<&str>(&properties, "LoopStatus")
                .map(|v| cap_str(v, MAX_ARTIST_BYTES)),
            position_us: get::<i64>(&properties, "Position").filter(|position| *position >= 0),
            sampled_at,
        })
    }

    pub async fn control(&self, command: Control) -> zbus::Result<()> {
        let method = match command {
            Control::Play => "Play",
            Control::Pause => "Pause",
            Control::PlayPause => "PlayPause",
            Control::Stop => "Stop",
            Control::Next => "Next",
            Control::Previous => "Previous",
        };
        call(&self.target(PLAYER).await?, method, &()).await
    }

    pub async fn raise(&self) -> zbus::Result<()> {
        call(&self.target(ROOT).await?, "Raise", &()).await
    }
    pub async fn position(&self) -> zbus::Result<i64> {
        property(&self.target(PLAYER).await?, "Position").await
    }
    pub async fn seek(&self, offset_us: i64) -> zbus::Result<()> {
        call(&self.target(PLAYER).await?, "Seek", &(offset_us,)).await
    }
    pub async fn set_position(&self, track: &ObjectPath<'_>, position_us: i64) -> zbus::Result<()> {
        call(
            &self.target(PLAYER).await?,
            "SetPosition",
            &(track, position_us.max(0)),
        )
        .await
    }
    pub async fn set_volume(&self, volume: f64) -> zbus::Result<()> {
        if !volume.is_finite() || volume < 0.0 {
            return Err(zbus::Error::Failure("Invalid MPRIS volume".into()));
        }
        set_property(&self.target(PLAYER).await?, "Volume", Value::from(volume)).await
    }
    pub async fn set_shuffle(&self, shuffle: bool) -> zbus::Result<()> {
        set_property(&self.target(PLAYER).await?, "Shuffle", Value::from(shuffle)).await
    }
    pub async fn set_loop_status(&self, status: LoopStatus) -> zbus::Result<()> {
        let status = match status {
            LoopStatus::None => "None",
            LoopStatus::Track => "Track",
            LoopStatus::Playlist => "Playlist",
        };
        set_property(
            &self.target(PLAYER).await?,
            "LoopStatus",
            Value::from(status),
        )
        .await
    }
    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(
            self.connection.connection(),
            self.name,
            PATH,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::OwnedValue;

    #[test]
    fn track_decode_accepts_u64_length_and_position_at_handles_negative_length() {
        let mut meta = Properties::new();
        meta.insert("mpris:length".into(), OwnedValue::from(120_000_000u64));
        let track = Track::decode(meta);
        assert_eq!(track.length_us, Some(120_000_000));

        let now = Instant::now();
        let state = PlayerState {
            name: "org.mpris.MediaPlayer2.test".into(),
            identity: "Test".into(),
            desktop_entry: String::new(),
            status: PlaybackStatus::Playing,
            track: Track {
                length_us: Some(-500),
                ..Track::default()
            },
            can_control: true,
            can_play: true,
            can_pause: true,
            can_seek: true,
            can_go_next: false,
            can_go_previous: false,
            volume: Some(1.0),
            rate: 1.0,
            shuffle: None,
            loop_status: None,
            position_us: Some(500),
            sampled_at: now,
        };
        assert_eq!(state.position_at(now), Some(0));
    }
}
