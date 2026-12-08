use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::builtin_palettes::{expand_builtin_palette, find_builtin_palette};
use crate::fixed_palette::{apply_standard_terminal_colors, map_generated_palette_mode};
use crate::image_loader::load_and_resize;
use crate::palette::{lerp_ui_palette, GeneratedPalette, UiPalette};
use crate::palette_generator::generate;
use crate::palette_transform::{apply_high_contrast, apply_pure_black_dark};
use crate::scheme::{scheme_from_str, Scheme};

#[cfg(test)]
#[path = "theme_service_tests.rs"]
mod tests;

pub const TRANSITION_DURATION: Duration = Duration::from_millis(400);
pub const TRANSITION_TICK: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Dark,
    Light,
    #[default]
    Auto,
}

impl ThemeMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Auto,
            Self::Auto => Self::Dark,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    fn resolve(self, night: bool) -> ResolvedMode {
        match self {
            Self::Dark => ResolvedMode::Dark,
            Self::Light => ResolvedMode::Light,
            Self::Auto if night => ResolvedMode::Dark,
            Self::Auto => ResolvedMode::Light,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedMode {
    Dark,
    Light,
}

impl ResolvedMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaletteSource {
    #[default]
    Builtin,
    Wallpaper,
    Community,
    Custom,
}

impl PaletteSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Wallpaper => "wallpaper",
            Self::Community => "community",
            Self::Custom => "custom",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "builtin" => Some(Self::Builtin),
            "wallpaper" => Some(Self::Wallpaper),
            "community" => Some(Self::Community),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalColors {
    #[default]
    Palette,
    Standard,
}

#[derive(Clone, Debug)]
pub struct ThemeConfig {
    pub mode: ThemeMode,
    pub shell_mode: Option<ThemeMode>,
    pub source: PaletteSource,
    pub builtin_palette: String,
    pub wallpaper_scheme: String,
    pub community_palette: String,
    pub custom_palette: String,
    pub terminal_colors: TerminalColors,
    pub pure_black_dark: bool,
    pub high_contrast: bool,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            shell_mode: None,
            source: PaletteSource::Builtin,
            builtin_palette: "Kaze Shell".into(),
            wallpaper_scheme: "m3-content".into(),
            community_palette: String::new(),
            custom_palette: String::new(),
            terminal_colors: TerminalColors::Palette,
            pure_black_dark: false,
            high_contrast: false,
        }
    }
}

impl ThemeConfig {
    pub fn color_scheme(&self) -> &str {
        match self.source {
            PaletteSource::Builtin => &self.builtin_palette,
            PaletteSource::Wallpaper => &self.wallpaper_scheme,
            PaletteSource::Community => &self.community_palette,
            PaletteSource::Custom => &self.custom_palette,
        }
    }

    fn has_auto_mode(&self) -> bool {
        self.mode == ThemeMode::Auto || self.shell_mode == Some(ThemeMode::Auto)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub night: bool,
    pub until_boundary: Duration,
}

impl Schedule {
    pub fn solar(latitude: Option<f64>, longitude: Option<f64>, wall: SystemTime) -> Self {
        let secs = wall
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0i64, |d| d.as_secs() as i64);
        if let (Some(lat), Some(lon)) = (
            latitude.filter(|v| v.is_finite() && (-90.0..=90.0).contains(v)),
            longitude.filter(|v| v.is_finite() && (-180.0..=180.0).contains(v)),
        ) {
            return solar_schedule(lat, lon, secs);
        }
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let t = secs as libc::time_t;
        unsafe {
            libc::localtime_r(&t, &mut tm);
        }
        let sec_of_day =
            i64::from(tm.tm_hour) * 3600 + i64::from(tm.tm_min) * 60 + i64::from(tm.tm_sec);
        let sunrise = 6 * 3600;
        let sunset = 18 * 3600;
        let (night, until) = if sec_of_day < sunrise {
            (true, sunrise - sec_of_day)
        } else if sec_of_day < sunset {
            (false, sunset - sec_of_day)
        } else {
            (true, 86400 - sec_of_day + sunrise)
        };
        Self {
            night,
            until_boundary: Duration::from_secs(until.max(1) as u64),
        }
    }
}

