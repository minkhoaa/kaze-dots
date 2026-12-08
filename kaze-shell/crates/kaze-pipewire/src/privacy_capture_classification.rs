use crate::audio_media_class::{CAPTURE, SOURCE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CaptureKind {
    Microphone,
    Camera,
    Screen,
}

#[derive(Default)]
pub struct AudioConsumer<'a> {
    pub media_class: &'a str,
    pub link_group: &'a str,
    pub passive: bool,
    pub capture_sink: bool,
}

pub fn is_privacy_audio_capture_consumer(props: &AudioConsumer<'_>) -> bool {
    props.media_class == CAPTURE
        && props.link_group.is_empty()
        && !props.passive
        && !props.capture_sink
}

fn screen_name(name: &str, weak: bool) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "xdpw-stream",
        "xdph-streaming",
        "gsr-default",
        "game capture",
        "screen",
        "desktop",
        "display",
        "cast",
        "webrtc",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
        || (weak && name.starts_with("v4l2"))
        || [
            "screen-cast",
            "screen-capture",
            "desktop-capture",
            "monitor-capture",
            "window-capture",
            "game-capture",
        ]
        .iter()
        .any(|part| name.contains(part))
}

pub fn classify_capture(
    source_class: &str,
    name: &str,
    media_name: &str,
    title: &str,
    consumer: &AudioConsumer<'_>,
) -> Option<CaptureKind> {
    if source_class == SOURCE && is_privacy_audio_capture_consumer(consumer) {
        return Some(CaptureKind::Microphone);
    }
    if consumer.media_class != "Stream/Input/Video"
        || !source_class.contains("Video")
        || source_class.contains("Audio")
    {
        return None;
    }
    let camera = source_class == "Video/Source";
    if screen_name(media_name, true) || screen_name(title, false) || screen_name(name, !camera) {
        Some(CaptureKind::Screen)
    } else {
        camera.then_some(CaptureKind::Camera)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_portal_streams_and_excludes_monitor_capture() {
        let video = AudioConsumer {
            media_class: "Stream/Input/Video",
            ..AudioConsumer::default()
        };
        assert_eq!(
            classify_capture("Video/Source", "v4l2-device", "", "", &video),
            Some(CaptureKind::Camera)
        );
        assert_eq!(
            classify_capture("Video/Source", "xdph-streaming", "", "", &video),
            Some(CaptureKind::Screen)
        );
        let monitor = AudioConsumer {
            media_class: CAPTURE,
            capture_sink: true,
            ..AudioConsumer::default()
        };
        assert_eq!(classify_capture(SOURCE, "mic", "", "", &monitor), None);
    }
}
