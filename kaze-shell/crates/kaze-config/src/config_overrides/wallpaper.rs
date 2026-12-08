use std::borrow::Cow;
use std::collections::BTreeMap;
use std::env;
use std::path::{self, Component, Path, PathBuf};

use toml::{Table, Value};

use crate::config_types::{PaletteSource, ThemeConfig, ThemeMode, WallpaperFavorite};

use super::{ensure_path, ensure_table, node_at, string_at, table_at};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WallpaperState {
    pub default_path: String,
    pub last_path: String,
    pub monitor_paths: BTreeMap<String, String>,
    pub favorites: Vec<WallpaperFavorite>,
}

impl WallpaperState {
    pub fn from_table(merged: &Table) -> Self {
        let path = |scope| {
            node_at(merged, &["wallpaper", scope, "path"])
                .and_then(Value::as_str)
                .map_or_else(String::new, |path| expand_user_path(path).into_owned())
        };
        let monitor_paths = table_at(merged, &["wallpaper", "monitors"])
            .into_iter()
            .flatten()
            .filter_map(|(connector, value)| {
                let path = string_at(value.as_table()?, "path")?;
                Some((connector.clone(), expand_user_path(path).into_owned()))
            })
            .collect();
        let favorites = node_at(merged, &["wallpaper", "favorite"])
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|value| {
                let table = value.as_table()?;
                let configured_path = string_at(table, "path")?;
                let path = normalize_wallpaper_path(&expand_env_vars(configured_path));
                if path.is_empty() {
                    return None;
                }
                let text = |key| string_at(table, key).map_or_else(String::new, str::to_owned);
                Some(WallpaperFavorite {
                    path,
                    configured_path: configured_path.to_owned(),
                    theme_mode: string_at(table, "theme_mode").and_then(ThemeMode::from_key),
                    palette_source: string_at(table, "palette_source")
                        .and_then(PaletteSource::from_key),
                    builtin_palette: text("builtin_palette"),
                    community_palette: text("community_palette"),
                    custom_palette: text("custom_palette"),
                    wallpaper_scheme: text("wallpaper_scheme"),
                })
            })
            .collect();
        Self {
            default_path: path("default"),
            last_path: path("last"),
            monitor_paths,
            favorites,
        }
    }

    pub fn has_configured_wallpaper(&self) -> bool {
        !self.default_path.is_empty()
            || !self.last_path.is_empty()
            || !self.monitor_paths.is_empty()
    }

    pub fn wallpaper_path<'a>(&'a self, connector: &str, bundled: Option<&'a str>) -> &'a str {
        self.fallback_wallpaper_path(bundled)
            .or_else(|| self.monitor_paths.get(connector).map(String::as_str))
            .unwrap_or(&self.default_path)
    }

    pub fn default_wallpaper_path<'a>(&'a self, bundled: Option<&'a str>) -> &'a str {
        self.fallback_wallpaper_path(bundled)
            .unwrap_or(&self.default_path)
    }

    pub fn palette_wallpaper_path<'a>(&'a self, bundled: Option<&'a str>) -> &'a str {
        if let Some(path) = self.fallback_wallpaper_path(bundled) {
            return path;
        }
        if !self.last_path.is_empty() {
            return &self.last_path;
        }
        &self.default_path
    }

    pub fn greeter_sync_wallpaper_path<'a>(&'a self, bundled: Option<&'a str>) -> &'a str {
        let palette_path = self.palette_wallpaper_path(bundled);
        if !palette_path.is_empty() {
            return palette_path;
        }
        self.monitor_paths
            .values()
            .find(|path| !path.is_empty())
            .map_or("", String::as_str)
    }

    fn fallback_wallpaper_path<'a>(&self, bundled: Option<&'a str>) -> Option<&'a str> {
        if self.has_configured_wallpaper() {
            return None;
        }
        bundled.filter(|path| !path.is_empty() && Path::new(path).exists())
    }

    pub fn set_wallpaper_path(
        &self,
        overrides: &Table,
        connector: Option<&str>,
        path: &str,
    ) -> Option<Table> {
        let selected = match connector {
            Some(connector) => self.monitor_paths.get(connector).map(String::as_str),
            None => Some(self.default_path.as_str()),
        };
        let last_changed = self.last_path != path;
        if selected == Some(path) && !last_changed {
            return None;
        }
        let mut next = overrides.clone();
        let wallpaper = ensure_table(&mut next, "wallpaper");
        write_selected_path(wallpaper, connector, path);
        if last_changed {
            write_path(wallpaper, &["last"], path);
        }
        Some(next)
    }

    pub fn apply_wallpaper_selection(
        &self,
        overrides: &Table,
        theme: &ThemeConfig,
        connector: Option<&str>,
        path: &str,
        preset: Option<&WallpaperFavorite>,
        all_connectors: &[String],
    ) -> Option<Table> {
        let connector = connector.filter(|connector| !connector.is_empty());
        let monitor_changed =
            |connector: &str| self.monitor_paths.get(connector).map(String::as_str) != Some(path);
        let selected_changed = match connector {
            Some(connector) => monitor_changed(connector),
            None => {
                self.default_path != path
                    || all_connectors
                        .iter()
                        .any(|connector| !connector.is_empty() && monitor_changed(connector))
            }
        };
        let last_changed = self.last_path != path;
        let mut next = preset.and_then(|preset| apply_favorite_theme(overrides, theme, preset));
        if !selected_changed && !last_changed && next.is_none() {
            return None;
        }
        let wallpaper = ensure_table(next.get_or_insert_with(|| overrides.clone()), "wallpaper");
        write_selected_path(wallpaper, connector, path);
        if connector.is_none() {
            for connector in all_connectors
                .iter()
                .filter(|connector| !connector.is_empty())
            {
                write_selected_path(wallpaper, Some(connector), path);
            }
        }
        if last_changed {
            write_path(wallpaper, &["last"], path);
        }
        next
    }

    pub fn wallpaper_favorite(&self, path: &str) -> Option<&WallpaperFavorite> {
        let normalized = normalize_wallpaper_path(path);
        self.favorites
            .iter()
            .find(|favorite| favorite.path == normalized)
    }

    pub fn is_wallpaper_favorite(&self, path: &str) -> bool {
        self.wallpaper_favorite(path).is_some()
    }

    pub fn add_wallpaper_favorite(
        &self,
        overrides: &Table,
        path: &str,
        preset: Option<&WallpaperFavorite>,
    ) -> Option<Table> {
        let path = normalize_wallpaper_path(path);
        if path.is_empty() {
            return None;
        }
        let mut favorite = preset.cloned().unwrap_or_default();
        favorite.path = path;
        Some(write_favorites(
            overrides,
            self.favorites
                .iter()
                .filter(|entry| entry.path != favorite.path)
                .chain([&favorite]),
        ))
    }

    pub fn remove_wallpaper_favorite(&self, overrides: &Table, path: &str) -> Option<Table> {
        let normalized = normalize_wallpaper_path(path);
        if !self
            .favorites
            .iter()
            .any(|favorite| favorite.path == normalized)
        {
            return None;
        }
        Some(write_favorites(
            overrides,
            self.favorites
                .iter()
                .filter(|favorite| favorite.path != normalized),
        ))
    }

    pub fn set_wallpaper_favorite_theme_mode(
        &self,
        overrides: &Table,
        path: &str,
        mode: ThemeMode,
    ) -> Option<Table> {
        let existing = self.wallpaper_favorite(path)?;
        if existing.theme_mode == Some(mode) {
            return None;
        }
        let mut updated = existing.clone();
        updated.theme_mode = Some(mode);
        Some(self.replace_favorite(overrides, existing, &updated))
    }

    pub fn set_wallpaper_favorite_palette_source(
        &self,
        overrides: &Table,
        path: &str,
        source: Option<PaletteSource>,
        theme: &ThemeConfig,
    ) -> Option<Table> {
        let existing = self.wallpaper_favorite(path)?;
        let seed = source.filter(|&source| favorite_palette(existing, source).is_empty());
        if existing.palette_source == source && seed.is_none() {
            return None;
        }
        let mut updated = existing.clone();
        updated.palette_source = source;
        if let Some(source) = seed {
            favorite_palette_mut(&mut updated, source).clone_from(theme_palette(theme, source));
        }
        Some(self.replace_favorite(overrides, existing, &updated))
    }

    pub fn set_wallpaper_favorite_palette_selection(
        &self,
        overrides: &Table,
        path: &str,
        selection: &str,
    ) -> Option<Table> {
        let normalized = normalize_wallpaper_path(path);
        let existing = self
            .favorites
            .iter()
            .find(|favorite| favorite.path == normalized && favorite.palette_source.is_some())?;
        let source = existing.palette_source?;
        if favorite_palette(existing, source) == selection {
            return None;
        }
        let mut updated = existing.clone();
        *favorite_palette_mut(&mut updated, source) = selection.to_owned();
        Some(self.replace_favorite(overrides, existing, &updated))
    }

    fn replace_favorite(
        &self,
        overrides: &Table,
        existing: &WallpaperFavorite,
        new: &WallpaperFavorite,
    ) -> Table {
        write_favorites(
            overrides,
            self.favorites.iter().map(|favorite| {
                if std::ptr::eq(favorite, existing) {
                    new
                } else {
                    favorite
                }
            }),
        )
    }
}

