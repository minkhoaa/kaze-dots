use kaze_theme::builtin_palettes::builtin_palettes;

use crate::dialogs::FileDialog;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupStep {
    Welcome,
    Appearance,
    Bar,
    Plugins,
    Complete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupWizardAction {
    OpenFileDialog,
    FileSelected(String),
    FileCancelled,
    PaletteSelected(String),
    ThemeModeSelected(String),
    WallpaperColorsToggled(bool),
    Finish,
    Cancel,
    None,
}

#[derive(Clone, Debug)]
pub struct SetupWizard {
    step: SetupStep,
    completed: bool,
    pub open: bool,
    pub wallpaper: String,
    pub theme_mode: String,
    pub color_scheme: String,
    pub use_wallpaper_colors: bool,
    pub file_dialog: FileDialog,
}

impl Default for SetupWizard {
    fn default() -> Self {
        let default_palette = builtin_palettes()
            .first()
            .map_or("Kanagawa", |palette| palette.name)
            .to_owned();
        Self {
            step: SetupStep::Welcome,
            completed: false,
            open: true,
            wallpaper: String::new(),
            theme_mode: "dark".to_owned(),
            color_scheme: default_palette,
            use_wallpaper_colors: false,
            file_dialog: FileDialog::default(),
        }
    }
}

impl SetupWizard {
    pub fn available_palettes() -> Vec<&'static str> {
        builtin_palettes()
            .iter()
            .map(|palette| palette.name)
            .collect()
    }

    pub fn step(&self) -> SetupStep {
        self.step
    }

    pub fn completed(&self) -> bool {
        self.completed
    }

    pub fn next(&mut self) {
        self.step = match self.step {
            SetupStep::Welcome => SetupStep::Appearance,
            SetupStep::Appearance => SetupStep::Bar,
            SetupStep::Bar => SetupStep::Plugins,
            SetupStep::Plugins => SetupStep::Complete,
            SetupStep::Complete => SetupStep::Complete,
        };
        self.completed = self.step == SetupStep::Complete;
    }

    pub fn back(&mut self) {
        self.step = match self.step {
            SetupStep::Welcome => SetupStep::Welcome,
            SetupStep::Appearance => SetupStep::Welcome,
            SetupStep::Bar => SetupStep::Appearance,
            SetupStep::Plugins => SetupStep::Bar,
            SetupStep::Complete => SetupStep::Plugins,
        };
        self.completed = false;
    }

    pub fn open_wallpaper_browser(&mut self, directory: impl Into<String>, entries: Vec<String>) {
        self.file_dialog.directory = directory.into();
        self.file_dialog.entries = entries;
        self.file_dialog.selected = None;
        self.file_dialog.open = true;
        self.open = true;
    }

    pub fn select_palette(&mut self, name: &str) -> bool {
        let Some(matched) = builtin_palettes()
            .iter()
            .find(|palette| palette.name.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        self.color_scheme = matched.name.to_owned();
        self.use_wallpaper_colors = false;
        true
    }

    pub fn handle_hit(&mut self, hit_id: &str) -> SetupWizardAction {
        match hit_id {
            "browse" => {
                self.file_dialog.open = true;
                self.open = true;
                SetupWizardAction::OpenFileDialog
            }
            "file-dialog:cancel" => {
                self.file_dialog.open = false;
                self.open = true;
                SetupWizardAction::FileCancelled
            }
            "file-dialog:apply" => {
                if let Some(selected) = self.file_dialog.accept() {
                    let full = if self.file_dialog.directory.is_empty() || selected.starts_with('/')
                    {
                        selected
                    } else {
                        format!(
                            "{}/{}",
                            self.file_dialog.directory.trim_end_matches('/'),
                            selected
                        )
                    };
                    self.wallpaper = full.clone();
                    self.open = true;
                    SetupWizardAction::FileSelected(full)
                } else {
                    self.open = true;
                    SetupWizardAction::FileCancelled
                }
            }
            "wallpaper-colors" => {
                self.use_wallpaper_colors = !self.use_wallpaper_colors;
                SetupWizardAction::WallpaperColorsToggled(self.use_wallpaper_colors)
            }
            "apply" => {
                while !self.completed {
                    self.next();
                }
                self.file_dialog.open = false;
                self.open = false;
                SetupWizardAction::Finish
            }
            "cancel" | "close" => {
                self.file_dialog.open = false;
                self.open = false;
                SetupWizardAction::Cancel
            }
            _ => {
                if let Some(mode) = hit_id.strip_prefix("mode:") {
                    if matches!(mode, "dark" | "light" | "auto") {
                        self.theme_mode = mode.to_owned();
                        return SetupWizardAction::ThemeModeSelected(self.theme_mode.clone());
                    }
                } else if let Some(palette) = hit_id.strip_prefix("palette:") {
                    if self.select_palette(palette) {
                        return SetupWizardAction::PaletteSelected(self.color_scheme.clone());
                    }
                } else if let Some(entry) = hit_id.strip_prefix("file:") {
                    self.file_dialog.select(entry);
                }
                SetupWizardAction::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browse_opens_file_dialog_without_closing_wizard_and_selects_wallpaper() {
        let mut wizard = SetupWizard::default();
        assert!(wizard.open);
        assert!(!wizard.file_dialog.open);
        assert_eq!(
            wizard.handle_hit("browse"),
            SetupWizardAction::OpenFileDialog
        );
        assert!(wizard.open);
        assert!(wizard.file_dialog.open);

        wizard.open_wallpaper_browser(
            "/home/user/Pictures",
            vec!["sunset.png".to_owned(), "forest.jpg".to_owned()],
        );
        assert!(wizard.file_dialog.select("sunset.png"));
        assert_eq!(
            wizard.handle_hit("file-dialog:apply"),
            SetupWizardAction::FileSelected("/home/user/Pictures/sunset.png".to_owned())
        );
        assert!(wizard.open);
        assert!(!wizard.file_dialog.open);
        assert_eq!(wizard.wallpaper, "/home/user/Pictures/sunset.png");
    }

    #[test]
    fn palette_quick_selector_updates_scheme_and_disables_wallpaper_colors() {
        let mut wizard = SetupWizard {
            use_wallpaper_colors: true,
            ..SetupWizard::default()
        };
        let palettes = SetupWizard::available_palettes();
        assert!(!palettes.is_empty());
        let chosen = palettes.last().copied().unwrap_or("Kanagawa");
        assert_eq!(
            wizard.handle_hit(&format!("palette:{chosen}")),
            SetupWizardAction::PaletteSelected(chosen.to_owned())
        );
        assert_eq!(wizard.color_scheme, chosen);
        assert!(!wizard.use_wallpaper_colors);
    }

    #[test]
    fn cancel_and_apply_close_child_file_dialog() {
        let mut wizard = SetupWizard::default();
        assert_eq!(
            wizard.handle_hit("browse"),
            SetupWizardAction::OpenFileDialog
        );
        assert!(wizard.file_dialog.open);
        assert_eq!(wizard.handle_hit("cancel"), SetupWizardAction::Cancel);
        assert!(!wizard.open);
        assert!(!wizard.file_dialog.open);

        let mut wizard2 = SetupWizard::default();
        assert_eq!(
            wizard2.handle_hit("browse"),
            SetupWizardAction::OpenFileDialog
        );
        assert!(wizard2.file_dialog.open);
        assert_eq!(wizard2.handle_hit("apply"), SetupWizardAction::Finish);
        assert!(!wizard2.open);
        assert!(!wizard2.file_dialog.open);
    }
}
