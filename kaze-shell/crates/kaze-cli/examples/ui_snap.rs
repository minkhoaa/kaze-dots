#![deny(clippy::unwrap_used)]

use image::{imageops, DynamicImage, ImageBuffer, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use kaze_core::{
    Anchor, AppState, AudioDeviceInfo, AudioState, AudioStreamInfo, BacklightState,
    BatteryDeviceDetail, BatteryState, BluetoothDeviceInfo, BluetoothState, CalendarEvent,
    CalendarSourceStatus, CalendarState, ClockTime, Color, Config, CustomActivity, DesktopApp,
    DiskMountInfo, DisplayActivity, DisplayStatus, DockHideMode, EdgeInsets, IslandStyle,
    KazeExtension, KeyEvent, KeyModifiers, KeyboardMode, Layer, LayoutPreset, MediaPlayback,
    MediaState, MonitorState, NetworkKind, NetworkState, NotificationAction, NotificationItem,
    NotificationUrgency, OsdKind, OutputInfo, PaintCmd, PointerButton, PolkitRequest,
    PowerCapabilities, PowerProfileState, RecordActivity, Rect, ShellAction, ShellContext,
    SurfaceSpec, SysmonState, SystemEvent, ThemeMode, TrayItem, TrayMenuEntry, TrayMenuState,
    TrayMenuToggle, UserAccountState, VpnInfo, WifiApInfo, WindowGeometry, WorkspaceState,
};
use kaze_ext_bar::BarExtension;
use kaze_ext_cc::ControlCenterExtension;
use kaze_ext_clipboard::ClipboardExtension;
use kaze_ext_dock::DockExtension;
use kaze_ext_island::IslandExtension;
use kaze_ext_launcher::LauncherExtension;
use kaze_ext_notify::NotifyExtension;
use kaze_ext_osd::OsdExtension;
use kaze_ext_polkit::PolkitExtension;
use kaze_ext_session::SessionMenuExtension;
use kaze_ext_settings::SettingsExtension;
use kaze_ext_switcher::SwitcherExtension;
use kaze_ext_tray::TrayExtension;
use kaze_ui::render::Renderer;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "ui_snap [--out /tmp/kaze-snap] [--mode dark|light|both] [--preset island|zentui|swiss|ghost|all] [--scale 1.0,1.25] [--surface all|bar,island,notify,osd,launcher,clipboard,cc,settings,dock,switcher,polkit,session,menu] [--wallpaper PATH]";
const ALL_SURFACES: &[&str] = &[
    "bar",
    "island",
    "notify",
    "osd",
    "launcher",
    "clipboard",
    "cc",
    "settings",
    "dock",
    "switcher",
    "polkit",
    "session",
    "menu",
];
const OUTPUT_NAME: &str = "Virtual-1";
const OUTPUT_W: i32 = 1920;
const OUTPUT_H: i32 = 1080;
const BACKDROP_PAD: u32 = 16;

struct Options {
    out_dir: PathBuf,
    modes: Vec<ThemeMode>,
    presets: Vec<LayoutPreset>,
    scales: Vec<f32>,
    surfaces: BTreeSet<String>,
    wallpaper: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Option<Self>, String> {
        let mut out_dir = PathBuf::from("/tmp/kaze-snap");
        let mut modes = vec![ThemeMode::Dark];
        let mut presets = vec![LayoutPreset::Island];
        let mut scales = vec![1.0f32];
        let mut surfaces: BTreeSet<String> =
            ALL_SURFACES.iter().map(|s| (*s).to_string()).collect();
        let mut wallpaper = None;

        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            if matches!(arg.as_str(), "-h" | "--help") {
                println!("{USAGE}");
                return Ok(None);
            }
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {arg}"))?;
            match arg.as_str() {
                "--out" => out_dir = PathBuf::from(value),
                "--mode" => {
                    modes = match value.as_str() {
                        "dark" => vec![ThemeMode::Dark],
                        "light" => vec![ThemeMode::Light],
                        "both" => vec![ThemeMode::Dark, ThemeMode::Light],
                        _ => return Err(format!("unknown --mode '{value}'")),
                    };
                }
                "--preset" => {
                    presets = if value == "all" {
                        vec![
                            LayoutPreset::Island,
                            LayoutPreset::Zentui,
                            LayoutPreset::Swiss,
                            LayoutPreset::Ghost,
                        ]
                    } else {
                        let mut list = Vec::new();
                        for token in value.split(',').filter(|s| !s.is_empty()) {
                            let preset = LayoutPreset::from_name(token)
                                .ok_or_else(|| format!("unknown --preset '{token}'"))?;
                            if !list.contains(&preset) {
                                list.push(preset);
                            }
                        }
                        if list.is_empty() {
                            return Err("--preset requires at least one preset".into());
                        }
                        list
                    };
                }
                "--scale" => {
                    scales.clear();
                    for token in value.split(',').filter(|s| !s.is_empty()) {
                        let s = token
                            .parse::<f32>()
                            .map_err(|_| format!("invalid --scale '{token}'"))?;
                        if !s.is_finite() || s <= 0.0 || s > 4.0 {
                            return Err(format!("--scale '{token}' out of range (0.0..=4.0]"));
                        }
                        scales.push(s);
                    }
                    if scales.is_empty() {
                        return Err("--scale requires at least one value".into());
                    }
                }
                "--surface" => {
                    surfaces.clear();
                    if value == "all" {
                        for name in ALL_SURFACES {
                            surfaces.insert((*name).to_string());
                        }
                    } else {
                        for token in value.split(',').filter(|s| !s.is_empty()) {
                            let lower = token.trim().to_ascii_lowercase();
                            if !ALL_SURFACES.contains(&lower.as_str()) {
                                return Err(format!("unknown --surface '{token}'"));
                            }
                            surfaces.insert(lower);
                        }
                    }
                    if surfaces.is_empty() {
                        return Err("--surface requires at least one surface".into());
                    }
                }
                "--wallpaper" => wallpaper = Some(PathBuf::from(value)),
                _ => return Err(format!("unknown option '{arg}'")),
            }
        }

        Ok(Some(Self {
            out_dir,
            modes,
            presets,
            scales,
            surfaces,
            wallpaper,
        }))
    }
}

fn format_scale(scale: f32) -> String {
    let rounded = (scale * 100.0).round() as i32;
    if rounded % 10 == 0 {
        format!("{:.1}", f32::from(rounded as i16) / 100.0)
    } else {
        format!("{:.2}", f32::from(rounded as i16) / 100.0)
    }
}

fn premul_bgra_to_straight_rgba(src: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    let (src_chunks, _) = src.as_chunks::<4>();
    let (out_chunks, _) = out.as_chunks_mut::<4>();
    for (sp, dp) in src_chunks.iter().zip(out_chunks.iter_mut()) {
        let a = sp[3];
        if a == 0 {
            *dp = [0, 0, 0, 0];
        } else if a == 255 {
            *dp = [sp[2], sp[1], sp[0], 255];
        } else {
            let a16 = u16::from(a);
            let half = a16 / 2;
            *dp = [
                ((u16::from(sp[2]) * 255 + half) / a16).min(255) as u8,
                ((u16::from(sp[1]) * 255 + half) / a16).min(255) as u8,
                ((u16::from(sp[0]) * 255 + half) / a16).min(255) as u8,
                a,
            ];
        }
    }
    out
}