fn apply_favorite_theme(
    overrides: &Table,
    theme: &ThemeConfig,
    favorite: &WallpaperFavorite,
) -> Option<Table> {
    let mode = favorite.theme_mode.filter(|&mode| mode != theme.mode);
    let source_override = favorite
        .palette_source
        .filter(|&source| source != theme.source);
    let selection = favorite.palette_source.and_then(|source| {
        let selection = favorite_palette(favorite, source);
        (!selection.is_empty() && selection != theme_palette(theme, source))
            .then_some((source, selection))
    });
    if mode.is_none() && source_override.is_none() && selection.is_none() {
        return None;
    }
    let mut next = overrides.clone();
    let theme = ensure_table(&mut next, "theme");
    if let Some(mode) = mode {
        theme.insert("mode".into(), mode.as_str().into());
    }
    if let Some(source) = source_override {
        theme.insert("source".into(), source.as_str().into());
    }
    if let Some((source, selection)) = selection {
        theme.insert(theme_palette_key(source).into(), selection.as_str().into());
    }
    Some(next)
}

fn write_selected_path(table: &mut Table, connector: Option<&str>, path: &str) {
    match connector {
        Some(connector) => write_path(table, &["monitors", connector], path),
        None => write_path(table, &["default"], path),
    }
}