fn solar_elevation_deg(lat_deg: f64, lon_deg: f64, unix_secs: i64) -> f64 {
    let jd = unix_secs as f64 / 86400.0 + 2440587.5;
    let t = (jd - 2451545.0) / 36525.0;
    let l0 = (280.46646 + t * (36000.76983 + t * 0.0003032)).rem_euclid(360.0);
    let m = (357.52911 + t * (35999.05029 - t * 0.0001537)).rem_euclid(360.0);
    let e = 0.016708634 - t * (0.000042037 + 0.0000001267 * t);
    let m_rad = m.to_radians();
    let eq_center = m_rad.sin() * (1.914602 - t * (0.004817 + 0.000014 * t))
        + (2.0 * m_rad).sin() * (0.019993 - 0.000101 * t)
        + (3.0 * m_rad).sin() * 0.000289;
    let true_lon = l0 + eq_center;
    let omega = (125.04 - 1934.136 * t).to_radians();
    let app_lon = true_lon - 0.00569 - 0.00478 * omega.sin();
    let obliq = (23.0
        + (26.0 + (21.448 - t * (46.815 + t * (0.00059 - t * 0.001813))) / 60.0) / 60.0
        + 0.00256 * omega.cos())
    .to_radians();
    let decl = (obliq.sin() * app_lon.to_radians().sin()).asin();
    let y = (obliq / 2.0).tan().powi(2);
    let l0_rad = l0.to_radians();
    let eq_time_min = 4.0
        * (y * (2.0 * l0_rad).sin() - 2.0 * e * m_rad.sin()
            + 4.0 * e * y * m_rad.sin() * (2.0 * l0_rad).cos()
            - 0.5 * y * y * (4.0 * l0_rad).sin()
            - 1.25 * e * e * (2.0 * m_rad).sin())
        .to_degrees();
    let utc_min = (unix_secs.rem_euclid(86400) as f64) / 60.0;
    let true_solar_min = (utc_min + eq_time_min + 4.0 * lon_deg).rem_euclid(1440.0);
    let hour_angle = (true_solar_min / 4.0 - 180.0).to_radians();
    let lat_rad = lat_deg.to_radians();
    let cos_zenith = (lat_rad.sin() * decl.sin() + lat_rad.cos() * decl.cos() * hour_angle.cos())
        .clamp(-1.0, 1.0);
    90.0 - cos_zenith.acos().to_degrees()
}

