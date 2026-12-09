use std::sync::{Mutex, OnceLock};

use resvg::usvg;
use tiny_skia::{Color as SkiaColor, FillRule, Paint, Path, Pixmap, Transform};

use crate::core::{Color, Rect};
use crate::text::exact::RasterizedRun;

pub const KAZE_MARK_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 -960 960 960"><rect x="40" y="-920" width="880" height="880" rx="220" fill="#0D1013"/><path fill="#76A1D9" d="M180-610h480q42 0 71-29t29-71q0-42-29-71t-71-29h-50v80h50q9 0 14.5 5.5T680-710q0 9-5.5 14.5T660-690H180v80Z"/><path fill="#ECEFF2" d="M180-430h580q42 0 71-29t29-71q0-42-29-71t-71-29v80q9 0 14.5 5.5T780-530q0 9-5.5 14.5T760-510H180v80Z"/><path fill="#A3C9F9" d="M180-250h380q9 0 14.5 5.5T580-230q0 9-5.5 14.5T560-210h-50v80h50q42 0 71-29t29-71q0-42-29-71t-71-29H180v80Z"/></svg>"##;

macro_rules! material_paths {
    ($($id:ident => $outline:literal $(, $filled:literal)?;)+) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
        enum Symbol { $($id,)+ }
        const PATHS: &[(&str, Option<&str>)] = &[$(($outline, material_paths!(@filled $($filled)?))),+];
    };
    (@filled) => { None };
    (@filled $path:literal) => { Some($path) };
}
include!("material_paths.rs");

