use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kaze_core::util::string_utils::trim_view;
use serde::Serialize;

use crate::community_palettes::{
    preview_from_mode, string_field, AvailablePalette, PalettePreview,
};
use crate::fixed_palette::synthesize_terminal_palette_mode_tokens;
use crate::fixed_palette_json::{
    palette_json_version, read_json_file, upgrade_fixed_palette_mode_json, ModeJson,
    PALETTE_FORMAT_VERSION,
};
use crate::palette::{GeneratedPalette, TokenMap};

pub fn custom_palette_dir(config_root: &Path) -> PathBuf {
    config_root.join("palettes")
}

pub fn custom_palette_path(config_root: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', '\0']) {
        return None;
    }
    Some(custom_palette_dir(config_root).join(format!("{name}.json")))
}

fn palette_metadata(path: &Path) -> (String, PalettePreview) {
    let Some(mut root) = read_json_file(path).filter(serde_json::Value::is_object) else {
        return Default::default();
    };
    let Ok(version) = palette_json_version(&root) else {
        return Default::default();
    };
    let base = trim_view(string_field(&root, "base")).to_owned();
    let mut mode = |key| {
        root.get_mut(key).map_or_else(Default::default, |mode| {
            upgrade_fixed_palette_mode_json(mode, version);
            preview_from_mode(mode)
        })
    };
    let mut dark = mode("dark");
    let mut light = mode("light");
    if dark.accents.is_empty() && light.accents.is_empty() {
        upgrade_fixed_palette_mode_json(&mut root, version);
        dark = preview_from_mode(&root);
        light = dark.clone();
    } else if light.accents.is_empty() {
        light = dark.clone();
    }
    (base, PalettePreview { dark, light })
}

pub fn available_custom_palettes(config_root: &Path) -> Vec<AvailablePalette> {
    let Ok(entries) = fs::read_dir(custom_palette_dir(config_root)) else {
        return Vec::new();
    };
    let mut palettes = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") || !path.is_file() {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        let (base, preview) = palette_metadata(&path);
        palettes.push(AvailablePalette {
            name: name.into(),
            base,
            preview,
            md5: String::new(),
        });
    }
    palettes.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    palettes
}

fn sanitize_name(raw: &str) -> String {
    let mut result = String::with_capacity(raw.len());
    let mut pending_dash = false;
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() {
            if pending_dash {
                result.push('-');
                pending_dash = false;
            }
            result.push(byte.to_ascii_lowercase() as char);
        } else if !result.is_empty() {
            pending_dash = true;
        }
    }
    result
}

fn short_scheme_tag(scheme: &str) -> Cow<'_, str> {
    let tag = match scheme {
        "m3-tonal-spot" => "ts",
        "m3-content" => "mc",
        "m3-fruit-salad" => "fs",
        "m3-rainbow" => "rb",
        "m3-monochrome" => "mo",
        "vibrant" => "vib",
        "faithful" => "fth",
        "soft" => "sft",
        "dysfunctional" => "dys",
        "muted" => "mut",
        _ => {
            let mut fallback = sanitize_name(scheme);
            fallback.truncate(4);
            if fallback.ends_with('-') {
                fallback.pop();
            }
            return Cow::Owned(fallback);
        }
    };
    Cow::Borrowed(tag)
}

pub fn suggest_custom_palette_name(wallpaper_path: &str, scheme: &str) -> String {
    let mut base = if let Some(color) = wallpaper_path.strip_prefix("color:") {
        let color = sanitize_name(color);
        if color.is_empty() {
            String::from("solid")
        } else {
            format!("color-{color}")
        }
    } else {
        sanitize_name(
            Path::new(wallpaper_path)
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
        )
    };
    if base.is_empty() {
        base.push_str("wallpaper");
    }
    let tag = short_scheme_tag(scheme);
    if !tag.is_empty() {
        base.push('-');
        base.push_str(&tag);
    }
    base
}