fn solar_schedule(lat: f64, lon: f64, now_secs: i64) -> Schedule {
    const TWILIGHT_DEG: f64 = -0.833;
    let night = solar_elevation_deg(lat, lon, now_secs) < TWILIGHT_DEG;
    let step = 300i64;
    let horizon = 86400i64;
    let mut probe = step;
    let mut until = horizon;
    while probe <= horizon {
        let is_night = solar_elevation_deg(lat, lon, now_secs + probe) < TWILIGHT_DEG;
        if is_night != night {
            let mut lo = probe - step;
            let mut hi = probe;
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if (solar_elevation_deg(lat, lon, now_secs + mid) < TWILIGHT_DEG) == night {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            until = hi;
            break;
        }
        probe += step;
    }
    Schedule {
        night,
        until_boundary: Duration::from_secs(until.max(1) as u64),
    }
}

pub trait ThemeHost {
    fn schedule(&self, latitude: Option<f64>, longitude: Option<f64>) -> Schedule;
    fn set_mode(&mut self, mode: ThemeMode) -> Result<(), String>;
    fn set_color_scheme(&mut self, source: PaletteSource, name: &str) -> Result<(), String>;
    fn load_custom(&self, name: &str) -> Result<GeneratedPalette, String>;
    fn load_community(&self, name: &str) -> CommunityPalette;
    fn download_community(&mut self, name: &str);
    fn save_custom(
        &mut self,
        wallpaper: &Path,
        scheme: &str,
        palette: &GeneratedPalette,
    ) -> Result<String, String>;
    fn decode_wallpaper(&mut self, request: WallpaperRequest);
    fn palette_changed(&mut self, palette: &UiPalette, shell_mode: ResolvedMode);
    fn theme_resolved(&mut self, palette: &GeneratedPalette, mode: ResolvedMode);
}

#[derive(Debug, Default)]
pub struct CommunityPalette {
    pub generated: Option<GeneratedPalette>,
    pub stale: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WallpaperKey {
    path: PathBuf,
    scheme_name: String,
    scheme: Scheme,
    modified: Option<SystemTime>,
}

impl WallpaperKey {
    fn new(path: &Path, scheme: &str) -> Option<Self> {
        if path.as_os_str().is_empty() {
            return None;
        }
        Some(Self {
            path: path.to_owned(),
            scheme_name: scheme.to_owned(),
            scheme: scheme_from_str(scheme).unwrap_or(Scheme::Content),
            modified: fs::metadata(path).and_then(|meta| meta.modified()).ok(),
        })
    }

    fn decode(&self) -> Result<GeneratedPalette, String> {
        let image = load_and_resize(&self.path, self.scheme)?;
        generate(&image.rgb, self.scheme)
    }
}

#[derive(Debug)]
pub struct WallpaperRequest {
    id: u64,
    key: WallpaperKey,
}

impl WallpaperRequest {
    pub fn path(&self) -> &Path {
        &self.key.path
    }

    pub fn decode(self) -> WallpaperResult {
        let generated = self.key.decode();
        WallpaperResult {
            request: self,
            generated,
        }
    }
}

#[derive(Debug)]
pub struct WallpaperResult {
    request: WallpaperRequest,
    pub generated: Result<GeneratedPalette, String>,
}

struct Transition {
    started: Instant,
    from: UiPalette,
    target: UiPalette,
}

pub struct ThemeService<H> {
    host: H,
    config: ThemeConfig,
    wallpaper: PathBuf,
    palette: UiPalette,
    app_mode: ResolvedMode,
    shell_mode: ResolvedMode,
    coords: (Option<f64>, Option<f64>),
    auto_deadline: Option<Instant>,
    transition: Option<Transition>,
    pending_resolved: Option<GeneratedPalette>,
    wallpaper_cache: Option<(WallpaperKey, GeneratedPalette)>,
    wallpaper_requested: Option<(u64, WallpaperKey)>,
    wallpaper_failed: Option<WallpaperKey>,
    request_id: u64,
    community_inflight: std::collections::HashSet<String>,
}

fn builtin_palette(name: &str) -> GeneratedPalette {
    let palette = find_builtin_palette(name)
        .or_else(|| find_builtin_palette("Kaze Shell"))
        .expect("Kaze Shell is in the built-in catalog");
    expand_builtin_palette(palette)
}

impl<H: ThemeHost> ThemeService<H> {
    pub fn new(host: H, config: ThemeConfig, wallpaper: PathBuf) -> Self {
        Self {
            host,
            config,
            wallpaper,
            palette: map_generated_palette_mode(&builtin_palette("Kaze Shell").dark),
            app_mode: ResolvedMode::Dark,
            shell_mode: ResolvedMode::Dark,
            coords: (None, None),
            auto_deadline: None,
            transition: None,
            pending_resolved: None,
            wallpaper_cache: None,
            wallpaper_requested: None,
            wallpaper_failed: None,
            request_id: 0,
            community_inflight: std::collections::HashSet::new(),
        }
    }

    pub fn host(&self) -> &H {
        &self.host
    }
    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
    pub fn palette(&self) -> &UiPalette {
        &self.palette
    }
    pub fn configured_mode(&self) -> ThemeMode {
        self.config.mode
    }
    pub fn resolved_mode(&self) -> ResolvedMode {
        self.app_mode
    }
    pub fn resolved_shell_mode(&self) -> ResolvedMode {
        self.shell_mode
    }
    pub fn is_light_mode(&self) -> bool {
        self.shell_mode == ResolvedMode::Light
    }
    pub fn transitioning(&self) -> bool {
        self.transition.is_some()
    }
    pub fn auto_deadline(&self) -> Option<Instant> {
        self.auto_deadline
    }

    pub fn apply(&mut self, now: Instant) {
        self.resolve(now, false);
    }

    pub fn on_config_reload(&mut self, config: ThemeConfig, wallpaper: PathBuf, now: Instant) {
        self.config = config;
        self.wallpaper = wallpaper;
        self.resolve(now, true);
    }

    pub fn on_wallpaper_change(&mut self, wallpaper: PathBuf, now: Instant) {
        self.wallpaper = wallpaper;
        if self.config.source == PaletteSource::Wallpaper {
            self.resolve(now, true);
        }
    }

    pub fn on_auto_scheme_changed(&mut self, now: Instant) {
        if self.config.has_auto_mode() {
            self.resolve(now, true);
        }
    }

    pub fn set_auto_coordinates(
        &mut self,
        latitude: Option<f64>,
        longitude: Option<f64>,
        now: Instant,
    ) {
        let coords = (
            latitude.filter(|v| v.is_finite()),
            longitude.filter(|v| v.is_finite()),
        );
        if self.coords != coords {
            self.coords = coords;
            self.on_auto_scheme_changed(now);
        }
    }

    pub fn toggle_light_dark(&mut self) -> Result<(), String> {
        self.host.set_mode(if self.app_mode == ResolvedMode::Light {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        })
    }

    pub fn cycle_mode(&mut self) -> Result<(), String> {
        self.host.set_mode(self.config.mode.next())
    }

    pub fn on_wallpaper_decoded(&mut self, result: WallpaperResult, now: Instant) {
        let WallpaperResult { request, generated } = result;
        if !self
            .wallpaper_requested
            .as_ref()
            .is_some_and(|(id, _)| *id == request.id)
        {
            return;
        }
        self.wallpaper_requested = None;
        match generated {
            Ok(palette) => self.wallpaper_cache = Some((request.key, palette)),
            Err(_) => self.wallpaper_failed = Some(request.key),
        }
        if self.config.source == PaletteSource::Wallpaper {
            self.resolve(now, true);
        }
    }

    pub fn on_community_downloaded(&mut self, name: &str, success: bool, now: Instant) {
        self.community_inflight.remove(name);
        if success
            && self.config.source == PaletteSource::Community
            && self.config.community_palette == name
        {
            self.resolve(now, true);
        }
    }

    fn cached_wallpaper(&self, key: &WallpaperKey) -> Option<&GeneratedPalette> {
        let (cache_key, palette) = self.wallpaper_cache.as_ref()?;
        (key.modified.is_some() && cache_key == key).then_some(palette)
    }

    fn decode_now(&mut self, key: WallpaperKey) -> Result<GeneratedPalette, String> {
        if let Some(palette) = self.cached_wallpaper(&key) {
            return Ok(palette.clone());
        }
        let generated = key.decode()?;
        if key.modified.is_some() {
            self.wallpaper_cache = Some((key, generated.clone()));
        }
        Ok(generated)
    }

    fn resolve(&mut self, now: Instant, animate: bool) {
        let schedule = self
            .config
            .has_auto_mode()
            .then(|| self.host.schedule(self.coords.0, self.coords.1));
        self.auto_deadline = schedule.and_then(|s| now.checked_add(s.until_boundary));
        let night = schedule.is_some_and(|s| s.night);
        let mode = self.config.mode.resolve(night);
        let shell_mode = self
            .config
            .shell_mode
            .unwrap_or(self.config.mode)
            .resolve(night);
        let mut generated = match self.config.source {
            PaletteSource::Builtin => None,
            PaletteSource::Custom => self.host.load_custom(&self.config.custom_palette).ok(),
            PaletteSource::Community if !self.config.community_palette.is_empty() => {
                let name = &self.config.community_palette;
                let result = self.host.load_community(name);
                if result.stale && self.community_inflight.insert(name.clone()) {
                    self.host.download_community(name);
                }
                result.generated
            }
            PaletteSource::Community => None,
            PaletteSource::Wallpaper => {
                let key = WallpaperKey::new(&self.wallpaper, &self.config.wallpaper_scheme);
                let wallpaper = if let Some(key) = key {
                    if let Some(palette) = self.cached_wallpaper(&key) {
                        Some(palette.clone())
                    } else if !animate || key.modified.is_none() {
                        self.decode_now(key).ok()
                    } else if self.wallpaper_failed.as_ref() == Some(&key) {
                        None
                    } else {
                        if !self
                            .wallpaper_requested
                            .as_ref()
                            .is_some_and(|(_, pending)| *pending == key)
                        {
                            self.request_id = self.request_id.wrapping_add(1);
                            self.wallpaper_requested = Some((self.request_id, key.clone()));
                            self.host.decode_wallpaper(WallpaperRequest {
                                id: self.request_id,
                                key,
                            });
                        }
                        return;
                    }
                } else {
                    None
                };
                wallpaper.map(|mut palette| {
                    if self.config.terminal_colors == TerminalColors::Standard {
                        apply_standard_terminal_colors(&mut palette);
                    }
                    palette
                })
            }
        }
        .unwrap_or_else(|| builtin_palette(&self.config.builtin_palette));
        if self.config.pure_black_dark {
            apply_pure_black_dark(&mut generated);
        }
        if self.config.high_contrast {
            apply_high_contrast(&mut generated);
        }
        let target = map_generated_palette_mode(match shell_mode {
            ResolvedMode::Light => &generated.light,
            ResolvedMode::Dark => &generated.dark,
        });
        let mode_changed = self.shell_mode != shell_mode;
        self.app_mode = mode;
        self.shell_mode = shell_mode;
        self.pending_resolved = Some(generated);
        if !animate || (self.transition.is_none() && self.palette == target) {
            self.transition = None;
            let changed = self.palette != target;
            self.palette = target;
            if changed || mode_changed {
                self.host.palette_changed(&self.palette, self.shell_mode);
            }
            self.publish_resolved();
        } else if self.transition.as_ref().is_some_and(|t| t.target == target) {
            self.publish_resolved();
        } else {
            self.transition = Some(Transition {
                started: now,
                from: self.palette,
                target,
            });
        }
    }

    pub fn tick_transition(&mut self, now: Instant) {
        let Some(t) = &self.transition else { return };
        let elapsed = now.saturating_duration_since(t.started);
        self.palette = if elapsed >= TRANSITION_DURATION {
            let target = t.target;
            self.transition = None;
            target
        } else {
            let p = elapsed.as_secs_f32() / TRANSITION_DURATION.as_secs_f32();
            lerp_ui_palette(&t.from, &t.target, 1.0 - (1.0 - p).powi(3))
        };
        self.host.palette_changed(&self.palette, self.shell_mode);
        self.publish_resolved();
    }

    fn publish_resolved(&mut self) {
        if let Some(palette) = self.pending_resolved.take() {
            self.host.theme_resolved(&palette, self.app_mode);
        }
    }

    pub fn save_wallpaper_palette_as_custom(&mut self) -> Result<String, String> {
        if self.config.source != PaletteSource::Wallpaper {
            return Err("palette source is not wallpaper".into());
        }
        let key = WallpaperKey::new(&self.wallpaper, &self.config.wallpaper_scheme)
            .ok_or_else(|| "wallpaper path is empty".to_owned())?;
        let mut palette = self.decode_now(key)?;
        if self.config.terminal_colors == TerminalColors::Standard {
            apply_standard_terminal_colors(&mut palette);
        }
        let name =
            self.host
                .save_custom(&self.wallpaper, &self.config.wallpaper_scheme, &palette)?;
        self.host.set_color_scheme(PaletteSource::Custom, &name)?;
        Ok(name)
    }

    pub fn dispatch_ipc(&mut self, command: &str, args: &str) -> Option<String> {
        let response = match command {
            "theme-mode-get" => format!("{}\n", self.app_mode.as_str()),
            "theme-mode-toggle" => ipc_result(self.toggle_light_dark()),
            "theme-mode-set" => match ThemeMode::parse(args.trim()) {
                Some(mode) => ipc_result(self.host.set_mode(mode)),
                None => "error: expected dark, light, or auto\n".into(),
            },
            "color-scheme-get" => format!(
                "{} {}\n",
                self.config.source.as_str(),
                self.config.color_scheme()
            ),
            "color-scheme-set" => {
                let mut words = args.split_whitespace();
                let source = words.next();
                let value = words.collect::<Vec<_>>().join(" ");
                if value.is_empty() {
                    "error: expected <builtin|wallpaper|community|custom> <name-or-scheme>\n".into()
                } else if let Some(source) = source.and_then(PaletteSource::parse) {
                    self.host.set_color_scheme(source, &value).map_or_else(
                        |_| "error: unknown scheme/palette or settings not writable\n".into(),
                        |()| "ok\n".into(),
                    )
                } else {
                    "error: unknown palette source (expected builtin, wallpaper, community, or custom)\n".into()
                }
            }
            _ => return None,
        };
        Some(response)
    }
}

fn ipc_result(result: Result<(), String>) -> String {
    result.map_or_else(|error| format!("error: {error}\n"), |()| "ok\n".into())
}
