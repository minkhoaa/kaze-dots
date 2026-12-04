use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Thresholds {
    pub start: Option<u32>,
    pub end: Option<u32>,
}

impl Thresholds {
    pub fn restrictive(self) -> bool {
        if self.start == Some(95) && self.end == Some(100) {
            return false;
        }
        self.start.is_some_and(|start| (1..100).contains(&start))
            || self.end.is_some_and(|end| end < 100)
    }
}

fn plain(component: &str) -> bool {
    !component.is_empty()
        && !matches!(component, "." | "..")
        && component
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-.:".contains(&byte))
}

fn supply(native_path: &str) -> Option<&str> {
    if plain(native_path) {
        return Some(native_path);
    }
    if !native_path.starts_with("/sys/")
        || native_path
            .split('/')
            .any(|part| matches!(part, "." | ".."))
    {
        return None;
    }
    let path = Path::new(native_path);
    let component = path.file_name()?.to_str()?;
    (path.parent()?.file_name()? == "power_supply" && plain(component)).then_some(component)
}

pub fn read_thresholds(native_path: &str, root: &Path) -> Thresholds {
    let Some(component) = supply(native_path) else {
        return Thresholds::default();
    };
    let path = root.join(component);
    let active = std::fs::read_to_string(path.join("charge_types")).ok();
    if let Some(active) = active
        .as_deref()
        .and_then(|text| text.split_once('[')?.1.split_once(']').map(|parts| parts.0))
    {
        if active != "Custom" {
            return Thresholds::default();
        }
    }
    let read = |name| {
        std::fs::read_to_string(path.join(name))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|value| *value <= 100)
    };
    Thresholds {
        start: read("charge_control_start_threshold"),
        end: read("charge_control_end_threshold"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_resolved_under_the_class_root() {
        assert_eq!(supply("BAT0"), Some("BAT0"));
        assert_eq!(supply("/sys/devices/x/power_supply/BAT1"), Some("BAT1"));
        assert_eq!(supply("/sys/../power_supply/BAT1"), None);
        assert_eq!(supply("/tmp/power_supply/BAT1"), None);
        assert_eq!(supply("/sys/devices/x/BAT1"), None);
    }

    #[test]
    fn custom_mode_and_thresholds_are_validated() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("BAT0");
        std::fs::create_dir(&path)?;
        std::fs::write(path.join("charge_control_start_threshold"), "49\n")?;
        std::fs::write(path.join("charge_control_end_threshold"), "101\n")?;
        std::fs::write(path.join("charge_types"), "[Standard] Custom\n")?;
        assert_eq!(read_thresholds("BAT0", root.path()), Thresholds::default());
        std::fs::write(path.join("charge_types"), "Standard [Custom]\n")?;
        assert_eq!(
            read_thresholds("BAT0", root.path()),
            Thresholds {
                start: Some(49),
                end: None
            }
        );
        Ok(())
    }
}
