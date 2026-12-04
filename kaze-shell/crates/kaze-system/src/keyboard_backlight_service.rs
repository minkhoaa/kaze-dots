use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, Proxy};

pub const UPOWER_BUS_NAME: &str = "org.freedesktop.UPower";
pub const UPOWER_PATH: &str = "/org/freedesktop/UPower";
pub const UPOWER_INTERFACE: &str = "org.freedesktop.UPower";
pub const KBD_BACKLIGHT_INTERFACE: &str = "org.freedesktop.UPower.KbdBacklight";
pub const KBD_BACKLIGHT_PATH_PREFIX: &str = "/org/freedesktop/UPower/KbdBacklight/";
pub const KBD_BACKLIGHT_STEP_PERCENT: i32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardBacklightDevice {
    pub path: String,
    pub brightness: i32,
    pub max_brightness: i32,
}

pub fn is_kbd_backlight_path(path: &str) -> bool {
    path.starts_with(KBD_BACKLIGHT_PATH_PREFIX)
}

pub fn keyboard_backlight_step_quanta(step_percent: i32, max_brightness: i32) -> i32 {
    if step_percent == 0 {
        return 0;
    }
    let percent = step_percent.abs();
    let magnitude = ((f64::from(percent) / 100.0) * f64::from(max_brightness))
        .round()
        .max(1.0) as i32;
    if step_percent > 0 {
        magnitude
    } else {
        -magnitude
    }
}

pub fn percent_to_raw(percent: i32, max_brightness: i32) -> i32 {
    let raw = ((f64::from(percent) / 100.0) * f64::from(max_brightness)).round() as i32;
    raw.clamp(0, max_brightness.max(0))
}

#[derive(Default)]
pub struct KeyboardBacklightService {
    devices: Vec<KeyboardBacklightDevice>,
    brightness: i32,
    max_brightness: i32,
    on_change: Option<Box<dyn FnMut() + Send>>,
}

