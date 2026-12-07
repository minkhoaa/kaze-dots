use std::collections::BTreeMap;

const BUILTIN: &[(&str, &str, &str)] = &[
    ("calendar", "Calendar", "calendar"),
    ("clipboard", "Clipboard", "clipboard"),
    ("color-picker", "Color Picker", "color-picker"),
    ("control-center", "Control center", "adjustments"),
    ("keybinds", "Keybinds", "keyboard"),
    ("launcher", "Launcher", "search"),
    ("overview", "Overview", "layout-grid"),
    ("polkit", "Authentication", "shield-lock"),
    ("session", "Session", "power"),
    ("settings", "Settings", "settings"),
    ("setup-wizard", "Setup wizard", "wand"),
    ("test", "Test", "bug"),
    ("theme-hub", "Theme Hub", "palette"),
    ("tray-drawer", "Tray drawer", "apps"),
    ("vm", "Virtual Machines", "cpu"),
    ("wallpaper", "Wallpaper", "wallpaper-selector"),
];

#[derive(Clone, Debug)]
pub struct PanelDescription {
    pub title: String,
    pub subtitle: String,
    pub glyph: String,
}

#[derive(Default)]
pub struct PanelCatalog {
    pub plugins: BTreeMap<String, PanelDescription>,
}

impl PanelCatalog {
    pub fn known_ids(&self) -> impl Iterator<Item = &str> {
        BUILTIN
            .iter()
            .map(|(id, _, _)| *id)
            .chain(self.plugins.keys().map(String::as_str))
    }

    pub fn describe(&self, id: &str) -> PanelDescription {
        if let Some((_, title, glyph)) = BUILTIN.iter().find(|(key, _, _)| *key == id) {
            return PanelDescription {
                title: (*title).into(),
                subtitle: String::new(),
                glyph: (*glyph).into(),
            };
        }
        let (title, subtitle) = id.split_once(':').unwrap_or((id, ""));
        let mut desc = self
            .plugins
            .get(id)
            .cloned()
            .unwrap_or_else(|| PanelDescription {
                title: title.into(),
                subtitle: subtitle.into(),
                glyph: String::new(),
            });
        if desc.glyph.is_empty() {
            desc.glyph = "apps".into();
        }
        desc
    }
}

#[cfg(test)]
mod tests {
    use super::{PanelCatalog, BUILTIN};

    #[test]
    fn known_ids_and_describe_cover_all_builtin_panels() {
        let catalog = PanelCatalog::default();
        let ids: Vec<&str> = catalog.known_ids().collect();
        assert_eq!(ids.len(), BUILTIN.len());
        for &(id, expected_title, expected_glyph) in BUILTIN {
            assert!(ids.contains(&id), "missing panel id {id}");
            let desc = catalog.describe(id);
            assert_eq!(desc.title, expected_title);
            assert_eq!(desc.glyph, expected_glyph);
        }
        for required in [
            "calendar",
            "color-picker",
            "keybinds",
            "overview",
            "settings",
            "theme-hub",
        ] {
            assert!(ids.contains(&required));
        }
    }
}
