use crate::config_types::Config;
use toml::{Table, Value};

pub fn serialize(config: &Config) -> Result<Table, toml::ser::Error> {
    let mut root = config.to_table()?;
    root.entry("plugin_settings".to_owned())
        .or_insert_with(|| Value::Table(Table::new()));
    if let Some(bars) = root.get_mut("bar").and_then(Value::as_table_mut) {
        for bar in bars
            .iter_mut()
            .filter_map(|(_, value)| value.as_table_mut())
        {
            flatten_monitor_overrides(bar);
        }
    }
    Ok(root)
}

fn flatten_monitor_overrides(bar: &mut Table) {
    let Some(Value::Table(overrides)) = bar.remove("monitor") else {
        return;
    };
    let mut monitors = Table::new();
    for (name, entry) in overrides {
        let Value::Table(mut monitor) = entry else {
            continue;
        };
        let name = match monitor.remove("match") {
            Some(Value::String(name)) => name,
            _ => name,
        };
        if name.is_empty() {
            continue;
        }

        if let Some(radius) = monitor.get("radius").and_then(Value::as_integer) {
            for corner in [
                "radius_top_left",
                "radius_top_right",
                "radius_bottom_left",
                "radius_bottom_right",
            ] {
                if !monitor.contains_key(corner) {
                    monitor.insert(corner.to_owned(), Value::Integer(radius));
                }
            }
        }
        for key in ["capsule_padding", "capsule_opacity"] {
            if let Some(Value::Float(value)) = monitor.get_mut(key) {
                *value = f64::from(*value as f32);
            }
        }

        if let Some(Value::Table(zone)) = monitor.get_mut("dead_zone") {
            if let Some(Value::Table(base_zone)) = bar.get("dead_zone") {
                for (key, value) in base_zone {
                    if !zone.contains_key(key) {
                        zone.insert(key.clone(), value.clone());
                    }
                }
            }
            if zone
                .get("actions")
                .and_then(Value::as_table)
                .is_some_and(Table::is_empty)
            {
                zone.remove("actions");
            }
        }
        for (key, value) in bar.iter() {
            if key != "position" && !monitor.contains_key(key) {
                monitor.insert(key.clone(), value.clone());
            }
        }
        monitor.insert("match".to_owned(), Value::String(name.clone()));
        monitors.insert(name, Value::Table(monitor));
    }
    bar.insert("monitor".to_owned(), Value::Table(monitors));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn effective_export_flattens_bar_monitors_with_override_precedence(
    ) -> Result<(), Box<dyn Error>> {
        let source: Table = r##"
[bar.panel]
position = 'bottom'
thickness = 60
radius = 16
radius_top_left = 9
capsule_border = '#112233'
[bar.panel.actions]
right = 'none'
[bar.panel.dead_zone]
click_through = true
[bar.panel.dead_zone.actions]
left = 'none'
right = 'media toggle'

[bar.panel.monitor.dp]
match = 'DP-2'
radius = 8
radius_top_right = 0
capsule_border = ''
capsule_opacity = 0.3
start = []
[bar.panel.monitor.dp.dead_zone.actions]
left = 'exec true'

[bar.panel.monitor.HDMI-A-1]
position = 'left'
[bar.panel.monitor.HDMI-A-1.dead_zone]
click_through = false
"##
        .parse()?;
        let config = Config::from_table(source)?;
        let root = serialize(&config)?;
        let bar = &root["bar"]["panel"];
        assert_eq!(bar["position"].as_str(), Some("bottom"));
        assert_eq!(bar["radius_top_left"].as_integer(), Some(9));
        assert_eq!(bar["capsule_border"].as_str(), Some("#112233"));
        assert!(bar["monitor"].get("dp").is_none());

        let dp = &bar["monitor"]["DP-2"];
        assert_eq!(dp["match"].as_str(), Some("DP-2"));
        assert_eq!(dp["thickness"].as_integer(), Some(60));
        assert_eq!(dp["radius"].as_integer(), Some(8));
        assert_eq!(dp["radius_top_left"].as_integer(), Some(8));
        assert_eq!(dp["radius_top_right"].as_integer(), Some(0));
        assert_eq!(dp["radius_bottom_left"].as_integer(), Some(8));
        assert_eq!(dp["radius_bottom_right"].as_integer(), Some(8));
        assert!(dp.get("position").is_none());
        assert_eq!(dp["capsule_border"].as_str(), Some(""));
        assert_eq!(dp["capsule_opacity"].as_float(), Some(f64::from(0.3_f32)));
        assert_eq!(dp["start"], Value::Array(Vec::new()));
        assert_eq!(dp["actions"]["right"].as_str(), Some("none"));
        assert_eq!(dp["dead_zone"]["click_through"].as_bool(), Some(true));
        assert_eq!(
            dp["dead_zone"]["actions"]["left"].as_str(),
            Some("exec true")
        );
        assert!(dp["dead_zone"]["actions"].get("right").is_none());

        let hdmi = &bar["monitor"]["HDMI-A-1"];
        assert_eq!(hdmi["position"].as_str(), Some("left"));
        assert_eq!(hdmi["radius_top_left"].as_integer(), Some(9));
        assert_eq!(hdmi["capsule_border"].as_str(), Some("#112233"));
        assert_eq!(hdmi["dead_zone"]["click_through"].as_bool(), Some(false));
        assert_eq!(
            hdmi["dead_zone"]["actions"]["right"].as_str(),
            Some("media toggle")
        );
        Ok(())
    }

    #[test]
    fn export_preserves_ordered_placements_and_plugin_setting_types() -> Result<(), Box<dyn Error>>
    {
        let source: Table = r#"
[bar]
order = ['two', 'one']
[bar.one]
position = 'left'
[bar.two]
position = 'right'

[widget.status]
type = 'local/meter:status'
labels = ['one', 'two']
[widget.status.actions]
left = 'none'

[desktop_widgets]
widget_order = ['second', 'first']
[desktop_widgets.widget.first]
type = 'clock'
[desktop_widgets.widget.second]
type = 'local/meter:desktop'
output = 'DP-1'
cx = 34.5
flip_x = true
[desktop_widgets.widget.second.settings]
headers = { a = 'alpha' }

[lockscreen_widgets]
enabled = true
[lockscreen_widgets.widget.clock]
type = 'clock'

[plugin_settings.'local/meter']
labels = ['one', 'two']
headers = { a = 'alpha', z = 'omega' }
"#
        .parse()?;
        let root = serialize(&Config::from_table(source)?)?;
        assert_eq!(root["bar"]["order"][0].as_str(), Some("two"));
        assert_eq!(root["bar"]["order"][1].as_str(), Some("one"));
        let desktop = &root["desktop_widgets"];
        assert_eq!(desktop["widget_order"][0].as_str(), Some("second"));
        assert_eq!(desktop["widget_order"][1].as_str(), Some("first"));
        let second = &desktop["widget"]["second"];
        assert_eq!(second["output"].as_str(), Some("DP-1"));
        assert_eq!(second["cx"].as_float(), Some(34.5));
        assert_eq!(second["flip_x"].as_bool(), Some(true));
        assert!(second.get("flip_y").is_none());
        assert_eq!(second["settings"]["headers"]["a"].as_str(), Some("alpha"));
        assert_eq!(
            root["lockscreen_widgets"]["widget"]["clock"]["type"].as_str(),
            Some("clock")
        );
        assert_eq!(root["widget"]["status"]["labels"][1].as_str(), Some("two"));
        assert_eq!(
            root["widget"]["status"]["actions"]["left"].as_str(),
            Some("none")
        );
        let plugin = &root["plugin_settings"]["local/meter"];
        assert_eq!(plugin["headers"]["z"].as_str(), Some("omega"));
        assert_eq!(plugin["labels"][0].as_str(), Some("one"));
        Ok(())
    }
}
