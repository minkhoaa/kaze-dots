use super::Daemon;
use kaze_core::config::{SettingEdit, SettingsUndo};
use kaze_core::{AppState, Config, DirtyFlags, SettingsStore, ShellContext, SystemEvent};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct SettingsJobs {
    undo: Option<SettingsUndo>,
    preview_section: Option<String>,
    doctor_active: bool,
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
        if section == "accessibility" {
            self.ui.set_accessibility(
                AppState::compute_effective_font_scale(&config),
                config.accessibility.high_contrast,
            );
            dirty = DirtyFlags::ALL;
        }
        let original = std::mem::replace(&mut self.state.config, config);
        let (actions, dirty) = {
            let mut ctx = ShellContext::new(&mut self.state);
            for ext in &mut self.extensions {
                if ext.id() == section {
                    dirty |= ext.on_event(&SystemEvent::ConfigReloaded, &mut ctx);
                }
            }
            (ctx.actions, dirty | ctx.dirty)
        };
        self.state.config = original;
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
                let images = kaze_ext_wallpaper::list_wallpapers(&path)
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
}
