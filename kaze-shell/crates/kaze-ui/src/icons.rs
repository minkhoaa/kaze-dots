//! Embedded Material Symbols Rounded at the 24 px optical size.

use kaze_core::{Color, IconKind, Rect};
use resvg::usvg;
use std::sync::OnceLock;
use tiny_skia::{FillRule, Paint, Path, PixmapMut, Transform};

macro_rules! material_paths {
    ($($id:ident => $outline:literal $(, $filled:literal)?;)+) => {
        #[derive(Clone, Copy)]
        enum Symbol { $($id,)+ }
        const PATHS: &[(&str, Option<&str>)] = &[$(($outline, material_paths!(@filled $($filled)?))),+];
    };
    (@filled) => { None };
    (@filled $path:literal) => { Some($path) };
}
include!("material_paths.rs");

fn symbol(kind: IconKind, level: Option<u8>) -> Symbol {
    match kind {
        IconKind::Wifi => match level.unwrap_or(100) {
            0..=24 => Symbol::WifiLow,
            25..=64 => Symbol::WifiMedium,
            _ => Symbol::Wifi,
        },
        IconKind::Volume => match level.unwrap_or(60) {
            0 => Symbol::VolumeZero,
            1..=39 => Symbol::VolumeLow,
            _ => Symbol::Volume,
        },
        IconKind::Battery => match level.unwrap_or(50) {
            0..=10 => Symbol::Battery0,
            11..=23 => Symbol::Battery1,
            24..=37 => Symbol::Battery2,
            38..=49 => Symbol::Battery3,
            50..=63 => Symbol::Battery,
            64..=76 => Symbol::Battery5,
            77..=89 => Symbol::Battery6,
            _ => Symbol::Battery7,
        },
        IconKind::BatteryCharging => match level.unwrap_or(100) {
            0..=24 => Symbol::Charging0,
            25..=39 => Symbol::Charging1,
            40..=54 => Symbol::Charging2,
            55..=69 => Symbol::Charging3,
            70..=84 => Symbol::Charging4,
            85..=94 => Symbol::Charging5,
            _ => Symbol::BatteryCharging,
        },
        IconKind::Display => Symbol::Display,
        IconKind::Ethernet => Symbol::Ethernet,
        IconKind::WifiOff => Symbol::WifiOff,
        IconKind::VolumeMuted => Symbol::VolumeMuted,
        IconKind::MicMuted => Symbol::MicMuted,
        IconKind::Brightness => Symbol::Brightness,
        IconKind::Bell => Symbol::Bell,
        IconKind::BellOff => Symbol::BellOff,
        IconKind::Play => Symbol::Play,
        IconKind::Pause => Symbol::Pause,
        IconKind::Prev => Symbol::Prev,
        IconKind::Next => Symbol::Next,
        IconKind::Record => Symbol::Record,
        IconKind::Cast => Symbol::Cast,
        IconKind::Close => Symbol::Close,
        IconKind::Check => Symbol::Check,
        IconKind::Bluetooth => Symbol::Bluetooth,
        IconKind::NightLight => Symbol::NightLight,
        IconKind::Caffeine => Symbol::Caffeine,
        IconKind::ThemeMode => Symbol::ThemeMode,
        IconKind::Sliders => Symbol::Sliders,
        IconKind::Lock => Symbol::Lock,
        IconKind::Suspend => Symbol::Suspend,
        IconKind::Hibernate => Symbol::Hibernate,
        IconKind::Logout => Symbol::Logout,
        IconKind::Reboot => Symbol::Reboot,
        IconKind::Uefi => Symbol::Uefi,
        IconKind::PowerOff => Symbol::PowerOff,
        IconKind::FileText => Symbol::FileText,
        IconKind::Photo => Symbol::Photo,
        IconKind::Settings => Symbol::Settings,
        IconKind::Layout => Symbol::Layout,
        IconKind::Calendar => Symbol::Calendar,
        IconKind::Weather => Symbol::Weather,
        IconKind::Cpu => Symbol::Cpu,
        IconKind::Clock => Symbol::Clock,
        IconKind::Keyboard => Symbol::Keyboard,
        IconKind::LockKey => Symbol::LockKey,
        IconKind::Camera => Symbol::Camera,
        IconKind::Clipboard => Symbol::Clipboard,
        IconKind::ColorPicker => Symbol::ColorPicker,
        IconKind::Search => Symbol::Search,
        IconKind::Windows => Symbol::Windows,
        IconKind::Shield => Symbol::Shield,
        IconKind::PowerProfile => Symbol::PowerProfile,
        IconKind::Music => Symbol::Music,
        IconKind::Plus => Symbol::Plus,
        IconKind::Undo => Symbol::Undo,
        IconKind::Redo => Symbol::Redo,
        IconKind::Trash => Symbol::Trash,
        IconKind::Pin => Symbol::Pin,
        IconKind::Vpn => Symbol::Vpn,
        IconKind::Refresh => Symbol::Refresh,
        IconKind::FlipH => Symbol::FlipH,
        IconKind::FlipV => Symbol::FlipV,
        IconKind::Rotate => Symbol::Rotate,
        IconKind::Grid => Symbol::Grid,
        IconKind::SelectTool => Symbol::SelectTool,
        IconKind::ArrowOutward => Symbol::ArrowOutward,
        IconKind::Rectangle => Symbol::Rectangle,
        IconKind::Circle => Symbol::Circle,
        IconKind::HorizontalRule => Symbol::HorizontalRule,
        IconKind::Pen => Symbol::Pen,
        IconKind::Highlighter => Symbol::Highlighter,
        IconKind::TextStyle => Symbol::TextStyle,
        IconKind::Blur => Symbol::Blur,
        IconKind::Pixelate => Symbol::Pixelate,
        IconKind::NumberedList => Symbol::NumberedList,
        IconKind::Crop => Symbol::Crop,
        IconKind::FitScreen => Symbol::FitScreen,
        IconKind::PaintBucket => Symbol::PaintBucket,
        IconKind::ContentCopy => Symbol::ContentCopy,
        IconKind::Save => Symbol::Save,
        IconKind::ChevronLeft => Symbol::ChevronLeft,
        IconKind::ChevronRight => Symbol::ChevronRight,
    }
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

fn material_path(kind: IconKind, filled: bool, level: Option<u8>) -> Option<&'static Path> {
    type IconCache = [OnceLock<Option<Path>>; 2];
    static CACHE: [IconCache; PATHS.len()] =
        [const { [const { OnceLock::new() }; 2] }; PATHS.len()];
    let idx = symbol(kind, level) as usize;
    let (outline, fill_path) = PATHS[idx];
    let variant = if filled { fill_path } else { None };
    CACHE[idx][usize::from(variant.is_some())]
        .get_or_init(|| parse_path(variant.unwrap_or(outline)))
        .as_ref()
}

