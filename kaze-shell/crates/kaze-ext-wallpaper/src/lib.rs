#![deny(clippy::unwrap_used)]

use image::imageops::FilterType;
use image::DynamicImage;
use kaze_core::config::WallpaperFillMode;
use kaze_core::ResolvedPalette;
use kaze_core::{
    AppState, Color, DirtyFlags, IpcResult, KazeExtension, ShellAction, ShellContext, SurfaceSpec,
    SystemEvent,
};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

mod decode;
mod frame;
mod transition;

pub use frame::{
    cover_scale_to_bgra, load_wallpaper_job, load_wallpaper_job_with_layout, prepare_overview,
    scale_to_bgra, OverviewBackdrop, WallpaperFrame, WallpaperOutput,
};
pub use transition::TransitionRenderer;

/// Requests worker decoding and tracks the outputs that received wallpaper frames.
pub struct WallpaperExtension {
    loaded_outputs: Vec<String>,
    last_cycle_attempt: Option<PathBuf>,
}

impl Default for WallpaperExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl WallpaperExtension {
    pub fn new() -> Self {
        Self {
            loaded_outputs: Vec::new(),
            last_cycle_attempt: None,
        }
    }

    fn collect_target_outputs(state: &AppState) -> Vec<(String, u32, u32)> {
        state
            .outputs
            .values()
            .filter(|o| o.name != "kaze-share" && o.width > 0 && o.height > 0)
            .map(|o| (o.name.clone(), o.width as u32, o.height as u32))
            .collect()
    }

    fn request_load(&self, path: PathBuf, extract_palette: bool, ctx: &mut ShellContext) {
        let outputs = Self::collect_target_outputs(ctx.state);
        if outputs.is_empty() {
            return;
        }
        ctx.push_action(ShellAction::RequestWallpaperLoad {
            path,
            outputs,
            extract_palette,
        });
    }
}