impl KeyboardBacklightService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn brightness(&self) -> i32 {
        self.brightness
    }

    pub fn max_brightness(&self) -> i32 {
        self.max_brightness
    }

    pub fn available(&self) -> bool {
        !self.devices.is_empty()
    }

    pub fn devices(&self) -> &[KeyboardBacklightDevice] {
        &self.devices
    }

    pub fn set_change_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.on_change = Some(Box::new(callback));
    }

    pub fn set_devices(&mut self, mut devices: Vec<KeyboardBacklightDevice>) {
        devices.retain(|device| device.max_brightness >= 0);
        for device in &mut devices {
            device.brightness = device.brightness.clamp(0, device.max_brightness);
        }
        self.devices = devices;
        if let Some(first) = self.devices.first() {
            self.brightness = first.brightness;
            self.max_brightness = first.max_brightness;
        } else {
            self.brightness = 0;
            self.max_brightness = 0;
        }
    }

    pub fn on_brightness_changed(&mut self, device_path: &str, value: i32) -> bool {
        let Some(device) = self.devices.iter_mut().find(|d| d.path == device_path) else {
            return false;
        };
        let clamped = value.clamp(0, device.max_brightness);
        if device.brightness == clamped {
            return false;
        }
        device.brightness = clamped;
        let snapshot = device.clone();
        self.publish_brightness(&snapshot);
        true
    }

    fn publish_brightness(&mut self, device: &KeyboardBacklightDevice) {
        self.brightness = device.brightness;
        self.max_brightness = device.max_brightness;
        if let Some(callback) = self.on_change.as_mut() {
            callback();
        }
    }

    pub fn apply_brightness_with<F>(&mut self, mut apply: F, targets: &[i32]) -> bool
    where
        F: FnMut(&str, i32) -> bool,
    {
        let mut success = true;
        let mut last_changed: Option<KeyboardBacklightDevice> = None;
        for (device, &target) in self.devices.iter_mut().zip(targets.iter()) {
            let clamped = target.clamp(0, device.max_brightness);
            if !apply(&device.path, clamped) {
                success = false;
                continue;
            }
            if device.brightness != clamped {
                device.brightness = clamped;
                last_changed = Some(device.clone());
            }
        }
        if let Some(changed) = last_changed {
            self.publish_brightness(&changed);
        }
        success
    }

    pub fn targets_for_percent(&self, percent: i32) -> Vec<i32> {
        self.devices
            .iter()
            .map(|d| percent_to_raw(percent, d.max_brightness))
            .collect()
    }

    pub fn targets_for_adjust(&self, step_percent: i32) -> Vec<i32> {
        self.devices
            .iter()
            .map(|d| {
                (d.brightness + keyboard_backlight_step_quanta(step_percent, d.max_brightness))
                    .clamp(0, d.max_brightness)
            })
            .collect()
    }

    pub fn targets_for_toggle(&self) -> Vec<i32> {
        self.devices
            .iter()
            .map(|d| {
                if d.brightness > 0 {
                    0
                } else {
                    d.max_brightness
                }
            })
            .collect()
    }

    pub async fn rescan_devices_dbus(&mut self, connection: &Connection) -> zbus::Result<()> {
        let upower = Proxy::new(connection, UPOWER_BUS_NAME, UPOWER_PATH, UPOWER_INTERFACE).await?;
        let paths: Vec<OwnedObjectPath> = upower.call("EnumerateKbdBacklights", &()).await?;
        let mut devices = Vec::with_capacity(paths.len());
        for path in paths {
            let Ok(proxy) = Proxy::new(
                connection,
                UPOWER_BUS_NAME,
                path.as_str(),
                KBD_BACKLIGHT_INTERFACE,
            )
            .await
            else {
                continue;
            };
            let Ok(max_brightness) = proxy.call::<_, _, i32>("GetMaxBrightness", &()).await else {
                continue;
            };
            let Ok(brightness) = proxy.call::<_, _, i32>("GetBrightness", &()).await else {
                continue;
            };
            if max_brightness < 0 {
                continue;
            }
            devices.push(KeyboardBacklightDevice {
                path: path.to_string(),
                brightness: brightness.clamp(0, max_brightness),
                max_brightness,
            });
        }
        self.set_devices(devices);
        Ok(())
    }

    pub async fn set_targets_dbus(&mut self, connection: &Connection, targets: &[i32]) -> bool {
        let mut success = true;
        let mut last_changed: Option<KeyboardBacklightDevice> = None;
        for (device, &target) in self.devices.iter_mut().zip(targets.iter()) {
            let clamped = target.clamp(0, device.max_brightness);
            let call_ok = match Proxy::new(
                connection,
                UPOWER_BUS_NAME,
                device.path.as_str(),
                KBD_BACKLIGHT_INTERFACE,
            )
            .await
            {
                Ok(proxy) => proxy
                    .call::<_, _, ()>("SetBrightness", &(clamped,))
                    .await
                    .is_ok(),
                Err(_) => false,
            };
            if !call_ok {
                success = false;
                continue;
            }
            if device.brightness != clamped {
                device.brightness = clamped;
                last_changed = Some(device.clone());
            }
        }
        if let Some(changed) = last_changed {
            self.publish_brightness(&changed);
        }
        success
    }

    pub fn handle_ipc_command<F>(&mut self, command: &str, args: &str, apply: F) -> String
    where
        F: FnMut(&str, i32) -> bool,
    {
        match command {
            "keyboard-backlight-set" => {
                let parts: Vec<&str> = args.split_whitespace().collect();
                if parts.len() != 1 {
                    return "error: keyboard-backlight-set requires <value>\n".to_string();
                }
                let Ok(value) = parts[0].parse::<i32>() else {
                    return "error: invalid keyboard backlight value (use 0-100 for percentage)\n"
                        .to_string();
                };
                if !(0..=100).contains(&value) {
                    return "error: invalid keyboard backlight value (use 0-100 for percentage)\n"
                        .to_string();
                }
                if !self.available() {
                    return "error: keyboard backlight unavailable\n".to_string();
                }
                let targets = self.targets_for_percent(value);
                if self.apply_brightness_with(apply, &targets) {
                    "ok\n".to_string()
                } else {
                    "error: failed to set keyboard backlight\n".to_string()
                }
            }
            "keyboard-backlight-up" | "keyboard-backlight-down" | "keyboard-backlight-toggle" => {
                if !args.trim().is_empty() {
                    return format!("error: {command} takes no arguments\n");
                }
                if !self.available() {
                    return "error: keyboard backlight unavailable\n".to_string();
                }
                let targets = match command {
                    "keyboard-backlight-up" => self.targets_for_adjust(KBD_BACKLIGHT_STEP_PERCENT),
                    "keyboard-backlight-down" => {
                        self.targets_for_adjust(-KBD_BACKLIGHT_STEP_PERCENT)
                    }
                    _ => self.targets_for_toggle(),
                };
                if self.apply_brightness_with(apply, &targets) {
                    "ok\n".to_string()
                } else {
                    "error: failed to set keyboard backlight\n".to_string()
                }
            }
            _ => format!("error: unknown command {command}\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_step_quanta_and_handles_ipc_commands() {
        assert!(is_kbd_backlight_path(
            "/org/freedesktop/UPower/KbdBacklight/kbd_backlight"
        ));
        assert!(!is_kbd_backlight_path(
            "/org/freedesktop/UPower/devices/bat0"
        ));
        assert_eq!(keyboard_backlight_step_quanta(5, 3), 1);
        assert_eq!(keyboard_backlight_step_quanta(-5, 3), -1);
        assert_eq!(keyboard_backlight_step_quanta(5, 255), 13);

        let mut service = KeyboardBacklightService::new();
        service.set_devices(vec![KeyboardBacklightDevice {
            path: "/org/freedesktop/UPower/KbdBacklight/0".to_string(),
            brightness: 1,
            max_brightness: 3,
        }]);
        assert!(service.available());

        let mut written = Vec::new();
        let reply = service.handle_ipc_command("keyboard-backlight-up", "", |p, v| {
            written.push((p.to_string(), v));
            true
        });
        assert_eq!(reply, "ok\n");
        assert_eq!(service.brightness(), 2);
        assert_eq!(
            written,
            vec![("/org/freedesktop/UPower/KbdBacklight/0".to_string(), 2)]
        );

        assert_eq!(
            service.handle_ipc_command("keyboard-backlight-toggle", "", |_, _| true),
            "ok\n"
        );
        assert_eq!(service.brightness(), 0);
        assert_eq!(
            service.handle_ipc_command("keyboard-backlight-set", "150", |_, _| true),
            "error: invalid keyboard backlight value (use 0-100 for percentage)\n"
        );
    }
}