fn composite_premul_bgra_onto_backdrop(
    src_bgra: &[u8],
    src_w: u32,
    src_h: u32,
    backdrop: &RgbImage,
    offset_x: u32,
    offset_y: u32,
) -> RgbaImage {
    let out_w = backdrop.width();
    let out_h = backdrop.height();
    let mut out = RgbaImage::new(out_w, out_h);
    for (x, y, bg) in backdrop.enumerate_pixels() {
        out.put_pixel(x, y, Rgba([bg[0], bg[1], bg[2], 255]));
    }
    for y in 0..src_h {
        let dy = y.saturating_add(offset_y);
        if dy >= out_h {
            break;
        }
        let row_start = (y as usize) * (src_w as usize) * 4;
        for x in 0..src_w {
            let dx = x.saturating_add(offset_x);
            if dx >= out_w {
                break;
            }
            let idx = row_start + (x as usize) * 4;
            let b_p = u16::from(src_bgra[idx]);
            let g_p = u16::from(src_bgra[idx + 1]);
            let r_p = u16::from(src_bgra[idx + 2]);
            let a = u16::from(src_bgra[idx + 3]);
            if a == 0 {
                continue;
            }
            if a == 255 {
                out.put_pixel(dx, dy, Rgba([r_p as u8, g_p as u8, b_p as u8, 255]));
            } else {
                let bg = backdrop.get_pixel(dx, dy);
                let inv = 255 - a;
                let r = (r_p + (u16::from(bg[0]) * inv + 127) / 255).min(255) as u8;
                let g = (g_p + (u16::from(bg[1]) * inv + 127) / 255).min(255) as u8;
                let b = (b_p + (u16::from(bg[2]) * inv + 127) / 255).min(255) as u8;
                out.put_pixel(dx, dy, Rgba([r, g, b, 255]));
            }
        }
    }
    out
}

fn verify_channel_order(renderer: &mut Renderer) -> Result<(), String> {
    let spec = SurfaceSpec {
        id: "selftest:rgb".into(),
        namespace: "kaze-selftest".into(),
        output: None,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::None,
        anchor: Anchor::empty(),
        exclusive_zone: 0,
        width: 4,
        height: 4,
        margin: EdgeInsets::default(),
        corner_radius: 0.0,
        background: Color::rgba(0xE6, 0x19, 0x19, 255),
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands: vec![PaintCmd::RoundedRect {
            rect: Rect::new(0.0, 0.0, 4.0, 4.0),
            radius: 0.0,
            fill: Some(Color::rgba(0xE6, 0x19, 0x19, 255)),
            stroke: None,
            stroke_width: 0.0,
        }],
        hit_targets: Vec::new(),
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: false,
    };
    let mut buf = vec![0u8; 4 * 4 * 4];
    renderer.render_spec_scaled(&spec, (4, 4), 1.0, &mut buf);
    let rgba = premul_bgra_to_straight_rgba(&buf);
    let center = (2 * 4 + 2) * 4;
    let px = [
        rgba[center],
        rgba[center + 1],
        rgba[center + 2],
        rgba[center + 3],
    ];
    if px != [0xE6, 0x19, 0x19, 255] {
        return Err(format!(
            "channel order verification failed: expected [230, 25, 25, 255], got {px:?}"
        ));
    }
    Ok(())
}

fn load_wallpaper(path: &Path) -> Result<RgbImage, String> {
    let resolved = if path.is_file() {
        path.to_path_buf()
    } else {
        let parent_rel = Path::new("..").join(path);
        if parent_rel.is_file() {
            parent_rel
        } else {
            return Err(format!("wallpaper not found: {}", path.display()));
        }
    };
    let img = image::open(&resolved)
        .map_err(|err| format!("failed to open wallpaper {}: {err}", resolved.display()))?;
    let rgb = img.to_rgb8();
    let scaled = if rgb.width() > 1920 || rgb.height() > 1080 {
        DynamicImage::ImageRgb8(rgb)
            .resize_to_fill(1920, 1080, imageops::FilterType::Triangle)
            .to_rgb8()
    } else {
        rgb
    };
    Ok(imageops::fast_blur(&scaled, 6.0))
}

fn make_backdrop(w: u32, h: u32, mode: ThemeMode, wallpaper: Option<&RgbImage>) -> RgbImage {
    if let Some(wall) = wallpaper {
        if wall.width() >= w && wall.height() >= h {
            let x = (wall.width() - w) / 2;
            let y = (wall.height() - h) / 2;
            return imageops::crop_imm(wall, x, y, w, h).to_image();
        }
        return DynamicImage::ImageRgb8(wall.clone())
            .resize_to_fill(w, h, imageops::FilterType::Triangle)
            .to_rgb8();
    }
    let (top, bot, band) = match mode {
        ThemeMode::Dark => ([20.0f32, 24.0, 36.0], [36.0f32, 46.0, 68.0], 10i16),
        ThemeMode::Light => ([204.0f32, 214.0, 228.0], [234.0f32, 226.0, 216.0], -10i16),
    };
    let mut img = RgbImage::new(w, h);
    let denom_x = (w.saturating_sub(1)).max(1) as f32;
    let denom_y = (h.saturating_sub(1)).max(1) as f32;
    for y in 0..h {
        let ty = y as f32 / denom_y;
        for x in 0..w {
            let tx = x as f32 / denom_x;
            let t = (tx * 0.45 + ty * 0.55).clamp(0.0, 1.0);
            let stripe = if ((x + y) / 16) % 2 == 0 { band } else { 0 };
            let r = (top[0] + (bot[0] - top[0]) * t).round() as i16 + stripe;
            let g = (top[1] + (bot[1] - top[1]) * t).round() as i16 + stripe;
            let b = (top[2] + (bot[2] - top[2]) * t).round() as i16 + stripe;
            img.put_pixel(
                x,
                y,
                Rgb([
                    r.clamp(0, 255) as u8,
                    g.clamp(0, 255) as u8,
                    b.clamp(0, 255) as u8,
                ]),
            );
        }
    }
    img
}

fn write_png_atomic(path: &Path, img: &RgbaImage) -> Result<(), String> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("invalid output path: {}", path.display()))?;
    let tmp_name = format!(".{file_name}.tmp.{}", std::process::id());
    let tmp_path = path.with_file_name(tmp_name);
    img.save_with_format(&tmp_path, ImageFormat::Png)
        .map_err(|err| format!("failed saving {}: {err}", tmp_path.display()))?;
    fs::rename(&tmp_path, path).map_err(|err| {
        format!(
            "failed renaming {} -> {}: {err}",
            tmp_path.display(),
            path.display()
        )
    })
}

fn make_sample_png_bytes(w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let r = ((x * 220) / w.max(1) + 25).min(255) as u8;
            let g = ((y * 180) / h.max(1) + 45).min(255) as u8;
            let b = (210u32.saturating_sub((x * 110) / w.max(1))).min(255) as u8;
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    let mut bytes = Vec::new();
    let mut cursor = Cursor::new(&mut bytes);
    DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, ImageFormat::Png)
        .map_err(|err| format!("failed encoding sample png: {err}"))?;
    Ok(bytes)
}