fn write_path(table: &mut Table, scope: &[&str], path: &str) {
    ensure_path(table, scope).insert("path".into(), path.into());
}

fn write_favorites<'a>(
    overrides: &Table,
    favorites: impl Iterator<Item = &'a WallpaperFavorite>,
) -> Table {
    let array: Vec<_> = favorites
        .map(|favorite| {
            let path = if favorite.configured_path.is_empty() {
                &favorite.path
            } else {
                &favorite.configured_path
            };
            let mut entry = Table::from_iter([("path".into(), path.as_str().into())]);
            if let Some(mode) = favorite.theme_mode {
                entry.insert("theme_mode".into(), mode.as_str().into());
            }
            if let Some(source) = favorite.palette_source {
                entry.insert("palette_source".into(), source.as_str().into());
                let selection = favorite_palette(favorite, source);
                if !selection.is_empty() {
                    entry.insert(
                        favorite_palette_key(source).into(),
                        selection.as_str().into(),
                    );
                }
            }
            Value::Table(entry)
        })
        .collect();
    let mut next = overrides.clone();
    let wallpaper = ensure_table(&mut next, "wallpaper");
    if array.is_empty() {
        wallpaper.remove("favorite");
    } else {
        wallpaper.insert("favorite".into(), Value::Array(array));
    }
    next
}

pub(super) fn theme_palette_key(source: PaletteSource) -> &'static str {
    match source {
        PaletteSource::Builtin => "builtin",
        _ => favorite_palette_key(source),
    }
}

fn favorite_palette_key(source: PaletteSource) -> &'static str {
    match source {
        PaletteSource::Builtin => "builtin_palette",
        PaletteSource::Wallpaper => "wallpaper_scheme",
        PaletteSource::Community => "community_palette",
        PaletteSource::Custom => "custom_palette",
    }
}

fn theme_palette(theme: &ThemeConfig, source: PaletteSource) -> &String {
    match source {
        PaletteSource::Builtin => &theme.builtin_palette,
        PaletteSource::Wallpaper => &theme.wallpaper_scheme,
        PaletteSource::Community => &theme.community_palette,
        PaletteSource::Custom => &theme.custom_palette,
    }
}

