use super::Daemon;
use kaze_core::config::{SettingEdit, SettingsUndo};
use kaze_core::plugin::{valid_id, Permission};
use kaze_core::{AppState, Config, DirtyFlags, SettingsStore, ShellContext, SystemEvent};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct SettingsJobs {
    undo: Option<SettingsUndo>,
    preview_section: Option<String>,
    doctor_active: bool,
    tool_active: bool,
    thumbnails_active: bool,
    thumbnails_queued: Option<PathBuf>,
}

impl Daemon {
    pub(super) fn edit_settings(&mut self, edit: SettingEdit) {
        let result = self
            .settings_path
            .as_deref()
            .ok_or_else(|| "settings path unavailable".to_string())
            .and_then(|path| SettingsStore::edit(&self.config_path, path, edit));
        let error = match result {
            Ok(undo) => {
                if undo.is_some() {
                    self.settings_jobs.undo = undo;
                }
                self.reload_config().err()
            }
            Err(error) => Some(error),
        };
        self.restore_settings_preview();
        self.sync_settings_status(error);
    }

    pub(super) fn undo_settings(&mut self) {
        let result = match (&self.settings_path, &self.settings_jobs.undo) {
            (Some(path), Some(undo)) => SettingsStore::undo(&self.config_path, path, undo),
            _ => return,
        };
        let error = match result {
            Ok(()) => {
                self.settings_jobs.undo = None;
                self.reload_config().err()
            }
            Err(error) => Some(error),
        };
        self.sync_settings_status(error);
    }

    pub(super) fn sync_settings_status(&mut self, error: Option<String>) {
        let config = Config::validate_file(&self.config_path);
        let mut warnings = config
            .warnings
            .iter()
            .chain(&config.errors)
            .take(32)
            .map(|issue| format!("{}: {}", issue.path, issue.message))
            .collect::<Vec<_>>();
        warnings.extend(
            self.theme_jobs
                .statuses()
                .into_iter()
                .filter(|status| !status.ok)
                .take(32)
                .map(|status| format!("{}: {}", status.id, status.message)),
        );
        let themes = kaze_core::ResolvedPalette::available_names(
            self.state.config.theme.palettes_dir.as_deref(),
        );
        let templates = kaze_ext_theming::TemplateEngine::from_env()
            .map(|engine| engine.available_templates())
            .unwrap_or_default();
        self.dispatch_system_event(SystemEvent::SettingsStatus {
            warnings,
            error,
            can_undo: self.settings_jobs.undo.is_some(),
            themes,
            templates,
        });
    }

    pub(super) fn preview_setting(&mut self, edit: SettingEdit) {
        let Some(section) = edit.key.first().map(String::as_str) else {
            return;
        };
        if !matches!(
            section,
            "accessibility" | "bar" | "island" | "dock" | "corners"
        ) {
            return;
        }
        if let Ok(config) = edit.preview(&self.state.config) {
            self.settings_jobs.preview_section = Some(section.to_string());
            self.draw_settings_preview(config, section);
        }
    }

    fn restore_settings_preview(&mut self) {
        if let Some(section) = self.settings_jobs.preview_section.take() {
            self.draw_settings_preview(self.state.config.clone(), &section);
        }
    }

    fn draw_settings_preview(&mut self, config: Config, section: &str) {
        let mut dirty = DirtyFlags::NONE;
        let original_scale = self.state.effective_font_scale;
        let original_design = self.state.design.clone();
        if section == "accessibility" {
            let scale = AppState::compute_effective_font_scale(&config);
            self.ui
                .set_accessibility(scale, config.accessibility.high_contrast);
            self.state.effective_font_scale = scale;
            dirty = DirtyFlags::ALL;
        }
        let original = std::mem::replace(&mut self.state.config, config);
        self.state.refresh_design();
        let (actions, dirty) = {
            let mut ctx = ShellContext::new(&mut self.state);
            for ext in &mut self.extensions {
                if ext.id() == section || (section == "accessibility" && ext.id() == "bar") {
                    dirty |= ext.on_event(&SystemEvent::ConfigReloaded, &mut ctx);
                }
            }
            (ctx.actions, dirty | ctx.dirty)
        };
        self.state.config = original;
        self.state.design = original_design;
        self.state.effective_font_scale = original_scale;
        self.execute_actions(actions);
        if !dirty.is_empty() {
            self.sync_ui_surfaces(dirty);
        }
    }

