use crate::{call, get, managed_objects, proxy, SystemBus};
use futures_util::Stream;
use zbus::{zvariant::OwnedObjectPath, Message};

const NAME: &str = "org.freedesktop.ModemManager1";
const PATH: &str = "/org/freedesktop/ModemManager1";
const MODEM: &str = "org.freedesktop.ModemManager1.Modem";
const MODEM_3GPP: &str = "org.freedesktop.ModemManager1.Modem.Modem3gpp";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellularModem {
    pub path: OwnedObjectPath,
    pub name: String,
    pub operator: String,
    pub state: i32,
    pub technologies: u32,
    pub signal_quality: u32,
}

impl CellularModem {
    pub fn enabled(&self) -> bool {
        self.state >= 5
    }
    pub fn connected(&self) -> bool {
        self.state == 11
    }
    pub fn technology(&self) -> Option<&'static str> {
        [
            (1 << 15, "5G"),
            ((1 << 14) | (1 << 16) | (1 << 17), "LTE"),
            (1 << 9, "HSPA+"),
            (0x1c0, "HSPA"),
            (1 << 5, "UMTS"),
            (1 << 4, "EDGE"),
            (1 << 3, "GPRS"),
            (6, "GSM"),
            (0x3800, "EVDO"),
            (1 << 10, "1xRTT"),
        ]
        .into_iter()
        .find_map(|(mask, name)| (self.technologies & mask != 0).then_some(name))
    }
}

pub fn primary_modem(modems: &[CellularModem]) -> Option<&CellularModem> {
    modems
        .iter()
        .find(|modem| modem.connected())
        .or_else(|| modems.iter().find(|modem| modem.enabled()))
        .or_else(|| modems.first())
}

pub struct ModemManagerService(SystemBus);

impl ModemManagerService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }
    pub async fn modems(&self) -> zbus::Result<Vec<CellularModem>> {
        let mut modems: Vec<_> = managed_objects(self.0.connection(), NAME, PATH)
            .await?
            .into_iter()
            .filter_map(|(path, interfaces)| {
                let properties = interfaces.get(MODEM)?;
                let manufacturer = get::<&str>(properties, "Manufacturer").unwrap_or_default();
                let model = get::<&str>(properties, "Model").unwrap_or_default();
                let quality = properties
                    .get("SignalQuality")
                    .and_then(|quality| quality.try_clone().ok())
                    .and_then(|quality| <(u32, bool)>::try_from(quality).ok());
                Some(CellularModem {
                    path,
                    name: format!("{manufacturer} {model}").trim().to_owned(),
                    operator: interfaces
                        .get(MODEM_3GPP)
                        .and_then(|props| get::<&str>(props, "OperatorName"))
                        .unwrap_or_default()
                        .to_owned(),
                    state: get(properties, "State").unwrap_or_default(),
                    technologies: get(properties, "AccessTechnologies").unwrap_or_default(),
                    signal_quality: quality.map_or(0, |(quality, _)| quality.min(100)),
                })
            })
            .collect();
        modems.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(modems)
    }
    pub async fn set_enabled(&self, path: &str, enabled: bool) -> zbus::Result<()> {
        call(
            &proxy(self.0.connection(), NAME, path, MODEM).await?,
            "Enable",
            &(enabled,),
        )
        .await
    }
    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(self.0.connection(), NAME, PATH).await
    }
}
