use kaze_core::{t, AppState, I18nKey, Locale, WidgetInstanceConfig};
use std::collections::BTreeSet;
use toml::{Table, Value};

pub(crate) struct Page {
    pub id: &'static str,
    pub title: I18nKey,
    pub sections: &'static [&'static str],
}

pub(crate) const PAGES: &[Page] = &[
    Page {
        id: "appearance",
        title: I18nKey::SettingsAppearance,
        sections: &["layout", "theme", "theming"],
    },
    Page {
        id: "wallpaper",
        title: I18nKey::SettingsWallpaper,
        sections: &["wallpaper"],
    },
    Page {
        id: "bars",
        title: I18nKey::SettingsBars,
        sections: &["bar", "widget"],
    },
    Page {
        id: "island",
        title: I18nKey::SettingsIsland,
        sections: &["island", "control_center"],
    },
    Page {
        id: "dock",
        title: I18nKey::SettingsDock,
        sections: &["dock", "switcher"],
    },
    Page {
        id: "canvas",
        title: I18nKey::SettingsCanvas,
        sections: &["canvas"],
    },
    Page {
        id: "notifications",
        title: I18nKey::SettingsNotifications,
        sections: &["notifications", "osd"],
    },
    Page {
        id: "launcher",
        title: I18nKey::SettingsLauncher,
        sections: &["launcher", "clipboard"],
    },
    Page {
        id: "display",
        title: I18nKey::SettingsDisplay,
        sections: &["display", "brightness", "location", "corners", "capture"],
    },
    Page {
        id: "idle",
        title: I18nKey::SettingsIdle,
        sections: &["idle", "lockscreen", "session"],
    },
    Page {
        id: "services",
        title: I18nKey::SettingsServices,
        sections: &[
            "weather",
            "screentime",
            "calendar",
            "privacy",
            "network",
            "hooks",
            "audio",
        ],
    },
    Page {
        id: "system",
        title: I18nKey::SettingsSystem,
        sections: &[
            "general",
            "accessibility",
            "input",
            "plugins",
            "greeter",
            "compositor",
        ],
    },
];

#[derive(Debug, Clone)]
pub(crate) struct Field {
    pub page: usize,
    pub key: Vec<String>,
    pub value: Value,
}

impl Field {
    pub fn name(&self) -> &str {
        self.key.last().map(String::as_str).unwrap_or("")
    }

    pub fn title(&self, locale: Locale) -> String {
        label_key(self.name()).map_or_else(
            || self.name().replace('_', " "),
            |key| t(locale, key).into(),
        )
    }

    pub fn matches(&self, query: &str) -> bool {
        let mut labels = self.key.join(" ");
        for &locale in Locale::ALL {
            labels.push(' ');
            labels.push_str(t(locale, PAGES[self.page].title));
            if let Some(key) = label_key(self.name()) {
                labels.push(' ');
                labels.push_str(t(locale, key));
            }
        }
        let text = fold(&labels);
        fold(query)
            .split_whitespace()
            .all(|word| text.contains(word))
    }

    pub fn color(&self) -> bool {
        self.value.is_str() && (self.name().ends_with("color") || self.name() == "fill_background")
    }

    pub fn slider(&self) -> Option<(f64, f64, f64)> {
        match self.name() {
            "font_scale" => Some((0.75, 2.0, 0.01)),
            "background_opacity" | "opacity" | "icon_saturation" => Some((0.0, 1.0, 0.01)),
            "corner_radius" | "screen_corners_radius" | "border_width" => Some((0.0, 64.0, 0.5)),
            "thickness" => Some((16.0, 256.0, 1.0)),
            "magnification" => Some((1.0, 2.0, 0.01)),
            _ => None,
        }
    }

    pub fn choices(&self) -> &[&str] {
        match self
            .key
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["layout", "preset"] => &["omarchy", "island", "swiss", "ghost"],
            ["theme", "mode"] => &["dark", "light"],
            ["wallpaper", "fill_mode"] => &["fill", "fit", "stretch", "center", "tile", "span"],
            ["wallpaper", "transition"] => &[
                "none",
                "fade",
                "wipe",
                "disc",
                "stripes",
                "zoom",
                "honeycomb",
                "vortex",
                "pixel",
                "diamond",
                "golden",
                "melt",
                "crt",
            ],
            ["wallpaper", "easing"] => &["linear", "ease_in", "ease_out", "ease_in_out"],
            ["island", "style"] => &["floating", "notch"],
            ["dock", "hide_mode"] => &["never", "always", "dodge_active", "dodge_any"],
            ["switcher", "layout"] => &["carousel", "compact", "grid", "icons"],
            ["general", "locale"] => &["", "en", "vi"],
            [.., "position"]
                if self
                    .value
                    .as_str()
                    .is_some_and(|value| ["top", "left", "right", "bottom"].contains(&value)) =>
            {
                &["top", "right", "bottom", "left"]
            }
            ["bar", .., "layer"] => &["auto", "top", "overlay"],
            ["compositor", "backend"] => &[
                "", "hyprland", "niri", "sway", "scroll", "labwc", "mango", "dwl", "umbriel",
                "generic",
            ],
            _ => &[],
        }
    }
}