    pub(super) fn run_settings_doctor(&mut self) {
        if self.settings_jobs.doctor_active {
            return;
        }
        let sender = self.event_tx.clone();
        let config = self.config_path.clone();
        self.settings_jobs.doctor_active = std::thread::Builder::new()
            .name("kaze-settings-doctor".into())
            .spawn(move || {
                let result = std::env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe)
                        .args(["doctor", "--offline", "--config"])
                        .arg(config)
                        .output()
                });
                let lines = match result {
                    Ok(output) => String::from_utf8_lossy(&output.stdout)
                        .lines()
                        .chain(String::from_utf8_lossy(&output.stderr).lines())
                        .take(32)
                        .map(str::to_string)
                        .collect(),
                    Err(error) => vec![format!("doctor: {error}")],
                };
                let _ = sender.send(SystemEvent::SettingsDiagnostics(lines));
            })
            .is_ok();
    }

    pub(super) fn finish_settings_doctor(&mut self) {
        self.settings_jobs.doctor_active = false;
    }

    pub(super) fn load_settings_thumbnails(&mut self, path: PathBuf) {
        if self.settings_jobs.thumbnails_active {
            self.settings_jobs.thumbnails_queued = Some(path);
            return;
        }
        let sender = self.event_tx.clone();
        self.settings_jobs.thumbnails_active = std::thread::Builder::new()
            .name("kaze-thumbnails".into())
            .spawn(move || {
                let expanded = kaze_ext_wallpaper::expand_tilde_path(&path);
                let images = kaze_ext_wallpaper::list_wallpapers(&expanded)
                    .into_iter()
                    .take(32)
                    .filter_map(|file| {
                        let (width, height, pixels) =
                            kaze_ext_wallpaper::wallpaper_thumbnail(&file).ok()?;
                        Some((file, width, height, pixels.into()))
                    })
                    .collect();
                let _ = sender.send(SystemEvent::SettingsThumbnails {
                    directory: path,
                    images,
                });
            })
            .is_ok();
    }

    pub(super) fn finish_settings_thumbnails(&mut self) {
        self.settings_jobs.thumbnails_active = false;
        if let Some(next) = self
            .settings_jobs
            .thumbnails_queued
            .take()
            .filter(|_| self.ui.has_settings_window())
        {
            self.load_settings_thumbnails(next);
        }
    }

    pub(super) fn run_settings_tool(&mut self, args: Vec<String>) {
        let refresh_plugins = match validate_tool_args(&args) {
            Ok(is_plugin) => is_plugin,
            Err(err) => {
                self.sync_settings_status(Some(err));
                return;
            }
        };
        if self.settings_jobs.tool_active {
            return;
        }
        let sender = self.event_tx.clone();
        match std::thread::Builder::new()
            .name("kaze-settings-tool".into())
            .spawn(move || {
                let error = run_tool_command(&args).err();
                let _ = sender.send(SystemEvent::SettingsToolDone {
                    refresh_plugins,
                    error,
                });
            }) {
            Ok(_) => self.settings_jobs.tool_active = true,
            Err(err) => self.sync_settings_status(Some(format!("tool spawn failed: {err}"))),
        }
    }

    pub(super) fn finish_settings_tool(&mut self, refresh_plugins: bool, error: Option<String>) {
        self.settings_jobs.tool_active = false;
        let error = if error.is_none() && refresh_plugins {
            self.refresh_plugins(None).err()
        } else {
            error
        };
        self.sync_settings_status(error);
    }
}

pub(super) fn validate_tool_args(args: &[String]) -> Result<bool, String> {
    let raw: Vec<&str> = args.iter().map(String::as_str).collect();
    match raw.as_slice() {
        ["greeter-sync"] => Ok(false),
        ["plugin", "enable" | "disable" | "remove", id] if valid_id(id) => Ok(true),
        ["plugin", "reload", id] if *id == "all" || valid_id(id) => Ok(true),
        ["plugin", "enable", id, "--grant", perms]
            if valid_id(id)
                && !perms.is_empty()
                && perms
                    .split(',')
                    .all(|perm| Permission::parse(perm).is_some()) =>
        {
            Ok(true)
        }
        _ => Err("disallowed settings tool command".into()),
    }
}

fn run_tool_command(args: &[String]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("current_exe: {err}"))?;
    let output = std::process::Command::new(exe)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|err| format!("spawn failed: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(summarize_tool_failure(&output))
    }
}

