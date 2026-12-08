use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;

#[derive(Default)]
struct Host {
    night: bool,
    requests: Vec<WallpaperRequest>,
    downloads: Vec<String>,
    written_modes: Vec<ThemeMode>,
    selection: Vec<(PaletteSource, String)>,
    saved: Option<GeneratedPalette>,
    events: Vec<(&'static str, ResolvedMode)>,
    community: Option<GeneratedPalette>,
    custom: Option<GeneratedPalette>,
    stale: bool,
    resolved: Option<GeneratedPalette>,
}

impl ThemeHost for Host {
    fn schedule(&self, _: Option<f64>, _: Option<f64>) -> Schedule {
        Schedule {
            night: self.night,
            until_boundary: Duration::from_secs(90),
        }
    }

    fn set_mode(&mut self, mode: ThemeMode) -> Result<(), String> {
        self.written_modes.push(mode);
        Ok(())
    }

    fn set_color_scheme(&mut self, source: PaletteSource, name: &str) -> Result<(), String> {
        self.selection.push((source, name.into()));
        Ok(())
    }

    fn load_custom(&self, name: &str) -> Result<GeneratedPalette, String> {
        self.custom.clone().ok_or_else(|| format!("missing {name}"))
    }

    fn load_community(&self, _: &str) -> CommunityPalette {
        CommunityPalette {
            generated: self.community.clone(),
            stale: self.stale,
        }
    }

    fn download_community(&mut self, name: &str) {
        self.downloads.push(name.into());
    }

    fn save_custom(
        &mut self,
        _: &Path,
        _: &str,
        palette: &GeneratedPalette,
    ) -> Result<String, String> {
        self.saved = Some(palette.clone());
        Ok("Saved Wallpaper".into())
    }

    fn decode_wallpaper(&mut self, request: WallpaperRequest) {
        self.requests.push(request);
    }

    fn palette_changed(&mut self, _: &UiPalette, mode: ResolvedMode) {
        self.events.push(("shell", mode));
    }

