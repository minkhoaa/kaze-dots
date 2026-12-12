use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kaze_core::util::string_utils::{trim_view, url_encode};
use serde_json::Value;

use crate::fixed_palette_json::{
    parse_palette_json, read_json_file, ParsedPaletteFile, PALETTE_FORMAT_VERSION,
};

const CATALOG_URL: &str = "https://api.kaze-shell.dev/palettes";
const PALETTE_URL_BASE: &str = "https://api.kaze-shell.dev/palette";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PalettePreviewMode {
    pub surface: String,
    pub accents: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PalettePreview {
    pub dark: PalettePreviewMode,
    pub light: PalettePreviewMode,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvailablePalette {
    pub name: String,
    pub md5: String,
    pub base: String,
    pub preview: PalettePreview,
}

pub(crate) fn string_field<'a>(object: &'a Value, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn preview_from_mode(mode: &Value) -> PalettePreviewMode {
    PalettePreviewMode {
        surface: string_field(mode, "surface").into(),
        accents: ["primary", "secondary", "tertiary", "error"]
            .into_iter()
            .map(|key| string_field(mode, key))
            .filter(|color| !color.is_empty())
            .map(str::to_owned)
            .collect(),
    }
}

fn parse_catalog(root: Value) -> Option<Vec<AvailablePalette>> {
    let entries = root.get("palettes").unwrap_or(&root).as_array()?;
    let mut palettes = Vec::with_capacity(entries.len());
    for entry in entries {
        let name = entry
            .as_str()
            .unwrap_or_else(|| string_field(entry, "name"));
        if !name.is_empty() {
            palettes.push(AvailablePalette {
                name: name.into(),
                md5: string_field(entry, "md5").into(),
                base: trim_view(string_field(entry, "base")).into(),
                preview: PalettePreview {
                    dark: entry
                        .get("dark")
                        .map_or_else(PalettePreviewMode::default, preview_from_mode),
                    light: entry
                        .get("light")
                        .map_or_else(PalettePreviewMode::default, preview_from_mode),
                },
            });
        }
    }
    palettes.sort_by(|a, b| a.name.cmp(&b.name));
    palettes.dedup_by(|a, b| a.name == b.name);
    Some(palettes)
}

pub fn community_palette_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("community-palettes")
}

pub fn community_palette_catalog_path(cache_root: &Path) -> PathBuf {
    community_palette_cache_dir(cache_root).join(".catalog/palettes.json")
}

pub fn community_palette_cache_path(cache_root: &Path, name: &str) -> PathBuf {
    community_palette_cache_dir(cache_root).join(format!("{}.json", url_encode(name)))
}

pub fn community_palette_catalog_url() -> String {
    format!("{CATALOG_URL}?version={PALETTE_FORMAT_VERSION}")
}

pub fn community_palette_download_url(name: &str) -> String {
    format!(
        "{PALETTE_URL_BASE}/{}?version={PALETTE_FORMAT_VERSION}",
        url_encode(name)
    )
}

pub fn available_community_palettes(cache_root: &Path) -> Vec<AvailablePalette> {
    cached_catalog(cache_root).unwrap_or_default()
}

fn cached_catalog(cache_root: &Path) -> Option<Vec<AvailablePalette>> {
    parse_catalog(read_json_file(&community_palette_catalog_path(cache_root))?)
}

pub fn community_palette_catalog_md5(cache_root: &Path, name: &str) -> String {
    available_community_palettes(cache_root)
        .into_iter()
        .find(|palette| palette.name == name)
        .map_or_else(String::new, |palette| palette.md5)
}

pub fn file_md5_hex(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| crate::community_templates::legacy_md5(&bytes))
}

pub fn sync_community_palette_catalog(
    cache_root: &Path,
    fetch: impl FnOnce(&str) -> io::Result<Vec<u8>>,
) -> io::Result<Vec<AvailablePalette>> {
    let data = fetch(&community_palette_catalog_url())?;
    let root = serde_json::from_slice(&data).map_err(io::Error::other)?;
    let palettes = parse_catalog(root).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid community palette catalog",
        )
    })?;
    store(&community_palette_catalog_path(cache_root), &data)?;
    Ok(palettes)
}

pub fn download_community_palette(
    cache_root: &Path,
    name: &str,
    fetch: impl FnOnce(&str) -> io::Result<Vec<u8>>,
) -> io::Result<ParsedPaletteFile> {
    let data = fetch(&community_palette_download_url(name))?;
    let palette = parse_palette_json(&data)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid community palette"))?;
    store(&community_palette_cache_path(cache_root, name), &data)?;
    Ok(palette)
}

fn store(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed_palette_json::parse_palette_file;

    #[test]
    fn catalog_sync_preserves_preview_and_cached_metadata_on_bad_response() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let catalog = sync_community_palette_catalog(root.path(), |url| {
            assert_eq!(url, "https://api.kaze-shell.dev/palettes?version=2");
            Ok(
                br##"{"palettes":["Zulu",{"name":"Alpha","md5":"abc","base":"  Base  ",
                "dark":{"secondary":"#222","primary":"#111","surface":"#333"}},"Alpha",{},17]}"##
                    .to_vec(),
            )
        })?;
        assert_eq!(
            catalog.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["Alpha", "Zulu"]
        );
        assert_eq!(catalog[0].base, "Base");
        assert_eq!(catalog[0].preview.dark.accents, ["#111", "#222"]);
        assert_eq!(catalog[0].preview.dark.surface, "#333");
        assert!(sync_community_palette_catalog(root.path(), |_| Ok(b"{}".to_vec())).is_err());
        assert_eq!(community_palette_catalog_md5(root.path(), "Alpha"), "abc");
        assert_eq!(available_community_palettes(root.path()), catalog);
        Ok(())
    }

    #[test]
    fn palette_download_encodes_name_and_validates_before_replacing_cache() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let name = "../Ros\u{e9} Pine";
        let parsed = download_community_palette(root.path(), name, |url| {
            assert_eq!(
                url,
                "https://api.kaze-shell.dev/palette/..%2FRos%C3%A9%20Pine?version=2"
            );
            Ok(br##"{"version":2,"dark":{"primary":"#aabbcc","terminal":{}}}"##.to_vec())
        })?;
        let path = community_palette_cache_path(root.path(), name);
        assert_eq!(
            path,
            root.path()
                .join("community-palettes/..%2FRos%C3%A9%20Pine.json")
        );
        assert!(download_community_palette(root.path(), name, |_| Ok(b"{}".to_vec())).is_err());
        assert_eq!(parse_palette_file(&path), Some(parsed));
        Ok(())
    }
}

#[test]
fn wave2b_cache_checksum_uses_exact_bytes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("palette");
    assert!(file_md5_hex(&path).is_none());
    fs::write(&path, b"abc")?;
    assert_eq!(
        file_md5_hex(&path).as_deref(),
        Some("900150983cd24fb0d6963f7d28e17f72")
    );
    Ok(())
}
