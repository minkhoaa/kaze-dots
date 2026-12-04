use std::fs::File;
use std::io::BufReader;
use std::path::Path;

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
    let input = BufReader::new(File::open(path).ok()?);
    serde_json::from_reader(input).ok()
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
        let color = parse_color(&mode, key).ok().flatten().or_else(|| {
            (key == "shadow")
                .then(|| parse_color(&mode, "surface").ok().flatten())
                .flatten()
        });
        color.map_or_else(
            || {
                missing = true;
                RgbaColor::clear()
            },
            |color| RgbaColor::rgb_hex(color.to_argb()),
        )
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
            if let Some(colors) = terminal.get(group) {
                for (key, _) in V1_ANSI {
                    if let Some(color) = parse_color(colors, key).map_err(|e| e.to_string())? {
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
        terminal
            .get(group)
            .map_or_else(TerminalAnsiColors::default, |colors| {
                TerminalAnsiColors::from_fields(|key| read_color(colors, key))
            })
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
}
