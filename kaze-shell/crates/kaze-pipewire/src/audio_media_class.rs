pub const SINK: &str = "Audio/Sink";
pub const SOURCE: &str = "Audio/Source";
pub const PLAYBACK: &str = "Stream/Output/Audio";
pub const CAPTURE: &str = "Stream/Input/Audio";

pub fn is_internal_audio_media_class(value: &str) -> bool {
    value.ends_with("/Internal")
}

pub fn normalize_audio_media_class(value: &str) -> &str {
    if is_internal_audio_media_class(value) {
        return value;
    }
    for class in [SINK, SOURCE] {
        if value.starts_with(class) {
            return class;
        }
    }
    value
}

pub fn is_tracked_node_class(value: &str) -> bool {
    !is_internal_audio_media_class(value)
        && ([SINK, SOURCE, PLAYBACK, CAPTURE].contains(&value) || value.contains("Video"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_filters_media_classes() {
        for (input, expected) in [
            ("Audio/Sink", "Audio/Sink"),
            ("Audio/Source", "Audio/Source"),
            ("Audio/Sink/Virtual", "Audio/Sink"),
            ("Audio/Source/Virtual", "Audio/Source"),
            ("Audio/Sink/Internal", "Audio/Sink/Internal"),
            ("Audio/Source/Internal", "Audio/Source/Internal"),
            ("Stream/Output/Audio", "Stream/Output/Audio"),
        ] {
            assert_eq!(normalize_audio_media_class(input), expected);
        }
        for class in [SINK, SOURCE, PLAYBACK, "Video/Source"] {
            assert!(is_tracked_node_class(class));
        }
        for class in [
            "Audio/Sink/Internal",
            "Audio/Source/Internal",
            "Video/Source/Internal",
            "Audio/Duplex",
        ] {
            assert!(!is_tracked_node_class(class));
        }
    }
}