fn label_key(key: &str) -> Option<I18nKey> {
    use I18nKey::*;
    Some(match key {
        "enabled" => SettingsEnabled,
        "font_scale" => SettingsFontScale,
        "sync_gnome_text_scale" => SettingsSyncTextScale,
        "high_contrast" => SettingsHighContrast,
        "corner_radius" => SettingsRounding,
        "thickness" => SettingsThickness,
        "background_opacity" => SettingsBackgroundOpacity,
        "start_slots" => SettingsStartSlots,
        "center_slots" => SettingsCenterSlots,
        "end_slots" => SettingsEndSlots,
        "type" => SettingsWidgetKind,
        "timezone" => SettingsTimeZone,
        "peek" => SettingsPeek,
        "position" => SettingsPosition,
        "fill_mode" => SettingsFillMode,
        "fill_background" => SettingsBackgroundColor,
        "transition" => SettingsTransition,
        "duration_ms" => SettingsDuration,
        "pause_on_fullscreen" => SettingsPauseOnFullscreen,
        "dynamic_palette" => SettingsDynamicPalette,
        "directory" => SettingsDirectory,
        "path" => SettingsPath,
        "interval_secs" => SettingsSlideshowInterval,
        "absorb_osd" => SettingsAbsorbOsd,
        "absorb_notify" => SettingsAbsorbNotifications,
        "pinned_apps" => SettingsPinnedApps,
        "grid_mode" => SettingsGridLayout,
        "providers" => SettingsProviders,
        "group_by_app" => SettingsGroupByApp,
        "ignore_mimes" => SettingsIgnoredMimeTypes,
        "offline_mode" => SettingsOfflineMode,
        "auto_nightlight" => SettingsAutoNightLight,
        "palette" => SettingsPalette,
        "templates" => SettingsAppTemplates,
        "preset" => SettingsLayoutPreset,
        "mode" => SettingsMode,
        "locale" => SettingsLanguage,
        "backend" => SettingsCompositorBackend,
        "avatar" => SettingsGreeterAvatar,
        _ => return None,
    })
}

fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter_map(|ch| {
            Some(match ch {
                '\u{e0}'..='\u{e3}' | '\u{103}' | '\u{1ea0}'..='\u{1eb7}' => 'a',
                '\u{e8}'..='\u{ea}' | '\u{1eb8}'..='\u{1ec7}' => 'e',
                '\u{ec}' | '\u{ed}' | '\u{129}' | '\u{1ec8}'..='\u{1ecb}' => 'i',
                '\u{f2}'..='\u{f5}' | '\u{1a1}' | '\u{1ecc}'..='\u{1ee3}' => 'o',
                '\u{f9}' | '\u{fa}' | '\u{169}' | '\u{1b0}' | '\u{1ee4}'..='\u{1ef1}' => 'u',
                '\u{fd}' | '\u{1ef2}'..='\u{1ef9}' => 'y',
                '\u{111}' => 'd',
                '\u{300}'..='\u{36f}' => return None,
                '_' | '-' | '.' => ' ',
                ch => ch,
            })
        })
        .collect()
}

pub(crate) fn target(raw: &str) -> Result<(usize, Vec<String>), String> {
    if raw.is_empty() {
        return Ok((0, Vec::new()));
    }
    let (section, id) = raw.split_once(':').unwrap_or((raw, ""));
    let index = PAGES
        .iter()
        .position(|page| page.id == section || page.sections.contains(&section))
        .or_else(|| (section == "theming").then_some(0))
        .ok_or_else(|| format!("unknown settings section {section:?}"))?;
    let path = if id.is_empty() {
        if PAGES[index].id == section {
            Vec::new()
        } else {
            vec![section.into()]
        }
    } else if section == "widget" {
        vec![section.into(), id.into()]
    } else {
        let root = if PAGES[index].sections.contains(&section) {
            section
        } else {
            PAGES[index].sections[0]
        };
        std::iter::once(root.to_string())
            .chain(id.split('.').map(str::to_string))
            .collect()
    };
    Ok((index, path))
}

