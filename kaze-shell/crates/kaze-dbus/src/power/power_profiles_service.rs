use crate::{all_properties, get, proxy, set_property, Properties, SystemBus};
use futures_util::Stream;
use zbus::{zvariant::Value, Proxy};

const NAME: &str = "org.freedesktop.UPower.PowerProfiles";
const PATH: &str = "/org/freedesktop/UPower/PowerProfiles";
pub const PROFILE_ORDER: [&str; 3] = ["power-saver", "balanced", "performance"];

pub fn profile_label(profile: &str) -> &str {
    match profile {
        "power-saver" => "Power Saver",
        "balanced" => "Balanced",
        "performance" => "Performance",
        unknown => unknown,
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PowerProfilesState {
    pub active: String,
    pub available: Vec<String>,
    pub performance_inhibited: String,
}

impl PowerProfilesState {
    pub fn stepped(&self, direction: i32) -> Option<&str> {
        let profiles: Vec<&str> = PROFILE_ORDER
            .iter()
            .copied()
            .filter(|profile| self.available.iter().any(|available| available == profile))
            .collect();
        let first = profiles.first()?;
        let Some(current) = profiles.iter().position(|profile| *profile == self.active) else {
            return Some(first);
        };
        let step = if direction < 0 { profiles.len() - 1 } else { 1 };
        Some(profiles[(current + step) % profiles.len()])
    }
}

pub struct PowerProfilesService(SystemBus);

impl PowerProfilesService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }
    async fn target(&self) -> zbus::Result<Proxy<'static>> {
        proxy(self.0.connection(), NAME, PATH, NAME).await
    }

    pub async fn snapshot(&self) -> zbus::Result<PowerProfilesState> {
        let mut properties = all_properties(&self.target().await?).await?;
        let available = properties
            .remove("Profiles")
            .and_then(|value| Vec::<Properties>::try_from(value).ok())
            .unwrap_or_default();
        Ok(PowerProfilesState {
            active: get::<&str>(&properties, "ActiveProfile")
                .unwrap_or_default()
                .into(),
            available: available
                .iter()
                .filter_map(|profile| get::<&str>(profile, "Profile").map(str::to_owned))
                .collect(),
            performance_inhibited: get::<&str>(&properties, "PerformanceInhibited")
                .unwrap_or_default()
                .into(),
        })
    }

    pub async fn set_active(&self, profile: &str) -> zbus::Result<()> {
        set_property(&self.target().await?, "ActiveProfile", Value::from(profile)).await
    }

    pub async fn cycle(&self, direction: i32) -> zbus::Result<Option<String>> {
        let state = self.snapshot().await?;
        if let Some(profile) = state.stepped(direction) {
            self.set_active(profile).await?;
            Ok(Some(profile.into()))
        } else {
            Ok(None)
        }
    }

    pub async fn changes(
        &self,
    ) -> zbus::Result<impl Stream<Item = (Properties, Vec<String>)> + use<>> {
        crate::system_bus_poll_source::property_changes(&self.target().await?).await
    }
}