fn make_preview_rgba(w: u32, h: u32, seed: u8) -> Arc<[u8]> {
    let mut raw = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let header = y < h / 6;
            let r = if header {
                48u8.wrapping_add(seed.wrapping_mul(37))
            } else {
                26u8.wrapping_add(((x * 90) / w.max(1)) as u8)
                    .wrapping_add(seed.wrapping_mul(23))
            };
            let g = if header {
                64u8.wrapping_add(seed.wrapping_mul(19))
            } else {
                34u8.wrapping_add(((y * 80) / h.max(1)) as u8)
            };
            let b = 84u8.wrapping_add(seed.wrapping_mul(29));
            raw[idx] = r;
            raw[idx + 1] = g;
            raw[idx + 2] = b;
            raw[idx + 3] = 255;
        }
    }
    Arc::from(raw)
}

fn make_tray_icon() -> Arc<[u8]> {
    let w = 16u32;
    let h = 16u32;
    let mut raw = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - 7.5;
            let dy = y as f32 - 7.5;
            let idx = ((y * w + x) * 4) as usize;
            if dx * dx + dy * dy <= 36.0 {
                raw[idx] = 114;
                raw[idx + 1] = 178;
                raw[idx + 2] = 248;
                raw[idx + 3] = 255;
            }
        }
    }
    Arc::from(raw)
}

fn sample_desktop_apps() -> Vec<DesktopApp> {
    let specs = [
        (
            "firefox.desktop",
            "Tr\u{ec}nh duy\u{1ec7}t Web Firefox",
            "Web Browser",
            "firefox",
            "firefox",
            "Network",
        ),
        (
            "music.desktop",
            "Tr\u{ec}nh ph\u{e1}t nh\u{1ea1}c Kaze",
            "Audio Player",
            "audio-volume-high",
            "kaze-music",
            "AudioVideo",
        ),
        (
            "fcitx5.desktop",
            "B\u{1ed9} g\u{f5} Ti\u{1ebf}ng Vi\u{1ec7}t Bamboo",
            "Vietnamese Input Method",
            "input-keyboard",
            "fcitx5-configtool",
            "Utility",
        ),
        (
            "settings.desktop",
            "C\u{e0}i \u{111}\u{1eb7}t h\u{1ec7} th\u{1ed1}ng",
            "System Preferences",
            "preferences-system",
            "kaze-settings",
            "Settings",
        ),
        (
            "foot.desktop",
            "Terminal Foot",
            "Wayland Terminal Emulator",
            "utilities-terminal",
            "foot",
            "System",
        ),
        (
            "editor.desktop",
            "Tr\u{ec}nh so\u{1ea1}n th\u{1ea3}o m\u{e3} ngu\u{1ed3}n",
            "Code Editor",
            "text-editor",
            "code",
            "Development",
        ),
        (
            "thunar.desktop",
            "Qu\u{1ea3}n l\u{fd} t\u{1ec7}p Thunar",
            "File Manager",
            "system-file-manager",
            "thunar",
            "System",
        ),
        (
            "notes.desktop",
            "Ghi ch\u{fa} nhanh",
            "Quick Notes",
            "accessories-text-editor",
            "notes",
            "Office",
        ),
    ];
    specs
        .into_iter()
        .map(|(id, name, comment, icon, wm_class, cat)| DesktopApp {
            id: id.into(),
            name: name.into(),
            generic_name: comment.into(),
            comment: comment.into(),
            keywords: format!("{name} {comment} {wm_class}"),
            exec: "true".into(),
            icon: icon.into(),
            startup_wm_class: wm_class.into(),
            terminal: false,
            categories: vec![cat.into()],
            actions: Vec::new(),
        })
        .collect()
}

fn sample_windows() -> Vec<WindowGeometry> {
    vec![
        WindowGeometry {
            address: "0x1001".into(),
            title: "kaze-shell - Tr\u{ec}nh so\u{1ea1}n th\u{1ea3}o m\u{e3} ngu\u{1ed3}n".into(),
            class: "code".into(),
            initial_class: "code".into(),
            workspace_id: 1,
            monitor: OUTPUT_NAME.into(),
            x: 64,
            y: 48,
            w: 1180,
            h: 820,
            floating: false,
            fullscreen: false,
            pinned: false,
            focused: true,
            pid: 1001,
            focus_history_id: 0,
        },
        WindowGeometry {
            address: "0x1002".into(),
            title: "T\u{e0}i li\u{1ec7}u thi\u{1ebf}t k\u{1ebf} OKLCH - Firefox".into(),
            class: "firefox".into(),
            initial_class: "firefox".into(),
            workspace_id: 1,
            monitor: OUTPUT_NAME.into(),
            x: 120,
            y: 72,
            w: 1280,
            h: 860,
            floating: false,
            fullscreen: false,
            pinned: false,
            focused: false,
            pid: 1002,
            focus_history_id: 1,
        },
        WindowGeometry {
            address: "0x1003".into(),
            title: "foot - cargo test --workspace --frozen".into(),
            class: "foot".into(),
            initial_class: "foot".into(),
            workspace_id: 2,
            monitor: OUTPUT_NAME.into(),
            x: 96,
            y: 96,
            w: 920,
            h: 640,
            floating: false,
            fullscreen: false,
            pinned: false,
            focused: false,
            pid: 1003,
            focus_history_id: 2,
        },
        WindowGeometry {
            address: "0x1004".into(),
            title: "Thunar - /home/khoa/Projects/kaze-dots".into(),
            class: "thunar".into(),
            initial_class: "thunar".into(),
            workspace_id: 3,
            monitor: OUTPUT_NAME.into(),
            x: 160,
            y: 120,
            w: 960,
            h: 620,
            floating: true,
            fullscreen: false,
            pinned: false,
            focused: false,
            pid: 1004,
            focus_history_id: 3,
        },
    ]
}

fn sample_notifications(now_secs: u64) -> Vec<NotificationItem> {
    let mut items = Vec::new();
    items.push(NotificationItem {
        id: 101,
        app_name: "L\u{1ecb}ch c\u{f4}ng vi\u{1ec7}c".into(),
        summary: "H\u{1ecd}p r\u{e0} so\u{e1}t giao di\u{1ec7}n KDS 2.0".into(),
        body: "Ph\u{f2}ng h\u{1ecd}p t\u{1ea7}ng 4 b\u{1eaf}t \u{111}\u{1ea7}u sau 10 ph\u{fa}t.\nKi\u{1ec3}m tra b\u{1ea3}ng m\u{e0}u OKLCH v\u{e0} \u{111}\u{1ed9} t\u{1b0}\u{1a1}ng ph\u{1ea3}n.".into(),
        app_icon: "calendar".into(),
        urgency: NotificationUrgency::Normal,
        actions: vec![
            NotificationAction {
                key: "join".into(),
                label: "Join Now".into(),
            },
            NotificationAction {
                key: "snooze".into(),
                label: "Snooze 5m".into(),
            },
        ],
        expire_timeout_ms: 12_000,
        resident: false,
        transient: false,
        sync_tag: None,
        timestamp_epoch_secs: now_secs.saturating_sub(45),
        progress_value: None,
    });
    items.push(NotificationItem {
        id: 102,
        app_name: "Kaze Security".into(),
        summary: "C\u{1ea3}nh b\u{e1}o b\u{1ea3}o m\u{1ead}t kh\u{1ea9}n c\u{1ea5}p".into(),
        body: "Ph\u{e1}t hi\u{1ec7}n y\u{ea}u c\u{1ea7}u x\u{e1}c th\u{1ef1}c quy\u{1ec1}n qu\u{1ea3}n tr\u{1ecb} m\u{1edb}i.\nVui l\u{f2}ng ki\u{1ec3}m tra phi\u{ea}n \u{111}\u{103}ng nh\u{1ead}p ngay.".into(),
        app_icon: "dialog-warning".into(),
        urgency: NotificationUrgency::Critical,
        actions: vec![NotificationAction {
            key: "review".into(),
            label: "Review".into(),
        }],
        expire_timeout_ms: 0,
        resident: true,
        transient: false,
        sync_tag: None,
        timestamp_epoch_secs: now_secs.saturating_sub(20),
        progress_value: None,
    });
    for i in 0..5u32 {
        items.push(NotificationItem {
            id: 200 + i,
            app_name: "Messages".into(),
            summary: format!("Minh Anh (#{})", i + 1),
            body: format!(
                "\u{110}\u{e3} c\u{1ead}p nh\u{1ead}t b\u{1ea3}n d\u{1ef1}ng #{} v\u{1edb}i t\u{1ec9} l\u{1ec7} 1.25x.",
                i + 1
            ),
            app_icon: "mail-message-new".into(),
            urgency: NotificationUrgency::Normal,
            actions: Vec::new(),
            expire_timeout_ms: 15_000,
            resident: false,
            transient: false,
            sync_tag: None,
            timestamp_epoch_secs: now_secs.saturating_sub(u64::from(i) * 30),
            progress_value: None,
        });
    }
    items
}

