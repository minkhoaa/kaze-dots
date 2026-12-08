pub fn audio_volume_glyph(volume: f32, muted: bool, input: bool) -> &'static str {
    let silent = muted || (volume.max(0.) * 100.).round() == 0.;
    match (input, silent) {
        (true, true) => "microphone-mute",
        (true, false) => "microphone",
        (false, true) => "volume-mute",
        (false, false) if volume < 0.4 => "volume-low",
        (false, false) => "volume-high",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_glyph_from_displayed_volume_and_mute_state() {
        assert_eq!(audio_volume_glyph(0.0, false, false), "volume-mute");
        assert_eq!(audio_volume_glyph(0.004, false, false), "volume-mute");
        assert_eq!(audio_volume_glyph(0.006, false, false), "volume-low");
        assert_eq!(audio_volume_glyph(0.39, false, false), "volume-low");
        assert_eq!(audio_volume_glyph(0.4, false, false), "volume-high");
        assert_eq!(audio_volume_glyph(0.8, true, false), "volume-mute");
        assert_eq!(audio_volume_glyph(0.0, false, true), "microphone-mute");
        assert_eq!(audio_volume_glyph(0.8, true, true), "microphone-mute");
    }
}
