use std::path::Path;

use kaze_core::util::file_utils::read_regular_file_bounded;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{Map, Value};

use crate::color::{Color, RgbaColor};
use crate::fixed_palette::{
    expand_fixed_palette_mode, fixed_palette_from_tokens, terminal_palette_from_tokens,
    FixedPalette, FixedPaletteMode, TerminalAnsiColors, TerminalPalette,
};
use crate::palette::{GeneratedPalette, TokenMap};

pub const PALETTE_FORMAT_VERSION: u64 = 2;

const V1_ROLES: [(&str, &str, &str); 16] = [
    ("primary", "primary", "mPrimary"),
    ("on_primary", "onPrimary", "mOnPrimary"),
    ("secondary", "secondary", "mSecondary"),
    ("on_secondary", "onSecondary", "mOnSecondary"),
    ("tertiary", "tertiary", "mTertiary"),
    ("on_tertiary", "onTertiary", "mOnTertiary"),
    ("error", "error", "mError"),
    ("on_error", "onError", "mOnError"),
    ("surface", "surface", "mSurface"),
    ("on_surface", "onSurface", "mOnSurface"),
    ("surface_container", "surfaceVariant", "mSurfaceVariant"),
    (
        "on_surface_variant",
        "onSurfaceVariant",
        "mOnSurfaceVariant",
    ),
    ("outline_variant", "outline", "mOutline"),
    ("shadow", "shadow", "mShadow"),
    ("hover", "hover", "mHover"),
    ("on_hover", "onHover", "mOnHover"),
];

const V1_TERMINAL: [(&str, &str, &str); 6] = [
    ("foreground", "foreground", "mForeground"),
    ("background", "background", "mBackground"),
    ("cursor", "cursor", "mCursor"),
    ("cursor_text", "cursorText", "mCursorText"),
    ("selection_fg", "selectionFg", "mSelectionFg"),
    ("selection_bg", "selectionBg", "mSelectionBg"),
];

const V1_ANSI: [(&str, &str); 8] = [
    ("black", "mBlack"),
    ("red", "mRed"),
    ("green", "mGreen"),
    ("yellow", "mYellow"),
    ("blue", "mBlue"),
    ("magenta", "mMagenta"),
    ("cyan", "mCyan"),
    ("white", "mWhite"),
];

pub fn palette_json_version(root: &Value) -> Result<u64, String> {
    let Some(version) = root.get("version") else {
        return Ok(1);
    };
    let version = version
        .as_u64()
        .filter(|version| *version != 0)
        .ok_or_else(|| String::from("palette \"version\" must be a positive integer"))?;
    if version > PALETTE_FORMAT_VERSION {
        return Err(format!(
            "palette format version {version} is newer than the supported version {PALETTE_FORMAT_VERSION}"
        ));
    }
    Ok(version)
}

fn rename_v1_key(object: &mut Map<String, Value>, (current, bare, prefixed): (&str, &str, &str)) {
    let prefixed = object.remove(prefixed);
    let bare = object.remove(bare);
    object.remove(current);
    if let Some(value) = prefixed.or(bare) {
        object.insert(current.into(), value);
    }
}

pub fn upgrade_fixed_palette_mode_json(mode: &mut Value, from_version: u64) {
    if from_version >= 2 {
        return;
    }
    let Some(mode) = mode.as_object_mut() else {
        return;
    };
    for key in V1_ROLES {
        rename_v1_key(mode, key);
    }
    if let Some(terminal) = mode.get_mut("terminal").and_then(Value::as_object_mut) {
        for key in V1_TERMINAL {
            rename_v1_key(terminal, key);
        }
        for group in ["normal", "bright"] {
            if let Some(colors) = terminal.get_mut(group).and_then(Value::as_object_mut) {
                for (key, prefixed) in V1_ANSI {
                    rename_v1_key(colors, (key, key, prefixed));
                }
            }
        }
    }
}