    fn theme_resolved(&mut self, palette: &GeneratedPalette, mode: ResolvedMode) {
        self.events.push(("apps", mode));
        self.resolved = Some(palette.clone());
    }
}

fn write_wallpaper(path: &Path, color: [u8; 3]) {
    image::RgbImage::from_pixel(8, 6, image::Rgb(color))
        .save(path)
        .expect("write PNG fixture");
}

#[test]
fn app_and_shell_modes_follow_one_schedule_but_can_differ() {
    let now = Instant::now();
    let cfg = ThemeConfig {
        mode: ThemeMode::Auto,
        shell_mode: Some(ThemeMode::Dark),
        ..ThemeConfig::default()
    };
    let mut service = ThemeService::new(Host::default(), cfg.clone(), PathBuf::new());
    service.apply(now);
    assert_eq!(service.resolved_mode(), ResolvedMode::Light);
    assert!(!service.is_light_mode());
    assert_eq!(service.host().events, [("apps", ResolvedMode::Light)]);
    assert_eq!(service.auto_deadline(), Some(now + Duration::from_secs(90)));
    service.toggle_light_dark().expect("persist mode");
    service.cycle_mode().expect("persist mode");
    assert_eq!(
        service.host().written_modes,
        [ThemeMode::Dark, ThemeMode::Dark]
    );
    service.host_mut().night = true;
    service.on_auto_scheme_changed(now);
    assert_eq!(
        service.dispatch_ipc("theme-mode-get", "").as_deref(),
        Some("dark\n")
    );
    assert_eq!(
        service
            .dispatch_ipc("color-scheme-set", "custom   My Palette")
            .as_deref(),
        Some("ok\n")
    );
    assert_eq!(
        service.host().selection,
        [(PaletteSource::Custom, "My Palette".into())]
    );
    assert_eq!(
        service.dispatch_ipc("theme-mode-set", "other").as_deref(),
        Some("error: expected dark, light, or auto\n")
    );
    assert!(service.dispatch_ipc("unknown", "").is_none());
}

#[test]
fn transition_publishes_external_theme_after_shell_and_rebases_on_reload() {
    let now = Instant::now();
    let mut service = ThemeService::new(Host::default(), ThemeConfig::default(), PathBuf::new());
    let dark = *service.palette();
    let light = map_generated_palette_mode(&builtin_palette("Kaze Shell").light);
    let cfg = ThemeConfig {
        mode: ThemeMode::Light,
        ..ThemeConfig::default()
    };
    service.on_config_reload(cfg, PathBuf::new(), now);
    assert!(service.transitioning());
    assert!(service.host().events.is_empty());
    let halfway = now + TRANSITION_DURATION / 2;
    service.tick_transition(halfway);
    assert_eq!(*service.palette(), lerp_ui_palette(&dark, &light, 0.875));
    assert_eq!(
        service.host().events,
        [
            ("shell", ResolvedMode::Light),
            ("apps", ResolvedMode::Light)
        ]
    );
    let intermediate = *service.palette();
    service.on_config_reload(ThemeConfig::default(), PathBuf::new(), halfway);
    service.tick_transition(halfway);
    assert_eq!(*service.palette(), intermediate);
    service.tick_transition(halfway + TRANSITION_DURATION);
    assert_eq!(*service.palette(), dark);
    assert!(!service.transitioning());
    assert_eq!(
        service
            .host()
            .events
            .iter()
            .filter(|e| e.0 == "apps")
            .count(),
        2
    );
}

#[test]
fn stale_wallpaper_results_do_not_replace_newer_selection_and_transforms_are_not_cached() {
    let dir = tempfile::tempdir().expect("temp directory");
    let first = dir.path().join("burgundy.png");
    let second = dir.path().join("green.png");
    write_wallpaper(&first, [150, 24, 100]);
    write_wallpaper(&second, [18, 160, 78]);
    let now = Instant::now();
    let cfg = ThemeConfig {
        source: PaletteSource::Wallpaper,
        pure_black_dark: true,
        ..ThemeConfig::default()
    };
    let mut service = ThemeService::new(Host::default(), ThemeConfig::default(), PathBuf::new());
    service.on_config_reload(cfg.clone(), first, now);
    service.on_wallpaper_change(second.clone(), now);
    let latest = service.host_mut().requests.pop().expect("second request");
    let old = service.host_mut().requests.pop().expect("first request");
    assert_eq!(latest.path(), second);
    service.on_wallpaper_decoded(old.decode(), now);
    assert!(!service.transitioning());
    service.on_wallpaper_decoded(latest.decode(), now);
    service.tick_transition(now + TRANSITION_DURATION);
    assert_eq!(
        service.host().resolved.as_ref().expect("resolved").dark["surface"],
        0xff00_0000
    );
    let cfg = ThemeConfig {
        pure_black_dark: false,
        ..cfg
    };
    service.on_config_reload(cfg, second, now + TRANSITION_DURATION);
    service.tick_transition(now + 2 * TRANSITION_DURATION);
    assert_ne!(
        service.host().resolved.as_ref().expect("resolved").dark["surface"],
        0xff00_0000
    );
    assert!(service.host().requests.is_empty());
    let name = service
        .save_wallpaper_palette_as_custom()
        .expect("export wallpaper");
    assert_eq!(name, "Saved Wallpaper");
    assert_eq!(service.host().selection, [(PaletteSource::Custom, name)]);
    assert_eq!(service.host().saved, service.host().resolved);
}

#[test]
fn failed_wallpaper_and_stale_community_cache_use_distinct_fallbacks() {
    let dir = tempfile::tempdir().expect("temp directory");
    let path = dir.path().join("broken.png");
    std::fs::write(&path, b"not a PNG").expect("write broken wallpaper");
    let now = Instant::now();
    let mut service = ThemeService::new(Host::default(), ThemeConfig::default(), PathBuf::new());
    let wallpaper = ThemeConfig {
        source: PaletteSource::Wallpaper,
        ..ThemeConfig::default()
    };
    service.on_config_reload(wallpaper.clone(), path.clone(), now);
    let request = service
        .host_mut()
        .requests
        .pop()
        .expect("wallpaper request");
    service.on_wallpaper_decoded(request.decode(), now);
    assert_eq!(service.host().resolved, Some(builtin_palette("Kaze Shell")));
    service.on_config_reload(wallpaper, path, now);
    assert!(service.host().requests.is_empty());
    assert!(service.save_wallpaper_palette_as_custom().is_err());

    let mut cached = builtin_palette("Kaze Shell");
    cached.dark.insert("source_color".into(), 0xff22_9944);
    service.host_mut().community = Some(cached.clone());
    service.host_mut().stale = true;
    let community = ThemeConfig {
        source: PaletteSource::Community,
        community_palette: "Old".into(),
        ..ThemeConfig::default()
    };
    service.on_config_reload(community.clone(), PathBuf::new(), now);
    service.on_config_reload(community, PathBuf::new(), now);
    assert_eq!(service.host().downloads, ["Old"]);
    assert_eq!(service.host().resolved, Some(cached));
    service.on_community_downloaded("Other", true, now);
    assert_eq!(service.host().downloads, ["Old"]);
}

#[test]
fn solar_schedule_distinguishes_noon_and_midnight_at_equator() {
    let noon = SystemTime::UNIX_EPOCH + Duration::from_secs(12 * 3600);
    let midnight = SystemTime::UNIX_EPOCH;
    let day = Schedule::solar(Some(0.0), Some(0.0), noon);
    let night = Schedule::solar(Some(0.0), Some(0.0), midnight);
    assert!(!day.night);
    assert!(night.night);
    assert!(day.until_boundary > Duration::from_secs(3600));
    assert!(night.until_boundary > Duration::from_secs(3600));
}