pub(crate) fn fields(state: &AppState, focus: &[String]) -> Vec<Field> {
    let mut table = Table::try_from(&state.config).unwrap_or_default();
    let defaults: &[(&str, &[&str])] = &[
        ("wallpaper", &["path", "directory"]),
        ("theme", &["palettes_dir"]),
        ("capture", &["save_dir"]),
        ("compositor", &["backend"]),
        ("greeter", &["avatar"]),
    ];
    for &(section, keys) in defaults {
        if let Some(sub) = table
            .entry(section)
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
        {
            for key in keys {
                sub.entry(*key)
                    .or_insert_with(|| Value::String(String::new()));
            }
        }
    }
    if let Some(layout) = table.get_mut("layout").and_then(Value::as_table_mut) {
        layout.insert("preset".into(), state.layout_preset.as_str().into());
    }
    if let Some(island) = table.get_mut("island").and_then(Value::as_table_mut) {
        for key in ["absorb_osd", "absorb_notify"] {
            island
                .entry(key)
                .or_insert_with(|| state.island_always_visible().into());
        }
    }
    if let Some(theme) = table.get_mut("theme").and_then(Value::as_table_mut) {
        theme.insert("mode".into(), state.theme_mode.as_str().into());
    }
    if let Some(wallpaper) = table.get_mut("wallpaper").and_then(Value::as_table_mut) {
        if let Some(path) = &state.wallpaper_path {
            wallpaper.insert("path".into(), path.to_string_lossy().into_owned().into());
        }
    }
    let bar = &state.config.bar;
    let mut widgets: BTreeSet<String> = bar
        .start_slots
        .iter()
        .chain(&bar.center_slots)
        .chain(&bar.end_slots)
        .chain(bar.bars.iter().flat_map(|bar| {
            bar.start_slots
                .iter()
                .chain(&bar.center_slots)
                .chain(&bar.end_slots)
        }))
        .chain(state.config.widget.keys())
        .cloned()
        .collect();
    if let [root, widget, ..] = focus {
        if root == "widget" {
            widgets.insert(widget.clone());
        }
    }
    if let Some(table) = table.get_mut("widget").and_then(Value::as_table_mut) {
        for widget in widgets {
            table.entry(widget.clone()).or_insert_with(|| {
                let config = WidgetInstanceConfig {
                    widget_type: widget,
                    ..Default::default()
                };
                Value::try_from(&config).unwrap_or_else(|_| Value::Table(Table::new()))
            });
        }
    }
    let mut fields = Vec::new();
    for (page, category) in PAGES.iter().enumerate() {
        for &section in category.sections {
            if let Some(value) = table.remove(section) {
                append(&mut fields, page, vec![section.into()], value);
            }
        }
    }
    fields
}

fn append(fields: &mut Vec<Field>, page: usize, path: Vec<String>, value: Value) {
    if let Value::Table(table) = value {
        if !table.is_empty() {
            for (name, value) in table {
                let mut key = path.clone();
                key.push(name);
                append(fields, page, key, value);
            }
            return;
        }
        if path.len() == 1 {
            return;
        }
        fields.push(Field {
            page,
            key: path,
            value: Value::Table(table),
        });
    } else {
        fields.push(Field {
            page,
            key: path,
            value,
        });
    }
}

pub(crate) fn parse(field: &Field, text: &str) -> Result<Value, String> {
    if field.value.is_str() {
        if field.color() && !text.is_empty() && kaze_core::Color::from_hex(text).is_none() {
            return Err("expected a hex color".into());
        }
        return Ok(text.to_string().into());
    }
    let mut parsed: Table = format!("v = {text}")
        .parse::<Table>()
        .map_err(|err| err.to_string())?;
    let value = parsed
        .remove("v")
        .filter(|_| parsed.is_empty())
        .ok_or("expected one TOML value")?;
    if field.value.is_float() && value.is_integer() {
        return Ok(Value::Float(value.as_integer().unwrap_or(0) as f64));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_vietnamese_and_english_settings_and_named_widget() {
        let (page, key) = target("widget:clock-local").expect("widget deep link");
        let fields = fields(&AppState::new(Default::default()), &key);
        assert!(fields.iter().any(|field| field.page == page
            && field.key.starts_with(&key)
            && field.matches("m\u{fa}i gi\u{1edd}")));
        assert!(fields
            .iter()
            .any(|field| field.matches("bo goc") && field.matches("rounding")));
        assert!(target("missing").is_err());
    }

    #[test]
    fn includes_compositor_backend_and_greeter_avatar_when_unset() {
        let state = AppState::new(Default::default());
        let all = fields(&state, &[]);
        let (system_page, comp_focus) = target("compositor").expect("compositor target");
        let (greeter_page, greeter_focus) = target("greeter").expect("greeter target");
        assert_eq!(system_page, PAGES.len() - 1);
        assert_eq!(greeter_page, PAGES.len() - 1);
        assert_eq!(comp_focus, ["compositor"]);
        assert_eq!(greeter_focus, ["greeter"]);

        let backend = all
            .iter()
            .find(|field| field.key == ["compositor", "backend"])
            .expect("compositor.backend field");
        assert_eq!(backend.page, system_page);
        assert_eq!(backend.value, Value::String(String::new()));
        assert_eq!(
            backend.choices(),
            &[
                "", "hyprland", "niri", "sway", "scroll", "labwc", "mango", "dwl", "umbriel",
                "generic"
            ]
        );
        assert_eq!(backend.title(Locale::En), "Compositor backend");
        assert_eq!(backend.title(Locale::Vi), "Backend compositor");

        let avatar = all
            .iter()
            .find(|field| field.key == ["greeter", "avatar"])
            .expect("greeter.avatar field");
        assert_eq!(avatar.page, greeter_page);
        assert_eq!(avatar.value, Value::String(String::new()));
        assert_eq!(avatar.title(Locale::En), "Greeter avatar");
        assert_eq!(
            avatar.title(Locale::Vi),
            t(Locale::Vi, I18nKey::SettingsGreeterAvatar)
        );
    }
}