pub(crate) fn draw_material_icon(
    pixmap: &mut PixmapMut<'_>,
    kind: IconKind,
    rect: Rect,
    color: Color,
    filled: bool,
    level: Option<u8>,
    scale: f32,
) {
    let Some(path) = material_path(kind, filled, level) else {
        return;
    };
    let side = rect.w.min(rect.h);
    if side <= 0.0 {
        return;
    }
    let x = (rect.x + (rect.w - side) * 0.5) * scale;
    let y = (rect.y + (rect.h - side) * 0.5) * scale;
    let size = side * scale / 24.0;
    let transform = Transform::from_scale(size, size).post_translate(x, y);
    fill_symbol(pixmap, path, color, transform);
}

pub(crate) fn draw_optical_icon(
    pixmap: &mut PixmapMut<'_>,
    kind: IconKind,
    rect: Rect,
    color: Color,
    filled: bool,
    level: Option<u8>,
    ink_fraction: f32,
) {
    let Some(path) = material_path(kind, filled, level) else {
        return;
    };
    let bounds = path.bounds();
    let axis = bounds.width().max(bounds.height());
    let ink = (rect.w.min(rect.h) * ink_fraction).round();
    if axis <= 0.0 || ink <= 0.0 {
        return;
    }
    let size = ink / axis;
    let x = (rect.x + (rect.w - bounds.width() * size) * 0.5).round() - bounds.left() * size;
    let y = (rect.y + (rect.h - bounds.height() * size) * 0.5).round() - bounds.top() * size;
    let transform = Transform::from_scale(size, size).post_translate(x, y);
    fill_symbol(pixmap, path, color, transform);
}

fn fill_symbol(pixmap: &mut PixmapMut<'_>, path: &Path, color: Color, transform: Transform) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, transform, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::Pixmap;

    #[test]
    fn all_embedded_variants_paint_visible_pixels() {
        for (index, (outline, filled)) in PATHS.iter().enumerate() {
            for data in [outline, &filled.unwrap_or(outline)] {
                let path =
                    parse_path(data).unwrap_or_else(|| panic!("invalid Material path #{index}"));
                let mut canvas = Pixmap::new(24, 24).expect("canvas");
                canvas.fill_path(
                    &path,
                    &Paint::default(),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                assert!(
                    canvas.pixels().iter().any(|px| px.alpha() != 0),
                    "Material path #{index} is empty"
                );
            }
        }
    }
}
