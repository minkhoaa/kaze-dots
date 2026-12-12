use super::*;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OsdContent {
    pub icon: String,
    #[serde(default, alias = "value")]
    pub text: String,
    #[serde(default, deserialize_with = "progress")]
    pub progress: Option<f32>,
    #[serde(default)]
    pub inactive: bool,
}

fn progress<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    let number: f64 = serde::Deserialize::deserialize(d)?;
    if !(0.0..=1.0).contains(&number) {
        return Err(serde::de::Error::custom("progress must be between 0 and 1"));
    }
    Ok(Some(number as f32))
}

impl OsdContent {
    pub(super) fn parse(input: &str) -> Result<Self, String> {
        let content = if input.starts_with(['{', '[']) {
            serde_json::from_str(input).map_err(|e| format!("invalid osd-show payload: {e}"))?
        } else {
            let (icon, text) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
            Self {
                icon: icon.into(),
                text: text.trim().into(),
                ..Default::default()
            }
        };
        if content.icon.trim().is_empty() {
            return Err("osd-show requires an icon".into());
        }
        Ok(content)
    }
}

impl ShellGuiState {
    pub(super) fn present_osd_content(&self, spec: &mut SurfaceSpec, scene: &mut Scene) {
        let Some(content) = self.osd_content.as_ref() else {
            return;
        };
        let model = extras::OsdState {
            kind: extras::OsdKind::Custom {
                icon: &content.icon,
                text: &content.text,
                progress: content.progress,
                inactive: content.inactive,
            },
            vertical: self.settings.config.osd.orientation == "vertical" && content.text.is_empty(),
            opacity: self.settings.config.osd.background_opacity,
        };
        (spec.width, spec.height, *scene) =
            parity_bridge::render_osd_scene_parity(&self.settings.config, &self.style, &model);
    }

    pub(super) fn brightness_command(&mut self, verb: &str, args: &str) -> Result<(), String> {
        use crate::application_ipc::normalized_or_percent;
        let set = verb == "brightness-set";
        let parts: Vec<_> = args.split_whitespace().collect();
        let parse = |s: &str| normalized_or_percent(s, 100.0);
        let (target, amount) = match parts.as_slice() {
            [] if !set => ("current", 0.05),
            [token] if !set && parse(token).is_none() => (*token, 0.05),
            [token] => ("current", parse(token).ok_or("invalid brightness value")?),
            [target, value] => (
                *target,
                parse(value).ok_or("invalid brightness value or step")?,
            ),
            _ => return Err(format!("invalid arguments for {verb}")),
        };
        if !set && amount == 0.0 {
            return Err("brightness step must be positive".into());
        }
        let target = match target {
            "current" | "focused" => self
                .focused_output
                .as_deref()
                .or({
                    if let [one] = self.monitor_displays.as_slice() {
                        Some(one.id.as_str())
                    } else {
                        None
                    }
                })
                .ok_or("could not resolve focused brightness display")?,
            other => other,
        };
        let exact = self.monitor_displays.iter().any(|d| d.id == target);
        let min = f32::from(min_brightness_percent(&self.settings.config.brightness)) / 100.0;
        let mut changes = Vec::new();
        for d in &self.monitor_displays {
            if !d.controllable
                || !(matches!(target, "all" | "*")
                    || d.id == target
                    || !exact
                        && (d.label.eq_ignore_ascii_case(target)
                            || self
                                .brightness_outputs
                                .iter()
                                .any(|o| o.connector == d.id && o.matches(target))))
            {
                continue;
            }
            let current = self
                .pending_monitor_brightness
                .iter()
                .rev()
                .find(|(id, _)| *id == d.id)
                .map_or(d.brightness, |(_, v)| *v);
            let value = match verb {
                "brightness-up" => current + amount,
                "brightness-down" => current - amount,
                _ => amount,
            };
            changes.push((d.id.clone(), value.clamp(min, 1.0)));
        }
        if changes.is_empty() {
            return Err(format!(
                "unknown or uncontrollable brightness target: {target}"
            ));
        }
        self.pending_monitor_brightness.extend(changes);
        Ok(())
    }

    pub fn set_brightness_displays(
        &mut self,
        displays: Vec<BrightnessDisplay>,
        focused: Option<String>,
    ) {
        self.monitor_displays = displays;
        self.focused_output = focused;
    }

