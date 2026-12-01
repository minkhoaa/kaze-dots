use crate::{HyprClient, HyprEvent, HyprEventStream};
use kaze_core::theme::{render_hyprland_lua, PaletteColors};
use kaze_core::{LayoutPreset, MonitorState, WindowGeometry, WorkspaceState};
use kaze_wm::{Capabilities, CompositorBackend, EventStream, Kind, Snapshot, Update, WmAction};
use std::io;

impl CompositorBackend for HyprClient {
    fn kind(&self) -> Kind {
        Kind::Hyprland
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            workspaces: true,
            toplevels: true,
            window_focus: true,
            window_close: true,
            window_minimize: true,
            window_fullscreen: true,
            window_float: true,
            window_pin: true,
            session_exit: true,
            dynamic_layout_rules: true,
            overview_events: true,
            output_management: true,
            ..Default::default()
        }
    }
    fn connect(&self) -> Result<Option<Box<dyn EventStream>>, String> {
        self.connect_event_stream()
            .map(|stream| Some(Box::new(stream) as Box<dyn EventStream>))
            .map_err(|err| err.to_string())
    }
    fn snapshot(&self) -> Result<Option<Snapshot>, String> {
        let snap = self.snapshot().map_err(|err| err.to_string())?;
        Ok(Some(Snapshot {
            windows: self
                .clients(&snap.monitors)
                .map_err(|err| err.to_string())?,
            active_window: self.active_window_address(),
            monitors: snap.monitors,
            workspaces: snap.workspaces,
            active_workspace_id: snap.active_workspace_id,
            focused_monitor: snap.focused_monitor,
        }))
    }
    fn capture_monitors(&self) -> Result<Vec<MonitorState>, String> {
        self.request("j/monitors")
            .and_then(|raw| crate::parse_monitors(&raw))
            .map_err(|err| err.to_string())
    }
    fn windows(&self, monitors: &[MonitorState]) -> Result<Option<Vec<WindowGeometry>>, String> {
        self.clients(monitors)
            .map(Some)
            .map_err(|err| err.to_string())
    }
    fn active_window(&self) -> Option<String> {
        self.active_window_address()
    }
    fn keyboard_layouts(&self) -> Vec<(String, String)> {
        self.active_keyboard_layouts()
    }
    fn lock_keys(&self) -> Option<(bool, bool)> {
        self.active_lock_keys()
    }
    fn perform(&self, action: &WmAction, _: &[WorkspaceState]) -> Result<bool, String> {
        let address = |address: &str| {
            address
                .strip_prefix("0x")
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        };
        let cmd = match action {
            WmAction::Workspace(id) => {
                return self
                    .switch_workspace(*id)
                    .map(|_| true)
                    .map_err(|err| err.to_string())
            }
            WmAction::CycleWorkspace { forward: true, .. } => "workspace e+1".into(),
            WmAction::CycleWorkspace { forward: false, .. } => "workspace e-1".into(),
            WmAction::Focus(id) | WmAction::Close(id) if address(id) => {
                let (lua, legacy) = if matches!(action, WmAction::Focus(_)) {
                    ("focus", "focuswindow")
                } else {
                    ("window.close", "closewindow")
                };
                if self
                    .eval(&format!(
                        "hl.dispatch(hl.dsp.{lua}({{ window = \"address:{id}\" }}))"
                    ))
                    .is_ok_and(|reply| reply.trim() == "ok")
                {
                    return Ok(true);
                }
                return self
                    .dispatch(&format!("{legacy} address:{id}"))
                    .map(|reply| reply.trim() == "ok")
                    .map_err(|err| err.to_string());
            }
            WmAction::Minimize(id) if address(id) => {
                format!("movetoworkspacesilent special:minimized,address:{id}")
            }
            WmAction::Fullscreen => "fullscreen 1".into(),
            WmAction::Floating => "togglefloating".into(),
            WmAction::Pin => "pin".into(),
            WmAction::Exit => "exit".into(),
            _ => return Ok(false),
        };
        self.dispatch(&cmd)
            .map(|_| true)
            .map_err(|err| err.to_string())
    }
    fn output_power(&self, on: bool) -> Result<bool, String> {
        self.dispatch(if on { "dpms on" } else { "dpms off" })
            .map(|_| true)
            .map_err(|err| err.to_string())
    }
    fn apply_layout(&self, preset: LayoutPreset) -> Result<(), String> {
        self.apply_layout_geometry(&preset.hypr_geometry())
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
    fn layer_blur_enabled(&self) -> bool {
        self.request("j/getoption decoration:blur:enabled")
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .is_some_and(|option| {
                option["bool"]
                    .as_bool()
                    .unwrap_or_else(|| option["int"].as_i64() == Some(1))
            })
    }
    fn theme_borders(&self, colors: &PaletteColors) {
        let (_, active, inactive, lua) = render_hyprland_lua(colors);
        if !self
            .eval(&lua)
            .is_ok_and(|reply| !reply.contains("unknown request") && !reply.contains("error"))
        {
            let _ = self.keyword("general:col.active_border", &active);
            let _ = self.keyword("general:col.inactive_border", &inactive);
        }
    }
    fn hide_on_share(&self, rules: &[String], active: bool) {
        self.set_privacy_noscreenshare(rules, active);
    }
}