fn resolve_symbol(name: &str) -> Option<(Symbol, bool)> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (base, explicit_filled) = match trimmed.strip_suffix("-filled") {
        Some(stem) => (stem, true),
        None => (trimmed, false),
    };
    let (sym, default_filled) = match base {
        "kaze-shell" | "kaze" => (Symbol::KazeMark, false),
        "home" => (Symbol::Home, false),
        "user" | "user-circle" | "person" => (Symbol::User, false),
        "folder" | "files" => (Symbol::Folder, false),
        "file" | "file-text" | "file-description" | "notes" | "id" | "label" => {
            (Symbol::FileText, false)
        }
        "search" => (Symbol::Search, false),
        "x" | "close" | "cancel" => (Symbol::Close, false),
        "check" | "circle-check" | "toast-notice" => (Symbol::Check, false),
        "plus" | "add" => (Symbol::Plus, false),
        "minus" => (Symbol::Minus, false),
        "chevron-left" => (Symbol::ChevronLeft, false),
        "chevron-right" => (Symbol::ChevronRight, false),
        "chevron-up" | "arrow-up" => (Symbol::ChevronUp, false),
        "chevron-down" => (Symbol::ChevronDown, false),
        "dots" | "separator" => (Symbol::DotsHorizontal, false),
        "dots-vertical" | "more-vertical" => (Symbol::DotsVertical, false),
        "menu" => (Symbol::Menu, false),
        "list" | "numbered-list" => (Symbol::NumberedList, false),
        "filter" => (Symbol::Filter, false),
        "sort-a-z" | "sort-ascending-letters" | "sort-descending-small-big" => {
            (Symbol::SortAz, false)
        }
        "apps" | "grid-dots" | "layout-grid" | "category" | "icons" | "components" | "widgets" => {
            (Symbol::Grid, false)
        }
        "layout-board"
        | "layout-navbar"
        | "layout-bottombar"
        | "layout-bottombar-inactive"
        | "crop-3-2"
        | "layout" => (Symbol::Layout, false),
        "app-window" | "windows" | "browser" => (Symbol::Windows, false),
        "device-desktop" | "device-desktop-cog" | "device-tv" | "gpu-usage" | "display" => {
            (Symbol::Display, false)
        }
        "screen-share" | "cast" | "presentation" => (Symbol::Cast, false),
        "screen-share-off" => (Symbol::Cast, false),
        "screenshot" | "crop" => (Symbol::Crop, false),
        "camera" | "camera-off" => (Symbol::Camera, false),
        "video" | "record" => (Symbol::Video, false),
        "server" | "mirror" => (Symbol::Server, false),
        "photo" | "image" | "wallpaper" | "wallpaper-selector" | "library-photo" | "wall"
        | "background" | "texture" | "png" | "jpg" | "gif" | "bmp" => (Symbol::Photo, false),
        "palette" | "paint" | "color-swatch" | "alpha" => (Symbol::PaintBucket, false),
        "color-picker" | "eyedropper" => (Symbol::ColorPicker, false),
        "settings" => (Symbol::Settings, false),
        "adjustments" | "adjustments-horizontal" | "sliders" => (Symbol::Sliders, false),
        "bell" | "notification" => (Symbol::Bell, false),
        "bell-off" => (Symbol::BellOff, false),
        "wifi" | "wifi-high" | "wifi-question" | "network" => (Symbol::Wifi, false),
        "wifi-2" | "wifi-medium" => (Symbol::WifiMedium, false),
        "wifi-1" | "wifi-0" | "wifi-low" => (Symbol::WifiLow, false),
        "wifi-off" => (Symbol::WifiOff, false),
        "ethernet" => (Symbol::Ethernet, false),
        "vpn" => (Symbol::Vpn, false),
        "bluetooth" | "bluetooth-device-generic" | "bluetooth-device-keyboard" => {
            (Symbol::Bluetooth, false)
        }
        "bluetooth-connected" => (Symbol::BluetoothConnected, false),
        "bluetooth-off" => (Symbol::BluetoothOff, false),
        "headphones"
        | "headset"
        | "device-airpods"
        | "device-speaker"
        | "bluetooth-device-headphones"
        | "bluetooth-device-headset"
        | "bluetooth-device-earbuds"
        | "bluetooth-device-speaker" => (Symbol::Headphones, false),
        "volume" | "volume-high" => (Symbol::Volume, false),
        "volume-2" | "volume-medium" | "volume-low" => (Symbol::VolumeLow, false),
        "volume-3" | "volume-x" | "volume-zero" => (Symbol::VolumeZero, false),
        "volume-off" | "volume-mute" | "volume-muted" => (Symbol::VolumeMuted, false),
        "mic" | "microphone" | "bluetooth-device-microphone" => (Symbol::Mic, false),
        "mic-off" | "microphone-off" | "microphone-mute" => (Symbol::MicMuted, false),
        "battery" | "battery-critical" | "battery-0" => (Symbol::Battery0, false),
        "battery-1" | "battery-low" => (Symbol::Battery1, false),
        "battery-2" => (Symbol::Battery2, false),
        "battery-medium" => (Symbol::Battery, false),
        "battery-3" => (Symbol::Battery3, false),
        "battery-high" => (Symbol::Battery5, false),
        "battery-6" => (Symbol::Battery6, false),
        "battery-4" | "battery-full" => (Symbol::Battery7, false),
        "battery-charging-0" => (Symbol::Charging0, false),
        "battery-charging-1" => (Symbol::Charging1, false),
        "battery-charging-2" => (Symbol::Charging2, false),
        "battery-charging-3" => (Symbol::Charging3, false),
        "battery-charging-4" => (Symbol::Charging4, false),
        "battery-charging-5" => (Symbol::Charging5, false),
        "battery-charging" | "battery-plugged" => (Symbol::BatteryCharging, false),
        "brightness" | "brightness-up" | "brightness-high" | "brightness-medium" | "sun"
        | "weather-clear" | "weather-sun" | "sunrise" | "sunset" | "weather-sunrise"
        | "weather-sunset" => (Symbol::Brightness, false),
        "brightness-down" | "brightness-low" => (Symbol::Brightness, false),
        "moon" | "moon-off" | "moon-stars" | "nightlight-on" | "nightlight-off"
        | "nightlight-forced" | "weather-moon" | "weather-moon-stars" => {
            (Symbol::NightLight, false)
        }
        "mug" | "coffee" | "caffeine-on" | "caffeine-off" => (Symbol::Caffeine, false),
        "contrast" | "theme-mode" => (Symbol::ThemeMode, false),
        "player-play" | "play" | "media-play" | "media" => (Symbol::Play, true),
        "player-pause" | "pause" | "media-pause" => (Symbol::Pause, true),
        "player-skip-back" | "skip-back" | "media-prev" => (Symbol::Prev, true),
        "player-skip-forward" | "skip-forward" | "media-next" => (Symbol::Next, true),
        "player-stop" | "stop" => (Symbol::Record, false),
        "disc" => (Symbol::Disc, false),
        "music" => (Symbol::Music, false),
        "arrows-shuffle" | "shuffle" => (Symbol::Refresh, false),
        "lock" | "password" => (Symbol::Lock, false),
        "lock-open" => (Symbol::LockOpen, false),
        "shield" | "shield-lock" | "shield-exclamation" | "shield-alert" | "official-plugin" => {
            (Symbol::Shield, false)
        }
        "power" | "shutdown" => (Symbol::PowerOff, false),
        "refresh" | "reboot" => (Symbol::Reboot, false),
        "rotate" => (Symbol::Rotate, false),
        "reboot-uefi" => (Symbol::Uefi, false),
        "suspend" => (Symbol::Suspend, false),
        "hibernate" | "zzz" => (Symbol::Hibernate, false),
        "logout" => (Symbol::Logout, false),
        "bolt" | "gauge" | "performance" | "power-performance" | "scale" | "balanced"
        | "power-balanced" | "leaf" | "powersaver" | "power-saver" | "brand-speedtest"
        | "cpu-usage" | "activity-heartbeat" => (Symbol::PowerProfile, false),
        "cpu" | "memory" | "database" | "storage" | "stack-2" => (Symbol::Cpu, false),
        "hard-drive" => (Symbol::HardDrive, false),
        "thermometer" | "flame" | "cpu-temperature" => (Symbol::Thermometer, false),
        "clock" | "history" | "hourglass" | "hourglass-empty" | "busy" => (Symbol::Clock, false),
        "calendar" | "calendar-event" => (Symbol::Calendar, false),
        "weather-cloud"
        | "weather-cloud-off"
        | "weather-cloud-haze"
        | "weather-cloud-lightning"
        | "weather-cloud-rain"
        | "weather-cloud-snow"
        | "weather-cloud-sun"
        | "cloud"
        | "cloud-off"
        | "cloud-fog"
        | "cloud-bolt"
        | "cloud-rain"
        | "cloud-snow"
        | "cloud-sun"
        | "snowflake" => (Symbol::Weather, false),
        "keyboard" | "keyboard-off" | "command" => (Symbol::Keyboard, false),
        "capslock" | "caps-lock" | "numlock" | "scrolllock" => (Symbol::LockKey, false),
        "clipboard" => (Symbol::Clipboard, false),
        "copy" => (Symbol::ContentCopy, false),
        "trash" | "clear-all" => (Symbol::Trash, false),
        "pin" | "pinned-off" | "unpin" | "anchor" => (Symbol::Pin, false),
        "eye" | "privacy" => (Symbol::Eye, false),
        "eye-off" | "disabled" => (Symbol::EyeOff, false),
        "info" | "info-circle" | "message-circle" | "tooltip" => (Symbol::Info, false),
        "alert-circle" | "circle-x" | "exclamation-circle" | "warning" | "toast-warning"
        | "toast-error" | "alert-octagon" | "cpu-intensive" | "bug" => (Symbol::Warning, false),
        "star" => (Symbol::Star, false),
        "sparkles" | "rocket" => (Symbol::Sparkles, false),
        "heart" | "mood-smile" => (Symbol::Heart, false),
        "terminal" | "terminal-2" => (Symbol::Terminal, false),
        "link" => (Symbol::Link, false),
        "external-link" => (Symbol::ArrowOutward, false),
        "puzzle" | "plug" | "plug-connected" | "plugin" | "package" | "box" | "flask" => {
            (Symbol::Extension, false)
        }
        "download" | "download-speed" => (Symbol::Download, false),
        "upload" | "upload-speed" => (Symbol::Upload, false),
        "world" | "map-pin" => (Symbol::Globe, false),
        "calculator" | "math" | "beta" => (Symbol::HorizontalRule, false),
        "circle" => (Symbol::Circle, false),
        "select" => (Symbol::SelectTool, false),
        "save" => (Symbol::Save, false),
        "undo" => (Symbol::Undo, false),
        "redo" => (Symbol::Redo, false),
        "pen" => (Symbol::Pen, false),
        "highlighter" => (Symbol::Highlighter, false),
        "blur" => (Symbol::Blur, false),
        "pixelate" => (Symbol::Pixelate, false),
        "fit-screen" => (Symbol::FitScreen, false),
        "flip-h" => (Symbol::FlipH, false),
        "flip-v" => (Symbol::FlipV, false),
        "rectangle" => (Symbol::Rectangle, false),
        "text-style" => (Symbol::TextStyle, false),
        "device-gamepad-2"
        | "bluetooth-device-gamepad"
        | "mouse-2"
        | "bluetooth-device-mouse"
        | "device-mobile"
        | "bluetooth-device-phone"
        | "device-watch"
        | "bluetooth-device-watch" => (Symbol::Bluetooth, false),
        _ => return None,
    };
    Some((sym, explicit_filled || default_filled))
}

