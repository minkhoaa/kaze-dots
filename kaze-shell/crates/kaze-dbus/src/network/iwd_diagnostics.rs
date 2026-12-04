use super::NetworkState;
use crate::{get, Properties};

pub fn signal_percent(dbm: i16) -> u8 {
    ((i32::from(dbm) + 100).clamp(0, 50) * 2) as u8
}

pub fn apply(state: &mut NetworkState, properties: &Properties) {
    if let Some(frequency) = get::<u32>(properties, "Frequency")
        .or_else(|| get::<u16>(properties, "Frequency").map(u32::from))
        .or_else(|| get::<i32>(properties, "Frequency").and_then(|value| u32::try_from(value).ok()))
        .filter(|value| *value > 0)
    {
        state.frequency_mhz = frequency;
    }
    if state.signal_strength == 0 {
        if let Some(rssi) = get::<i16>(properties, "RSSI")
            .or_else(|| get::<i32>(properties, "RSSI").and_then(|value| i16::try_from(value).ok()))
        {
            state.signal_strength = signal_percent(rssi);
        }
    }
}