fn build_fixture_state(preset: LayoutPreset, mode: ThemeMode) -> AppState {
    let mut config = Config::default();
    config.layout.preset = preset;
    config.theme.mode = mode;
    config.theme.palette = "Kanagawa".into();
    let repo_palettes = Path::new("config/kaze-shell/palettes");
    if repo_palettes.is_dir() {
        config.theme.palettes_dir = Some(repo_palettes.to_path_buf());
    } else {
        let parent_palettes = Path::new("../config/kaze-shell/palettes");
        if parent_palettes.is_dir() {
            config.theme.palettes_dir = Some(parent_palettes.to_path_buf());
        }
    }
    config.bar.enabled = true;
    config.bar.persistent_workspaces = 5;
    config.control_center.sidebar_mode = "full".into();
    config.control_center.height = 560;
    config.launcher.max_rows = 8;
    config.notifications.max_visible = 10;
    config.notifications.group_by_app = true;
    config.session.confirm = true;
    config.dock.enabled = true;
    config.dock.hide_mode = DockHideMode::Never;
    config.dock.pinned_apps = vec![
        "firefox.desktop".into(),
        "foot.desktop".into(),
        "editor.desktop".into(),
        "thunar.desktop".into(),
        "music.desktop".into(),
    ];

    let mut state = AppState::new(config);
    state.compositor_blur = true;
    state.compositor_connected = true;
    state.hypr_connected = true;
    state.capabilities.session_exit = true;
    state.refresh_design();

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_760_000_000);
    let now_ms = now_secs.saturating_mul(1000);

    state.clock = ClockTime {
        hour: 21,
        minute: 48,
        second: 36,
    };
    state.user_account = UserAccountState::from_username("khoa", "Khoa Nguy\u{1ec5}n");

    state.outputs.insert(
        OUTPUT_NAME.into(),
        OutputInfo::new(OUTPUT_NAME, OUTPUT_W, OUTPUT_H, 1),
    );
    state.monitors = vec![MonitorState {
        id: 0,
        name: OUTPUT_NAME.into(),
        make: "Kaze".into(),
        model: "Reference".into(),
        serial: "0001".into(),
        width: OUTPUT_W,
        height: OUTPUT_H,
        scale: 1.0,
        transform: Some(0),
        focused: true,
        disabled: false,
        active_workspace_id: 1,
    }];
    state.focused_monitor = Some(OUTPUT_NAME.into());
    state.active_workspace_id = 1;
    state.workspaces = vec![
        WorkspaceState {
            id: 1,
            name: "1".into(),
            monitor: OUTPUT_NAME.into(),
            windows: 3,
            urgent: false,
        },
        WorkspaceState {
            id: 2,
            name: "2".into(),
            monitor: OUTPUT_NAME.into(),
            windows: 2,
            urgent: false,
        },
        WorkspaceState {
            id: 3,
            name: "3".into(),
            monitor: OUTPUT_NAME.into(),
            windows: 1,
            urgent: false,
        },
        WorkspaceState {
            id: 4,
            name: "4".into(),
            monitor: OUTPUT_NAME.into(),
            windows: 1,
            urgent: true,
        },
        WorkspaceState {
            id: 5,
            name: "5".into(),
            monitor: OUTPUT_NAME.into(),
            windows: 0,
            urgent: false,
        },
    ];

    state.display_status = DisplayStatus::VirtualShare {
        detail: "WS 9".into(),
    };
    state.unread_notifications = 2;
    state.active_notifications = 1;
    state.notification_history = sample_notifications(now_secs).into_iter().take(3).collect();
    state.history_notifications = state.notification_history.len();

    state.network = NetworkState {
        available: true,
        wifi_enabled: true,
        connected: true,
        kind: NetworkKind::Wifi,
        ssid: "Kaze-Studio-5G".into(),
        strength: 84,
        access_points: vec![
            WifiApInfo {
                ssid: "Kaze-Studio-5G".into(),
                strength: 84,
                secured: true,
                active: true,
                saved: true,
            },
            WifiApInfo {
                ssid: "Qu\u{e1}n C\u{e0} Ph\u{ea} G\u{f3}c Ph\u{1ed1}".into(),
                strength: 62,
                secured: true,
                active: false,
                saved: true,
            },
            WifiApInfo {
                ssid: "Guest-Lab".into(),
                strength: 41,
                secured: false,
                active: false,
                saved: false,
            },
        ],
        vpns: vec![
            VpnInfo {
                uuid: "vpn-wg-01".into(),
                name: "WireGuard HCM-01".into(),
                kind: "wireguard".into(),
                active: true,
            },
            VpnInfo {
                uuid: "vpn-corp-02".into(),
                name: "Office Tailnet".into(),
                kind: "vpn".into(),
                active: false,
            },
        ],
    };

    state.bluetooth = BluetoothState {
        available: true,
        powered: true,
        discovering: false,
        connected_device: "WH-1000XM5".into(),
        devices: vec![BluetoothDeviceInfo {
            path: "/org/bluez/hci0/dev_AA".into(),
            address: "AA:BB:CC:DD:EE:01".into(),
            name: "WH-1000XM5".into(),
            icon: "audio-headphones".into(),
            paired: true,
            trusted: true,
            connected: true,
            battery_pct: Some(78),
        }],
    };

    state.audio = AudioState {
        available: true,
        volume_pct: 68,
        muted: false,
        mic_muted: false,
        sink_name: "alsa_output.pci.analog-stereo".into(),
        source_name: "alsa_input.usb-mic".into(),
        sinks: vec![
            AudioDeviceInfo {
                index: 1,
                name: "alsa_output.pci.analog-stereo".into(),
                description: "Built-in Audio Stereo".into(),
                volume_pct: 68,
                muted: false,
                is_default: true,
            },
            AudioDeviceInfo {
                index: 2,
                name: "bluez_output.xm5".into(),
                description: "Sony WH-1000XM5".into(),
                volume_pct: 74,
                muted: false,
                is_default: false,
            },
        ],
        sources: vec![AudioDeviceInfo {
            index: 10,
            name: "alsa_input.usb-mic".into(),
            description: "USB Condenser Mic".into(),
            volume_pct: 80,
            muted: false,
            is_default: true,
        }],
        streams: vec![
            AudioStreamInfo {
                index: 41,
                app_name: "Firefox".into(),
                media_name: "Lo-Fi S\u{e0}i G\u{f2}n \u{110}\u{ea}m".into(),
                volume_pct: 82,
                muted: false,
                corked: false,
            },
            AudioStreamInfo {
                index: 42,
                app_name: "Spotify".into(),
                media_name: "N\u{1eaf}ng Chi\u{1ec1}u - Instrumental".into(),
                volume_pct: 64,
                muted: false,
                corked: false,
            },
        ],
    };

    state.backlight = BacklightState {
        present: true,
        percentage: 74,
        device: "intel_backlight".into(),
    };

    state.battery = BatteryState {
        present: true,
        percentage: 82,
        charging: false,
        low: false,
        ac_online: false,
        health_pct: Some(94),
        charge_limit_pct: Some(80),
        devices: vec![BatteryDeviceDetail {
            name: "BAT0".into(),
            kind: "Battery".into(),
            percentage: 82,
            charging: false,
            capacity_pct: Some(94),
            charge_limit_pct: Some(80),
        }],
        peripherals: vec![BatteryDeviceDetail {
            name: "WH-1000XM5".into(),
            kind: "Headphones".into(),
            percentage: 78,
            charging: false,
            capacity_pct: None,
            charge_limit_pct: None,
        }],
    };

    state.power_profile = PowerProfileState {
        available: true,
        active: "balanced".into(),
        available_profiles: vec![
            "power-saver".into(),
            "balanced".into(),
            "performance".into(),
        ],
        degraded_reason: String::new(),
    };
    state.power_capabilities = PowerCapabilities {
        can_suspend: true,
        can_hibernate: true,
        can_reboot: true,
        can_poweroff: true,
        can_reboot_to_uefi: true,
        uwsm_active: false,
    };

    state.media = MediaState {
        active: true,
        player: "spotify".into(),
        seek_track: Some("/org/mpris/MediaPlayer2/track/42".into()),
        title: "M\u{1b0}a Ph\u{1ed1} \u{110}\u{ea}m (Acoustic)".into(),
        artist: "Ng\u{1ecd}t & V\u{169}.".into(),
        status: MediaPlayback::Playing,
        position_us: 94_000_000,
        length_us: 238_000_000,
        rate_milli: 1000,
        updated_at_epoch_ms: now_ms,
    };

    state.tray_items = vec![TrayItem {
        id: "fcitx5".into(),
        service: "org.fcitx.Fcitx5".into(),
        object_path: "/StatusNotifierItem".into(),
        title: "Fcitx5 Bamboo".into(),
        icon_name: "input-keyboard".into(),
        menu_path: "/MenuBar".into(),
        icon_width: 16,
        icon_height: 16,
        icon_rgba: Some(make_tray_icon()),
    }];

    state.sysmon = SysmonState {
        active: true,
        cpu_pct: 37.4,
        per_core_pct: vec![28.0, 44.5, 51.2, 32.8, 19.4, 62.1, 41.0, 20.2],
        cpu_history: vec![
            18.0, 22.0, 25.0, 31.0, 29.0, 42.0, 48.0, 39.0, 34.0, 36.0, 44.0, 37.4,
        ],
        ram_used_mib: 7_420,
        ram_total_mib: 32_768,
        swap_used_mib: 256,
        swap_total_mib: 8_192,
        zram_used_mib: 180,
        temp_c: Some(54.2),
        net_rx_bps: 2_450_000,
        net_tx_bps: 380_000,
        disks: vec![
            DiskMountInfo {
                mount: "/".into(),
                used_gib: 118.4,
                total_gib: 476.0,
            },
            DiskMountInfo {
                mount: "/home".into(),
                used_gib: 312.6,
                total_gib: 931.5,
            },
        ],
        distro: "CachyOS Linux".into(),
        kernel: "6.14.6-cachyos".into(),
        cpu_model: "Intel Core Ultra 7 155H".into(),
        gpu_model: "Intel Arc Graphics".into(),
        uptime_secs: 14_820,
        install_age_days: Some(92),
    };

    let day_base = (now_secs as i64) - ((now_secs as i64) % 86_400);
    state.calendar = CalendarState {
        events: vec![
            CalendarEvent {
                uid: "ev-1".into(),
                source_id: "personal".into(),
                title: "R\u{e0} so\u{e1}t b\u{1ea3}ng m\u{e0}u KDS".into(),
                location: "Ph\u{f2}ng 4B".into(),
                start_epoch_secs: day_base + 9 * 3600 + 1800,
                end_epoch_secs: day_base + 10 * 3600 + 1800,
                all_day: false,
                reminder_mins: Some(15),
                alarm_epoch_secs: None,
            },
            CalendarEvent {
                uid: "ev-2".into(),
                source_id: "personal".into(),
                title: "Release v0.2.0 Verification".into(),
                location: "Meet".into(),
                start_epoch_secs: day_base + 15 * 3600,
                end_epoch_secs: day_base + 16 * 3600,
                all_day: false,
                reminder_mins: Some(10),
                alarm_epoch_secs: None,
            },
        ],
        sources: vec![CalendarSourceStatus {
            id: "personal".into(),
            name: "Personal".into(),
            kind: "vdir".into(),
            ok: true,
            last_sync_epoch_secs: now_secs.saturating_sub(120),
            error: None,
        }],
    };

    state.desktop_apps = sample_desktop_apps();
    state.windows = sample_windows();
    state.window_mru = state.windows.iter().map(|w| w.address.clone()).collect();
    state.active_window_address = Some("0x1001".into());
    state
}