pub(crate) fn read_json_file(path: &Path) -> Option<Value> {
    let bytes = read_regular_file_bounded(path, 4 * 1024 * 1024, false).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn read_color(object: &Value, key: &str) -> RgbaColor {
    object
        .get(key)
        .and_then(Value::as_str)
        .and_then(|color| RgbaColor::from_hex(color).ok())
        .unwrap_or(RgbaColor::clear())
}

pub(crate) fn expand_cli_fixed_mode(
    mode: &Value,
    version: u64,
    dark: bool,
) -> Result<TokenMap, String> {
    let mut mode = mode.clone();
    upgrade_fixed_palette_mode_json(&mut mode, version);
    let parse_color = |object: &Value, key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(Color::from_hex)
            .transpose()
    };
    let mut missing = false;
    let fixed = FixedPalette::from_fields(|key| {
        let color = parse_color(&mode, key).ok().flatten();
        match color {
            Some(color) => RgbaColor::rgb_hex(color.to_argb()),
            None if matches!(key, "shadow" | "hover" | "on_hover") => RgbaColor::clear(),
            None => {
                missing = true;
                RgbaColor::clear()
            }
        }
    });
    if missing {
        return Err("fixed palette json is missing required colors".into());
    }
    let mut tokens = expand_fixed_palette_mode(&fixed, dark);
    if let Some(terminal) = mode.get("terminal").filter(|value| value.is_object()) {
        for (key, ..) in V1_TERMINAL {
            if let Some(color) = parse_color(terminal, key).map_err(|e| e.to_string())? {
                tokens.insert(format!("terminal_{key}"), color.to_argb());
            }
        }
        for group in ["normal", "bright"] {
            if let Some(colors) = terminal.get(group).filter(|value| value.is_object()) {
                for (key, _) in V1_ANSI {
                    if let Some(color) = parse_color(colors, key).map_err(|e| e.to_string())? {
                        tokens.insert(format!("terminal_{group}_{key}"), color.to_argb());
                    }
                }
            } else {
                for (key, _) in V1_ANSI {
                    let flat_key = if group == "bright" {
                        format!("bright_{key}")
                    } else {
                        key.to_owned()
                    };
                    if let Some(color) =
                        parse_color(terminal, &flat_key).map_err(|e| e.to_string())?
                    {
                        tokens.insert(format!("terminal_{group}_{key}"), color.to_argb());
                    }
                }
            }
        }
    }
    Ok(tokens)
}

fn read_mode(mode: &mut Value, version: u64) -> Option<FixedPaletteMode> {
    upgrade_fixed_palette_mode_json(mode, version);
    let terminal = mode.get("terminal").filter(|value| value.is_object())?;
    let ansi = |group| {
        if let Some(colors) = terminal.get(group).filter(|value| value.is_object()) {
            TerminalAnsiColors::from_fields(|key| read_color(colors, key))
        } else {
            TerminalAnsiColors::from_fields(|key| {
                if group == "bright" {
                    read_color(terminal, &format!("bright_{key}"))
                } else {
                    read_color(terminal, key)
                }
            })
        }
    };
    Some(FixedPaletteMode {
        palette: FixedPalette::from_fields(|key| read_color(mode, key)),
        terminal: TerminalPalette::from_fields(ansi("normal"), ansi("bright"), |key| {
            read_color(terminal, key)
        }),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParsedPaletteFile {
    pub dark: FixedPaletteMode,
    pub light: FixedPaletteMode,
}

impl ParsedPaletteFile {
    pub fn expand(&self) -> GeneratedPalette {
        GeneratedPalette {
            dark: self.dark.expand(true),
            light: self.light.expand(false),
        }
    }
}

fn parse(mut root: Value) -> Option<ParsedPaletteFile> {
    let version = palette_json_version(&root).ok()?;
    let dark = read_mode(root.get_mut("dark")?, version)?;
    let light = match root.get_mut("light").filter(|mode| mode.is_object()) {
        Some(mode) => read_mode(mode, version)?,
        None => dark,
    };
    Some(ParsedPaletteFile { dark, light })
}

pub fn parse_palette_file(path: &Path) -> Option<ParsedPaletteFile> {
    parse(read_json_file(path)?)
}

pub fn parse_palette_json(bytes: &[u8]) -> Option<ParsedPaletteFile> {
    parse(serde_json::from_slice(bytes).ok()?)
}

struct AnsiJson(TerminalAnsiColors);

impl Serialize for AnsiJson {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(8))?;
        for (key, color) in self.0.fields() {
            map.serialize_entry(key, &color.format_rgb_hex())?;
        }
        map.end()
    }
}

struct TerminalJson(TerminalPalette);

impl Serialize for TerminalJson {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(8))?;
        map.serialize_entry("normal", &AnsiJson(self.0.normal))?;
        map.serialize_entry("bright", &AnsiJson(self.0.bright))?;
        for (key, color) in self.0.direct_fields() {
            map.serialize_entry(key, &color.format_rgb_hex())?;
        }
        map.end()
    }
}

pub(crate) struct ModeJson<'a>(pub &'a TokenMap);