pub fn allocate_custom_palette_name(
    config_root: &Path,
    wallpaper_path: &str,
    scheme: &str,
) -> io::Result<Option<String>> {
    let base = suggest_custom_palette_name(wallpaper_path, scheme);
    let dir = custom_palette_dir(config_root);
    if !dir.join(format!("{base}.json")).try_exists()? {
        return Ok(Some(base));
    }
    for suffix in 2..1000 {
        let candidate = format!("{base}-{suffix}");
        if !dir.join(format!("{candidate}.json")).try_exists()? {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn with_terminal(tokens: &TokenMap) -> Cow<'_, TokenMap> {
    if crate::tokens::TOKENS
        .iter()
        .filter(|key| key.starts_with("terminal_"))
        .all(|key| tokens.contains_key(*key))
    {
        Cow::Borrowed(tokens)
    } else {
        let mut tokens = tokens.clone();
        synthesize_terminal_palette_mode_tokens(&mut tokens);
        Cow::Owned(tokens)
    }
}

#[derive(Serialize)]
struct PaletteJson<'a> {
    version: u64,
    dark: ModeJson<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    light: Option<ModeJson<'a>>,
}

pub fn save_custom_palette_from_generated(
    config_root: &Path,
    name: &str,
    palette: &GeneratedPalette,
) -> io::Result<PathBuf> {
    let name = sanitize_name(name);
    let path = custom_palette_path(config_root, &name).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "invalid custom palette name")
    })?;
    let light = (!palette.light.is_empty()).then(|| with_terminal(&palette.light));
    let dark = (!palette.dark.is_empty()).then(|| with_terminal(&palette.dark));
    let dark = dark
        .as_deref()
        .or(light.as_deref())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "generated palette is empty"))?;
    let data = serde_json::to_vec_pretty(&PaletteJson {
        version: PALETTE_FORMAT_VERSION,
        dark: ModeJson(dark),
        light: light.as_deref().map(ModeJson),
    })
    .map_err(io::Error::other)?;
    fs::create_dir_all(custom_palette_dir(config_root))?;
    if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to write custom palette through symlink",
        ));
    }
    crate::kde_color_scheme::write_atomic(&path, &data, None, true)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_palettes::{expand_builtin_palette, find_builtin_palette};
    use crate::fixed_palette_json::parse_palette_file;

    #[test]
    fn generated_palette_round_trips_and_names_do_not_collide() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let builtin = find_builtin_palette("Kaze Shell").expect("default palette");
        let generated = expand_builtin_palette(builtin);
        let path = save_custom_palette_from_generated(root.path(), " (Night Sky) TS ", &generated)?;
        assert_eq!(path, root.path().join("palettes/night-sky-ts.json"));
        assert_eq!(
            parse_palette_file(&path).expect("saved palette").expand(),
            generated
        );
        let available = available_custom_palettes(root.path());
        assert_eq!(available[0].preview.dark.accents[0], "#f7e9a8");
        assert_eq!(
            allocate_custom_palette_name(
                root.path(),
                "/wallpapers/Night Sky.png",
                "m3-tonal-spot"
            )?
            .as_deref(),
            Some("night-sky-ts-2")
        );
        assert_eq!(
            suggest_custom_palette_name("color:#F8f8f8", "unknown mode"),
            "color-f8f8f8-unkn"
        );
        assert!(custom_palette_path(root.path(), "../escape").is_none());
        Ok(())
    }

    #[test]
    fn legacy_root_preview_and_light_only_generated_palette_remain_usable() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir_all(custom_palette_dir(root.path()))?;
        let legacy = custom_palette_path(root.path(), "legacy").expect("valid name");
        fs::write(
            legacy,
            br##"{"base":"  Family  ","mPrimary":"#123","mSurface":"#456"}"##,
        )?;
        let available = available_custom_palettes(root.path());
        assert_eq!(available[0].base, "Family");
        assert_eq!(available[0].preview.dark.accents, ["#123"]);
        assert_eq!(available[0].preview.light.surface, "#456");
        let generated = GeneratedPalette {
            dark: TokenMap::new(),
            light: TokenMap::from([("primary".into(), 0xff11_2233)]),
        };
        let path = save_custom_palette_from_generated(root.path(), "Only light", &generated)?;
        let parsed = parse_palette_file(&path).expect("light-only palette saves a readable file");
        assert_eq!(parsed.dark.palette.primary.to_argb(), 0xff11_2233);
        assert_eq!(parsed.light.terminal.foreground.to_argb(), 0xffff_ffff);
        Ok(())
    }

    #[test]
    fn custom_palette_save_refuses_symlinks_and_dot_names() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        assert!(custom_palette_path(root.path(), ".").is_none());
        assert!(custom_palette_path(root.path(), "..").is_none());
        assert!(custom_palette_path(root.path(), "a\\b").is_none());

        let outside = root.path().join("outside.txt");
        fs::write(&outside, "keep")?;
        let dir = custom_palette_dir(root.path());
        fs::create_dir_all(&dir)?;
        std::os::unix::fs::symlink(&outside, dir.join("evil.json"))?;

        let generated = GeneratedPalette {
            dark: TokenMap::from([("primary".into(), 0xff11_2233)]),
            light: TokenMap::new(),
        };
        assert!(save_custom_palette_from_generated(root.path(), "evil", &generated).is_err());
        assert_eq!(fs::read_to_string(&outside)?, "keep");
        Ok(())
    }
}