fn summarize_tool_failure(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .find(|line| !line.is_empty());
    match line {
        Some(msg) => truncate_chars(msg, 160),
        None => match output.status.code() {
            Some(code) => format!("command exited with status {code}"),
            None => "command terminated by signal".into(),
        },
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn args(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| (*s).into()).collect()
    }

    #[test]
    fn font_scale_override_changes_pixels_on_vertical_and_horizontal_bars() {
        use kaze_core::{KazeExtension, OutputInfo};
        let mut renderer = kaze_ui::render::Renderer::new("DejaVu Sans");
        let mut bar = kaze_ext_bar::BarExtension::new();
        let mut state = AppState::new(Config::default());
        state.outputs.insert(
            "Virtual-1".into(),
            OutputInfo {
                name: "Virtual-1".into(),
                width: 1920,
                height: 1080,
                scale: 1,
                ..Default::default()
            },
        );
        bar.on_init(&mut ShellContext::new(&mut state));
        let dir = std::env::temp_dir().join(format!("kaze-bar-scale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("fixture directory");
        let base = dir.join("config.toml");
        let overlay = dir.join("settings.toml");
        let mut draw = |raw, expected| {
            SettingsStore::set_override(&base, &overlay, "accessibility.font_scale", raw)
                .expect("set override");
            state.config = Config::load_layered(&base, Some(&overlay)).expect("reload override");
            state.effective_font_scale = AppState::compute_effective_font_scale(&state.config);
            assert_eq!(state.effective_font_scale, expected);
            renderer.set_accessibility(state.effective_font_scale, false);
            bar.on_event(
                &SystemEvent::ConfigReloaded,
                &mut ShellContext::new(&mut state),
            );
            let spec = &bar.surfaces()[0];
            let width = if spec.width == 0 { 1920 } else { spec.width };
            let height = if spec.height == 0 { 1080 } else { spec.height };
            assert!((1..=1920).contains(&width) && (1..=1080).contains(&height));
            let mut pixels = vec![0; (width * height * 4) as usize];
            renderer.render_spec(spec, width, height, 1, &mut pixels);
            (width, height, pixels)
        };
        for position in ["left", "top"] {
            std::fs::write(&base, format!("[bar]\nposition = '{position}'\n"))
                .expect("base config");
            let (width, height, small) = draw("0.75", 0.75);
            let (large_width, large_height, large) = draw("2.0", 2.0);
            assert_eq!((width, height), (large_width, large_height));
            assert!(
                small != large,
                "font scale must alter the {position} bar buffer"
            );
            draw("0.05", 0.75);
            draw("10.0", 2.0);
        }
        std::fs::remove_dir_all(dir).expect("remove fixtures");
    }

    #[test]
    fn validates_allowed_and_rejected_tool_commands() {
        assert_eq!(validate_tool_args(&args(&["greeter-sync"])), Ok(false));
        assert_eq!(
            validate_tool_args(&args(&["plugin", "enable", "weather-mini"])),
            Ok(true)
        );
        assert_eq!(
            validate_tool_args(&args(&["plugin", "disable", "weather-mini"])),
            Ok(true)
        );
        assert_eq!(
            validate_tool_args(&args(&["plugin", "reload", "weather-mini"])),
            Ok(true)
        );
        assert_eq!(
            validate_tool_args(&args(&["plugin", "reload", "all"])),
            Ok(true)
        );
        assert_eq!(
            validate_tool_args(&args(&["plugin", "remove", "weather-mini"])),
            Ok(true)
        );
        assert_eq!(
            validate_tool_args(&args(&[
                "plugin",
                "enable",
                "weather-mini",
                "--grant",
                "http,ipc"
            ])),
            Ok(true)
        );

        for bad in [
            args(&[]),
            args(&["greeter-sync", "--target", "/tmp/evil"]),
            args(&["plugin", "install", "/tmp/evil"]),
            args(&["plugin", "list"]),
            args(&["plugin", "enable", "../evil"]),
            args(&["plugin", "remove", "BadUpper"]),
            args(&["plugin", "remove", ""]),
            args(&["plugin", "enable", "weather-mini", "--grant", ""]),
            args(&["plugin", "enable", "weather-mini", "--grant", "http,"]),
            args(&["plugin", "enable", "weather-mini", "--grant", "bogus"]),
            args(&["daemon"]),
        ] {
            assert!(
                validate_tool_args(&bad).is_err(),
                "expected err for {bad:?}"
            );
        }
    }

    #[test]
    fn summarizes_and_truncates_tool_failure_output() {
        let out = std::process::Output {
            status: std::process::ExitStatus::from_raw(1 << 8),
            stdout: b"stdout fallback\n".to_vec(),
            stderr: b"\n  kaze-shell greeter-sync: permission denied on /var/cache/kaze-greeter\nsecond line\n".to_vec(),
        };
        assert_eq!(
            summarize_tool_failure(&out),
            "kaze-shell greeter-sync: permission denied on /var/cache/kaze-greeter"
        );

        let long_utf8 = "L\u{1ed7}i ".repeat(60);
        let truncated = truncate_chars(&long_utf8, 40);
        assert_eq!(truncated.chars().count(), 40);
        assert!(truncated.ends_with("..."));

        let empty = std::process::Output {
            status: std::process::ExitStatus::from_raw(2 << 8),
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        assert_eq!(
            summarize_tool_failure(&empty),
            "command exited with status 2"
        );
    }
}
