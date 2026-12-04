use super::{Connectivity, NetworkState};

pub fn status_glyph(state: &NetworkState) -> &'static str {
    match (state.kind, state.connected) {
        (Connectivity::Wired, true) => "ethernet",
        (Connectivity::Wired, false) => "ethernet-off",
        (Connectivity::Cellular, true) => cellular_signal_glyph(state.signal_strength),
        (Connectivity::Cellular, false) => "cell-signal-off",
        _ => wifi_glyph(state),
    }
}

pub fn wifi_glyph(state: &NetworkState) -> &'static str {
    match state {
        state if !state.wireless_enabled => "wifi-off",
        state if state.hotspot_active => "access-point",
        state if state.kind == Connectivity::Unknown => "wifi-question",
        state if state.connected && state.kind == Connectivity::Wireless => {
            wifi_signal_glyph(state.signal_strength)
        }
        _ => "wifi-exclamation",
    }
}

pub fn wifi_signal_band(signal: u8) -> usize {
    match signal {
        80.. => 4,
        60..=79 => 3,
        35..=59 => 2,
        15..=34 => 1,
        _ => 0,
    }
}

pub fn wifi_signal_glyph(signal: u8) -> &'static str {
    ["wifi-0", "wifi-1", "wifi-2", "wifi-3", "wifi"][wifi_signal_band(signal)]
}
pub fn cellular_signal_glyph(signal: u8) -> &'static str {
    [
        "cell-signal-1",
        "cell-signal-2",
        "cell-signal-3",
        "cell-signal-4",
        "cell-signal-5",
    ][wifi_signal_band(signal)]
}
pub const VPN_GLYPH: &str = "shield-check";

pub fn wifi_frequency_label(mhz: u32) -> Option<&'static str> {
    match mhz {
        2400..=2500 => Some("2.4 GHz"),
        4900..=5924 => Some("5 GHz"),
        5925..=7125 => Some("6 GHz"),
        57000..=71000 => Some("60 GHz"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{cellular_signal_glyph, status_glyph, wifi_glyph};
    use crate::network::{Connectivity, NetworkState};

    #[test]
    fn cellular_signal_uses_wifi_bands_shifted_to_one_through_five() {
        for (signal, glyph) in [
            (0, "cell-signal-1"),
            (20, "cell-signal-2"),
            (40, "cell-signal-3"),
            (70, "cell-signal-4"),
            (79, "cell-signal-4"),
            (80, "cell-signal-5"),
            (100, "cell-signal-5"),
        ] {
            assert_eq!(cellular_signal_glyph(signal), glyph);
        }
    }

    #[test]
    fn cellular_state_uses_signal_or_off_glyph() {
        let mut state = NetworkState {
            kind: Connectivity::Cellular,
            connected: true,
            ..NetworkState::default()
        };
        assert_eq!(status_glyph(&state), "cell-signal-1");
        state.connected = false;
        assert_eq!(status_glyph(&state), "cell-signal-off");
    }

    #[test]
    fn hotspot_is_access_point_and_non_hotspot_cellular_wifi_is_error() {
        let mut state = NetworkState {
            kind: Connectivity::Cellular,
            connected: true,
            wireless_enabled: true,
            hotspot_active: true,
            ..NetworkState::default()
        };
        assert_eq!(wifi_glyph(&state), "access-point");
        state.hotspot_active = false;
        assert_eq!(wifi_glyph(&state), "wifi-exclamation");
    }
}