fn settle_extension(ext: &mut impl KazeExtension, state: &mut AppState) {
    for _ in 0..240 {
        let specs = ext.surfaces();
        let animating_ids: Vec<String> = specs
            .into_iter()
            .filter(|s| s.animating)
            .map(|s| s.id)
            .collect();
        if animating_ids.is_empty() {
            break;
        }
        let mut ctx = ShellContext::new(state);
        for surface_id in animating_ids {
            ext.on_event(
                &SystemEvent::FrameTick {
                    surface_id,
                    dt_secs: 1.0 / 60.0,
                },
                &mut ctx,
            );
        }
    }
}

fn resolve_logical_size(spec: &SurfaceSpec) -> (u32, u32) {
    let w = if spec.width == 0 {
        (OUTPUT_W - spec.margin.left - spec.margin.right).max(1) as u32
    } else {
        spec.width
    };
    let h = if spec.height == 0 {
        (OUTPUT_H - spec.margin.top - spec.margin.bottom).max(1) as u32
    } else {
        spec.height
    };
    (w, h)
}

struct ExportTarget<'a> {
    preset: LayoutPreset,
    mode: ThemeMode,
    scale: f32,
    out_dir: &'a Path,
    wallpaper: Option<&'a RgbImage>,
}

fn export_spec(
    renderer: &mut Renderer,
    spec: &SurfaceSpec,
    surface_tag: &str,
    target: &ExportTarget<'_>,
) -> Result<(), String> {
    let (logical_w, logical_h) = resolve_logical_size(spec);
    let px_w = ((logical_w as f32) * target.scale).round().max(1.0) as u32;
    let px_h = ((logical_h as f32) * target.scale).round().max(1.0) as u32;
    let mut bgra = vec![0u8; (px_w as usize) * (px_h as usize) * 4];
    renderer.render_spec_scaled(spec, (px_w, px_h), target.scale, &mut bgra);

    let has_alpha = bgra.as_chunks::<4>().0.iter().any(|px| px[3] < 255);
    let img = if has_alpha || target.wallpaper.is_some() {
        let pad = ((BACKDROP_PAD as f32) * target.scale).round() as u32;
        let out_w = px_w + pad * 2;
        let out_h = px_h + pad * 2;
        let backdrop = make_backdrop(out_w, out_h, target.mode, target.wallpaper);
        composite_premul_bgra_onto_backdrop(&bgra, px_w, px_h, &backdrop, pad, pad)
    } else {
        let rgba = premul_bgra_to_straight_rgba(&bgra);
        ImageBuffer::from_raw(px_w, px_h, rgba)
            .ok_or_else(|| format!("invalid image buffer size for {surface_tag}"))?
    };

    let filename = format!(
        "{}_{}_{}x_{}.png",
        target.preset.as_str(),
        target.mode.as_str(),
        format_scale(target.scale),
        surface_tag
    );
    write_png_atomic(&target.out_dir.join(filename), &img)
}