fn favorite_palette(favorite: &WallpaperFavorite, source: PaletteSource) -> &String {
    match source {
        PaletteSource::Builtin => &favorite.builtin_palette,
        PaletteSource::Wallpaper => &favorite.wallpaper_scheme,
        PaletteSource::Community => &favorite.community_palette,
        PaletteSource::Custom => &favorite.custom_palette,
    }
}

fn favorite_palette_mut(favorite: &mut WallpaperFavorite, source: PaletteSource) -> &mut String {
    match source {
        PaletteSource::Builtin => &mut favorite.builtin_palette,
        PaletteSource::Wallpaper => &mut favorite.wallpaper_scheme,
        PaletteSource::Community => &mut favorite.community_palette,
        PaletteSource::Custom => &mut favorite.custom_palette,
    }
}

pub(super) fn valid_palette_selection(
    source: PaletteSource,
    selection: &str,
    custom_dir: &Path,
) -> bool {
    !selection.is_empty()
        && match source {
            PaletteSource::Builtin => matches!(
                selection,
                "Ayu"
                    | "Catppuccin"
                    | "Dracula"
                    | "Eldritch"
                    | "Gruvbox"
                    | "Kanagawa"
                    | "Kaze Shell"
                    | "Nord"
                    | "Ros\u{e9} Pine"
                    | "Tokyo-Night"
            ),
            PaletteSource::Wallpaper => matches!(
                selection,
                "m3-tonal-spot"
                    | "m3-content"
                    | "m3-fruit-salad"
                    | "m3-rainbow"
                    | "m3-monochrome"
                    | "vibrant"
                    | "faithful"
                    | "soft"
                    | "dysfunctional"
                    | "muted"
            ),
            PaletteSource::Community => true,
            PaletteSource::Custom => custom_dir.join(format!("{selection}.json")).exists(),
        }
}

fn expand_user_path(path: &str) -> Cow<'_, str> {
    if path == "~" || path.starts_with("~/") {
        if let Ok(home) = env::var("HOME") {
            if !home.is_empty() {
                return Cow::Owned(if let Some(tail) = path.strip_prefix("~/") {
                    Path::new(&home).join(tail).to_string_lossy().into_owned()
                } else {
                    home
                });
            }
        }
    }
    Cow::Borrowed(path)
}

fn expand_env_vars(path: &str) -> Cow<'_, str> {
    let Some(mut dollar) = path.find('$') else {
        return Cow::Borrowed(path);
    };
    let mut expanded = String::with_capacity(path.len());
    let mut cursor = 0;
    loop {
        expanded.push_str(&path[cursor..dollar]);
        let tail = &path[dollar + 1..];
        let name = if let Some(braced) = tail.strip_prefix('{') {
            braced
                .split_once('}')
                .map(|(name, _)| (name, name.len() + 2))
        } else if tail
            .as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
        {
            let len = tail
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count();
            Some((&tail[..len], len))
        } else {
            None
        };
        cursor = dollar + 1;
        if let Some((name, len)) = name {
            if let Ok(value) = env::var(name) {
                expanded.push_str(&value);
            }
            cursor += len;
        } else {
            expanded.push('$');
        }
        let Some(next) = path[cursor..].find('$') else {
            break;
        };
        dollar = cursor + next;
    }
    expanded.push_str(&path[cursor..]);
    Cow::Owned(expanded)
}

fn normalize_wallpaper_path(path: &str) -> String {
    if path.is_empty() || path.starts_with("color:") {
        return path.to_owned();
    }
    let expanded = expand_user_path(path);
    let absolute =
        path::absolute(expanded.as_ref()).unwrap_or_else(|_| PathBuf::from(expanded.as_ref()));
    let mut normalized = PathBuf::new();
    let mut trailing_directory = false;
    for component in absolute.components() {
        match component {
            Component::CurDir => trailing_directory = true,
            Component::ParentDir if normalized.file_name().is_some_and(|name| name != "..") => {
                normalized.pop();
                trailing_directory = true;
            }
            Component::ParentDir if normalized.has_root() => trailing_directory = true,
            _ => {
                normalized.push(component.as_os_str());
                trailing_directory = false;
            }
        }
    }
    let raw = absolute.as_os_str().as_encoded_bytes();
    if normalized.as_os_str().is_empty() {
        normalized.push(".");
    } else if normalized.file_name().is_some_and(|name| name != "..")
        && (trailing_directory || raw.ends_with(b"/") || raw.ends_with(b"/."))
    {
        normalized.push("");
    }
    normalized.to_string_lossy().into_owned()
}
