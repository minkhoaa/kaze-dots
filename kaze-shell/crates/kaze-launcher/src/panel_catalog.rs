use std::collections::BTreeMap;

const BUILTIN: &[(&str, &str, &str)] = &[
    ("clipboard", "Clipboard", "clipboard"),
    ("control-center", "Control center", "adjustments"),
    ("launcher", "Launcher", "search"),
    ("polkit", "Authentication", "shield-lock"),
    ("session", "Session", "power"),
    ("setup-wizard", "Setup wizard", "wand"),
    ("test", "Test", "bug"),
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