impl KazeExtension for WallpaperExtension {
    fn id(&self) -> &'static str {
        "wallpaper"
    }

    fn on_init(&mut self, ctx: &mut ShellContext) {
        if !ctx.state.config.wallpaper.enabled {
            return;
        }
        if let Some(path) = ctx.state.config.wallpaper.path.clone() {
            if wallpaper_source_exists(&path) {
                let extract = ctx.state.config.wallpaper.dynamic_palette;
                self.request_load(path, extract, ctx);
            }
        }
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::OutputAdded(info) | SystemEvent::OutputUpdated(info) => {
                if !ctx.state.config.wallpaper.enabled
                    || info.name == "kaze-share"
                    || info.width <= 0
                    || info.height <= 0
                {
                    return DirtyFlags::NONE;
                }
                let active_path = ctx
                    .state
                    .wallpaper_path
                    .clone()
                    .or_else(|| ctx.state.config.wallpaper.path.clone());
                if let Some(path) = active_path.filter(|path| wallpaper_source_exists(path)) {
                    let extract_palette = self.loaded_outputs.is_empty()
                        && ctx.state.config.wallpaper.dynamic_palette;
                    if ctx.state.config.wallpaper.fill_mode == WallpaperFillMode::Span {
                        self.request_load(path, extract_palette, ctx);
                    } else {
                        ctx.push_action(ShellAction::RequestWallpaperLoad {
                            path,
                            outputs: vec![(
                                info.name.clone(),
                                info.width as u32,
                                info.height as u32,
                            )],
                            extract_palette,
                        });
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::OutputRemoved { name } => {
                self.loaded_outputs.retain(|o| o != name);
                if name != "kaze-share"
                    && ctx.state.config.wallpaper.enabled
                    && ctx.state.config.wallpaper.fill_mode == WallpaperFillMode::Span
                {
                    if let Some(path) = ctx.state.wallpaper_path.clone() {
                        self.request_load(path, false, ctx);
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::WallpaperReady { buffers, .. } => {
                self.last_cycle_attempt = None;
                for (out, _, _, _) in buffers {
                    if !self.loaded_outputs.contains(out) {
                        self.loaded_outputs.push(out.clone());
                    }
                }
                DirtyFlags::WALLPAPER
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "wallpaper-set" => {
                let Some(raw) = args.first() else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: wallpaper-set <path|color:#RRGGBB>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                let path = expand_tilde(raw);
                if let Err(err) = validate_wallpaper_file(&path) {
                    return IpcResult::Handled {
                        ok: false,
                        message: err,
                        dirty: DirtyFlags::NONE,
                    };
                }
                let outputs = Self::collect_target_outputs(ctx.state);
                if outputs.is_empty() {
                    ctx.state.wallpaper_path = Some(path.clone());
                    return IpcResult::Handled {
                        ok: true,
                        message: format!("queued {}", path.display()),
                        dirty: DirtyFlags::NONE,
                    };
                }
                ctx.push_action(ShellAction::RequestWallpaperLoad {
                    path: path.clone(),
                    outputs,
                    extract_palette: ctx.state.config.wallpaper.dynamic_palette,
                });
                IpcResult::Handled {
                    ok: true,
                    message: path.display().to_string(),
                    dirty: DirtyFlags::WALLPAPER,
                }
            }
            "wallpaper-next" => {
                let dir = ctx
                    .state
                    .config
                    .wallpaper
                    .directory
                    .clone()
                    .or_else(default_wallpaper_dir);
                let Some(dir) = dir else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "no wallpaper directory found".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                let files = list_wallpapers(&dir);
                if files.is_empty() {
                    return IpcResult::Handled {
                        ok: false,
                        message: format!("no wallpapers in {}", dir.display()),
                        dirty: DirtyFlags::NONE,
                    };
                }
                let next_idx = match self
                    .last_cycle_attempt
                    .as_ref()
                    .or(ctx.state.wallpaper_path.as_ref())
                {
                    Some(cur) => files
                        .iter()
                        .position(|p| p == cur)
                        .map(|i| (i + 1) % files.len())
                        .unwrap_or(0),
                    None => 0,
                };
                let next_path = files[next_idx].clone();
                self.last_cycle_attempt = Some(next_path.clone());
                self.request_load(
                    next_path.clone(),
                    ctx.state.config.wallpaper.dynamic_palette,
                    ctx,
                );
                IpcResult::Handled {
                    ok: true,
                    message: next_path.display().to_string(),
                    dirty: DirtyFlags::WALLPAPER,
                }
            }
            "wallpaper-clear" => {
                if let Some(old) = ctx.state.wallpaper_path.take() {
                    ctx.push_action(ShellAction::RunHook {
                        event: "wallpaper_changed".into(),
                        old: Some(old.display().to_string()),
                        new: None,
                        value: None,
                    });
                }
                self.loaded_outputs.clear();
                self.last_cycle_attempt = None;
                ctx.push_action(ShellAction::ClearWallpaper);
                IpcResult::Handled {
                    ok: true,
                    message: "cleared".into(),
                    dirty: DirtyFlags::WALLPAPER,
                }
            }
            "wallpaper-status" => {
                let msg = ctx
                    .state
                    .wallpaper_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "none".to_string());
                IpcResult::Handled {
                    ok: true,
                    message: msg,
                    dirty: DirtyFlags::NONE,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        // Wallpaper surfaces are managed directly via `UiState::set_wallpaper_buffer`
        // to avoid keeping 8 MiB+ RGBA buffers inside `SurfaceSpec` / `PaintCmd` caches.
        Vec::new()
    }
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

/// Validate the source before scheduling the worker, preserving the current frame on error.
pub fn validate_wallpaper_file(path: &Path) -> Result<(), String> {
    decode::validate(path)
}

fn wallpaper_source_exists(path: &Path) -> bool {
    decode::solid_color(path).is_ok_and(|color| color.is_some()) || path.is_file()
}

pub fn load_public_image(path: &Path) -> Result<DynamicImage, String> {
    if let Some(color) = decode::solid_color(path)? {
        return Ok(DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([color.r, color.g, color.b, 255]),
        )));
    }
    decode::decode(path)
}

pub fn wallpaper_thumbnail(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let mut image = decode::decode(path)?.thumbnail(144, 81).into_rgba8();
    let (width, height) = image.dimensions();
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Ok((width, height, image.into_raw()))
}

pub fn default_wallpaper_dir() -> Option<PathBuf> {
    let home = env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Pictures").join("Wallpapers"))
}

pub fn list_wallpapers(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .is_some_and(|e| {
                        matches!(
                            e.as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "avif" | "heif" | "heic"
                        )
                    })
        })
        .collect();
    files.sort();
    files
}

/// Pick a representative seed from a small median-cut histogram, preferring
/// colorful, prominent clusters. Both palette modes use the same Material generator.
pub fn extract_dynamic_palette(img: &DynamicImage, name: &str) -> ResolvedPalette {
    let small = img.resize_exact(64, 64, FilterType::Nearest).to_rgb8();
    let pixels: Vec<[u8; 3]> = small.pixels().map(|p| p.0).collect();
    let score = |rgb: [u8; 3], count: usize| {
        let high = f32::from(*rgb.iter().max().unwrap_or(&0)) / 255.0;
        let low = f32::from(*rgb.iter().min().unwrap_or(&0)) / 255.0;
        let chroma = high - low;
        let lightness = (high + low) * 0.5;
        let lightness_weight = 1.0 - (lightness - 0.52).abs() * 1.1;
        (chroma + 0.025).powf(1.3) * lightness_weight * (count as f32).sqrt()
    };
    let [r, g, b] = median_cut(&pixels, 8)
        .into_iter()
        .max_by(|(a, a_count), (b, b_count)| score(*a, *a_count).total_cmp(&score(*b, *b_count)))
        .map(|(rgb, _)| rgb)
        .unwrap_or([0x6d, 0x87, 0xb5]);
    ResolvedPalette::from_seed(format!("Dynamic:{name}"), Color::rgba(r, g, b, 255))
}

fn median_cut(pixels: &[[u8; 3]], target_buckets: usize) -> Vec<([u8; 3], usize)> {
    if pixels.is_empty() {
        return Vec::new();
    }
    let mut buckets: Vec<Vec<[u8; 3]>> = vec![pixels.to_vec()];
    while buckets.len() < target_buckets {
        let Some((idx, _)) = buckets
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() > 4)
            .max_by_key(|(_, b)| channel_range(b).1)
        else {
            break;
        };
        let mut bucket = buckets.swap_remove(idx);
        let (chan, span) = channel_range(&bucket);
        if span < 8 {
            buckets.push(bucket);
            break;
        }
        bucket.sort_unstable_by_key(|p| p[chan]);
        let mid = bucket.len() / 2;
        let right = bucket.split_off(mid);
        buckets.push(bucket);
        buckets.push(right);
    }

    buckets
        .into_iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let n = b.len() as u64;
            let (mut r, mut g, mut bl) = (0u64, 0u64, 0u64);
            for p in &b {
                r += u64::from(p[0]);
                g += u64::from(p[1]);
                bl += u64::from(p[2]);
            }
            ([(r / n) as u8, (g / n) as u8, (bl / n) as u8], b.len())
        })
        .collect()
}

fn channel_range(bucket: &[[u8; 3]]) -> (usize, u8) {
    let (mut min_v, mut max_v) = ([255u8; 3], [0u8; 3]);
    for p in bucket {
        for c in 0..3 {
            min_v[c] = min_v[c].min(p[c]);
            max_v[c] = max_v[c].max(p[c]);
        }
    }
    let mut best_c = 0usize;
    let mut best_r = 0u8;
    for c in 0..3 {
        let r = max_v[c].saturating_sub(min_v[c]);
        if r > best_r {
            best_r = r;
            best_c = c;
        }
    }
    (best_c, best_r)
}

pub fn relative_luminance(c: Color) -> f32 {
    let lin = |ch: u8| {
        let s = f32::from(ch) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use kaze_core::{Config, OutputInfo};
    use std::time::Instant;

    fn sample_gradient_image() -> DynamicImage {
        let buf = ImageBuffer::from_fn(256, 144, |x, y| {
            let r = ((x * 255) / 256) as u8;
            let g = ((y * 200) / 144) as u8;
            let b = 180u8.saturating_sub((x / 2) as u8);
            Rgb([r, g, b])
        });
        DynamicImage::ImageRgb8(buf)
    }

    #[test]
    fn dynamic_palette_meets_wcag_contrast_in_dark_and_light_under_budget() {
        let img = sample_gradient_image();
        let t0 = Instant::now();
        let pal = extract_dynamic_palette(&img, "sunset");
        let elapsed_ms = t0.elapsed().as_millis();
        assert!(
            elapsed_ms < 50,
            "palette extraction too slow: {elapsed_ms}ms"
        );

        for (label, colors) in [("dark", &pal.dark), ("light", &pal.light)] {
            let bg = colors.surface_color();
            assert!(
                contrast_ratio(colors.on_surface_color(), bg) >= 7.0,
                "{label} on_surface failed AAA"
            );
            assert!(
                contrast_ratio(colors.on_surface_variant_color(), bg) >= 4.5,
                "{label} on_surface_variant failed AA"
            );
            assert!(
                contrast_ratio(colors.primary_color(), bg) >= 4.5,
                "{label} primary failed AA"
            );
            assert!(
                contrast_ratio(colors.secondary_color(), bg) >= 4.5,
                "{label} secondary failed AA"
            );
            assert!(
                contrast_ratio(colors.error_color(), bg) >= 4.5,
                "{label} error failed AA"
            );
        }
    }

    #[test]
    fn cover_scales_to_exact_bgra_frame_and_excludes_kaze_share() {
        let img = sample_gradient_image();
        let bgra = cover_scale_to_bgra(&img, 320, 180);
        assert_eq!(bgra.len(), 320 * 180 * 4);
        assert_eq!(bgra[3], 255);

        let dir = std::env::temp_dir().join(format!("kaze-wp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let p1 = dir.join("01.png");
        let p2 = dir.join("02.jpg");
        img.save(&p1).expect("save png");
        img.save(&p2).expect("save jpg");

        let mut cfg = Config::default();
        cfg.wallpaper.directory = Some(dir.clone());
        let mut state = AppState::new(cfg);
        state.outputs.insert(
            "Virtual-1".into(),
            OutputInfo {
                name: "Virtual-1".into(),
                width: 1920,
                height: 1080,
                scale: 1,
                ..OutputInfo::default()
            },
        );
        state.outputs.insert(
            "kaze-share".into(),
            OutputInfo {
                name: "kaze-share".into(),
                width: 1920,
                height: 1080,
                scale: 1,
                ..OutputInfo::default()
            },
        );

        let mut ext = WallpaperExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            let res = ext.on_ipc("wallpaper-next", &[], &mut ctx);
            assert!(matches!(res, IpcResult::Handled { ok: true, .. }));
            assert_eq!(
                ctx.actions,
                vec![ShellAction::RequestWallpaperLoad {
                    path: p1.clone(),
                    outputs: vec![("Virtual-1".into(), 1920, 1080)],
                    extract_palette: true,
                }]
            );
        }
        {
            let mut ctx = ShellContext::new(&mut state);
            let res = ext.on_ipc("wallpaper-next", &[], &mut ctx);
            assert!(matches!(res, IpcResult::Handled { ok: true, .. }));
            assert!(matches!(
                ctx.actions.first(),
                Some(ShellAction::RequestWallpaperLoad { path, .. }) if path == &p2
            ));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_wallpaper_returns_error_and_preserves_existing_path() {
        let dir = std::env::temp_dir().join(format!("kaze-wp-corrupt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let good = dir.join("good.png");
        let bad = dir.join("corrupt.png");
        sample_gradient_image().save(&good).expect("save good");
        fs::write(&bad, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDRbroken").expect("write bad");

        let mut state = AppState::new(Config::default());
        state.wallpaper_path = Some(good.clone());
        let mut ext = WallpaperExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            let res = ext.on_ipc("wallpaper-set", &[bad.display().to_string()], &mut ctx);
            assert!(matches!(res, IpcResult::Handled { ok: false, .. }));
            assert!(ctx.actions.is_empty());
        }
        assert_eq!(state.wallpaper_path.as_ref(), Some(&good));
        let _ = fs::remove_dir_all(&dir);
    }
}