impl Serialize for ModeJson<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(17))?;
        for (key, color) in fixed_palette_from_tokens(self.0).fields() {
            map.serialize_entry(key, &color.format_rgb_hex())?;
        }
        map.serialize_entry(
            "terminal",
            &TerminalJson(terminal_palette_from_tokens(self.0)),
        )?;
        map.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_migration_prefers_prefixed_keys_and_falls_back_to_dark() {
        let parsed = parse_palette_json(
            br##"{
            "dark": {
                "primary":"#111111", "mPrimary":"#abcd", "mOnPrimary":"#222222",
                "surfaceVariant":"#123456", "outline_variant":"#333333", "mOutline":"#444444",
                "terminal":{"cursorText":"#555555","normal":{"mRed":"#abcdef"}}
            }
        }"##,
        )
        .expect("legacy palette");
        assert_eq!(parsed.dark, parsed.light);
        assert_eq!(
            parsed.dark.palette.primary,
            RgbaColor::rgba_hex(0xaabb_ccdd)
        );
        assert_eq!(
            parsed.dark.palette.surface_container,
            RgbaColor::rgb_hex(0x12_3456)
        );
        assert_eq!(
            parsed.dark.palette.outline_variant,
            RgbaColor::rgb_hex(0x44_4444)
        );
        assert_eq!(
            parsed.dark.terminal.cursor_text,
            RgbaColor::rgb_hex(0x55_5555)
        );
        assert_eq!(parsed.expand().light["terminal_normal_red"], 0xffab_cdef);
    }

    #[test]
    fn explicit_light_mode_requires_terminal_and_missing_colors_are_clear() {
        let parsed = parse_palette_json(
            br##"{
            "version":2,"dark":{"primary":17,"terminal":{}},"light":{"terminal":{"cursor":"#eee"}}
        }"##,
        )
        .expect("current palette");
        assert_eq!(parsed.dark.palette.primary, RgbaColor::clear());
        assert_eq!(parsed.dark.terminal.foreground, RgbaColor::clear());
        assert_eq!(parsed.light.terminal.cursor, RgbaColor::rgb_hex(0xee_eeee));
        assert!(parse_palette_json(br#"{"dark":{"terminal":{}},"light":{}}"#).is_none());
        assert!(parse_palette_json(br#"{"dark":{}}"#).is_none());
        assert!(parse_palette_json(br#"{"version":3,"dark":{"terminal":{}}}"#).is_none());
        assert!(parse_palette_json(br#"{"version":2.0,"dark":{"terminal":{}}}"#).is_none());
    }

    #[test]
    fn custom_v2_palette_without_hover_derives_non_black_contrast_hover_and_flat_terminal() {
        use crate::builtin_palettes::{builtin_palettes, expand_builtin_palette};
        use crate::contrast::contrast_ratio;
        use crate::fixed_palette::map_generated_palette_mode;

        let everforest = br##"{
          "version": 2,
          "base": "Kaze-Everforest",
          "dark": {
            "primary": "#a7c080",
            "on_primary": "#1e2326",
            "secondary": "#83c092",
            "on_secondary": "#1e2326",
            "tertiary": "#dbbc7f",
            "on_tertiary": "#1e2326",
            "error": "#e67e80",
            "on_error": "#1e2326",
            "surface": "#1e2326",
            "on_surface": "#d3c6aa",
            "surface_container": "#272e33",
            "on_surface_variant": "#9da9a0",
            "outline_variant": "#374145",
            "terminal": {
              "black": "#272e33",
              "red": "#e67e80",
              "green": "#a7c080",
              "yellow": "#dbbc7f",
              "blue": "#7fbbb3",
              "magenta": "#d699b6",
              "cyan": "#83c092",
              "white": "#d3c6aa",
              "bright_black": "#7a8478",
              "bright_red": "#e67e80",
              "bright_green": "#a7c080",
              "bright_yellow": "#dbbc7f",
              "bright_blue": "#7fbbb3",
              "bright_magenta": "#d699b6",
              "bright_cyan": "#83c092",
              "bright_white": "#e4dcc8",
              "foreground": "#d3c6aa",
              "background": "#1e2326",
              "selection_fg": "#1e2326",
              "selection_bg": "#a7c080",
              "cursor": "#a7c080",
              "cursor_text": "#1e2326"
            }
          },
          "light": {
            "primary": "#5b7a38",
            "on_primary": "#fdf6e3",
            "secondary": "#35a77c",
            "on_secondary": "#fdf6e3",
            "tertiary": "#dfa000",
            "on_tertiary": "#fdf6e3",
            "error": "#f85552",
            "on_error": "#fdf6e3",
            "surface": "#fdf6e3",
            "on_surface": "#5c6a72",
            "surface_container": "#f4f0d9",
            "on_surface_variant": "#829181",
            "outline_variant": "#d5d8c4",
            "terminal": {
              "black": "#5c6a72",
              "white": "#efebd4",
              "bright_white": "#fdf6e3",
              "foreground": "#5c6a72",
              "background": "#fdf6e3"
            }
          }
        }"##;
        let parsed = parse_palette_json(everforest).expect("everforest parses");
        let expanded = parsed.expand();
        for tokens in [&expanded.dark, &expanded.light] {
            let ui = map_generated_palette_mode(tokens);
            assert_ne!(
                ui.hover,
                RgbaColor::rgb_hex(0x0000_0000),
                "hover must never default to pure black"
            );
            assert_ne!(ui.hover, ui.surface);
            assert!(
                contrast_ratio(ui.on_hover.to_color(), ui.hover.to_color()) >= 4.5,
                "derived on_hover must be readable against derived hover"
            );
        }
        assert_eq!(expanded.dark["hover"], 0xffdb_bc7f);
        assert_eq!(expanded.dark["on_hover"], 0xff1e_2326);
        assert_eq!(expanded.dark["terminal_normal_white"], 0xffd3_c6aa);
        assert_eq!(expanded.dark["terminal_bright_white"], 0xffe4_dcc8);

        let cli_root: Value = serde_json::from_slice(everforest).expect("json");
        let cli_dark = expand_cli_fixed_mode(&cli_root["dark"], 2, true).expect("cli dark");
        assert_eq!(cli_dark["hover"], 0xffdb_bc7f);
        assert_eq!(cli_dark["terminal_bright_white"], 0xffe4_dcc8);

        let no_tertiary = br##"{
          "version": 2,
          "dark": {
            "primary": "#a7c080",
            "on_primary": "#1e2326",
            "surface": "#1e2326",
            "on_surface": "#d3c6aa",
            "surface_container": "#272e33",
            "terminal": {}
          }
        }"##;
        let fallback_ui = map_generated_palette_mode(
            &parse_palette_json(no_tertiary)
                .expect("fallback parses")
                .expand()
                .dark,
        );
        assert_ne!(fallback_ui.hover, RgbaColor::rgb_hex(0x0000_0000));
        assert_eq!(fallback_ui.hover, fallback_ui.surface_container_high);
        assert!(
            contrast_ratio(
                fallback_ui.on_hover.to_color(),
                fallback_ui.hover.to_color()
            ) >= 4.5
        );

        for builtin in builtin_palettes() {
            let gen = expand_builtin_palette(builtin);
            for tokens in [&gen.dark, &gen.light] {
                let ui = map_generated_palette_mode(tokens);
                assert_ne!(
                    ui.hover,
                    RgbaColor::rgb_hex(0x0000_0000),
                    "builtin {} must not have black hover",
                    builtin.name
                );
                assert_ne!(ui.hover, ui.surface);
            }
        }

        let null_group = br##"{
          "version": 2,
          "dark": {
            "primary": "#a7c080",
            "on_primary": "#1e2326",
            "secondary": "#83c092",
            "on_secondary": "#1e2326",
            "tertiary": "#dbbc7f",
            "on_tertiary": "#1e2326",
            "error": "#e67e80",
            "on_error": "#1e2326",
            "surface": "#1e2326",
            "on_surface": "#d3c6aa",
            "surface_container": "#272e33",
            "on_surface_variant": "#9da9a0",
            "outline_variant": "#374145",
            "terminal": {
              "normal": null,
              "bright": null,
              "white": "#d3c6aa",
              "bright_white": "#e4dcc8"
            }
          }
        }"##;
        let parsed_null = parse_palette_json(null_group).expect("null group parses");
        let expanded_null = parsed_null.expand();
        assert_eq!(expanded_null.dark["terminal_normal_white"], 0xffd3_c6aa);
        assert_eq!(expanded_null.dark["terminal_bright_white"], 0xffe4_dcc8);

        let palettes_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../config/kaze-shell/palettes");
        if palettes_dir.is_dir() {
            let mut checked = 0usize;
            for entry in std::fs::read_dir(&palettes_dir).expect("read palettes dir") {
                let path = entry.expect("dir entry").path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                checked += 1;
                let parsed = parse_palette_file(&path).expect("bundled custom v2 palette parses");
                let gen = parsed.expand();
                for (mode_name, tokens) in [("dark", &gen.dark), ("light", &gen.light)] {
                    let ui = map_generated_palette_mode(tokens);
                    assert_ne!(
                        ui.hover,
                        RgbaColor::rgb_hex(0x0000_0000),
                        "{} {mode_name} hover must not be black",
                        path.display()
                    );
                    assert_ne!(
                        ui.hover,
                        ui.surface,
                        "{} {mode_name} hover must differ from surface",
                        path.display()
                    );
                    assert!(
                        contrast_ratio(ui.on_hover.to_color(), ui.hover.to_color()) >= 4.5,
                        "{} {mode_name} on_hover contrast must be >= 4.5",
                        path.display()
                    );
                    assert_ne!(tokens["terminal_normal_white"], 0xff00_0000);
                    assert_ne!(tokens["terminal_bright_white"], 0xff00_0000);
                }
            }
            assert!(checked >= 8, "expected all 8 bundled custom v2 palettes");
        }
    }
}