    pub(super) fn update_displays(&mut self, displays: &[BrightnessDisplay]) {
        if self.monitor_displays == displays {
            return;
        }
        for display in displays.iter().filter(|d| d.controllable) {
            if self.monitor_displays.iter().any(|old| {
                old.id == display.id
                    && old.controllable
                    && (old.brightness - display.brightness).abs() > f32::EPSILON
            }) {
                self.display_osd(display.brightness, &display.label);
            }
        }
        self.monitor_displays = displays.to_vec();
        self.dirty = true;
    }

    pub(super) fn passive_brightness(&mut self, percent: Option<u8>) {
        let previous = std::mem::replace(&mut self.brightness_percent, percent);
        if let Some(value) = percent {
            let level = f32::from(value) / 100.0;
            self.control_center.brightness = level;
            if previous.is_some() && previous != percent {
                let label = self
                    .monitor_displays
                    .iter()
                    .find(|d| {
                        d.controllable
                            && (d.id.starts_with("eDP")
                                || d.id.starts_with("LVDS")
                                || self.monitor_displays.len() == 1)
                    })
                    .map(|d| d.label.clone())
                    .unwrap_or_default();
                self.display_osd(level, &label);
            }
        }
    }

    fn display_osd(&mut self, level: f32, label: &str) {
        let content = (!label.is_empty()).then(|| OsdContent {
            icon: "brightness-high".into(),
            text: format!("{label} {:.0}%", level * 100.0),
            progress: Some(level),
            inactive: false,
        });
        self.show_osd_content(OsdKind::Brightness, level, false, content);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_osd_and_explicit_mic_values() {
        let mut state = ShellGuiState::new();
        state.settings.config.osd.kinds.custom = false;
        state
            .handle_action("osd-show star disabled")
            .expect("disabled");
        assert!(state.osd_content.is_none());
        state.settings.config.osd.kinds.custom = true;
        state
            .handle_action("osd-show star hello world")
            .expect("pair");
        assert_eq!(
            state.osd_content.as_ref().expect("payload").text,
            "hello world"
        );
        state
            .handle_action(
                r#"osd-show {"icon":"star","text":"test","progress":0.4,"inactive":true}"#,
            )
            .expect("json");
        let content = state.osd_content.as_ref().expect("payload");
        assert!(content.inactive && content.progress == Some(0.4));
        for s in [
            "{",
            "[]",
            "{}",
            r#"{"icon":"ok","inactive":1}"#,
            r#"{"icon":"ok","progress":2}"#,
            r#"{"icon":"ok","progress":null}"#,
        ] {
            assert!(state.handle_action(&format!("osd-show {s}")).is_err());
        }
        state.handle_action("mic-volume-osd 65%").expect("mic");
        assert_eq!(state.osd.value, 0.65);
        assert!(state.osd_content.is_none());
    }

    #[test]
    fn passive_changes_and_target_resolution() {
        let mut state = ShellGuiState::new();
        let mut audio = LiveAudioSnapshot::default();
        state.apply_audio_snapshot(audio.clone());
        let display = |id: &str| BrightnessDisplay {
            id: id.into(),
            label: format!("Panel {id}"),
            brightness: 0.6,
            controllable: true,
            physical_size: (0, 0),
            logical_size: (0, 0),
            scale: 1,
        };
        let mut displays = [display("A"), display("B")];
        state.update_displays(&displays);
        state.passive_brightness(Some(20));
        assert!(!state.osd.is_active_at(Instant::now()));
        audio.mic_muted = true;
        state.apply_audio_snapshot(audio.clone());
        assert_eq!(state.osd.kind, OsdKind::MicVolume);
        audio.output_device = Some("Headphones".into());
        state.apply_audio_snapshot(audio);
        assert_eq!(
            state.osd_content.as_ref().expect("route").text,
            "Headphones"
        );
        state.passive_brightness(Some(35));
        assert_eq!(state.osd.value, 0.35);
        displays[1].brightness = 0.8;
        state.update_displays(&displays);
        assert_eq!(
            state.osd_content.as_ref().expect("label").text,
            "Panel B 80%"
        );
        state.focused_output = Some("B".into());
        for invalid in [
            "brightness-up unknown",
            "brightness-set A 999",
            "brightness-down B nan",
            "brightness-up B 0",
        ] {
            assert!(state.handle_action(invalid).is_err());
        }
        assert!(state.pending_monitor_brightness.is_empty());
        state
            .handle_action("brightness-set focused 0.65")
            .expect("focused");
        assert_eq!(state.pending_monitor_brightness, [("B".into(), 0.65)]);
        state.handle_action("brightness-up all 10%").expect("all");
        assert_eq!(state.pending_monitor_brightness.len(), 3);
        assert!(state.pending_power_commands.is_empty());
    }
}