fn collect_surfaces(
    preset: LayoutPreset,
    mode: ThemeMode,
    wanted: &BTreeSet<String>,
) -> Result<Vec<(String, SurfaceSpec)>, String> {
    let mut out = Vec::new();
    let sample_png = make_sample_png_bytes(160, 100)?;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_760_000_000);

    if wanted.contains("bar") {
        let mut state = build_fixture_state(preset, mode);
        let mut ext = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        settle_extension(&mut ext, &mut state);
        let initial = ext.surfaces();
        {
            let mut ctx = ShellContext::new(&mut state);
            for spec in &initial {
                if spec.width == 0 || spec.height == 0 {
                    let (w, h) = resolve_logical_size(spec);
                    ext.on_event(
                        &SystemEvent::SurfaceResized {
                            surface_id: spec.id.clone(),
                            width: w,
                            height: h,
                        },
                        &mut ctx,
                    );
                }
            }
        }
        settle_extension(&mut ext, &mut state);
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("bar".into(), spec));
        }
    }

    if wanted.contains("island") {
        for style in [IslandStyle::Floating, IslandStyle::Notch] {
            let style_name = style.as_str();

            let mut collapsed_state = build_fixture_state(preset, mode);
            collapsed_state.config.island.enabled = true;
            collapsed_state.config.island.style = style;
            collapsed_state.media.active = false;
            collapsed_state.display_status = DisplayStatus::Idle;
            collapsed_state.display_activity = None;
            collapsed_state.record_activity = None;
            collapsed_state.custom_activities.clear();
            let mut collapsed = IslandExtension::new();
            {
                let mut ctx = ShellContext::new(&mut collapsed_state);
                collapsed.on_init(&mut ctx);
            }
            settle_extension(&mut collapsed, &mut collapsed_state);
            if let Some(spec) = collapsed.surfaces().into_iter().next() {
                out.push((format!("island_{style_name}_collapsed"), spec));
            }

            let mut compact_state = build_fixture_state(preset, mode);
            compact_state.config.island.enabled = true;
            compact_state.config.island.style = style;
            compact_state.display_status = DisplayStatus::Idle;
            let mut compact = IslandExtension::new();
            {
                let mut ctx = ShellContext::new(&mut compact_state);
                compact.on_init(&mut ctx);
            }
            settle_extension(&mut compact, &mut compact_state);
            if let Some(spec) = compact.surfaces().into_iter().next() {
                out.push((format!("island_{style_name}_compact_media"), spec));
            }

            let mut osd_state = build_fixture_state(preset, mode);
            osd_state.config.island.enabled = true;
            osd_state.config.island.style = style;
            osd_state.config.island.absorb_osd = Some(true);
            let mut osd_island = IslandExtension::new();
            {
                let mut ctx = ShellContext::new(&mut osd_state);
                osd_island.on_init(&mut ctx);
                osd_island.on_event(&SystemEvent::OsdRequested(OsdKind::Volume), &mut ctx);
            }
            settle_extension(&mut osd_island, &mut osd_state);
            if let Some(spec) = osd_island.surfaces().into_iter().next() {
                out.push((format!("island_{style_name}_compact_osd"), spec));
            }

            let mut expanded_state = build_fixture_state(preset, mode);
            expanded_state.config.island.enabled = true;
            expanded_state.config.island.style = style;
            expanded_state.config.island.absorb_notify = Some(true);
            expanded_state.display_activity = Some(DisplayActivity {
                mode: "virtual-share".into(),
                ws: Some(9),
                control: true,
                output: Some("kaze-share".into()),
            });
            expanded_state.record_activity = Some(RecordActivity {
                active: true,
                started_at: now_secs.saturating_sub(142),
                audio: true,
                gif: false,
            });
            expanded_state.custom_activities.insert(
                "notify".into(),
                CustomActivity {
                    id: "notify".into(),
                    badge: "MSG".into(),
                    title: "Minh Anh".into(),
                    subtitle: "\u{110}\u{e3} g\u{1eed}i 2 th\u{f4}ng b\u{e1}o m\u{1edb}i".into(),
                },
            );
            let mut expanded = IslandExtension::new();
            {
                let mut ctx = ShellContext::new(&mut expanded_state);
                expanded.on_init(&mut ctx);
                expanded.on_ipc("island-toggle", &[], &mut ctx);
            }
            settle_extension(&mut expanded, &mut expanded_state);
            if let Some(spec) = expanded.surfaces().into_iter().next() {
                out.push((format!("island_{style_name}_expanded"), spec));
            }

            let mut notify_state = build_fixture_state(preset, mode);
            notify_state.config.island.enabled = true;
            notify_state.config.island.style = style;
            notify_state.config.island.absorb_notify = Some(true);
            notify_state.config.notifications.group_by_app = false;
            let mut notify_island = IslandExtension::new();
            {
                let mut ctx = ShellContext::new(&mut notify_state);
                notify_island.on_init(&mut ctx);
                if let Some(first) = sample_notifications(now_secs).into_iter().next() {
                    notify_island.on_event(&SystemEvent::NotificationReceived(first), &mut ctx);
                }
            }
            settle_extension(&mut notify_island, &mut notify_state);
            if let Some(spec) = notify_island.surfaces().into_iter().next() {
                out.push((format!("island_{style_name}_notify"), spec));
            }
        }
    }

    if wanted.contains("notify") {
        let mut state = build_fixture_state(preset, mode);
        state.config.island.absorb_notify = Some(false);
        state.config.notifications.group_by_app = true;
        state.config.notifications.max_visible = 10;
        let mut ext = NotifyExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
            for item in sample_notifications(now_secs) {
                ext.on_event(&SystemEvent::NotificationReceived(item), &mut ctx);
            }
        }
        settle_extension(&mut ext, &mut state);
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("notify".into(), spec));
        }
    }

    if wanted.contains("osd") {
        for (suffix, muted) in [("osd_volume", false), ("osd_mute", true)] {
            let mut state = build_fixture_state(preset, mode);
            state.config.island.absorb_osd = Some(false);
            state.audio.volume_pct = 68;
            state.audio.muted = muted;
            let mut ext = OsdExtension::new();
            {
                let mut ctx = ShellContext::new(&mut state);
                ext.on_init(&mut ctx);
                ext.on_event(&SystemEvent::OsdRequested(OsdKind::Volume), &mut ctx);
            }
            settle_extension(&mut ext, &mut state);
            if let Some(spec) = ext.surfaces().into_iter().next() {
                out.push((suffix.into(), spec));
            }
        }
    }

    if wanted.contains("launcher") {
        let mut list_state = build_fixture_state(preset, mode);
        list_state.config.launcher.grid_mode = false;
        let mut list_ext = LauncherExtension::new();
        list_ext.set_apps_for_test(sample_desktop_apps());
        {
            let mut ctx = ShellContext::new(&mut list_state);
            list_ext.on_ipc("launcher-open", &[], &mut ctx);
        }
        settle_extension(&mut list_ext, &mut list_state);
        if let Some(spec) = list_ext.surfaces().into_iter().next() {
            out.push(("launcher_list".into(), spec));
        }

        let mut calc_state = build_fixture_state(preset, mode);
        calc_state.config.launcher.grid_mode = false;
        let mut calc_ext = LauncherExtension::new();
        calc_ext.set_apps_for_test(sample_desktop_apps());
        {
            let mut ctx = ShellContext::new(&mut calc_state);
            calc_ext.on_ipc("launcher-open", &["= (12 + 8) * 3.5".into()], &mut ctx);
        }
        settle_extension(&mut calc_ext, &mut calc_state);
        if let Some(spec) = calc_ext.surfaces().into_iter().next() {
            out.push(("launcher_calc".into(), spec));
        }

        let mut grid_state = build_fixture_state(preset, mode);
        grid_state.config.launcher.grid_mode = true;
        let mut grid_ext = LauncherExtension::new();
        grid_ext.set_apps_for_test(sample_desktop_apps());
        {
            let mut ctx = ShellContext::new(&mut grid_state);
            grid_ext.on_ipc("launcher-open", &[], &mut ctx);
        }
        settle_extension(&mut grid_ext, &mut grid_state);
        if let Some(spec) = grid_ext.surfaces().into_iter().next() {
            out.push(("launcher_grid".into(), spec));
        }
    }

    if wanted.contains("clipboard") {
        let mut state = build_fixture_state(preset, mode);
        let mut ext = ClipboardExtension::new(None, None);
        ext.record_offer(
            "text/plain",
            b"cargo clippy --workspace --all-targets --frozen -- -D warnings".to_vec(),
            &state,
        );
        ext.record_offer(
            "text/plain",
            "B\u{1ea3}ng m\u{e0}u OKLCH: l=0.68, c=0.14, h=242 (Ti\u{1ebf}ng Vi\u{1ec7}t c\u{f3} d\u{1ea5}u)"
                .as_bytes()
                .to_vec(),
            &state,
        );
        ext.record_offer("image/png", sample_png, &state);
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("clipboard-pin", &["1".into()], &mut ctx);
            ext.on_ipc("clipboard-toggle", &[], &mut ctx);
        }
        settle_extension(&mut ext, &mut state);
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("clipboard".into(), spec));
        }
    }

    if wanted.contains("cc") {
        for tab in ["home", "network", "audio", "sysmon", "calendar"] {
            let mut state = build_fixture_state(preset, mode);
            let mut ext = ControlCenterExtension::new();
            {
                let mut ctx = ShellContext::new(&mut state);
                ext.on_ipc("cc-open", &[tab.into()], &mut ctx);
            }
            settle_extension(&mut ext, &mut state);
            if let Some(mut spec) = ext.surfaces().into_iter().next() {
                spec.height = spec.height.max(560);
                out.push((format!("cc_{tab}"), spec));
            }
        }
    }

    if wanted.contains("settings") {
        let mut state = build_fixture_state(preset, mode);
        let mut ext = SettingsExtension::default();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("settings-open", &["appearance".into()], &mut ctx);
            ext.on_event(
                &SystemEvent::SettingsStatus {
                    warnings: Vec::new(),
                    error: None,
                    can_undo: true,
                    themes: vec![
                        "Kanagawa".into(),
                        "TokyoNight".into(),
                        "Catppuccin".into(),
                        "Everforest".into(),
                        "Nord".into(),
                    ],
                    templates: vec![
                        "hyprland".into(),
                        "foot".into(),
                        "gtk3".into(),
                        "gtk4".into(),
                        "btop".into(),
                    ],
                },
                &mut ctx,
            );
        }
        settle_extension(&mut ext, &mut state);
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("settings".into(), spec));
        }
    }

    if wanted.contains("dock") {
        let mut state = build_fixture_state(preset, mode);
        let mut ext = DockExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_init(&mut ctx);
        }
        settle_extension(&mut ext, &mut state);
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("dock".into(), spec));
        }
    }

    if wanted.contains("switcher") {
        for layout in ["carousel", "grid"] {
            let mut state = build_fixture_state(preset, mode);
            let mut ext = SwitcherExtension::new();
            let req_info = {
                let mut ctx = ShellContext::new(&mut state);
                ext.on_ipc("switcher-open", &[format!("layout={layout}")], &mut ctx);
                ctx.actions.into_iter().find_map(|action| match action {
                    ShellAction::RequestWindowPreviews {
                        request_id,
                        windows,
                    } => Some((request_id, windows)),
                    _ => None,
                })
            };
            if let Some((request_id, windows)) = req_info {
                let mut ctx = ShellContext::new(&mut state);
                for (idx, (address, _, _)) in windows.into_iter().enumerate() {
                    ext.on_event(
                        &SystemEvent::WindowPreviewReady {
                            request_id,
                            address,
                            width: 240,
                            height: 150,
                            rgba_premul: make_preview_rgba(240, 150, (idx + 1) as u8),
                        },
                        &mut ctx,
                    );
                }
            }
            settle_extension(&mut ext, &mut state);
            if let Some(spec) = ext.surfaces().into_iter().next() {
                out.push((format!("switcher_{layout}"), spec));
            }
        }
    }

    if wanted.contains("polkit") {
        let mut state = build_fixture_state(preset, mode);
        let mut ext = PolkitExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::PolkitBegin(PolkitRequest {
                    cookie: "snap-cookie-1".into(),
                    action_id: "org.freedesktop.systemd1.manage-units".into(),
                    message: "X\u{e1}c th\u{1ef1}c quy\u{1ec1}n qu\u{1ea3}n tr\u{1ecb} \u{111}\u{1ec3} kh\u{1edf}i \u{111}\u{1ed9}ng l\u{1ea1}i d\u{1ecb}ch v\u{1ee5} h\u{1ec7} th\u{1ed1}ng.".into(),
                    icon_name: "dialog-password".into(),
                    identities: vec!["khoa".into(), "root".into()],
                    details: vec![
                        ("unit".into(), "greetd.service".into()),
                        ("verb".into(), "restart".into()),
                    ],
                }),
                &mut ctx,
            );
            ext.on_event(
                &SystemEvent::PolkitPrompt {
                    cookie: "snap-cookie-1".into(),
                    prompt: "Password:".into(),
                    echo: false,
                },
                &mut ctx,
            );
            for ch in ["k", "a", "z", "e", "1", "2"] {
                ext.on_event(
                    &SystemEvent::KeyInput {
                        surface_id: "polkit:modal".into(),
                        key: KeyEvent {
                            keysym: ch.chars().next().map_or(0, |c| c as u32),
                            utf8: Some(ch.into()),
                            modifiers: KeyModifiers::default(),
                            pressed: true,
                        },
                    },
                    &mut ctx,
                );
            }
        }
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("polkit".into(), spec));
        }
    }

    if wanted.contains("session") {
        let mut state = build_fixture_state(preset, mode);
        let mut ext = SessionMenuExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("session-menu-toggle", &[], &mut ctx);
        }
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("session".into(), spec));
        }
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: "session:main".into(),
                    key: KeyEvent {
                        keysym: u32::from(b'p'),
                        utf8: Some("p".into()),
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
        }
        if let Some(spec) = ext.surfaces().into_iter().next() {
            out.push(("session_confirm".into(), spec));
        }
    }

    if wanted.contains("menu") {
        let mut state = build_fixture_state(preset, mode);
        let mut tray = TrayExtension::new();
        let tray_menu = TrayMenuState {
            service: ":1.88".into(),
            menu_path: "/MenuBar".into(),
            items: vec![
                TrayMenuEntry {
                    id: 1,
                    label: "Open Dashboard".into(),
                    enabled: true,
                    icon_name: "window-new".into(),
                    shortcut: Some("Ctrl+O".into()),
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 2,
                    label: "Auto-Sync Enabled".into(),
                    enabled: true,
                    toggle_type: TrayMenuToggle::Check,
                    toggle_state: 1,
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 3,
                    label: "Audio Profile".into(),
                    enabled: true,
                    icon_name: "preferences-system".into(),
                    children: vec![
                        TrayMenuEntry {
                            id: 31,
                            label: "Balanced".into(),
                            enabled: true,
                            toggle_type: TrayMenuToggle::Radio,
                            toggle_state: 1,
                            ..TrayMenuEntry::default()
                        },
                        TrayMenuEntry {
                            id: 32,
                            label: "Low Latency".into(),
                            enabled: true,
                            toggle_type: TrayMenuToggle::Radio,
                            toggle_state: 0,
                            ..TrayMenuEntry::default()
                        },
                        TrayMenuEntry {
                            id: 33,
                            label: "Studio Direct".into(),
                            enabled: false,
                            toggle_type: TrayMenuToggle::Radio,
                            toggle_state: 0,
                            ..TrayMenuEntry::default()
                        },
                    ],
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 4,
                    separator: true,
                    ..TrayMenuEntry::default()
                },
                TrayMenuEntry {
                    id: 5,
                    label: "Quit Application".into(),
                    enabled: true,
                    icon_name: "application-exit".into(),
                    shortcut: Some("Ctrl+Q".into()),
                    ..TrayMenuEntry::default()
                },
            ],
        };
        {
            let mut ctx = ShellContext::new(&mut state);
            tray.on_event(&SystemEvent::TrayMenuLoaded(tray_menu), &mut ctx);
            tray.on_event(
                &SystemEvent::KeyInput {
                    surface_id: "tray:menu".into(),
                    key: KeyEvent {
                        keysym: 0xff54,
                        utf8: None,
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
        }
        if let Some(spec) = tray.surfaces().into_iter().next() {
            out.push(("tray_menu".into(), spec));
        }
        {
            let mut ctx = ShellContext::new(&mut state);
            tray.on_event(
                &SystemEvent::PointerClick {
                    surface_id: "tray:menu".into(),
                    target_id: "tray:menu-item:3".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            tray.on_event(
                &SystemEvent::KeyInput {
                    surface_id: "tray:menu".into(),
                    key: KeyEvent {
                        keysym: 0xff54,
                        utf8: None,
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
        }
        if let Some(spec) = tray.surfaces().into_iter().next() {
            out.push(("tray_submenu".into(), spec));
        }

        let mut dock_state = build_fixture_state(preset, mode);
        dock_state.capabilities.window_close = true;
        let mut dock = DockExtension::new();
        {
            let mut ctx = ShellContext::new(&mut dock_state);
            dock.on_init(&mut ctx);
            dock.on_ipc("dock-menu-open", &["firefox.desktop".into()], &mut ctx);
            dock.on_event(
                &SystemEvent::KeyInput {
                    surface_id: "dock:menu".into(),
                    key: KeyEvent {
                        keysym: 0xff57,
                        utf8: None,
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
        }
        if let Some(spec) = dock.surfaces().into_iter().find(|s| s.id == "dock:menu") {
            out.push(("dock_menu".into(), spec));
        }

        let mut bar_state = build_fixture_state(preset, mode);
        bar_state.capabilities.window_fullscreen = true;
        bar_state.capabilities.window_float = true;
        bar_state.capabilities.window_pin = true;
        bar_state.capabilities.window_close = true;
        if let Some(first) = bar_state.windows.first_mut() {
            first.pinned = true;
        }
        let mut bar = BarExtension::new();
        {
            let mut ctx = ShellContext::new(&mut bar_state);
            bar.on_init(&mut ctx);
            bar.on_event(
                &SystemEvent::PointerClick {
                    surface_id: format!("bar:{OUTPUT_NAME}"),
                    target_id: "active_window".into(),
                    button: PointerButton::Right,
                },
                &mut ctx,
            );
            bar.on_event(
                &SystemEvent::KeyInput {
                    surface_id: "bar:winmenu".into(),
                    key: KeyEvent {
                        keysym: 0xff57,
                        utf8: None,
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
        }
        if let Some(spec) = bar.surfaces().into_iter().find(|s| s.id == "bar:winmenu") {
            out.push(("win_menu".into(), spec));
        }
    }

    Ok(out)
}

fn run() -> Result<(), String> {
    let Some(options) = Options::parse()? else {
        return Ok(());
    };
    let start = Instant::now();
    fs::create_dir_all(&options.out_dir)
        .map_err(|err| format!("failed creating {}: {err}", options.out_dir.display()))?;

    let wallpaper = match options.wallpaper.as_deref() {
        Some(path) => Some(load_wallpaper(path)?),
        None => None,
    };

    let mut renderer = Renderer::with_fonts("Rubik", "Rubik", "Rubik");
    verify_channel_order(&mut renderer)?;

    let mut exported = 0usize;
    for &preset in &options.presets {
        for &mode in &options.modes {
            let surfaces = collect_surfaces(preset, mode, &options.surfaces)?;
            for &scale in &options.scales {
                let target = ExportTarget {
                    preset,
                    mode,
                    scale,
                    out_dir: &options.out_dir,
                    wallpaper: wallpaper.as_ref(),
                };
                for (tag, spec) in &surfaces {
                    export_spec(&mut renderer, spec, tag, &target)?;
                    exported += 1;
                }
            }
        }
    }

    let elapsed_ms = start.elapsed().as_millis();
    println!(
        "exported {exported} PNG(s) to {} in {elapsed_ms} ms",
        options.out_dir.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ui_snap: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_red_channel_is_not_swapped() {
        let mut renderer = Renderer::with_fonts("Rubik", "Rubik", "Rubik");
        assert!(verify_channel_order(&mut renderer).is_ok());
    }
}