impl EventStream for HyprEventStream {
    fn read_events(&mut self) -> io::Result<Option<Vec<Update>>> {
        let Some(events) = self.read_events()? else {
            return Ok(None);
        };
        let mut updates = Vec::new();
        let mut full = false;
        let mut windows = false;
        let mut settling = false;
        for event in events {
            full |= event.requires_full_resync();
            match event {
                HyprEvent::WorkspaceV2 { id, name } => updates.push(Update::Workspace(id, name)),
                HyprEvent::Workspace { name } => {
                    if let Ok(id) = name.parse::<i32>() {
                        updates.push(Update::Workspace(id, name));
                    } else {
                        full = true;
                    }
                }
                HyprEvent::FocusedMonV2 {
                    monitor,
                    workspace_id,
                } => updates.push(Update::FocusedMonitor(monitor, Some(workspace_id))),
                HyprEvent::FocusedMon {
                    monitor,
                    workspace_name,
                } => updates.push(Update::FocusedMonitor(monitor, workspace_name.parse().ok())),
                HyprEvent::WindowSettling => settling = true,
                HyprEvent::WindowChanged
                | HyprEvent::WindowGeometryChanged
                | HyprEvent::Fullscreen { .. }
                | HyprEvent::ActiveWindow { .. }
                | HyprEvent::ActiveWindowV2 { .. } => windows = true,
                HyprEvent::ActiveLayout { keyboard, layout } => {
                    updates.push(Update::DeviceKeyboardLayout { keyboard, layout });
                }
                HyprEvent::Other { kind, data } if kind == "custom" => match data.as_str() {
                    "kaze-overview:on" => updates.push(Update::Overview(true)),
                    "kaze-overview:off" => updates.push(Update::Overview(false)),
                    "kaze-lock-keys" => updates.push(Update::LockKeysChanged),
                    "kaze-shift:1:down" | "kaze-shift:1:up" | "kaze-shift:2:down"
                    | "kaze-shift:2:up" => {
                        updates.push(Update::ShiftKey {
                            right: data.starts_with("kaze-shift:2:"),
                            pressed: data.ends_with(":down"),
                        });
                    }
                    _ => {}
                },
                HyprEvent::ConfigReloaded => updates.push(Update::ConfigReloaded),
                HyprEvent::Screencast { active, .. } => updates.push(Update::Screencast(active)),
                _ => {}
            }
        }
        if full {
            updates.insert(0, Update::Resync);
        } else if windows {
            updates.push(Update::Windows);
        }
        if settling {
            updates.push(Update::WindowGeometrySettling);
        }
        Ok(Some(updates))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HyprPaths;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    #[test]
    fn socket_events_forward_layout_lock_keys_and_floating_geometry_changes() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("kaze-hypr-keyboard-{}.sock", std::process::id()));
        let listener = UnixListener::bind(&path)?;
        let mut stream = HyprEventStream::connect(&path).expect("event stream");
        let (mut writer, _) = listener.accept()?;
        writer.write_all(b"activelayout>>qemu-virtual,\nactivelayout>>at-translated-set-2-keyboard, English (US, intl.) \ncustom>>kaze-lock-keys\nchangefloatingmode>>abc,1\n")?;
        assert!(matches!(EventStream::read_events(&mut stream)?.as_deref(),
            Some([Update::Resync, Update::DeviceKeyboardLayout { keyboard: qemu, layout: blank }, Update::DeviceKeyboardLayout { keyboard: at, layout: name }, Update::LockKeysChanged, Update::WindowGeometrySettling])
            if qemu == "qemu-virtual" && blank.is_empty() && at == "at-translated-set-2-keyboard" && name == "English (US, intl.)"));
        writer.write_all(b"custom>>kaze-shift:1:down\ncustom>>kaze-shift:2:up\nresizewindow>>abc\nactivewindowv2>>abc\nfullscreen>>1\n")?;
        assert!(matches!(
            EventStream::read_events(&mut stream)?.as_deref(),
            Some([
                Update::ShiftKey {
                    right: false,
                    pressed: true
                },
                Update::ShiftKey {
                    right: true,
                    pressed: false
                },
                Update::Windows
            ])
        ));
        writer.write_all(b"openwindow>>abc,1,example,title\nchangefloatingmode>>abc,1\n")?;
        assert!(matches!(
            EventStream::read_events(&mut stream)?.as_deref(),
            Some([Update::Resync, Update::WindowGeometrySettling])
        ));
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn layout_and_lock_key_snapshots_read_the_main_keyboard() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("kaze-hypr-devices-{}.sock", std::process::id()));
        let listener = UnixListener::bind(&path)?;
        let client = HyprClient::new(HyprPaths {
            command_sock: path.clone(),
            event_sock: path.clone(),
        });
        let server = std::thread::spawn(move || -> io::Result<()> {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept()?;
                let mut request = String::new();
                stream.read_to_string(&mut request)?;
                assert_eq!(request, "j/devices");
                stream.write_all(br#"{"keyboards":[{"name":"qemu","capsLock":false,"numLock":true,"active_keymap":"English (US)"},{"name":"at","main":true,"capsLock":1,"numLock":false,"active_keymap":" German "}]}"#)?;
            }
            Ok(())
        });
        assert_eq!(client.lock_keys(), Some((true, false)));
        assert_eq!(
            client.keyboard_layouts(),
            [
                ("at".into(), "German".into()),
                ("qemu".into(), "English (US)".into())
            ]
        );
        server.join().expect("mock socket server")?;
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn window_focus_and_close_prefer_lua_and_fall_back_to_legacy_dispatch() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("kaze-hypr-actions-{}.sock", std::process::id()));
        let listener = UnixListener::bind(&path)?;
        let client = HyprClient::new(HyprPaths {
            command_sock: path.clone(),
            event_sock: path.clone(),
        });
        let server = std::thread::spawn(move || -> io::Result<Vec<String>> {
            let mut received = Vec::new();
            for reply in ["ok", "unknown request", "ok"] {
                let (mut stream, _) = listener.accept()?;
                let mut command = String::new();
                stream.read_to_string(&mut command)?;
                received.push(command);
                stream.write_all(reply.as_bytes())?;
            }
            Ok(received)
        });
        assert!(client
            .perform(&WmAction::Focus("0x123".into()), &[])
            .expect("focus"));
        assert!(client
            .perform(&WmAction::Close("0x456".into()), &[])
            .expect("close"));
        assert!(!client
            .perform(&WmAction::Close("bogus".into()), &[])
            .expect("invalid ID"));
        let requests = server.join().expect("mock socket server")?;
        std::fs::remove_file(path)?;
        assert_eq!(
            requests,
            [
                r#"/eval hl.dispatch(hl.dsp.focus({ window = "address:0x123" }))"#,
                r#"/eval hl.dispatch(hl.dsp.window.close({ window = "address:0x456" }))"#,
                "/dispatch closewindow address:0x456",
            ]
        );
        Ok(())
    }
}