pub fn has_icon_glyph(name: &str) -> bool {
    resolve_symbol(name).is_some()
}

fn parse_path(data: &str) -> Option<Path> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="960" height="960"><path d="{data}"/></svg>"#
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    let usvg::Node::Path(path) = tree.root().children().first()? else {
        return None;
    };
    path.data()
        .clone()
        .transform(Transform::from_translate(0.0, 960.0).post_scale(0.025, 0.025))
}

fn cached_path(symbol: Symbol, filled: bool) -> Option<&'static Path> {
    type IconCache = [OnceLock<Option<Path>>; 2];
    static CACHE: [IconCache; PATHS.len()] =
        [const { [const { OnceLock::new() }; 2] }; PATHS.len()];
    let idx = symbol as usize;
    let (outline, fill_path) = PATHS[idx];
    let variant = if filled { fill_path } else { None };
    CACHE[idx][usize::from(variant.is_some())]
        .get_or_init(|| parse_path(variant.unwrap_or(outline)))
        .as_ref()
}

type IconMaskKey = (Symbol, bool, u16, u16, u16);

fn icon_mask_cache() -> &'static Mutex<Vec<(IconMaskKey, RasterizedRun)>> {
    static MASK_CACHE: OnceLock<Mutex<Vec<(IconMaskKey, RasterizedRun)>>> = OnceLock::new();
    MASK_CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn clear_icon_mask_cache() {
    if let Ok(mut guard) = icon_mask_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

pub fn rasterize_icon_mask(
    name: &str,
    size: f32,
    scale: f32,
    box_w: f32,
    box_h: f32,
) -> Option<RasterizedRun> {
    let (symbol, filled) = resolve_symbol(name)?;
    let scale = if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.01, 16.0)
    } else {
        1.0
    };
    let clean_size = if size.is_finite() {
        size.clamp(1.0, 512.0)
    } else {
        1.0
    };
    let px_size = (clean_size * scale).round().clamp(1.0, 512.0);
    let clean_box = |v: f32| {
        if v.is_finite() {
            (v.clamp(0.0, 65535.0) * scale)
                .round()
                .clamp(0.0, u16::MAX as f32)
        } else {
            0.0
        }
    };
    let box_px_w = clean_box(box_w);
    let box_px_h = clean_box(box_h);
    let key: IconMaskKey = (
        symbol,
        filled,
        px_size as u16,
        box_px_w as u16,
        box_px_h as u16,
    );
    if let Ok(guard) = icon_mask_cache().lock() {
        if let Some((_, cached)) = guard.iter().find(|(k, _)| *k == key) {
            return Some(cached.clone());
        }
    }
    let path = cached_path(symbol, filled)?;
    let bounds = path.bounds();
    let max_dim = bounds.width().max(bounds.height());
    if max_dim <= 0.0 {
        return None;
    }
    let box_px_w = if box_px_w > 0.0 { box_px_w } else { px_size };
    let box_px_h = if box_px_h > 0.0 { box_px_h } else { px_size };
    let s = (px_size / 24.0).min(px_size / max_dim);
    let scaled_w = bounds.width() * s;
    let scaled_h = bounds.height() * s;
    let origin_x = (box_px_w - scaled_w) * 0.5;
    let origin_y = (box_px_h - scaled_h) * 0.5;
    let pad = 2.0_f32;
    let base_x = (origin_x - pad).floor();
    let base_y = (origin_y - pad).floor();
    let canvas_w = ((origin_x + scaled_w + pad).ceil() - base_x).clamp(1.0, 1024.0) as u32;
    let canvas_h = ((origin_y + scaled_h + pad).ceil() - base_y).clamp(1.0, 1024.0) as u32;
    let mut pixmap = Pixmap::new(canvas_w, canvas_h)?;
    let tx = origin_x - base_x - bounds.left() * s;
    let ty = origin_y - base_y - bounds.top() * s;
    let mut paint = Paint::default();
    paint.set_color(SkiaColor::WHITE);
    paint.anti_alias = true;
    pixmap.fill_path(
        path,
        &paint,
        FillRule::Winding,
        Transform::from_scale(s, s).post_translate(tx, ty),
        None,
    );
    let raw = pixmap.data();
    let mut min_x = canvas_w;
    let mut min_y = canvas_h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for y in 0..canvas_h {
        for x in 0..canvas_w {
            let a = raw[((y * canvas_w + x) * 4 + 3) as usize];
            if a > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    let out_w = max_x - min_x;
    let out_h = max_y - min_y;
    let mut data = Vec::with_capacity((out_w * out_h) as usize);
    for y in min_y..max_y {
        for x in min_x..max_x {
            data.push(raw[((y * canvas_w + x) * 4 + 3) as usize]);
        }
    }
    let offset_x = (base_x as i32).saturating_add(min_x as i32);
    let offset_y = (base_y as i32).saturating_add(min_y as i32);
    let run = RasterizedRun {
        width: out_w,
        height: out_h,
        offset_x,
        offset_y,
        is_rgba: false,
        data,
    };
    if let Ok(mut guard) = icon_mask_cache().lock() {
        if guard.len() >= 64 {
            guard.remove(0);
        }
        guard.push((key, run.clone()));
    }
    Some(run)
}

pub fn draw_icon_pixmap(
    pixmap: &mut Pixmap,
    name: &str,
    rect: Rect,
    color: Color,
    scale: f32,
) -> bool {
    if !scale.is_finite()
        || scale <= 0.0
        || !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
    {
        return false;
    }
    let side = rect.width.min(rect.height).max(1.0);
    let Some(run) = rasterize_icon_mask(name, side * 0.88, scale, rect.width, rect.height) else {
        return false;
    };
    let dst_x = i64::from((rect.x * scale).round() as i32) + i64::from(run.offset_x);
    let dst_y = i64::from((rect.y * scale).round() as i32) + i64::from(run.offset_y);
    let pw = pixmap.width();
    let ph = pixmap.height();
    let data = pixmap.data_mut();
    for row in 0..run.height {
        let py = dst_y + i64::from(row);
        if py < 0 || py >= i64::from(ph) {
            continue;
        }
        for col in 0..run.width {
            let px = dst_x + i64::from(col);
            if px < 0 || px >= i64::from(pw) {
                continue;
            }
            let cov = u16::from(run.data[(row * run.width + col) as usize]);
            if cov == 0 {
                continue;
            }
            let alpha = (cov * u16::from(color.a) + 127) / 255;
            let idx = ((py as u32 * pw + px as u32) * 4) as usize;
            let inv = 255 - alpha;
            data[idx] =
                ((u16::from(color.r) * alpha + u16::from(data[idx]) * inv + 127) / 255) as u8;
            data[idx + 1] =
                ((u16::from(color.g) * alpha + u16::from(data[idx + 1]) * inv + 127) / 255) as u8;
            data[idx + 2] =
                ((u16::from(color.b) * alpha + u16::from(data[idx + 2]) * inv + 127) / 255) as u8;
            data[idx + 3] = (alpha + (u16::from(data[idx + 3]) * inv + 127) / 255).min(255) as u8;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const UI_ICONS: &[&str] = &[
        "kaze-shell",
        "kaze",
        "home",
        "user",
        "user-circle",
        "person",
        "folder",
        "files",
        "file",
        "file-text",
        "file-description",
        "notes",
        "id",
        "label",
        "search",
        "x",
        "close",
        "cancel",
        "check",
        "circle-check",
        "toast-notice",
        "plus",
        "add",
        "minus",
        "chevron-left",
        "chevron-right",
        "chevron-up",
        "arrow-up",
        "chevron-down",
        "dots",
        "separator",
        "dots-vertical",
        "more-vertical",
        "menu",
        "list",
        "numbered-list",
        "filter",
        "sort-a-z",
        "sort-ascending-letters",
        "sort-descending-small-big",
        "apps",
        "grid-dots",
        "layout-grid",
        "category",
        "icons",
        "components",
        "widgets",
        "layout-board",
        "layout-navbar",
        "layout-bottombar",
        "layout-bottombar-inactive",
        "crop-3-2",
        "layout",
        "app-window",
        "windows",
        "browser",
        "device-desktop",
        "device-desktop-cog",
        "device-tv",
        "gpu-usage",
        "display",
        "screen-share",
        "cast",
        "screen-share-off",
        "screenshot",
        "crop",
        "camera",
        "camera-off",
        "video",
        "server",
        "presentation",
        "photo",
        "image",
        "wallpaper",
        "wallpaper-selector",
        "library-photo",
        "wall",
        "background",
        "texture",
        "palette",
        "paint",
        "color-swatch",
        "alpha",
        "color-picker",
        "eyedropper",
        "settings",
        "adjustments",
        "adjustments-horizontal",
        "sliders",
        "bell",
        "notification",
        "bell-off",
        "wifi",
        "wifi-high",
        "wifi-question",
        "network",
        "wifi-2",
        "wifi-medium",
        "wifi-1",
        "wifi-0",
        "wifi-low",
        "wifi-off",
        "ethernet",
        "vpn",
        "bluetooth",
        "bluetooth-connected",
        "bluetooth-off",
        "headphones",
        "headset",
        "volume",
        "volume-high",
        "volume-2",
        "volume-medium",
        "volume-low",
        "volume-3",
        "volume-x",
        "volume-zero",
        "volume-off",
        "volume-mute",
        "volume-muted",
        "mic",
        "mic-off",
        "microphone",
        "microphone-off",
        "microphone-mute",
        "battery",
        "battery-critical",
        "battery-0",
        "battery-1",
        "battery-low",
        "battery-2",
        "battery-medium",
        "battery-3",
        "battery-high",
        "battery-6",
        "battery-4",
        "battery-full",
        "battery-charging-0",
        "battery-charging-1",
        "battery-charging-2",
        "battery-charging-3",
        "battery-charging-4",
        "battery-charging-5",
        "battery-charging",
        "battery-plugged",
        "brightness",
        "brightness-up",
        "brightness-high",
        "brightness-medium",
        "brightness-down",
        "brightness-low",
        "sun",
        "moon",
        "nightlight-on",
        "nightlight-off",
        "mug",
        "coffee",
        "caffeine-on",
        "contrast",
        "theme-mode",
        "player-play",
        "play",
        "player-pause",
        "pause",
        "player-skip-back",
        "player-skip-forward",
        "player-stop",
        "disc",
        "music",
        "arrows-shuffle",
        "lock",
        "lock-open",
        "password",
        "shield",
        "shield-lock",
        "power",
        "shutdown",
        "refresh",
        "reboot",
        "rotate",
        "reboot-uefi",
        "suspend",
        "hibernate",
        "logout",
        "bolt",
        "gauge",
        "performance",
        "power-performance",
        "balanced",
        "power-balanced",
        "powersaver",
        "power-saver",
        "cpu",
        "memory",
        "database",
        "storage",
        "hard-drive",
        "stack-2",
        "thermometer",
        "flame",
        "clock",
        "history",
        "calendar",
        "calendar-event",
        "cloud",
        "keyboard",
        "capslock",
        "clipboard",
        "copy",
        "trash",
        "pin",
        "eye",
        "eye-off",
        "info",
        "info-circle",
        "alert-circle",
        "warning",
        "star",
        "sparkles",
        "rocket",
        "heart",
        "terminal",
        "link",
        "external-link",
        "puzzle",
        "plug",
        "download",
        "upload",
        "world",
        "map-pin",
        "calculator",
        "circle",
        "select",
        "save",
        "undo",
        "redo",
        "pen",
        "highlighter",
        "blur",
        "pixelate",
        "fit-screen",
        "flip-h",
        "flip-v",
        "rectangle",
        "text-style",
    ];

    #[test]
    fn all_embedded_material_icons_resolve_and_rasterize() {
        for &name in UI_ICONS {
            assert!(has_icon_glyph(name), "missing icon mapping for {name}");
            let run = rasterize_icon_mask(name, 18.0, 1.0, 24.0, 24.0);
            let Some(mask) = run else {
                panic!("failed to rasterize embedded icon {name}");
            };
            assert!(
                mask.width > 0 && mask.height > 0 && mask.data.iter().any(|&a| a > 0),
                "empty alpha mask for icon {name}"
            );
        }
    }

    #[test]
    fn icon_mask_handles_extreme_and_non_finite_dimensions() {
        let huge = rasterize_icon_mask("close", 16.0, 1.0, 1.0e12, 1.0e12);
        assert!(huge.is_some());
        let non_finite =
            rasterize_icon_mask("close", f32::NAN, f32::INFINITY, f32::INFINITY, f32::NAN);
        assert!(non_finite.is_some());
    }
}
