use crate::buffer::{BufferLayout, RasterScale};
use crate::icons::draw_material_icon;
use kaze_core::design::TypeStyle;

#[path = "kds_render.rs"]
mod kds_render;
use ab_glyph::{point, Font, FontRef, GlyphId, ScaleFont, VariableFont};
use cosmic_text::{
    fontdb, Align as CosmicAlign, Attrs, Buffer as CosmicBuffer, Ellipsize, EllipsizeHeightLimit,
    Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight, Wrap,
};
use kaze_core::{
    resolve_icon_path, system_icon_kind, Color, CornerPos, CornerRadii, FontWeight, IconKind,
    PaintCmd, Rect, SurfaceSpec, TextAlign,
};
use memmap2::Mmap;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::path::{Path as FsPath, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tiny_skia::{
    BlendMode, Color as SkiaColor, FillRule, FilterQuality, GradientStop, LineCap, LineJoin,
    LinearGradient, Mask, Paint, Path, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Point,
    Rect as SkiaRect, SpreadMode, Stroke, Transform,
};

const KAPPA: f32 = 0.552_284_8;
const DEFAULT_UI_FONT: &str = "Rubik";
const ARCH_RUBIK_VF_BRACKETS: &str = "/usr/share/fonts/TTF/Rubik[wght].ttf";
const ARCH_RUBIK_VF: &str = "/usr/share/fonts/TTF/Rubik%5Bwght%5D.ttf";
const ARCH_RUBIK_REGULAR: &str = "/usr/share/fonts/TTF/Rubik-Regular.ttf";
const ARCH_RUBIK_MEDIUM: &str = "/usr/share/fonts/TTF/Rubik-Medium.ttf";
const ARCH_RUBIK_SEMIBOLD: &str = "/usr/share/fonts/TTF/Rubik-SemiBold.ttf";
const ARCH_RUBIK_BOLD: &str = "/usr/share/fonts/TTF/Rubik-Bold.ttf";
const ARCH_INTER_VF: &str = "/usr/share/fonts/inter/InterVariable.ttf";
const ARCH_INTER_TTF_VF: &str = "/usr/share/fonts/TTF/InterVariable.ttf";
const ARCH_INTER_REGULAR: &str = "/usr/share/fonts/inter/Inter-Regular.otf";
const ARCH_INTER_MEDIUM: &str = "/usr/share/fonts/inter/Inter-Medium.otf";
const ARCH_INTER_BOLD: &str = "/usr/share/fonts/inter/Inter-Bold.otf";
const ARCH_INTER_TTF_REGULAR: &str = "/usr/share/fonts/TTF/Inter-Regular.ttf";
const ARCH_INTER_OTF_REGULAR: &str = "/usr/share/fonts/OTF/Inter-Regular.otf";
const ARCH_CJK_FONT: &str = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";
const ARCH_NOTO_REGULAR: &str = "/usr/share/fonts/noto/NotoSans-Regular.ttf";
const ARCH_NOTO_MEDIUM: &str = "/usr/share/fonts/noto/NotoSans-Medium.ttf";
const ARCH_NOTO_BOLD: &str = "/usr/share/fonts/noto/NotoSans-Bold.ttf";
const ARCH_CASKAYDIA_REGULAR: &str = "/usr/share/fonts/TTF/CaskaydiaCoveNerdFont-Regular.ttf";
const ARCH_CASKAYDIA_SEMIBOLD: &str = "/usr/share/fonts/TTF/CaskaydiaCoveNerdFont-SemiBold.ttf";
const ARCH_CASKAYDIA_BOLD: &str = "/usr/share/fonts/TTF/CaskaydiaCoveNerdFont-Bold.ttf";
const ARCH_JETBRAINS_REGULAR: &str = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf";
const ARCH_JETBRAINS_MEDIUM: &str = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Medium.ttf";
const ARCH_JETBRAINS_BOLD: &str = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf";
const ARCH_EMOJI_FONT: &str = "/usr/share/fonts/noto/NotoColorEmoji.ttf";
const ARCH_ARABIC_FONT: &str = "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf";
const ARCH_HEBREW_FONT: &str = "/usr/share/fonts/noto/NotoSansHebrew-Regular.ttf";
const ARCH_DEJAVU_REGULAR: &str = "/usr/share/fonts/TTF/DejaVuSans.ttf";
const ARCH_DEJAVU_MONO_REGULAR: &str = "/usr/share/fonts/TTF/DejaVuSansMono.ttf";
const ARCH_DEJAVU_MONO_BOLD: &str = "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf";

fn contains_cjk(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(ch as u32,
            0x1100..=0x11ff | 0x2e80..=0x9fff | 0xa960..=0xa97f | 0xac00..=0xd7ff
                | 0xf900..=0xfaff | 0xff00..=0xffef | 0x1b000..=0x1b16f | 0x20000..=0x323af
        )
    })
}

fn contains_emoji(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch as u32,
            0x200D | 0x20E3 | 0x2190..=0x2BFF | 0xFE00..=0xFE0F | 0x1F000..=0x1FAFF
        )
    })
}

fn contains_rtl(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch as u32,
            0x0590..=0x05FF
                | 0x0600..=0x06FF
                | 0x0750..=0x077F
                | 0x08A0..=0x08FF
                | 0xFB1D..=0xFDFF
                | 0xFE70..=0xFEFF
        )
    })
}

fn resolve_static_or_fc(static_path: &str, query: &str) -> Option<PathBuf> {
    let p = FsPath::new(static_path);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    resolve_font_path(query)
}

fn user_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            dirs.push(PathBuf::from(xdg).join("fonts"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let local = PathBuf::from(home).join(".local/share/fonts");
        if !dirs.contains(&local) {
            dirs.push(local);
        }
    }
    dirs
}

fn find_font_in_dirs(prefix: &str, weight_idx: usize) -> Option<PathBuf> {
    let pref_lower = prefix.to_ascii_lowercase();
    let weight_tag = match weight_idx {
        1 => "medium",
        2 => "bold",
        _ => "regular",
    };
    let mut variable = None;
    let mut weighted = None;
    let mut fallback = None;
    for dir in user_font_dirs() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !lower.starts_with(&pref_lower)
                || !(lower.ends_with(".ttf") || lower.ends_with(".otf"))
                || lower.contains("italic")
            {
                continue;
            }
            if lower.contains("wght") || lower.contains("variable") {
                variable = Some(path);
                break;
            }
            if lower.contains(weight_tag) {
                weighted = Some(path);
            } else if fallback.is_none() {
                fallback = Some(path);
            }
        }
        if variable.is_some() {
            break;
        }
    }
    variable.or(weighted).or(fallback)
}

fn fc_match_family(family: &str, weight_idx: usize) -> Option<(String, PathBuf)> {
    let query = match weight_idx {
        1 => format!("{family}:weight=medium"),
        2 => format!("{family}:weight=bold"),
        _ => family.to_string(),
    };
    let (matched, path) = resolve_font_spec(&query)?;
    let needle = family.to_ascii_lowercase();
    if matched.to_ascii_lowercase().contains(&needle) && path.is_file() {
        Some((matched, path))
    } else {
        None
    }
}

fn resolve_rubik_path(weight_idx: usize) -> Option<PathBuf> {
    for path in [ARCH_RUBIK_VF_BRACKETS, ARCH_RUBIK_VF] {
        let p = FsPath::new(path);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    let static_candidates = match weight_idx {
        1 => [ARCH_RUBIK_MEDIUM, ARCH_RUBIK_SEMIBOLD, ARCH_RUBIK_REGULAR],
        2 => [ARCH_RUBIK_BOLD, ARCH_RUBIK_SEMIBOLD, ARCH_RUBIK_REGULAR],
        _ => [ARCH_RUBIK_REGULAR, ARCH_RUBIK_MEDIUM, ARCH_RUBIK_BOLD],
    };
    for path in static_candidates {
        let p = FsPath::new(path);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    if let Some(p) = find_font_in_dirs("Rubik", weight_idx) {
        return Some(p);
    }
    fc_match_family("Rubik", weight_idx).map(|(_, p)| p)
}

fn resolve_inter_path(weight_idx: usize) -> Option<PathBuf> {
    for path in [ARCH_INTER_VF, ARCH_INTER_TTF_VF] {
        let p = FsPath::new(path);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    let static_candidates = match weight_idx {
        1 => [
            ARCH_INTER_MEDIUM,
            ARCH_INTER_REGULAR,
            ARCH_INTER_TTF_REGULAR,
            ARCH_INTER_OTF_REGULAR,
        ],
        2 => [
            ARCH_INTER_BOLD,
            ARCH_INTER_REGULAR,
            ARCH_INTER_TTF_REGULAR,
            ARCH_INTER_OTF_REGULAR,
        ],
        _ => [
            ARCH_INTER_REGULAR,
            ARCH_INTER_TTF_REGULAR,
            ARCH_INTER_OTF_REGULAR,
            ARCH_INTER_MEDIUM,
        ],
    };
    for path in static_candidates {
        let p = FsPath::new(path);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    if let Some(p) = find_font_in_dirs("Inter", weight_idx) {
        return Some(p);
    }
    fc_match_family("Inter", weight_idx).map(|(_, p)| p)
}

fn resolve_noto_sans_path(weight_idx: usize) -> Option<PathBuf> {
    let path = [ARCH_NOTO_REGULAR, ARCH_NOTO_MEDIUM, ARCH_NOTO_BOLD][weight_idx];
    let p = FsPath::new(path);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    fc_match_family("Noto Sans", weight_idx).map(|(_, p)| p)
}

fn resolve_named_font_spec(hint: &str, weight_idx: usize) -> Option<(String, PathBuf)> {
    let trimmed = hint.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("Rubik") {
        if let Some(p) = resolve_rubik_path(weight_idx) {
            return Some(("Rubik".to_string(), p));
        }
        if let Some(p) = resolve_inter_path(weight_idx) {
            return Some(("Inter".to_string(), p));
        }
        if let Some(p) = resolve_noto_sans_path(weight_idx) {
            return Some(("Noto Sans".to_string(), p));
        }
    } else if trimmed.eq_ignore_ascii_case("Inter") {
        if let Some(p) = resolve_inter_path(weight_idx) {
            return Some(("Inter".to_string(), p));
        }
        if let Some(p) = resolve_noto_sans_path(weight_idx) {
            return Some(("Noto Sans".to_string(), p));
        }
    } else if trimmed.eq_ignore_ascii_case("Noto Sans") {
        if let Some(p) = resolve_noto_sans_path(weight_idx) {
            return Some(("Noto Sans".to_string(), p));
        }
    } else if trimmed.eq_ignore_ascii_case("CaskaydiaCove Nerd Font")
        || trimmed.eq_ignore_ascii_case("CaskaydiaCove NF")
    {
        let path = [
            ARCH_CASKAYDIA_REGULAR,
            ARCH_CASKAYDIA_SEMIBOLD,
            ARCH_CASKAYDIA_BOLD,
        ][weight_idx];
        let p = FsPath::new(path);
        if p.is_file() {
            return Some(("CaskaydiaCove Nerd Font".to_string(), p.to_path_buf()));
        }
    } else if trimmed.eq_ignore_ascii_case("JetBrainsMono Nerd Font") {
        let path = [
            ARCH_JETBRAINS_REGULAR,
            ARCH_JETBRAINS_MEDIUM,
            ARCH_JETBRAINS_BOLD,
        ][weight_idx];
        let p = FsPath::new(path);
        if p.is_file() {
            return Some(("JetBrainsMono Nerd Font".to_string(), p.to_path_buf()));
        }
    }
    let query = match weight_idx {
        1 => format!("{trimmed}:weight=medium"),
        2 => format!("{trimmed}:weight=bold"),
        _ => trimmed.to_string(),
    };
    resolve_font_spec(&query)
}

fn push_unique_path(paths: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, path: PathBuf) {
    if seen.insert(path.clone()) {
        paths.push(path);
    }
}

fn resolve_family_paths(hint: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for idx in 0..=2 {
        if let Some((_, p)) = resolve_named_font_spec(hint, idx) {
            push_unique_path(&mut paths, &mut seen, p);
        }
    }
    if paths.is_empty() {
        for idx in 0..=2 {
            if let Some(p) = resolve_inter_path(idx).or_else(|| resolve_noto_sans_path(idx)) {
                push_unique_path(&mut paths, &mut seen, p);
            }
        }
    }
    if paths.is_empty() && FsPath::new(ARCH_DEJAVU_REGULAR).is_file() {
        paths.push(PathBuf::from(ARCH_DEJAVU_REGULAR));
    }
    paths
}

fn resolve_mono_fallback_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for pair in [
        (ARCH_CASKAYDIA_REGULAR, ARCH_CASKAYDIA_BOLD),
        (ARCH_JETBRAINS_REGULAR, ARCH_JETBRAINS_BOLD),
        (ARCH_DEJAVU_MONO_REGULAR, ARCH_DEJAVU_MONO_BOLD),
    ] {
        if FsPath::new(pair.0).is_file() {
            paths.push(PathBuf::from(pair.0));
            if FsPath::new(pair.1).is_file() {
                paths.push(PathBuf::from(pair.1));
            }
            return paths;
        }
    }
    if let Some(p) = resolve_font_path("monospace") {
        paths.push(p);
    }
    paths
}

struct RichBaseFonts {
    sans_paths: Vec<PathBuf>,
    clock_paths: Vec<PathBuf>,
    mono_paths: Vec<PathBuf>,
}

fn resolve_rich_base_fonts(font_hint: &str, sans_hint: &str, clock_hint: &str) -> RichBaseFonts {
    let sans_paths = resolve_family_paths(sans_hint);
    let clock_paths = if clock_hint.trim().is_empty()
        || clock_hint.trim().eq_ignore_ascii_case(sans_hint.trim())
    {
        Vec::new()
    } else {
        resolve_family_paths(clock_hint)
    };
    let mono_paths =
        if font_hint.trim().is_empty() || font_hint.trim().eq_ignore_ascii_case(sans_hint.trim()) {
            Vec::new()
        } else {
            resolve_family_paths(font_hint)
        };
    RichBaseFonts {
        sans_paths,
        clock_paths,
        mono_paths,
    }
}

fn load_paths_and_family(db: &mut fontdb::Database, paths: &[PathBuf]) -> Option<String> {
    let existing: HashSet<fontdb::ID> = db.faces().map(|f| f.id).collect();
    for path in paths {
        let _ = db.load_font_file(path);
    }
    db.faces()
        .find(|face| !existing.contains(&face.id))
        .and_then(|face| face.families.first().map(|(name, _)| name.clone()))
}

/// Read-only memory-mapped TTF/OTF font: zero eager outline unpacking and shared
/// clean file-backed pages so Nerd Fonts add <1 MiB PSS at T0.
#[derive(Clone)]
struct MmappedFont {
    mmap: Arc<Mmap>,
    wght: Option<f32>,
}

impl MmappedFont {
    fn open(path: &PathBuf, wght: Option<f32>) -> Option<Self> {
        let file = File::open(path).ok()?;
        // SAFETY: system font files under `/usr/share/fonts` are immutable read-only assets.
        let mmap = unsafe { Mmap::map(&file).ok()? };
        FontRef::try_from_slice(&mmap).ok()?;
        Some(Self {
            mmap: Arc::new(mmap),
            wght,
        })
    }

    fn as_font_ref(&self) -> Option<FontRef<'_>> {
        let mut font = FontRef::try_from_slice(&self.mmap).ok()?;
        if let Some(w) = self.wght {
            let _ = font.set_variation(b"wght", w);
        }
        Some(font)
    }
}

#[derive(Default)]
struct CachedGlyph {
    width: usize,
    height: usize,
    offset_x: f32,
    offset_y: f32,
    alpha: Vec<u8>,
}

const GLYPH_CAP: usize = 1024;
const LAYOUT_CAP: usize = 128;
const MAX_CACHED_TEXT_BYTES: usize = 4096;

#[derive(Clone, Copy, PartialEq)]
struct RichStyle {
    weight: FontWeight,
    align: TextAlign,
    max_lines: u8,
    ellipsize: bool,
    mono: bool,
    clock: bool,
    design: Option<TypeStyle>,
}

impl RichStyle {
    fn legacy(bold: bool, align: TextAlign, max_lines: u8) -> Self {
        Self {
            weight: if bold {
                FontWeight::Bold
            } else {
                FontWeight::Regular
            },
            align,
            max_lines,
            ellipsize: false,
            mono: false,
            clock: false,
            design: None,
        }
    }
}

struct CachedLayout {
    text: String,
    style: RichStyle,
    metrics: [f32; 3],
    buffer: CosmicBuffer,
}

struct RichTextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    layouts: VecDeque<CachedLayout>,
    clock_family: Option<String>,
    tabular_widths: HashMap<(u16, u32, bool), Option<f32>>,
    extended_latin_checked: bool,
    mono_checked: bool,
    cjk_checked: bool,
    emoji_checked: bool,
    rtl_checked: bool,
}

impl RichTextEngine {
    fn from_base(base: &RichBaseFonts) -> Self {
        let mut db = fontdb::Database::new();
        let sans_family = load_paths_and_family(&mut db, &base.sans_paths);
        if let Some(ref fam) = sans_family {
            db.set_sans_serif_family(fam);
        }
        let clock_family = if base.clock_paths.is_empty() {
            None
        } else {
            load_paths_and_family(&mut db, &base.clock_paths)
        };
        let mono_checked = if base.mono_paths.is_empty() {
            false
        } else {
            if let Some(fam) = load_paths_and_family(&mut db, &base.mono_paths) {
                db.set_monospace_family(fam);
            }
            true
        };

        Self {
            font_system: FontSystem::new_with_locale_and_db("en-US".to_string(), db),
            swash_cache: SwashCache::new(),
            layouts: VecDeque::new(),
            clock_family,
            tabular_widths: HashMap::new(),
            extended_latin_checked: false,
            mono_checked,
            cjk_checked: false,
            emoji_checked: false,
            rtl_checked: false,
        }
    }

    fn ensure_scripts(&mut self, text: &str) {
        let before = (
            self.extended_latin_checked,
            self.cjk_checked,
            self.emoji_checked,
            self.rtl_checked,
        );
        self.ensure_extended_latin(text);
        self.ensure_cjk(text);
        self.ensure_emoji(text);
        self.ensure_rtl(text);
        if before
            != (
                self.extended_latin_checked,
                self.cjk_checked,
                self.emoji_checked,
                self.rtl_checked,
            )
        {
            self.layouts.clear();
            self.tabular_widths.clear();
        }
    }

    fn ensure_extended_latin(&mut self, text: &str) {
        if self.extended_latin_checked || text.is_ascii() {
            return;
        }
        self.extended_latin_checked = true;
        let db = self.font_system.db_mut();
        let mut loaded = false;
        for idx in [0, 2] {
            if let Some(path) = resolve_inter_path(idx).or_else(|| resolve_noto_sans_path(idx)) {
                if db.load_font_file(path).is_ok() {
                    loaded = true;
                }
            }
        }
        if !loaded && FsPath::new(ARCH_DEJAVU_REGULAR).is_file() {
            let _ = db.load_font_file(ARCH_DEJAVU_REGULAR);
        }
    }

    fn ensure_mono(&mut self) {
        if self.mono_checked {
            return;
        }
        self.mono_checked = true;
        let paths = resolve_mono_fallback_paths();
        if let Some(fam) = load_paths_and_family(self.font_system.db_mut(), &paths) {
            self.font_system.db_mut().set_monospace_family(fam);
            self.layouts.clear();
        }
    }

    fn ensure_cjk(&mut self, text: &str) {
        if self.cjk_checked || !contains_cjk(text) {
            return;
        }
        self.cjk_checked = true;
        if let Some(path) = resolve_static_or_fc(ARCH_CJK_FONT, "Noto Sans CJK SC:charset=4e00") {
            let _ = self.font_system.db_mut().load_font_file(path);
        }
    }

    fn ensure_emoji(&mut self, text: &str) {
        if self.emoji_checked || !contains_emoji(text) {
            return;
        }
        self.emoji_checked = true;
        if let Some(path) = resolve_static_or_fc(ARCH_EMOJI_FONT, "Noto Color Emoji") {
            let _ = self.font_system.db_mut().load_font_file(path);
        }
    }

    fn ensure_rtl(&mut self, text: &str) {
        if self.rtl_checked || !contains_rtl(text) {
            return;
        }
        self.rtl_checked = true;
        let db = self.font_system.db_mut();
        if let Some(path) = resolve_static_or_fc(ARCH_ARABIC_FONT, "Noto Sans Arabic") {
            let _ = db.load_font_file(path);
        }
        if let Some(path) = resolve_static_or_fc(ARCH_HEBREW_FONT, "Noto Sans Hebrew") {
            let _ = db.load_font_file(path);
        }
    }

    fn tabular_digit_cell(
        &mut self,
        weight: Weight,
        px_size: f32,
        line_height: f32,
        clock: bool,
    ) -> Option<f32> {
        let key = (weight.0, px_size.to_bits(), clock);
        if let Some(&cached) = self.tabular_widths.get(&key) {
            return cached;
        }
        if self.tabular_widths.len() >= 64 {
            self.tabular_widths.clear();
        }
        let family = if clock {
            self.clock_family
                .as_deref()
                .map_or(Family::SansSerif, Family::Name)
        } else {
            Family::SansSerif
        };
        let mut features = cosmic_text::FontFeatures::new();
        features.enable(cosmic_text::FeatureTag::new(b"tnum"));
        let attrs = Attrs::new()
            .family(family)
            .weight(weight)
            .font_features(features);
        let mut buf = CosmicBuffer::new(&mut self.font_system, Metrics::new(px_size, line_height));
        buf.set_wrap(Wrap::None);
        buf.set_text("0123456789", &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.font_system, false);
        let mut min_w = f32::INFINITY;
        let mut max_w = 0.0f32;
        if let Some(run) = buf.layout_runs().next() {
            for g in run.glyphs.iter() {
                min_w = min_w.min(g.w);
                max_w = max_w.max(g.w);
            }
        }
        let result = (max_w > 0.0 && (max_w - min_w) > 0.05).then_some(max_w);
        self.tabular_widths.insert(key, result);
        result
    }

    fn measure_tabular_width(&mut self, text: &str, px_size: f32, bold: bool) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        self.ensure_scripts(text);
        let px_size = ((px_size * 4.0).round() * 0.25).max(1.0);
        let line_height = (px_size * 1.32).max(px_size + 2.0);
        let weight = if bold { Weight::BOLD } else { Weight::NORMAL };
        let cell = self.tabular_digit_cell(weight, px_size, line_height, false);
        let mut features = cosmic_text::FontFeatures::new();
        features.enable(cosmic_text::FeatureTag::new(b"tnum"));
        let attrs = Attrs::new()
            .family(Family::SansSerif)
            .weight(weight)
            .font_features(features);
        let mut buf = CosmicBuffer::new(&mut self.font_system, Metrics::new(px_size, line_height));
        buf.set_wrap(Wrap::None);
        buf.set_text(text, &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.font_system, false);
        let Some(run) = buf.layout_runs().next() else {
            return 0.0;
        };
        if let Some(cell_w) = cell {
            run.glyphs
                .iter()
                .map(|g| {
                    if is_ascii_digit_slice(run.text, g.start, g.end) {
                        cell_w
                    } else {
                        g.w
                    }
                })
                .sum()
        } else {
            run.line_w
        }
    }

    fn run_cap_height(&mut self, run: &cosmic_text::LayoutRun<'_>, px_size: f32) -> f32 {
        let sample = run
            .glyphs
            .iter()
            .find(|g| {
                run.text
                    .get(g.start..g.end)
                    .is_some_and(|s| !s.trim().is_empty())
            })
            .or_else(|| run.glyphs.first());
        let Some(glyph) = sample else {
            return px_size * 0.70;
        };
        self.font_system
            .get_font(glyph.font_id, glyph.font_weight)
            .map(|font| {
                let m = font.metrics();
                let upem = f32::from(m.units_per_em).max(1.0);
                let cap = m.cap_height.filter(|&c| c > 0.0).unwrap_or(m.ascent * 0.72);
                cap / upem * glyph.font_size
            })
            .unwrap_or(px_size * 0.70)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        rect: Rect,
        text: &str,
        color: Color,
        px_size: f32,
        style: RichStyle,
        scale: RasterScale,
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || text.is_empty() {
            return;
        }
        let rx = rect.x * scale.x;
        let ry = rect.y * scale.y;
        let rw = (rect.w * scale.x).max(1.0);
        let rh = (rect.h * scale.y).max(1.0);
        let quantize = |v: f32| (v * 4.0).round() * 0.25;
        let [width, height, px_size] = [rw, rh, px_size].map(quantize);
        let metrics = [width, height, px_size];
        let limit = if style.max_lines == 0 {
            usize::MAX
        } else {
            usize::from(style.max_lines)
        };
        let line_height = style
            .design
            .map_or((px_size * 1.32).max(px_size + 2.0), |design| {
                let scaled = design.line_height.0 * (px_size / design.size_px.0.max(1.0));
                if limit == 1 {
                    scaled.max(px_size).min(rh.max(px_size))
                } else {
                    scaled.max(px_size * 1.15)
                }
            });
        if style.mono {
            self.ensure_mono();
        }
        self.ensure_scripts(text);
        let tabular_cell = style.design.filter(|d| d.tabular_nums).and_then(|d| {
            self.tabular_digit_cell(Weight(d.weight), px_size, line_height, style.clock)
        });
        let layout = self
            .layouts
            .iter()
            .position(|entry| {
                entry.style == style && entry.metrics == metrics && entry.text == text
            })
            .and_then(|idx| self.layouts.remove(idx))
            .unwrap_or_else(|| {
                let mut buffer =
                    CosmicBuffer::new(&mut self.font_system, Metrics::new(px_size, line_height));
                buffer.set_wrap(Wrap::WordOrGlyph);
                buffer.set_size(Some(width), Some(height.max(line_height)));
                if style.ellipsize {
                    let lines = ((height + 0.5) / line_height).floor().max(1.0) as usize;
                    buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(
                        lines.min(limit),
                    )));
                }
                let family = if style.mono {
                    Family::Monospace
                } else if style.clock {
                    self.clock_family
                        .as_deref()
                        .map_or(Family::SansSerif, Family::Name)
                } else {
                    Family::SansSerif
                };
                let weight = match style.weight {
                    FontWeight::Regular => Weight::NORMAL,
                    FontWeight::Medium => Weight::MEDIUM,
                    FontWeight::Bold => Weight::BOLD,
                };
                let attrs = design_attrs(
                    Attrs::new().family(family).weight(weight),
                    style.design,
                    px_size,
                );
                let align = match style.align {
                    TextAlign::Left => CosmicAlign::Left,
                    TextAlign::Center => CosmicAlign::Center,
                    TextAlign::Right => CosmicAlign::Right,
                };
                buffer.set_text(text, &attrs, Shaping::Advanced, Some(align));
                buffer.shape_until_scroll(&mut self.font_system, false);
                CachedLayout {
                    text: text.into(),
                    style,
                    metrics,
                    buffer,
                }
            });

        let pm_w = pixmap.width() as i32;
        let pm_h = pixmap.height() as i32;
        let clip_x0 = rx.floor() as i32;
        let clip_y0 = ry.floor() as i32;
        let clip_x1 = (rx + rw).ceil() as i32;
        let clip_y1 = (ry + rh).ceil() as i32;
        let luma = color_luma(color);
        let data = pixmap.data_mut();

        let y_off = if limit == 1 {
            ((rh - line_height) * 0.5).max(0.0)
        } else {
            0.0
        };

        for (line_idx, run) in layout.buffer.layout_runs().enumerate() {
            if line_idx >= limit {
                break;
            }
            let baseline_y = if limit == 1 && style.design.is_some() {
                let cap_h = self.run_cap_height(&run, px_size);
                (ry + (rh + cap_h) * 0.5).round()
            } else {
                (ry + y_off + run.line_y).round()
            };
            let total_delta = tabular_cell.map_or(0.0, |cell_w| {
                run.glyphs
                    .iter()
                    .filter(|g| is_ascii_digit_slice(run.text, g.start, g.end))
                    .map(|g| cell_w - g.w)
                    .sum::<f32>()
            });
            let mut accum_x = match style.align {
                TextAlign::Left => 0.0,
                TextAlign::Center => -total_delta * 0.5,
                TextAlign::Right => -total_delta,
            };
            for glyph in run.glyphs.iter() {
                let glyph_shift = if let Some(cell_w) =
                    tabular_cell.filter(|_| is_ascii_digit_slice(run.text, glyph.start, glyph.end))
                {
                    let delta = cell_w - glyph.w;
                    let shift = accum_x + delta * 0.5;
                    accum_x += delta;
                    shift
                } else {
                    accum_x
                };
                let physical = glyph.physical((rx + glyph_shift, baseline_y), 1.0);
                let Some(image) = self.glyph_image(physical.cache_key) else {
                    continue;
                };

                let gw = image.placement.width as usize;
                let gh = image.placement.height as usize;
                if gw == 0 || gh == 0 {
                    continue;
                }
                let gx = physical.x + image.placement.left;
                let gy = physical.y - image.placement.top;

                match image.content {
                    SwashContent::Mask => {
                        for row in 0..gh {
                            let py = gy + row as i32;
                            if py < 0 || py >= pm_h || py < clip_y0 || py >= clip_y1 {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col as i32;
                                if px < 0 || px >= pm_w || px < clip_x0 || px >= clip_x1 {
                                    continue;
                                }
                                let cov = image.data[row * gw + col];
                                if cov == 0 {
                                    continue;
                                }
                                let adj = glyph_gamma_coverage(luma, cov);
                                blend_pixel_premul(data, (py * pm_w + px) as usize * 4, color, adj);
                            }
                        }
                    }
                    SwashContent::Color => {
                        for row in 0..gh {
                            let py = gy + row as i32;
                            if py < 0 || py >= pm_h || py < clip_y0 || py >= clip_y1 {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col as i32;
                                if px < 0 || px >= pm_w || px < clip_x0 || px >= clip_x1 {
                                    continue;
                                }
                                let src_idx = (row * gw + col) * 4;
                                if src_idx + 3 >= image.data.len() {
                                    continue;
                                }
                                let src = Color::rgba(
                                    image.data[src_idx],
                                    image.data[src_idx + 1],
                                    image.data[src_idx + 2],
                                    image.data[src_idx + 3],
                                );
                                if src.a == 0 {
                                    continue;
                                }
                                blend_pixel_premul(
                                    data,
                                    (py * pm_w + px) as usize * 4,
                                    src,
                                    color.a,
                                );
                            }
                        }
                    }
                    SwashContent::SubpixelMask => {
                        for row in 0..gh {
                            let py = gy + row as i32;
                            if py < 0 || py >= pm_h || py < clip_y0 || py >= clip_y1 {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col as i32;
                                if px < 0 || px >= pm_w || px < clip_x0 || px >= clip_x1 {
                                    continue;
                                }
                                let s = (row * gw + col) * 3;
                                if s + 2 >= image.data.len() {
                                    continue;
                                }
                                let cov = ((u16::from(image.data[s])
                                    + u16::from(image.data[s + 1])
                                    + u16::from(image.data[s + 2]))
                                    / 3) as u8;
                                if cov == 0 {
                                    continue;
                                }
                                let adj = glyph_gamma_coverage(luma, cov);
                                blend_pixel_premul(data, (py * pm_w + px) as usize * 4, color, adj);
                            }
                        }
                    }
                }
            }
        }
        if text.len() <= MAX_CACHED_TEXT_BYTES {
            if self.layouts.len() == LAYOUT_CAP {
                self.layouts.pop_front();
            }
            self.layouts.push_back(layout);
        }
    }

    fn glyph_image(&mut self, key: cosmic_text::CacheKey) -> Option<&cosmic_text::SwashImage> {
        if self.swash_cache.image_cache.len() >= GLYPH_CAP
            && !self.swash_cache.image_cache.contains_key(&key)
        {
            self.swash_cache.image_cache.clear();
        }
        self.swash_cache
            .get_image(&mut self.font_system, key)
            .as_ref()
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_input(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        rect: Rect,
        text: &str,
        preedit: &str,
        cursor_byte: usize,
        selection: Option<(usize, usize)>,
        placeholder: &str,
        password_mode: bool,
        color: Color,
        preedit_color: Color,
        selection_color: Color,
        placeholder_color: Color,
        px_size: f32,
        scale: RasterScale,
        design: Option<(TypeStyle, bool)>,
    ) -> Rect {
        let rx = rect.x * scale.x;
        let ry = rect.y * scale.y;
        let rw = (rect.w * scale.x).max(1.0);
        let rh = (rect.h * scale.y).max(1.0);

        let style = design.map(|(style, _)| style);
        let show_caret = design.is_none_or(|(_, focus)| focus);
        let line_height = style.map_or((px_size * 1.32).max(px_size + 2.0), |style| {
            style.line_height.0.min(rh).max(1.0)
        });

        let y_off = ((rh - line_height) * 0.5).max(0.0);
        let caret_h = line_height.min((rh - 4.0 * scale.y).max(6.0));
        let caret_y = ry + ((rh - caret_h) * 0.5).max(2.0 * scale.y);

        if text.is_empty() && preedit.is_empty() {
            if !placeholder.is_empty() {
                self.draw(
                    pixmap,
                    rect,
                    placeholder,
                    placeholder_color,
                    px_size,
                    RichStyle {
                        design: style,
                        ..RichStyle::legacy(false, TextAlign::Left, 1)
                    },
                    scale,
                );
            }
            if let Some(caret) = SkiaRect::from_xywh(rx, caret_y, (2.0 * scale.x).max(1.0), caret_h)
                .filter(|_| show_caret)
            {
                let mut paint = Paint::default();
                paint.set_color(to_skia_color(color));
                pixmap.fill_rect(caret, &paint, Transform::identity(), None);
            }
            return caret_rect(rx, caret_y, caret_h, scale);
        }

        let safe_cursor = clamp_char_boundary(text, cursor_byte.min(text.len()));
        let mut display = String::new();
        let mut sel_disp: Option<(usize, usize)> = None;
        let (sel_start_orig, sel_end_orig) = selection
            .map(|(a, b)| {
                let s = clamp_char_boundary(text, a.min(text.len()));
                let e = clamp_char_boundary(text, b.min(text.len()));
                if s <= e {
                    (s, e)
                } else {
                    (e, s)
                }
            })
            .unwrap_or((safe_cursor, safe_cursor));

        let pre_start_disp;
        let pre_end_disp;
        if password_mode {
            let mut d_sel_s = 0usize;
            let mut d_sel_e = 0usize;
            for (idx, _) in text[..safe_cursor].char_indices() {
                if idx == sel_start_orig {
                    d_sel_s = display.len();
                }
                if idx == sel_end_orig {
                    d_sel_e = display.len();
                }
                display.push('*');
            }
            if sel_start_orig == safe_cursor {
                d_sel_s = display.len();
            }
            if sel_end_orig == safe_cursor {
                d_sel_e = display.len();
            }
            pre_start_disp = display.len();
            for _ in preedit.chars() {
                display.push('*');
            }
            pre_end_disp = display.len();
            for (rel_idx, _) in text[safe_cursor..].char_indices() {
                let orig = safe_cursor + rel_idx;
                if orig == sel_start_orig {
                    d_sel_s = display.len();
                }
                if orig == sel_end_orig {
                    d_sel_e = display.len();
                }
                display.push('*');
            }
            if sel_start_orig >= safe_cursor && sel_start_orig == text.len() {
                d_sel_s = display.len();
            }
            if sel_end_orig >= safe_cursor && sel_end_orig == text.len() {
                d_sel_e = display.len();
            }
            if selection.is_some() && d_sel_s < d_sel_e {
                sel_disp = Some((d_sel_s, d_sel_e));
            }
        } else {
            display.push_str(&text[..safe_cursor]);
            pre_start_disp = display.len();
            display.push_str(preedit);
            pre_end_disp = display.len();
            display.push_str(&text[safe_cursor..]);
            if selection.is_some() && sel_start_orig < sel_end_orig {
                let pre_len = preedit.len();
                let map_orig = |pos: usize| {
                    if pos <= safe_cursor {
                        pos
                    } else {
                        pos + pre_len
                    }
                };
                sel_disp = Some((map_orig(sel_start_orig), map_orig(sel_end_orig)));
            }
        }

        self.ensure_scripts(&display);
        let mut buffer =
            CosmicBuffer::new(&mut self.font_system, Metrics::new(px_size, line_height));
        buffer.set_wrap(Wrap::None);
        buffer.set_size(design.is_none().then_some(rw * 4.0), Some(rh));

        let attrs = design_attrs(Attrs::new().family(Family::SansSerif), style, px_size);
        buffer.set_text(&display, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let visual_caret = design.and_then(|_| {
            buffer
                .layout_runs()
                .next()?
                .cursor_position(&cosmic_text::Cursor::new(0, pre_end_disp))
        });
        let text_x = rx - visual_caret.map_or(0.0, |x| (x - rw + 2.0 * scale.x).max(0.0));

        let pm_w = pixmap.width() as i32;
        let pm_h = pixmap.height() as i32;
        let clip_x0 = rx.floor() as i32;
        let clip_y0 = ry.floor() as i32;
        let clip_x1 = (rx + rw).ceil() as i32;
        let clip_y1 = (ry + rh).ceil() as i32;

        // First pass: selection highlights & preedit underlines + compute visual caret X.
        let mut caret_x = visual_caret.map_or(rx, |x| text_x + x);
        if let Some(run) = buffer.layout_runs().next() {
            let baseline_y = ry + y_off + run.line_y;
            let caret_target = pre_end_disp;
            for glyph in run.glyphs.iter() {
                let gx = text_x + glyph.x;
                let gw = glyph.w.max(1.0);
                if let Some((ss, se)) = sel_disp {
                    if glyph.start < se && glyph.end > ss {
                        let clamped_x = gx.max(rx);
                        let max_w = ((rx + rw) - clamped_x).max(0.0);
                        if max_w > 0.0 {
                            if let Some(sr) = SkiaRect::from_xywh(
                                clamped_x,
                                ry + y_off,
                                gw.min(max_w),
                                line_height.min(rh),
                            ) {
                                let mut paint = Paint::default();
                                paint.set_color(to_skia_color(selection_color));
                                pixmap.fill_rect(sr, &paint, Transform::identity(), None);
                            }
                        }
                    }
                }
                if !preedit.is_empty() && glyph.start >= pre_start_disp && glyph.end <= pre_end_disp
                {
                    let clamped_x = gx.max(rx);
                    let max_w = ((rx + rw) - clamped_x).max(0.0);
                    if max_w > 0.0 {
                        if let Some(ur) = SkiaRect::from_xywh(
                            clamped_x,
                            (baseline_y + 2.0 * scale.y).min(ry + rh - 2.0),
                            gw.min(max_w),
                            (1.5 * scale.y).max(1.0),
                        ) {
                            let mut paint = Paint::default();
                            paint.set_color(to_skia_color(preedit_color));
                            pixmap.fill_rect(ur, &paint, Transform::identity(), None);
                        }
                    }
                }
                if visual_caret.is_none() && glyph.end <= caret_target {
                    caret_x = (gx + gw).min(rx + rw - 2.0 * scale.x);
                }
            }
        }

        let data = pixmap.data_mut();
        if let Some(run) = buffer.layout_runs().next() {
            let baseline_y = if style.is_some() {
                let cap_h = self.run_cap_height(&run, px_size);
                (ry + (rh + cap_h) * 0.5).round()
            } else {
                (ry + y_off + run.line_y).round()
            };
            for glyph in run.glyphs.iter() {
                let is_preedit = !preedit.is_empty()
                    && glyph.start >= pre_start_disp
                    && glyph.end <= pre_end_disp;
                let glyph_color = if is_preedit { preedit_color } else { color };
                let glyph_luma = color_luma(glyph_color);
                let physical = glyph.physical((text_x, baseline_y), 1.0);
                let Some(image) = self.glyph_image(physical.cache_key) else {
                    continue;
                };
                let gw = image.placement.width as usize;
                let gh = image.placement.height as usize;
                if gw == 0 || gh == 0 {
                    continue;
                }
                let gx = physical.x + image.placement.left;
                let gy = physical.y - image.placement.top;

                match image.content {
                    SwashContent::Mask => {
                        for row in 0..gh {
                            let py = gy + row as i32;
                            if py < 0 || py >= pm_h || py < clip_y0 || py >= clip_y1 {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col as i32;
                                if px < 0 || px >= pm_w || px < clip_x0 || px >= clip_x1 {
                                    continue;
                                }
                                let cov = image.data[row * gw + col];
                                if cov > 0 {
                                    let adj = glyph_gamma_coverage(glyph_luma, cov);
                                    blend_pixel_premul(
                                        data,
                                        (py * pm_w + px) as usize * 4,
                                        glyph_color,
                                        adj,
                                    );
                                }
                            }
                        }
                    }
                    SwashContent::Color => {
                        for row in 0..gh {
                            let py = gy + row as i32;
                            if py < 0 || py >= pm_h || py < clip_y0 || py >= clip_y1 {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col as i32;
                                if px < 0 || px >= pm_w || px < clip_x0 || px >= clip_x1 {
                                    continue;
                                }
                                let sidx = (row * gw + col) * 4;
                                if sidx + 3 >= image.data.len() {
                                    continue;
                                }
                                let src = Color::rgba(
                                    image.data[sidx],
                                    image.data[sidx + 1],
                                    image.data[sidx + 2],
                                    image.data[sidx + 3],
                                );
                                if src.a > 0 {
                                    blend_pixel_premul(
                                        data,
                                        (py * pm_w + px) as usize * 4,
                                        src,
                                        glyph_color.a,
                                    );
                                }
                            }
                        }
                    }
                    SwashContent::SubpixelMask => {
                        for row in 0..gh {
                            let py = gy + row as i32;
                            if py < 0 || py >= pm_h || py < clip_y0 || py >= clip_y1 {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col as i32;
                                if px < 0 || px >= pm_w || px < clip_x0 || px >= clip_x1 {
                                    continue;
                                }
                                let sidx = (row * gw + col) * 3;
                                if sidx + 2 >= image.data.len() {
                                    continue;
                                }
                                let cov = ((u16::from(image.data[sidx])
                                    + u16::from(image.data[sidx + 1])
                                    + u16::from(image.data[sidx + 2]))
                                    / 3) as u8;
                                if cov > 0 {
                                    let adj = glyph_gamma_coverage(glyph_luma, cov);
                                    blend_pixel_premul(
                                        data,
                                        (py * pm_w + px) as usize * 4,
                                        glyph_color,
                                        adj,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // Third pass: draw vertical caret bar.
        let caret_x = caret_x.clamp(rx, (rx + rw - 2.0).max(rx));
        if let Some(caret) =
            SkiaRect::from_xywh(caret_x, caret_y, (2.0 * scale.x).max(1.0), caret_h)
                .filter(|_| show_caret)
        {
            let mut paint = Paint::default();
            paint.set_color(to_skia_color(color));
            pixmap.fill_rect(caret, &paint, Transform::identity(), None);
        }
        caret_rect(caret_x, caret_y, caret_h, scale)
    }
}

fn caret_rect(x: f32, y: f32, height: f32, scale: RasterScale) -> Rect {
    Rect::new(x / scale.x, y / scale.y, 2.0, height / scale.y)
}

fn design_attrs(mut attrs: Attrs<'_>, design: Option<TypeStyle>, px_size: f32) -> Attrs<'_> {
    if let Some(style) = design {
        attrs = attrs
            .weight(Weight(style.weight))
            .letter_spacing(style.letter_spacing.0 / px_size);
        if style.tabular_nums {
            let mut features = cosmic_text::FontFeatures::new();
            features.enable(cosmic_text::FeatureTag::new(b"tnum"));
            attrs = attrs.font_features(features);
        }
    }
    attrs
}

fn clamp_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

type DecodedBitmap = (u32, u32, Arc<[u8]>);

struct CachedThemeIcon {
    bitmap: Option<DecodedBitmap>,
    last_use: u64,
}

const THEME_ICON_CACHE_CAP: usize = 48;

pub struct Renderer {
    font_hint: String,
    sans_hint: String,
    clock_hint: String,
    regular_font: Option<MmappedFont>,
    medium_mono_font: Option<Option<MmappedFont>>,
    bold_font: Option<MmappedFont>,
    glyph_cache: HashMap<(FastFace, GlyphId, u16, u16), CachedGlyph>,
    sans: Option<[Option<MmappedFont>; 3]>,
    clock: Option<[Option<MmappedFont>; 3]>,
    scratch_pixmaps: Vec<Pixmap>,
    scratch_masks: Vec<Mask>,
    theme_icon_cache: HashMap<(String, u32), CachedThemeIcon>,
    theme_icon_use_seq: u64,
    rich_base_fonts: Option<RichBaseFonts>,
    rich_text: Option<RichTextEngine>,
    font_scale: f32,
    high_contrast: bool,
    design_caret: Option<Rect>,
}

impl Renderer {
    pub fn new(font_hint: &str) -> Self {
        Self::with_fonts(font_hint, DEFAULT_UI_FONT, DEFAULT_UI_FONT)
    }

    pub fn with_fonts(font_hint: &str, sans_hint: &str, clock_hint: &str) -> Self {
        let regular_font = load_system_font(font_hint, false);
        let bold_font = load_system_font(font_hint, true);
        Self {
            font_hint: font_hint.to_string(),
            sans_hint: sans_hint.to_string(),
            clock_hint: clock_hint.to_string(),
            regular_font,
            medium_mono_font: None,
            bold_font,
            glyph_cache: HashMap::new(),
            sans: None,
            clock: None,
            scratch_pixmaps: Vec::new(),
            scratch_masks: Vec::new(),
            theme_icon_cache: HashMap::new(),
            theme_icon_use_seq: 0,
            rich_base_fonts: None,
            rich_text: None,
            font_scale: 1.0,
            high_contrast: false,
            design_caret: None,
        }
    }

    pub(crate) fn take_design_caret(&mut self) -> Option<Rect> {
        self.design_caret.take()
    }

    fn rich_text_engine(&mut self) -> &mut RichTextEngine {
        let hint = &self.font_hint;
        let sans_hint = &self.sans_hint;
        let clock_hint = &self.clock_hint;
        let base = self
            .rich_base_fonts
            .get_or_insert_with(|| resolve_rich_base_fonts(hint, sans_hint, clock_hint));
        self.rich_text
            .get_or_insert_with(|| RichTextEngine::from_base(base))
    }

    pub fn set_accessibility(&mut self, font_scale: f32, high_contrast: bool) -> bool {
        let font_scale = font_scale.clamp(0.75, 2.0);
        let changed = self.font_scale != font_scale || self.high_contrast != high_contrast;
        self.font_scale = font_scale;
        self.high_contrast = high_contrast;
        changed
    }

    pub fn has_rich_text_engine(&self) -> bool {
        self.rich_text.is_some()
    }

    pub fn theme_icon_cache_len(&self) -> usize {
        self.theme_icon_cache.len()
    }

    pub(crate) fn for_settings(&self) -> Self {
        let mut renderer = Self::with_fonts(&self.font_hint, &self.sans_hint, &self.clock_hint);
        renderer.set_accessibility(self.font_scale, self.high_contrast);
        renderer
    }

    /// Release raster/shaping scratch and any theme icons not referenced by active surfaces.
    pub fn trim_caches(&mut self, drop_rich_text: bool, active_theme_icons: &HashSet<String>) {
        let mask_bytes = self
            .glyph_cache
            .values()
            .map(|g| g.alpha.capacity())
            .sum::<usize>();
        if self.glyph_cache.len() > 64 || mask_bytes > 64 * 1024 {
            self.glyph_cache = HashMap::new();
        }
        if active_theme_icons.is_empty() {
            self.theme_icon_cache = HashMap::new();
            self.theme_icon_use_seq = 0;
        } else {
            self.theme_icon_cache
                .retain(|(name, _), _| active_theme_icons.contains(name));
        }
        self.scratch_pixmaps = Vec::new();
        self.scratch_masks = Vec::new();
        if drop_rich_text {
            self.rich_text = None;
        } else if let Some(ref mut rt) = self.rich_text {
            rt.swash_cache = SwashCache::new();
            rt.layouts = VecDeque::new();
            rt.tabular_widths = HashMap::new();
        }
    }

    pub fn reload_fonts_if_needed(
        &mut self,
        font_hint: &str,
        sans_hint: &str,
        clock_hint: &str,
    ) -> bool {
        if self.font_hint == font_hint
            && self.sans_hint == sans_hint
            && self.clock_hint == clock_hint
        {
            return false;
        }
        if self.font_hint != font_hint {
            self.font_hint = font_hint.to_string();
            self.regular_font = load_system_font(font_hint, false);
            self.medium_mono_font = None;
            self.bold_font = load_system_font(font_hint, true);
        }
        if self.sans_hint != sans_hint {
            self.sans_hint = sans_hint.to_string();
            self.sans = None;
        }
        if self.clock_hint != clock_hint {
            self.clock_hint = clock_hint.to_string();
            self.clock = None;
        }
        self.glyph_cache.clear();
        self.rich_base_fonts = None;
        self.rich_text = None;
        true
    }

    pub fn render_spec(
        &mut self,
        spec: &SurfaceSpec,
        logical_w: u32,
        logical_h: u32,
        scale: i32,
        out_argb8888: &mut [u8],
    ) {
        let scale = scale.max(1) as u32;
        self.render_spec_scaled(
            spec,
            (
                logical_w.saturating_mul(scale),
                logical_h.saturating_mul(scale),
            ),
            scale as f32,
            out_argb8888,
        );
    }

    pub fn render_spec_scaled(
        &mut self,
        spec: &SurfaceSpec,
        pixels: (u32, u32),
        s: f32,
        out_argb8888: &mut [u8],
    ) {
        self.render_layer(
            spec,
            pixels,
            RasterScale::uniform(s),
            out_argb8888,
            None,
            None,
        );
    }

    pub fn render_spec_layout(
        &mut self,
        spec: &SurfaceSpec,
        layout: BufferLayout,
        out_argb8888: &mut [u8],
    ) {
        self.render_layer_layout(spec, layout, out_argb8888, None, None);
    }

    pub(crate) fn render_layer_layout(
        &mut self,
        spec: &SurfaceSpec,
        layout: BufferLayout,
        out_argb8888: &mut [u8],
        motion: Option<crate::OverlayFrame>,
        hover: Option<PaintCmd>,
    ) {
        self.render_layer(
            spec,
            layout.pixels,
            layout.scale,
            out_argb8888,
            motion,
            hover,
        );
    }

    fn render_layer(
        &mut self,
        spec: &SurfaceSpec,
        (px_w, px_h): (u32, u32),
        s: RasterScale,
        out_argb8888: &mut [u8],
        motion: Option<crate::OverlayFrame>,
        hover: Option<PaintCmd>,
    ) {
        self.design_caret = None;
        // At rest paint directly into the caller's SHM slot.
        let len = u64::from(px_w) * u64::from(px_h);
        let pixels = usize::try_from(len).ok().and_then(|n| n.checked_mul(4));
        let Some(mut pixmap) = pixels
            .and_then(|n| out_argb8888.get_mut(..n))
            .and_then(|dst| PixmapMut::from_bytes(dst, px_w, px_h))
        else {
            out_argb8888.fill(0);
            return;
        };

        if let Some(motion) = motion {
            pixmap.data_mut().fill(0);
            if motion.opacity > 0.0 {
                if let Some(mut scratch) = self.take_pixmap(px_w, px_h) {
                    let mut local = scratch.as_mut();
                    self.paint_spec(&mut local, spec, s);
                    if let Some(hover) = hover {
                        self.render_commands(&mut local, &[hover], s);
                    }
                    let paint = PixmapPaint {
                        opacity: motion.opacity,
                        quality: FilterQuality::Bilinear,
                        ..PixmapPaint::default()
                    };
                    let inset = (1.0 - motion.scale) * 0.5;
                    let transform = Transform::from_scale(motion.scale, motion.scale)
                        .post_translate(
                            inset * px_w as f32,
                            inset * px_h as f32 + motion.shift_y * s.y,
                        );
                    pixmap.draw_pixmap(0, 0, scratch.as_ref(), &paint, transform, None);
                    self.recycle_pixmap(scratch);
                }
            }
        } else {
            self.paint_spec(&mut pixmap, spec, s);
            if let Some(hover) = hover {
                self.render_commands(&mut pixmap, &[hover], s);
            }
        }
        for px in pixmap.data_mut().as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }

    fn paint_spec(&mut self, pixmap: &mut PixmapMut<'_>, spec: &SurfaceSpec, s: RasterScale) {
        let w = pixmap.width() as f32;
        let h = pixmap.height() as f32;
        let radius = (spec.corner_radius * s.nominal).clamp(0.0, w.min(h) * 0.5);
        if spec.background.a == 0 {
            pixmap.data_mut().fill(0);
        } else if radius <= 0.01 {
            pixmap.fill(to_skia_color(spec.background));
        } else {
            pixmap.data_mut().fill(0);
            if let Some(bg_path) = rounded_rect_path(0.0, 0.0, w, h, radius) {
                let mut paint = solid_paint(spec.background, true);
                // The destination is already clear, so the interior needs no blend.
                paint.blend_mode = BlendMode::Source;
                pixmap.fill_path(
                    &bg_path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }

        // Border frame (inset by half stroke width so edges stay crisp and unclipped)
        let legacy_high_contrast = self.high_contrast
            && spec.background.a > 0
            && (spec.border_width > 0.0
                || !spec
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, PaintCmd::Design(_))));
        let eff_border_w = if legacy_high_contrast {
            spec.border_width.max(2.0)
        } else {
            spec.border_width
        };
        let eff_border_color = if legacy_high_contrast {
            Color::rgba(
                spec.border_color.r.max(0xb0),
                spec.border_color.g.max(0xb0),
                spec.border_color.b.max(0xb0),
                255,
            )
        } else {
            spec.border_color
        };
        if eff_border_w > 0.0 && eff_border_color.a > 0 {
            let bw = eff_border_w * s.nominal;
            let inset = bw * 0.5;
            if w > bw && h > bw {
                if let Some(border_path) =
                    rounded_rect_path(inset, inset, w - bw, h - bw, (radius - inset).max(0.0))
                {
                    let mut paint = Paint::default();
                    paint.set_color(to_skia_color(eff_border_color));
                    paint.anti_alias = radius > 0.0;
                    let stroke = Stroke {
                        width: bw,
                        line_cap: LineCap::Square,
                        line_join: LineJoin::Miter,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&border_path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }

        self.render_commands(pixmap, &spec.commands, s);
    }

    fn render_commands(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        commands: &[PaintCmd],
        s: RasterScale,
    ) {
        let mut remaining = commands.iter();
        while let Some(cmd) = remaining.next() {
            match cmd {
                PaintCmd::Design(command) => self.draw_design(pixmap, command, s),
                PaintCmd::ClipPush { rect, radii } => {
                    let children = remaining.as_slice();
                    let mut depth = 0;
                    let end = children
                        .iter()
                        .position(|cmd| match cmd {
                            PaintCmd::ClipPush { .. } => {
                                depth += 1;
                                false
                            }
                            PaintCmd::ClipPop if depth == 0 => true,
                            PaintCmd::ClipPop => {
                                depth -= 1;
                                false
                            }
                            _ => false,
                        })
                        .unwrap_or(children.len());
                    self.draw_clipped(pixmap, *rect, *radii, &children[..end], s);
                    remaining = children.get(end + 1..).unwrap_or_default().iter();
                }
                PaintCmd::ClipPop => {}
                PaintCmd::RoundedRectEx {
                    rect,
                    radii,
                    fill,
                    stroke,
                    stroke_width,
                } => {
                    let paint = fill.map(|c| solid_paint(c, true));
                    paint_rounded(
                        pixmap,
                        *rect,
                        *radii,
                        paint.as_ref(),
                        *stroke,
                        *stroke_width,
                        s,
                    );
                }
                PaintCmd::GradientRect {
                    rect,
                    radii,
                    start,
                    end,
                    stops,
                    stroke,
                    stroke_width,
                } => {
                    let color_stops = stops
                        .iter()
                        .map(|(t, c)| GradientStop::new(*t, to_skia_color(*c)))
                        .collect();
                    let paint = LinearGradient::new(
                        Point::from_xy(start.0 * s.x, start.1 * s.y),
                        Point::from_xy(end.0 * s.x, end.1 * s.y),
                        color_stops,
                        SpreadMode::Pad,
                        Transform::identity(),
                    )
                    .map(|shader| Paint {
                        shader,
                        anti_alias: true,
                        ..Paint::default()
                    });
                    paint_rounded(
                        pixmap,
                        *rect,
                        *radii,
                        paint.as_ref(),
                        *stroke,
                        *stroke_width,
                        s,
                    );
                }
                PaintCmd::Shadow {
                    rect,
                    radii,
                    blur_radius,
                    offset_y,
                    color,
                } => {
                    let blur = blur_radius.max(0.0);
                    for (spread, alpha) in [(1.0, 0.09), (0.72, 0.14), (0.45, 0.23), (0.18, 0.54)] {
                        let d = blur * spread;
                        let r = Rect::new(
                            rect.x - d,
                            rect.y + offset_y - d,
                            rect.w + 2.0 * d,
                            rect.h + 2.0 * d,
                        );
                        let paint = solid_paint(color.with_opacity(alpha), true);
                        paint_rounded(pixmap, r, radii.map(|v| v + d), Some(&paint), None, 0.0, s);
                    }
                }
                PaintCmd::RoundedRect {
                    rect,
                    radius,
                    fill,
                    stroke,
                    stroke_width,
                } => {
                    let outer = s.map_rect(*rect);
                    let rr = (*radius).min(rect.w * 0.5).min(rect.h * 0.5);

                    if let Some(fill_col) = fill {
                        if let Some(path) = round_ex_scaled(*rect, CornerRadii::uniform(rr), s) {
                            let mut paint = Paint::default();
                            paint.set_color(to_skia_color(*fill_col));
                            paint.anti_alias = rr > 0.0;
                            pixmap.fill_path(
                                &path,
                                &paint,
                                FillRule::Winding,
                                Transform::identity(),
                                None,
                            );
                        }
                    }

                    if let Some(stroke_col) = stroke {
                        if *stroke_width > 0.0 {
                            let width = *stroke_width * s.nominal;
                            let inset = *stroke_width * 0.5;
                            if outer.w > width && outer.h > width {
                                let inner = Rect::new(
                                    rect.x + inset,
                                    rect.y + inset,
                                    rect.w - *stroke_width,
                                    rect.h - *stroke_width,
                                );
                                let inner_radii = CornerRadii::uniform((rr - inset).max(0.0));
                                if let Some(path) = round_ex_scaled(inner, inner_radii, s) {
                                    let mut paint = Paint::default();
                                    paint.set_color(to_skia_color(*stroke_col));
                                    paint.anti_alias = rr > 0.0;
                                    let st = Stroke {
                                        width,
                                        ..Stroke::default()
                                    };
                                    pixmap.stroke_path(
                                        &path,
                                        &paint,
                                        &st,
                                        Transform::identity(),
                                        None,
                                    );
                                }
                            }
                        }
                    }
                }
                PaintCmd::NotchPill {
                    rect,
                    bottom_radius,
                    flare_radius,
                    fill,
                    stroke,
                    stroke_width,
                    specular,
                } => kds_render::draw_notch_frame(
                    pixmap,
                    s.map_rect(*rect),
                    bottom_radius * s.nominal,
                    flare_radius * s.nominal,
                    *fill,
                    stroke.unwrap_or(Color::TRANSPARENT),
                    *stroke_width,
                    *specular,
                ),
                PaintCmd::Circle {
                    cx,
                    cy,
                    radius,
                    fill,
                } => {
                    let path = if s.x == s.y {
                        PathBuilder::from_circle(*cx * s.x, *cy * s.y, *radius * s.x)
                    } else {
                        PathBuilder::from_circle(*cx, *cy, *radius)
                            .and_then(|path| path.transform(Transform::from_scale(s.x, s.y)))
                    };
                    if let Some(path) = path {
                        let mut paint = Paint::default();
                        paint.set_color(to_skia_color(*fill));
                        paint.anti_alias = true;
                        pixmap.fill_path(
                            &path,
                            &paint,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
                PaintCmd::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    color,
                    width,
                } => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(*x1 * s.x, *y1 * s.y);
                    pb.line_to(*x2 * s.x, *y2 * s.y);
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(to_skia_color(*color));
                        paint.anti_alias = false;
                        let st = Stroke {
                            width: (*width * s.nominal).max(1.0),
                            ..Stroke::default()
                        };
                        pixmap.stroke_path(&path, &paint, &st, Transform::identity(), None);
                    }
                }
                PaintCmd::MonitorIcon { rect, color, .. } => {
                    draw_material_icon(
                        pixmap,
                        IconKind::Display,
                        s.map_rect(*rect),
                        *color,
                        false,
                        None,
                        1.0,
                    );
                }
                PaintCmd::Icon {
                    rect,
                    kind,
                    color,
                    level,
                    ..
                }
                | PaintCmd::FilledIcon {
                    rect,
                    kind,
                    color,
                    level,
                } => {
                    draw_material_icon(
                        pixmap,
                        *kind,
                        s.map_rect(*rect),
                        *color,
                        matches!(cmd, PaintCmd::FilledIcon { .. }),
                        *level,
                        1.0,
                    );
                }
                PaintCmd::ThemeIcon {
                    rect,
                    name,
                    fallback_color,
                    fallback_kind,
                    saturation,
                    colorize,
                    shadow,
                } => {
                    self.draw_theme_icon(
                        pixmap,
                        *rect,
                        name,
                        *fallback_color,
                        *fallback_kind,
                        *saturation,
                        *colorize,
                        *shadow,
                        s,
                    );
                }
                PaintCmd::Image {
                    rect,
                    width,
                    height,
                    rgba_premul,
                } => {
                    draw_premul_rgba_image(pixmap, *rect, *width, *height, rgba_premul, s);
                }
                PaintCmd::StyledImage {
                    rect,
                    width,
                    height,
                    rgba_premul,
                    saturation,
                    colorize,
                    shadow,
                    opacity,
                    rotation_deg,
                    flip_x,
                    flip_y,
                } => {
                    draw_styled_premul_image(
                        pixmap,
                        *rect,
                        *width,
                        *height,
                        rgba_premul,
                        *saturation,
                        *colorize,
                        *shadow,
                        *opacity,
                        *rotation_deg,
                        *flip_x,
                        *flip_y,
                        s,
                    );
                }
                PaintCmd::TransformedGroup {
                    rect,
                    scale,
                    rotation_deg,
                    flip_x,
                    flip_y,
                    opacity,
                    commands: children,
                } => {
                    self.draw_transformed_group(
                        pixmap,
                        *rect,
                        *scale,
                        *rotation_deg,
                        *flip_x,
                        *flip_y,
                        *opacity,
                        children,
                        s,
                    );
                }
                PaintCmd::ConcaveCorner {
                    corner,
                    radius,
                    color,
                } => {
                    draw_concave_corner(pixmap, *corner, *radius, *color, s);
                }
                PaintCmd::Polyline {
                    points,
                    color,
                    width,
                    closed,
                    fill,
                } => {
                    draw_polyline(pixmap, points, *color, *width, *closed, *fill, s);
                }
                PaintCmd::Arc {
                    cx,
                    cy,
                    radius,
                    start_deg,
                    sweep_deg,
                    color,
                    width,
                } => {
                    draw_arc(
                        pixmap, *cx, *cy, *radius, *start_deg, *sweep_deg, *color, *width, s,
                    );
                }
                PaintCmd::Text {
                    rect,
                    text,
                    color,
                    size,
                    bold,
                    align,
                } => {
                    let min_size = 6.0 * s.nominal;
                    let eff_size = (*size * self.font_scale * s.nominal)
                        .clamp(min_size, (rect.h * s.y * 0.92).max(min_size));
                    self.draw_text(
                        pixmap, *rect, text, *color, eff_size, *bold, *align, false, s,
                    );
                }
                PaintCmd::TabularText {
                    rect,
                    text,
                    color,
                    size,
                    bold,
                    align,
                } => {
                    let min_size = 6.0 * s.nominal;
                    let eff_size = (*size * self.font_scale * s.nominal)
                        .clamp(min_size, (rect.h * s.y * 0.92).max(min_size));
                    self.draw_text(
                        pixmap, *rect, text, *color, eff_size, *bold, *align, true, s,
                    );
                }
                PaintCmd::RichText {
                    rect,
                    text,
                    color,
                    size,
                    bold,
                    align,
                    max_lines,
                } => {
                    let min_size = 6.0 * s.nominal;
                    let eff_size = (*size * self.font_scale * s.nominal)
                        .clamp(min_size, (rect.h * s.y * 0.92).max(min_size));
                    let engine = self.rich_text_engine();
                    engine.draw(
                        pixmap,
                        *rect,
                        text,
                        *color,
                        eff_size,
                        RichStyle::legacy(*bold, *align, *max_lines),
                        s,
                    );
                }
                PaintCmd::UiText {
                    rect,
                    text,
                    color,
                    size,
                    weight,
                    align,
                    max_lines,
                    ellipsize,
                    mono,
                } => {
                    let min_size = 6.0 * s.nominal;
                    let eff_size = (*size * self.font_scale * s.nominal)
                        .clamp(min_size, (rect.h * s.y * 0.92).max(min_size));
                    if ui_text_fast(text, *max_lines) {
                        self.draw_fast_text(
                            pixmap,
                            *rect,
                            text,
                            *color,
                            eff_size,
                            *align,
                            FastFace {
                                family: if *mono {
                                    FastFamily::Mono
                                } else {
                                    FastFamily::Sans
                                },
                                weight: *weight,
                            },
                            *mono,
                            Some(*ellipsize),
                            s,
                            None,
                        );
                    } else {
                        let style = RichStyle {
                            weight: *weight,
                            align: *align,
                            max_lines: *max_lines,
                            ellipsize: *ellipsize,
                            mono: *mono,
                            clock: false,
                            design: None,
                        };
                        self.rich_text_engine()
                            .draw(pixmap, *rect, text, *color, eff_size, style, s);
                    }
                }
                PaintCmd::TextInputField {
                    rect,
                    text,
                    preedit,
                    cursor_byte,
                    selection,
                    placeholder,
                    password_mode,
                    color,
                    preedit_color,
                    selection_color,
                    placeholder_color,
                    size,
                } => {
                    let min_size = 6.0 * s.nominal;
                    let eff_size = (*size * self.font_scale * s.nominal)
                        .clamp(min_size, (rect.h * s.y * 0.92).max(min_size));
                    let engine = self.rich_text_engine();
                    engine.draw_text_input(
                        pixmap,
                        *rect,
                        text,
                        preedit,
                        *cursor_byte,
                        *selection,
                        placeholder,
                        *password_mode,
                        *color,
                        *preedit_color,
                        *selection_color,
                        *placeholder_color,
                        eff_size,
                        s,
                        None,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_theme_icon(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        rect: Rect,
        name: &str,
        fallback_color: Color,
        fallback_kind: Option<IconKind>,
        saturation: f32,
        colorize: Option<Color>,
        shadow: bool,
        s: RasterScale,
    ) {
        if rect.w <= 0.5 || rect.h <= 0.5 {
            return;
        }
        let key = name.trim();
        if let Some(kind) = (!key.is_empty()).then(|| system_icon_kind(key)).flatten() {
            draw_material_icon(
                pixmap,
                kind,
                s.map_rect(rect),
                fallback_color,
                false,
                None,
                1.0,
            );
            return;
        }
        let device_rect = s.map_rect(rect);
        let target_px = snap_icon_px(device_rect.w.max(device_rect.h), 1.0);
        if let Some((iw, ih, rgba)) = self.load_theme_icon_bitmap(key, target_px) {
            let fit = aspect_fit_rect(rect, iw, ih);
            if saturation < 0.999 || colorize.is_some() || shadow {
                draw_styled_premul_image(
                    pixmap, fit, iw, ih, &rgba, saturation, colorize, shadow, 1.0, 0.0, false,
                    false, s,
                );
            } else {
                draw_premul_rgba_image(pixmap, fit, iw, ih, &rgba, s);
            }
            return;
        }

        if let Some(kind) = fallback_kind {
            draw_material_icon(pixmap, kind, device_rect, fallback_color, false, None, 1.0);
            return;
        }

        let rr = (rect.w.min(rect.h) * 0.24).clamp(2.0, 10.0);
        if let Some(path) = round_ex_scaled(rect, CornerRadii::uniform(rr), s) {
            let mut fill_p = Paint::default();
            fill_p.set_color(to_skia_color(fallback_color.with_opacity(0.16)));
            fill_p.anti_alias = true;
            pixmap.fill_path(
                &path,
                &fill_p,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            let mut stroke_p = Paint::default();
            stroke_p.set_color(to_skia_color(fallback_color.with_opacity(0.55)));
            stroke_p.anti_alias = true;
            let st = Stroke {
                width: s.nominal.max(1.0),
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &stroke_p, &st, Transform::identity(), None);
        }
        let ch = key
            .rsplit('/')
            .next()
            .unwrap_or(key)
            .chars()
            .find(|c| c.is_ascii_alphanumeric())
            .unwrap_or('A')
            .to_ascii_uppercase();
        let text_sz =
            (rect.w.min(rect.h) * 0.46 * s.nominal).clamp(8.0 * s.nominal, 22.0 * s.nominal);
        let mut buf = [0u8; 4];
        let label = ch.encode_utf8(&mut buf);
        self.draw_text(
            pixmap,
            rect,
            label,
            fallback_color,
            text_sz,
            true,
            TextAlign::Center,
            false,
            s,
        );
    }

    fn load_theme_icon_bitmap(&mut self, key: &str, target_px: u32) -> Option<DecodedBitmap> {
        if key.is_empty() {
            return None;
        }
        let cache_key = (key.to_string(), target_px);
        if let Some(entry) = self.theme_icon_cache.get_mut(&cache_key) {
            self.theme_icon_use_seq = self.theme_icon_use_seq.saturating_add(1);
            entry.last_use = self.theme_icon_use_seq;
            return entry.bitmap.clone();
        }
        let decoded = resolve_icon_path(key).and_then(|path| decode_icon_file(&path, target_px));
        if self.theme_icon_cache.len() >= THEME_ICON_CACHE_CAP {
            if let Some(oldest_key) = self
                .theme_icon_cache
                .iter()
                .min_by_key(|(_, v)| v.last_use)
                .map(|(k, _)| k.clone())
            {
                self.theme_icon_cache.remove(&oldest_key);
            }
        }
        self.theme_icon_use_seq = self.theme_icon_use_seq.saturating_add(1);
        let seq = self.theme_icon_use_seq;
        self.theme_icon_cache.insert(
            cache_key,
            CachedThemeIcon {
                bitmap: decoded.clone(),
                last_use: seq,
            },
        );
        decoded
    }

    fn take_pixmap(&mut self, width: u32, height: u32) -> Option<Pixmap> {
        if let Some(idx) = self
            .scratch_pixmaps
            .iter()
            .position(|p| p.width() == width && p.height() == height)
        {
            let mut p = self.scratch_pixmaps.swap_remove(idx);
            p.data_mut().fill(0);
            Some(p)
        } else {
            Pixmap::new(width, height)
        }
    }

    fn recycle_pixmap(&mut self, pixmap: Pixmap) {
        if pixmap.data().len() <= 2 * 1024 * 1024 {
            if self.scratch_pixmaps.len() >= 2 {
                self.scratch_pixmaps.remove(0);
            }
            self.scratch_pixmaps.push(pixmap);
        }
    }

    fn draw_clipped(
        &mut self,
        parent: &mut PixmapMut<'_>,
        rect: Rect,
        radii: CornerRadii,
        children: &[PaintCmd],
        s: RasterScale,
    ) {
        let Some(path) = round_ex_scaled(rect, radii, s) else {
            return;
        };
        let (w, h) = (parent.width(), parent.height());
        // Composite the clip as a group so shared AA edges do not build extra coverage.
        let Some(mut local) = self.take_pixmap(w, h) else {
            return;
        };
        let mask = self
            .scratch_masks
            .iter()
            .position(|mask| mask.width() == w && mask.height() == h)
            .map(|idx| self.scratch_masks.swap_remove(idx))
            .or_else(|| Mask::new(w, h));
        let Some(mut mask) = mask else {
            return;
        };
        self.render_commands(&mut local.as_mut(), children, s);
        mask.clear();
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        parent.draw_pixmap(
            0,
            0,
            local.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            Some(&mask),
        );
        if mask.data().len() <= 512 * 1024 {
            if self.scratch_masks.len() >= 2 {
                self.scratch_masks.remove(0);
            }
            self.scratch_masks.push(mask);
        }
        self.recycle_pixmap(local);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_transformed_group(
        &mut self,
        parent: &mut PixmapMut<'_>,
        rect: Rect,
        group_scale: f32,
        rotation_deg: f32,
        flip_x: bool,
        flip_y: bool,
        opacity: f32,
        children: &[PaintCmd],
        s: RasterScale,
    ) {
        if !rect.w.is_finite()
            || !rect.h.is_finite()
            || !rect.x.is_finite()
            || !rect.y.is_finite()
            || rect.w <= 0.5
            || rect.h <= 0.5
            || !group_scale.is_finite()
            || group_scale <= 0.0
            || opacity <= 0.01
        {
            return;
        }
        let pw = (rect.w * s.x).ceil().clamp(1.0, 4096.0) as u32;
        let ph = (rect.h * s.y).ceil().clamp(1.0, 4096.0) as u32;
        let Some(mut local) = self.take_pixmap(pw, ph) else {
            return;
        };
        self.render_commands(&mut local.as_mut(), children, s);

        let cx = (rect.x + rect.w * 0.5) * s.x;
        let cy = (rect.y + rect.h * 0.5) * s.y;
        let sx = if flip_x { -1.0 } else { 1.0 };
        let sy = if flip_y { -1.0 } else { 1.0 };
        let rad = if rotation_deg.is_finite() {
            rotation_deg
        } else {
            0.0
        };
        let transform = Transform::from_translate(-(pw as f32) * 0.5, -(ph as f32) * 0.5);
        let transform = if s.x == s.y {
            transform
                .post_scale(sx * group_scale, sy * group_scale)
                .post_rotate(rad)
        } else {
            transform
                .post_scale(sx * group_scale / s.x, sy * group_scale / s.y)
                .post_rotate(rad)
                .post_scale(s.x, s.y)
        }
        .post_translate(cx, cy);
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
            blend_mode: BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        parent.draw_pixmap(0, 0, local.as_ref(), &paint, transform, None);
        self.recycle_pixmap(local);
    }

    fn select_fast_font(&mut self, face: FastFace) -> Option<MmappedFont> {
        let legacy = if face.weight == FontWeight::Bold {
            self.bold_font.as_ref().or(self.regular_font.as_ref())
        } else {
            self.regular_font.as_ref()
        };
        let font = match face.family {
            FastFamily::Mono if face.weight == FontWeight::Medium => {
                let hint = &self.font_hint;
                self.medium_mono_font
                    .get_or_insert_with(|| {
                        resolve_named_font_spec(hint, 1)
                            .and_then(|(_, path)| MmappedFont::open(&path, Some(500.0)))
                    })
                    .as_ref()
                    .or(self.bold_font.as_ref())
                    .or(legacy)
            }
            FastFamily::Mono => legacy,
            FastFamily::Sans => {
                let hint = &self.sans_hint;
                let fonts = self.sans.get_or_insert_with(|| load_family_fonts(hint));
                fonts[face.weight as usize]
                    .as_ref()
                    .or(fonts[0].as_ref())
                    .or(legacy)
            }
            FastFamily::Clock => {
                let fonts = if self.clock_hint == self.sans_hint {
                    let hint = &self.sans_hint;
                    self.sans.get_or_insert_with(|| load_family_fonts(hint))
                } else {
                    let hint = &self.clock_hint;
                    self.clock.get_or_insert_with(|| load_family_fonts(hint))
                };
                fonts[face.weight as usize]
                    .as_ref()
                    .or(fonts[0].as_ref())
                    .or(legacy)
            }
        };
        font.cloned()
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        rect: Rect,
        text: &str,
        color: Color,
        px_size: f32,
        bold: bool,
        align: TextAlign,
        tabular: bool,
        scale: RasterScale,
    ) {
        if !text.is_ascii() {
            self.rich_text_engine().draw(
                pixmap,
                rect,
                text,
                color,
                px_size,
                RichStyle::legacy(bold, align, 1),
                scale,
            );
        } else {
            self.draw_fast_text(
                pixmap,
                rect,
                text,
                color,
                px_size,
                align,
                FastFace::legacy(bold, tabular),
                tabular,
                None,
                scale,
                None,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_fast_text(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        rect: Rect,
        text: &str,
        color: Color,
        px_size: f32,
        align: TextAlign,
        face: FastFace,
        tabular: bool,
        ellipsize: Option<bool>,
        scale: RasterScale,
        design: Option<TypeStyle>,
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || text.is_empty() {
            return;
        }
        let Rect {
            x: rx,
            y: ry,
            w: rw,
            h: rh,
        } = scale.map_rect(rect);
        let selected = self.select_fast_font(face);
        let Some(mut font) = selected.as_ref().and_then(MmappedFont::as_font_ref) else {
            if ellipsize.is_some() {
                self.rich_text_engine().draw(
                    pixmap,
                    rect,
                    text,
                    color,
                    px_size,
                    RichStyle {
                        weight: face.weight,
                        align,
                        max_lines: 1,
                        ellipsize: ellipsize == Some(true),
                        mono: face.family == FastFamily::Mono,
                        clock: face.family == FastFamily::Clock,
                        design,
                    },
                    scale,
                );
            } else {
                draw_bitmap_fallback_text(
                    pixmap,
                    Rect::new(rx, ry, rw, rh),
                    text,
                    color,
                    scale.nominal,
                );
            }
            return;
        };

        if let Some(style) = design {
            let _ = font.set_variation(b"wght", f32::from(style.weight));
        }
        let weight_key = design.map_or(0, |style| style.weight);
        let tracking = design.map_or(0.0, |style| style.letter_spacing.0);
        let size_key = glyph_size_key(px_size);
        let scaled = font.as_scaled(f32::from(size_key) * 0.25);
        let digits = if tabular { digit_width(&scaled) } else { 0.0 };
        let kern = |prev: Option<GlyphId>, next| {
            if ellipsize.is_some() && !tabular {
                prev.map_or(0.0, |p| scaled.kern(p, next) + tracking)
            } else {
                0.0
            }
        };
        let advance = |ch: char, id| {
            if tabular && ch.is_ascii_digit() {
                digits
            } else {
                scaled.h_advance(id)
            }
        };
        let (text, suffix, total) = fit_label(
            text,
            rw,
            ellipsize == Some(true),
            |prev: Option<char>, ch| {
                let id = scaled.glyph_id(ch);
                kern(prev.map(|p| scaled.glyph_id(p)), id) + advance(ch, id)
            },
        );
        let mut pen = match align {
            TextAlign::Left => rx,
            TextAlign::Center => rx + (rw - total) * 0.5,
            TextAlign::Right => rx + rw - total,
        };
        let line_center = ry + rh * 0.5;
        let mut baseline = line_center + scaled.ascent() - scaled.height() * 0.5;
        if design.is_some() {
            let cap = scaled.glyph_id('H');
            let key = (face, cap, size_key, weight_key);
            if self.glyph_cache.len() >= GLYPH_CAP && !self.glyph_cache.contains_key(&key) {
                self.glyph_cache.clear();
            }
            let glyph = self
                .glyph_cache
                .entry(key)
                .or_insert_with(|| rasterize_glyph(&font, cap, scaled.scale().x));
            if glyph.height != 0 {
                baseline = line_center - glyph.offset_y - glyph.height as f32 * 0.5;
            }
        }
        let w = pixmap.width() as i32;
        let h = pixmap.height() as i32;
        let (x0, y0, x1, y1) = if ellipsize.is_some() {
            (
                (rx - 0.5).ceil().max(0.0) as i32,
                (ry - 0.5).ceil().max(0.0) as i32,
                ((rx + rw - 0.5).ceil() as i32).min(w),
                ((ry + rh - 0.5).ceil() as i32).min(h),
            )
        } else {
            (0, 0, w, h)
        };
        let luma = color_luma(color);
        let pixels = pixmap.data_mut();
        let mut prev = None;
        for ch in text.chars().chain(suffix.chars()) {
            let id = scaled.glyph_id(ch);
            pen += kern(prev, id);
            prev = Some(id);
            let adv = advance(ch, id);
            let key = (face, id, size_key, weight_key);
            if self.glyph_cache.len() >= GLYPH_CAP && !self.glyph_cache.contains_key(&key) {
                self.glyph_cache.clear();
            }
            let g = self
                .glyph_cache
                .entry(key)
                .or_insert_with(|| rasterize_glyph(&font, id, scaled.scale().x));
            let gx = (pen + (adv - scaled.h_advance(id)) * 0.5 + g.offset_x).round() as i32;
            let gy = (baseline + g.offset_y).round() as i32;
            for py in gy.max(y0)..(gy + g.height as i32).min(y1) {
                for px in gx.max(x0)..(gx + g.width as i32).min(x1) {
                    let cov = g.alpha[(py - gy) as usize * g.width + (px - gx) as usize];
                    if cov != 0 {
                        let adj = glyph_gamma_coverage(luma, cov);
                        blend_pixel_premul(pixels, (py * w + px) as usize * 4, color, adj);
                    }
                }
            }
            pen += adv;
        }
    }

    pub fn measure_tabular_width(&mut self, text: &str, px_size: f32, bold: bool) -> f32 {
        self.rich_text_engine()
            .measure_tabular_width(text, px_size, bold)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum FastFamily {
    Mono,
    Sans,
    Clock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FastFace {
    family: FastFamily,
    weight: FontWeight,
}

impl FastFace {
    fn legacy(bold: bool, tabular: bool) -> Self {
        Self {
            family: if tabular {
                FastFamily::Clock
            } else {
                FastFamily::Sans
            },
            weight: if bold {
                FontWeight::Bold
            } else {
                FontWeight::Regular
            },
        }
    }
}

pub(crate) fn ui_text_fast(text: &str, max_lines: u8) -> bool {
    max_lines == 1 && text.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
}

fn load_family_fonts(hint: &str) -> [Option<MmappedFont>; 3] {
    let specs = [
        (
            0usize,
            400.0f32,
            ARCH_NOTO_REGULAR,
            "Noto Sans",
            "DejaVu Sans",
        ),
        (
            1usize,
            500.0f32,
            ARCH_NOTO_MEDIUM,
            "Noto Sans:weight=medium",
            "DejaVu Sans",
        ),
        (
            2usize,
            700.0f32,
            ARCH_NOTO_BOLD,
            "Noto Sans:weight=bold",
            "DejaVu Sans:weight=bold",
        ),
    ];
    let mut opened: Vec<(PathBuf, Arc<Mmap>)> = Vec::new();
    let mut open_cached = |path: &PathBuf, wght: f32| -> Option<MmappedFont> {
        if let Some((_, mmap)) = opened.iter().find(|(p, _)| p == path) {
            return Some(MmappedFont {
                mmap: Arc::clone(mmap),
                wght: Some(wght),
            });
        }
        let font = MmappedFont::open(path, Some(wght))?;
        opened.push((path.clone(), Arc::clone(&font.mmap)));
        Some(font)
    };
    specs.map(|(idx, wght, noto_path, noto_query, dejavu_query)| {
        resolve_named_font_spec(hint, idx)
            .map(|(_, p)| p)
            .and_then(|p| open_cached(&p, wght))
            .or_else(|| {
                resolve_static_or_fc(noto_path, noto_query).and_then(|p| open_cached(&p, wght))
            })
            .or_else(|| resolve_font_path(dejavu_query).and_then(|p| open_cached(&p, wght)))
    })
}

fn glyph_size_key(px_size: f32) -> u16 {
    (px_size * 4.0).round().clamp(1.0, 2000.0) as u16
}

fn digit_width<F: Font>(font: &impl ScaleFont<F>) -> f32 {
    ('0'..='9')
        .map(|ch| font.h_advance(font.glyph_id(ch)))
        .fold(0.0, f32::max)
}

fn fit_label(
    text: &str,
    width: f32,
    ellipsize: bool,
    advance: impl Fn(Option<char>, char) -> f32,
) -> (&str, &'static str, f32) {
    let mut previous = None;
    let mut total = 0.0;
    let dots = if ellipsize {
        advance(Some('.'), '.') * 2.0
    } else {
        0.0
    };
    let mut best = (0, f32::INFINITY);
    for (offset, ch) in text.char_indices() {
        if ellipsize {
            let end = total + advance(previous, '.') + dots;
            if end <= width {
                best = (offset, end);
            }
        }
        total += advance(previous, ch);
        previous = Some(ch);
    }
    if !ellipsize || total <= width {
        (text, "", total)
    } else if best.1 <= width {
        (&text[..best.0], "...", best.1)
    } else {
        ("", "", 0.0)
    }
}

fn rasterize_glyph(font: &FontRef<'_>, id: GlyphId, size: f32) -> CachedGlyph {
    let glyph = id.with_scale_and_position(size, point(0.0, 0.0));
    let Some(outline) = font.outline_glyph(glyph) else {
        return CachedGlyph::default();
    };
    let bounds = outline.px_bounds();
    let width = bounds.width().ceil().max(0.0) as usize;
    let height = bounds.height().ceil().max(0.0) as usize;
    let mut alpha = vec![0u8; width.saturating_mul(height)];
    outline.draw(|x, y, cov| {
        let (x, y) = (x as usize, y as usize);
        if x < width && y < height {
            alpha[y * width + x] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    });
    CachedGlyph {
        width,
        height,
        offset_x: bounds.min.x,
        offset_y: bounds.min.y,
        alpha,
    }
}

const GLYPH_LUT_LIGHT_INK: [u8; 256] = [
    0, 13, 19, 23, 27, 30, 34, 37, 39, 42, 44, 47, 49, 51, 53, 55, 57, 59, 61, 63, 64, 66, 68, 69,
    71, 73, 74, 76, 77, 79, 80, 82, 83, 84, 86, 87, 89, 90, 91, 92, 94, 95, 96, 97, 99, 100, 101,
    102, 103, 105, 106, 107, 108, 109, 110, 111, 112, 113, 115, 116, 117, 118, 119, 120, 121, 122,
    123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 133, 134, 135, 136, 137, 138, 139, 140,
    141, 142, 143, 143, 144, 145, 146, 147, 148, 149, 150, 150, 151, 152, 153, 154, 155, 155, 156,
    157, 158, 159, 159, 160, 161, 162, 163, 163, 164, 165, 166, 167, 167, 168, 169, 170, 170, 171,
    172, 173, 173, 174, 175, 176, 176, 177, 178, 179, 179, 180, 181, 182, 182, 183, 184, 184, 185,
    186, 187, 187, 188, 189, 189, 190, 191, 191, 192, 193, 193, 194, 195, 196, 196, 197, 198, 198,
    199, 200, 200, 201, 202, 202, 203, 204, 204, 205, 205, 206, 207, 207, 208, 209, 209, 210, 211,
    211, 212, 213, 213, 214, 214, 215, 216, 216, 217, 218, 218, 219, 219, 220, 221, 221, 222, 222,
    223, 224, 224, 225, 225, 226, 227, 227, 228, 228, 229, 230, 230, 231, 231, 232, 233, 233, 234,
    234, 235, 235, 236, 237, 237, 238, 238, 239, 239, 240, 241, 241, 242, 242, 243, 243, 244, 245,
    245, 246, 246, 247, 247, 248, 248, 249, 250, 250, 251, 251, 252, 252, 253, 253, 254, 254, 255,
];

const GLYPH_LUT_DARK_INK: [u8; 256] = [
    0, 1, 1, 2, 3, 3, 4, 5, 6, 6, 7, 8, 8, 9, 10, 10, 11, 12, 13, 13, 14, 15, 15, 16, 17, 18, 18,
    19, 20, 20, 21, 22, 23, 23, 24, 25, 25, 26, 27, 28, 28, 29, 30, 30, 31, 32, 33, 33, 34, 35, 36,
    36, 37, 38, 39, 39, 40, 41, 42, 42, 43, 44, 45, 45, 46, 47, 48, 48, 49, 50, 51, 51, 52, 53, 54,
    54, 55, 56, 57, 58, 58, 59, 60, 61, 61, 62, 63, 64, 65, 65, 66, 67, 68, 69, 69, 70, 71, 72, 72,
    73, 74, 75, 76, 77, 77, 78, 79, 80, 81, 81, 82, 83, 84, 85, 86, 86, 87, 88, 89, 90, 91, 91, 92,
    93, 94, 95, 96, 96, 97, 98, 99, 100, 101, 102, 103, 103, 104, 105, 106, 107, 108, 109, 110,
    110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 119, 120, 121, 122, 123, 124, 125, 126, 127,
    128, 129, 130, 131, 132, 133, 134, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145,
    146, 147, 148, 149, 150, 151, 153, 154, 155, 156, 157, 158, 159, 160, 161, 162, 163, 164, 165,
    166, 168, 169, 170, 171, 172, 173, 174, 176, 177, 178, 179, 180, 181, 183, 184, 185, 186, 188,
    189, 190, 191, 193, 194, 195, 197, 198, 199, 201, 202, 204, 205, 206, 208, 209, 211, 212, 214,
    216, 217, 219, 221, 222, 224, 226, 228, 230, 232, 234, 236, 238, 240, 243, 246, 249, 255,
];

fn color_luma(color: Color) -> u32 {
    (77 * u32::from(color.r) + 150 * u32::from(color.g) + 29 * u32::from(color.b)) >> 8
}

fn glyph_gamma_coverage(luma: u32, coverage: u8) -> u8 {
    let dark = u32::from(GLYPH_LUT_DARK_INK[usize::from(coverage)]);
    let light = u32::from(GLYPH_LUT_LIGHT_INK[usize::from(coverage)]);
    ((dark * (255 - luma) + light * luma + 127) / 255) as u8
}

fn is_ascii_digit_slice(text: &str, start: usize, end: usize) -> bool {
    text.get(start..end)
        .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
}

fn blend_pixel_premul(buf: &mut [u8], idx: usize, color: Color, coverage: u8) {
    if idx + 3 >= buf.len() {
        return;
    }
    let sa = ((u32::from(color.a) * u32::from(coverage)) + 127) / 255;
    if sa == 0 {
        return;
    }
    let sr = (u32::from(color.r) * sa + 127) / 255;
    let sg = (u32::from(color.g) * sa + 127) / 255;
    let sb = (u32::from(color.b) * sa + 127) / 255;
    let inv = 255 - sa;

    buf[idx] = (sr + (u32::from(buf[idx]) * inv + 127) / 255).min(255) as u8;
    buf[idx + 1] = (sg + (u32::from(buf[idx + 1]) * inv + 127) / 255).min(255) as u8;
    buf[idx + 2] = (sb + (u32::from(buf[idx + 2]) * inv + 127) / 255).min(255) as u8;
    buf[idx + 3] = (sa + (u32::from(buf[idx + 3]) * inv + 127) / 255).min(255) as u8;
}

fn to_skia_color(c: Color) -> SkiaColor {
    SkiaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

fn solid_paint(color: Color, aa: bool) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(to_skia_color(color));
    paint.anti_alias = aa;
    paint
}

fn normalized_radii(r: Rect, radii: CornerRadii) -> CornerRadii {
    let CornerRadii { tl, tr, br, bl } = radii.map(|v| v.max(0.0));
    let factor = [
        (r.w, tl + tr),
        (r.w, bl + br),
        (r.h, tl + bl),
        (r.h, tr + br),
    ]
    .into_iter()
    .filter(|(_, sum)| *sum > 0.0)
    .fold(1.0f32, |factor, (side, sum)| {
        factor.min(side.max(0.0) / sum)
    });
    CornerRadii { tl, tr, br, bl }.map(|v| v * factor)
}

fn paint_rounded(
    pixmap: &mut PixmapMut<'_>,
    rect: Rect,
    radii: CornerRadii,
    fill: Option<&Paint<'_>>,
    stroke: Option<Color>,
    stroke_width: f32,
    s: RasterScale,
) {
    let radii = normalized_radii(rect, radii);
    if let Some(paint) = fill {
        if let Some(path) = round_ex_scaled(rect, radii, s) {
            pixmap.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    if let Some(color) = stroke.filter(|c| c.a > 0 && stroke_width > 0.0) {
        let d = stroke_width * 0.5;
        let inner = Rect::new(
            rect.x + d,
            rect.y + d,
            rect.w - stroke_width,
            rect.h - stroke_width,
        );
        if let Some(path) = round_ex_scaled(inner, radii.map(|v| (v - d).max(0.0)), s) {
            let stroke = Stroke {
                width: stroke_width * s.nominal,
                ..Stroke::default()
            };
            pixmap.stroke_path(
                &path,
                &solid_paint(color, true),
                &stroke,
                Transform::identity(),
                None,
            );
        }
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    round_ex(Rect::new(x, y, w, h), CornerRadii::uniform(r), 1.0)
}

fn round_ex_scaled(rect: Rect, radii: CornerRadii, scale: RasterScale) -> Option<Path> {
    if scale.x == scale.y {
        round_ex(rect, radii, scale.x)
    } else {
        round_ex(rect, radii, 1.0)?.transform(Transform::from_scale(scale.x, scale.y))
    }
}

fn round_ex(r: Rect, radii: CornerRadii, s: f32) -> Option<Path> {
    let bounds = SkiaRect::from_xywh(r.x * s, r.y * s, r.w * s, r.h * s)?;
    let CornerRadii { tl, tr, br, bl } = normalized_radii(r, radii).map(|v| v * s);
    if tl.max(tr).max(br).max(bl) <= 0.01 {
        return Some(PathBuilder::from_rect(bounds));
    }
    let (x, y, right, bottom) = (bounds.left(), bounds.top(), bounds.right(), bounds.bottom());
    let c = 1.0 - KAPPA;
    let mut pb = PathBuilder::new();
    pb.move_to(x + tl, y);
    pb.line_to(right - tr, y);
    pb.cubic_to(right - c * tr, y, right, y + c * tr, right, y + tr);
    pb.line_to(right, bottom - br);
    pb.cubic_to(
        right,
        bottom - c * br,
        right - c * br,
        bottom,
        right - br,
        bottom,
    );
    pb.line_to(x + bl, bottom);
    pb.cubic_to(x + c * bl, bottom, x, bottom - c * bl, x, bottom - bl);
    pb.line_to(x, y + tl);
    pb.cubic_to(x, y + c * tl, x + c * tl, y, x + tl, y);
    pb.close();
    pb.finish()
}

/// Hardware-notch silhouette flushed to `y` with concave top-left / top-right ear flares
/// (extending `fr` horizontally into the bezel) and convex rounded bottom corners (`br`).
fn notch_pill_path(x: f32, y: f32, w: f32, h: f32, br: f32, fr: f32) -> Option<Path> {
    if w <= fr * 2.0 + 4.0 || h <= 4.0 {
        return rounded_rect_path(x, y, w, h, br);
    }
    let inner_x0 = x + fr;
    let inner_x1 = x + w - fr;
    let fk = fr * KAPPA;
    let bk = br * KAPPA;

    let mut pb = PathBuilder::new();
    // Top flush bezel span including both concave ears
    pb.move_to(x, y);
    pb.line_to(x + w, y);
    // Right concave ear curving downward into right side wall
    pb.cubic_to(x + w - fk, y, inner_x1, y + fr - fk, inner_x1, y + fr);
    pb.line_to(inner_x1, y + h - br);
    // Bottom-right convex corner
    pb.cubic_to(
        inner_x1,
        y + h - br + bk,
        inner_x1 - br + bk,
        y + h,
        inner_x1 - br,
        y + h,
    );
    pb.line_to(inner_x0 + br, y + h);
    // Bottom-left convex corner
    pb.cubic_to(
        inner_x0 + br - bk,
        y + h,
        inner_x0,
        y + h - br + bk,
        inner_x0,
        y + h - br,
    );
    pb.line_to(inner_x0, y + fr);
    // Left concave ear curving outward back to top-left bezel corner
    pb.cubic_to(inner_x0, y + fr - fk, x + fk, y, x, y);
    pb.close();
    pb.finish()
}

#[allow(clippy::too_many_arguments)]
fn draw_styled_premul_image(
    pixmap: &mut PixmapMut<'_>,
    rect: Rect,
    src_w: u32,
    src_h: u32,
    rgba_premul: &[u8],
    saturation: f32,
    colorize: Option<Color>,
    shadow: bool,
    opacity: f32,
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
    scale: RasterScale,
) {
    if src_w == 0
        || src_h == 0
        || rect.w <= 0.5
        || rect.h <= 0.5
        || opacity <= 0.01
        || rgba_premul.len() < (src_w as usize) * (src_h as usize) * 4
    {
        return;
    }

    let mut buf = rgba_premul[..(src_w as usize) * (src_h as usize) * 4].to_vec();
    let sat = saturation.clamp(0.0, 1.0);
    if sat < 0.999 || colorize.is_some() {
        for px in buf.as_chunks_mut::<4>().0 {
            let a = px[3];
            if a == 0 {
                continue;
            }
            let af = f32::from(a) / 255.0;
            let mut r = (f32::from(px[0]) / af).clamp(0.0, 255.0);
            let mut g = (f32::from(px[1]) / af).clamp(0.0, 255.0);
            let mut b = (f32::from(px[2]) / af).clamp(0.0, 255.0);
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if let Some(tint) = colorize {
                let lnorm = 0.22 + 0.78 * (lum / 255.0);
                r = f32::from(tint.r) * lnorm;
                g = f32::from(tint.g) * lnorm;
                b = f32::from(tint.b) * lnorm;
            }
            if sat < 0.999 {
                let out_lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                r = out_lum + (r - out_lum) * sat;
                g = out_lum + (g - out_lum) * sat;
                b = out_lum + (b - out_lum) * sat;
            }
            px[0] = (r * af).round().clamp(0.0, 255.0) as u8;
            px[1] = (g * af).round().clamp(0.0, 255.0) as u8;
            px[2] = (b * af).round().clamp(0.0, 255.0) as u8;
        }
    }

    let Some(src_pm) = tiny_skia::PixmapRef::from_bytes(&buf, src_w, src_h).map(|r| r.to_owned())
    else {
        return;
    };

    let dst_sx = rect.w / src_w as f32;
    let dst_sy = rect.h / src_h as f32;
    let fx = if flip_x { -1.0 } else { 1.0 };
    let fy = if flip_y { -1.0 } else { 1.0 };
    let cx = (rect.x + rect.w * 0.5) * scale.x;
    let cy = (rect.y + rect.h * 0.5) * scale.y;
    let rad = if rotation_deg.is_finite() {
        rotation_deg
    } else {
        0.0
    };
    let transform = Transform::from_translate(-(src_w as f32) * 0.5, -(src_h as f32) * 0.5)
        .post_scale(dst_sx * fx, dst_sy * fy)
        .post_rotate(rad)
        .post_scale(scale.x, scale.y);

    if shadow {
        let mut sh_buf = buf.clone();
        for px in sh_buf.as_chunks_mut::<4>().0 {
            let sa = ((u16::from(px[3]) * 90) / 255) as u8;
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
            px[3] = sa;
        }
        if let Some(sh_pm) =
            tiny_skia::PixmapRef::from_bytes(&sh_buf, src_w, src_h).map(|r| r.to_owned())
        {
            let sh_tr = transform.post_translate(cx + scale.x, cy + 2.0 * scale.y);
            let sh_paint = PixmapPaint {
                opacity: opacity.clamp(0.0, 1.0),
                blend_mode: BlendMode::SourceOver,
                quality: FilterQuality::Bilinear,
            };
            pixmap.draw_pixmap(0, 0, sh_pm.as_ref(), &sh_paint, sh_tr, None);
        }
    }

    let paint = PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    pixmap.draw_pixmap(
        0,
        0,
        src_pm.as_ref(),
        &paint,
        transform.post_translate(cx, cy),
        None,
    );
}

fn draw_concave_corner(
    pixmap: &mut PixmapMut<'_>,
    corner: CornerPos,
    r: f32,
    color: Color,
    scale: RasterScale,
) {
    if !r.is_finite() || r * scale.nominal <= 0.5 || color.a == 0 {
        return;
    }
    let w = pixmap.width() as f32 / scale.x;
    let h = pixmap.height() as f32 / scale.y;
    let r = r.min(w).min(h);
    let k = r * KAPPA;
    let mut pb = PathBuilder::new();
    match corner {
        CornerPos::TopLeft => {
            pb.move_to(0.0, 0.0);
            pb.line_to(r, 0.0);
            pb.cubic_to(r - k, 0.0, 0.0, r - k, 0.0, r);
            pb.close();
        }
        CornerPos::TopRight => {
            pb.move_to(w, 0.0);
            pb.line_to(w, r);
            pb.cubic_to(w, r - k, w - r + k, 0.0, w - r, 0.0);
            pb.close();
        }
        CornerPos::BottomLeft => {
            pb.move_to(0.0, h);
            pb.line_to(0.0, h - r);
            pb.cubic_to(0.0, h - r + k, r - k, h, r, h);
            pb.close();
        }
        CornerPos::BottomRight => {
            pb.move_to(w, h);
            pb.line_to(w - r, h);
            pb.cubic_to(w - r + k, h, w, h - r + k, w, h - r);
            pb.close();
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(to_skia_color(color));
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(scale.x, scale.y),
            None,
        );
    }
}

fn draw_polyline(
    pixmap: &mut PixmapMut<'_>,
    points: &[(f32, f32)],
    color: Color,
    width: f32,
    closed: bool,
    fill: Option<Color>,
    scale: RasterScale,
) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.move_to(first.0 * scale.x, first.1 * scale.y);
    for &(px, py) in rest {
        if px.is_finite() && py.is_finite() {
            pb.line_to(px * scale.x, py * scale.y);
        }
    }
    if closed {
        pb.close();
    }
    if let Some(path) = pb.finish() {
        if let Some(fill_col) = fill {
            let mut fpaint = Paint::default();
            fpaint.set_color(to_skia_color(fill_col));
            fpaint.anti_alias = true;
            pixmap.fill_path(
                &path,
                &fpaint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if width > 0.0 && color.a > 0 {
            let mut paint = Paint::default();
            paint.set_color(to_skia_color(color));
            paint.anti_alias = true;
            let st = Stroke {
                width: (width * scale.nominal).max(1.0),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &st, Transform::identity(), None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_arc(
    pixmap: &mut PixmapMut<'_>,
    cx: f32,
    cy: f32,
    radius: f32,
    start_deg: f32,
    sweep_deg: f32,
    color: Color,
    width: f32,
    scale: RasterScale,
) {
    if radius <= 0.5 || sweep_deg.abs() < 0.5 || color.a == 0 {
        return;
    }
    let steps = ((sweep_deg.abs() / 6.0).ceil() as usize).clamp(4, 96);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let frac = i as f32 / steps as f32;
        let rad = (start_deg + sweep_deg * frac).to_radians();
        let px = (cx + radius * rad.cos()) * scale.x;
        let py = (cy + radius * rad.sin()) * scale.y;
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(to_skia_color(color));
        paint.anti_alias = true;
        let st = Stroke {
            width: (width * scale.nominal).max(1.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &st, Transform::identity(), None);
    }
}

fn draw_premul_rgba_image(
    pixmap: &mut PixmapMut<'_>,
    rect: Rect,
    src_w: u32,
    src_h: u32,
    rgba_premul: &[u8],
    scale: RasterScale,
) {
    if src_w == 0 || src_h == 0 || rgba_premul.len() < (src_w as usize) * (src_h as usize) * 4 {
        return;
    }
    let rect = scale.map_rect(rect);
    let x0 = rect.x.round();
    let y0 = rect.y.round();
    let dst_x0 = x0 as i32;
    let dst_y0 = y0 as i32;
    let (w, h) = if scale == RasterScale::uniform(scale.nominal) {
        (rect.w.round(), rect.h.round())
    } else {
        (
            (rect.x + rect.w).round() - x0,
            (rect.y + rect.h).round() - y0,
        )
    };
    let dst_w = w.max(1.0) as i32;
    let dst_h = h.max(1.0) as i32;
    let pm_w = pixmap.width() as i32;
    let pm_h = pixmap.height() as i32;
    let dst = pixmap.data_mut();

    for dy in 0..dst_h {
        let py = dst_y0 + dy;
        if py < 0 || py >= pm_h {
            continue;
        }
        let sy =
            ((dy as u64 * u64::from(src_h)) / (dst_h as u64)).min(u64::from(src_h - 1)) as usize;
        for dx in 0..dst_w {
            let px = dst_x0 + dx;
            if px < 0 || px >= pm_w {
                continue;
            }
            let sx = ((dx as u64 * u64::from(src_w)) / (dst_w as u64)).min(u64::from(src_w - 1))
                as usize;
            let s_idx = (sy * (src_w as usize) + sx) * 4;
            let sr = u32::from(rgba_premul[s_idx]);
            let sg = u32::from(rgba_premul[s_idx + 1]);
            let sb = u32::from(rgba_premul[s_idx + 2]);
            let sa = u32::from(rgba_premul[s_idx + 3]);
            if sa == 0 {
                continue;
            }
            let d_idx = (py * pm_w + px) as usize * 4;
            let inv = 255 - sa;
            dst[d_idx] = (sr + (u32::from(dst[d_idx]) * inv + 127) / 255).min(255) as u8;
            dst[d_idx + 1] = (sg + (u32::from(dst[d_idx + 1]) * inv + 127) / 255).min(255) as u8;
            dst[d_idx + 2] = (sb + (u32::from(dst[d_idx + 2]) * inv + 127) / 255).min(255) as u8;
            dst[d_idx + 3] = (sa + (u32::from(dst[d_idx + 3]) * inv + 127) / 255).min(255) as u8;
        }
    }
}

fn snap_icon_px(logical_max: f32, scale: f32) -> u32 {
    let target = (logical_max * scale).round() as u32;
    for bucket in [24, 36, 48, 64, 96, 128] {
        if target <= bucket {
            return bucket;
        }
    }
    128
}

fn aspect_fit_rect(rect: Rect, src_w: u32, src_h: u32) -> Rect {
    if src_w == 0 || src_h == 0 || rect.w <= 0.5 || rect.h <= 0.5 {
        return rect;
    }
    let src_aspect = src_w as f32 / src_h as f32;
    let dst_aspect = rect.w / rect.h;
    if (src_aspect - dst_aspect).abs() < 0.02 {
        rect
    } else if src_aspect > dst_aspect {
        let fh = (rect.w / src_aspect).max(1.0);
        Rect::new(rect.x, rect.y + (rect.h - fh) * 0.5, rect.w, fh)
    } else {
        let fw = (rect.h * src_aspect).max(1.0);
        Rect::new(rect.x + (rect.w - fw) * 0.5, rect.y, fw, rect.h)
    }
}

fn decode_icon_file(path: &FsPath, target_px: u32) -> Option<DecodedBitmap> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext == "svg" {
        let meta = std::fs::metadata(path).ok()?;
        if meta.len() > 2 * 1024 * 1024 {
            return None;
        }
        let data = std::fs::read(path).ok()?;
        let opt = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_data(&data, &opt).ok()?;
        let size = tree.size();
        let sw = size.width().max(1.0);
        let sh = size.height().max(1.0);
        let scale = (target_px as f32 / sw.max(sh)).clamp(0.05, 8.0);
        let out_w = (sw * scale).round().clamp(1.0, 256.0) as u32;
        let out_h = (sh * scale).round().clamp(1.0, 256.0) as u32;
        let mut pm = Pixmap::new(out_w, out_h)?;
        let sx = out_w as f32 / sw;
        let sy = out_h as f32 / sh;
        resvg::render(&tree, Transform::from_scale(sx, sy), &mut pm.as_mut());
        return Some((out_w, out_h, Arc::<[u8]>::from(pm.take())));
    }

    let img = image::open(path).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let rgba_img = if w > 128 || h > 128 {
        img.resize(128, 128, image::imageops::FilterType::Triangle)
            .into_rgba8()
    } else {
        img.into_rgba8()
    };
    let (rw, rh) = rgba_img.dimensions();
    let mut raw = rgba_img.into_raw();
    for px in raw.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
        px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
        px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
    }
    Some((rw, rh, Arc::<[u8]>::from(raw)))
}

fn resolve_font_spec(query: &str) -> Option<(String, PathBuf)> {
    let out = Command::new("fc-match")
        .args(["-f", "%{family}\n%{file}", query])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let family = lines
        .next()
        .unwrap_or("")
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let p = lines.next().unwrap_or("").trim();
    if p.is_empty() {
        None
    } else {
        Some((family, PathBuf::from(p)))
    }
}

fn resolve_font_path(query: &str) -> Option<PathBuf> {
    resolve_font_spec(query).map(|(_, p)| p)
}

fn load_system_font(hint: &str, bold: bool) -> Option<MmappedFont> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let weight_idx = if bold { 2 } else { 0 };
    if let Some((_, p)) = resolve_named_font_spec(hint, weight_idx) {
        candidates.push(p);
    }

    let static_paths = if bold {
        [
            ARCH_CASKAYDIA_BOLD,
            ARCH_JETBRAINS_BOLD,
            "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/noto/NotoSansMono-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        ]
    } else {
        [
            ARCH_CASKAYDIA_REGULAR,
            ARCH_JETBRAINS_REGULAR,
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
            "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ]
    };
    for p in static_paths {
        candidates.push(PathBuf::from(p));
    }

    let wght = Some(if bold { 700.0 } else { 400.0 });
    for path in candidates {
        if let Some(font) = MmappedFont::open(&path, wght) {
            return Some(font);
        }
    }
    None
}

/// Minimal 3x5 pixel fallback font for digits and `:` if no system TTF font exists.
fn draw_bitmap_fallback_text(
    pixmap: &mut PixmapMut<'_>,
    rect: Rect,
    text: &str,
    color: Color,
    scale: f32,
) {
    let px = (2.0 * scale).max(1.0);
    let char_w = 4.0 * px;
    let total_w = text.len() as f32 * char_w;
    let start_x = rect.x + (rect.w - total_w) * 0.5;
    let start_y = rect.y + (rect.h - 5.0 * px) * 0.5;
    let mut paint = Paint::default();
    paint.set_color(to_skia_color(color));

    for (i, ch) in text.chars().enumerate() {
        let rows: [u8; 5] = match ch {
            '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
            '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
            '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
            '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
            '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
            '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
            '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
            '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
            '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
            '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
            ':' => [0b000, 0b010, 0b000, 0b010, 0b000],
            '%' => [0b101, 0b001, 0b010, 0b100, 0b101],
            _ => [0b111, 0b101, 0b101, 0b101, 0b111],
        };
        for (r, bits) in rows.iter().enumerate() {
            for c in 0..3 {
                if (bits >> (2 - c)) & 1 == 1 {
                    if let Some(rect) = SkiaRect::from_xywh(
                        start_x + i as f32 * char_w + c as f32 * px,
                        start_y + r as f32 * px,
                        px,
                        px,
                    ) {
                        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Anchor, EdgeInsets, KeyboardMode, Layer};

    fn make_spec(commands: Vec<PaintCmd>) -> SurfaceSpec {
        SurfaceSpec {
            id: "test".into(),
            namespace: "kaze-osd".into(),
            output: None,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardMode::None,
            anchor: Anchor::TOP,
            exclusive_zone: 0,
            width: 240,
            height: 60,
            margin: EdgeInsets::default(),
            corner_radius: 0.0,
            background: Color::rgba(0x1f, 0x1f, 0x28, 0xff),
            border_color: Color::rgba(0x36, 0x36, 0x46, 0xff),
            border_width: 2.0,
            commands,
            hit_targets: vec![],
            animating: false,
            input_regions: None,
            ime_cursor_rect: None,
            track_pointer_motion: false,
        }
    }

    #[test]
    fn nested_clips_preserve_background_and_pop_restores_painting() {
        let full = Rect::new(0.0, 0.0, 40.0, 32.0);
        let blue = Color::rgba(0, 0, 255, 255);
        let red = Color::rgba(255, 0, 0, 255);
        let rounded = CornerRadii {
            tl: 12.0,
            ..CornerRadii::default()
        };
        let mut spec = make_spec(vec![
            PaintCmd::ClipPush {
                rect: Rect::new(3.0, 3.0, 26.0, 26.0),
                radii: rounded,
            },
            PaintCmd::ClipPush {
                rect: Rect::new(3.0, 3.0, 16.0, 26.0),
                radii: CornerRadii::default(),
            },
            PaintCmd::RoundedRectEx {
                rect: full,
                radii: CornerRadii::default(),
                fill: Some(red),
                stroke: None,
                stroke_width: 0.0,
            },
            PaintCmd::ClipPop,
            PaintCmd::ClipPop,
            PaintCmd::Circle {
                cx: 32.0,
                cy: 20.0,
                radius: 3.0,
                fill: red,
            },
        ]);
        spec.background = blue;
        spec.border_width = 0.0;
        let mut renderer = Renderer::new("monospace");
        let mut buf = vec![0; 40 * 32 * 4];
        renderer.render_spec(&spec, 40, 32, 1, &mut buf);
        let rgb = |x: usize, y: usize| &buf[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4];
        assert_eq!(rgb(3, 3), &[255, 0, 0, 255]); // Outer rounded corner.
        assert_eq!(rgb(25, 15), &[255, 0, 0, 255]); // Nested clip.
        assert_eq!(rgb(10, 15), &[0, 0, 255, 255]);
        assert_eq!(rgb(32, 20), &[0, 0, 255, 255]); // After the pop.
        assert!(!renderer.scratch_pixmaps.is_empty() && !renderer.scratch_masks.is_empty());
        renderer.trim_caches(false, &HashSet::new());
        assert!(renderer.scratch_pixmaps.is_empty() && renderer.scratch_masks.is_empty());
    }

    #[test]
    fn gradient_and_shadow_keep_asymmetric_corners_and_a_transparent_margin() {
        let rect = Rect::new(8.0, 8.0, 32.0, 24.0);
        let radii = CornerRadii {
            tr: 12.0,
            ..CornerRadii::default()
        };
        let mut spec = make_spec(vec![
            PaintCmd::Shadow {
                rect,
                radii,
                blur_radius: 6.0,
                offset_y: 2.0,
                color: Color::rgba(0, 0, 0, 56),
            },
            PaintCmd::GradientRect {
                rect,
                radii,
                start: (8.0, 8.0),
                end: (8.0, 32.0),
                stops: vec![
                    (0.0, Color::rgba(255, 0, 0, 255)),
                    (1.0, Color::rgba(0, 0, 255, 255)),
                ],
                stroke: None,
                stroke_width: 0.0,
            },
        ]);
        spec.background = Color::TRANSPARENT;
        spec.border_width = 0.0;
        let mut renderer = Renderer::new("monospace");
        let mut buf = vec![0; 48 * 40 * 4];
        renderer.render_spec(&spec, 48, 40, 1, &mut buf);
        let pixel = |x: usize, y: usize| &buf[(y * 48 + x) * 4..(y * 48 + x) * 4 + 4];
        assert!(pixel(20, 10)[2] > pixel(20, 28)[2]);
        assert_eq!(pixel(8, 8)[3], 255);
        assert!(pixel(39, 8)[3] < 64);
        assert!((1..64).contains(&pixel(20, 34)[3]));
        assert_eq!(pixel(0, 0)[3], 0);
    }

    #[test]
    fn ui_label_uses_measured_advances_to_fit_ellipsis() {
        let advances = |previous, ch| match (previous, ch) {
            (Some('V'), '.') => 1.0,
            (Some('A'), 'V') => 6.0,
            (_, 'W' | 'A' | 'V') => 8.0,
            _ => 2.0,
        };
        assert_eq!(
            fit_label("AVWWW", 19.0, true, advances),
            ("AV", "...", 19.0)
        );
        assert_eq!(
            fit_label("iiiiiii", 19.0, true, advances),
            ("iiiiiii", "", 14.0)
        );
        assert_eq!(fit_label("WWWW", 4.0, true, advances), ("", "", 0.0));
        let mut renderer = Renderer::new("monospace");
        let spec = make_spec(vec![PaintCmd::UiText {
            rect: Rect::new(6.0, 4.0, 32.0, 16.0),
            text: "Kaze Settings".into(),
            color: Color::rgba(255, 255, 255, 255),
            size: 14.0,
            weight: FontWeight::Medium,
            align: TextAlign::Left,
            max_lines: 1,
            ellipsize: true,
            mono: false,
        }]);
        let mut buf = vec![0; 48 * 24 * 4];
        renderer.render_spec(&spec, 48, 24, 1, &mut buf);
        assert!(!renderer.has_rich_text_engine());
    }

    #[test]
    fn reused_shm_canvas_is_cleared_and_written_in_bgra_order() {
        let mut renderer = Renderer::new("sans-serif");
        let mut spec = make_spec(Vec::new());
        let mut pixels = [255; 8];
        spec.background = Color::rgba(255, 0, 0, 128);
        renderer.render_spec(&spec, 2, 1, 1, &mut pixels);
        assert_eq!(pixels, [0, 0, 128, 128, 0, 0, 128, 128]);
        spec.background = Color::TRANSPARENT;
        renderer.render_spec(&spec, 2, 1, 1, &mut pixels);
        assert_eq!(pixels, [0; 8]);
    }

    #[test]
    fn static_text_keeps_cosmic_text_lazy_and_uninitialized() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let spec = make_spec(vec![PaintCmd::Text {
            rect: Rect::new(4.0, 4.0, 232.0, 52.0),
            text: "19:00".into(),
            color: Color::rgba(0xdc, 0xd7, 0xba, 0xff),
            size: 14.0,
            bold: true,
            align: TextAlign::Center,
        }]);
        let mut buf = vec![0u8; 240 * 60 * 4];
        renderer.render_spec(&spec, 240, 60, 1, &mut buf);
        assert!(!renderer.has_rich_text_engine());
    }

    #[test]
    fn rich_text_shapes_vietnamese_and_emoji_lazily() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let spec = make_spec(vec![PaintCmd::RichText {
            rect: Rect::new(8.0, 8.0, 224.0, 44.0),
            text: "Th\u{f4}ng b\u{e1}o ti\u{1ebf}ng Vi\u{1ec7}t \u{1ec7} \u{1a1} \u{1b0} \u{111} \u{1f514}\u{2705}".into(),
            color: Color::rgba(0xdc, 0xd7, 0xba, 0xff),
            size: 14.0,
            bold: false,
            align: TextAlign::Left,
            max_lines: 2,
        }]);
        let mut buf = vec![0u8; 240 * 60 * 4];
        renderer.render_spec(&spec, 240, 60, 1, &mut buf);
        assert!(renderer.has_rich_text_engine());
        // Verify foreground text pixels differ from pure background (0x28, 0x1f, 0x1f, 0xff in BGRA).
        let (chunks, _) = buf.as_chunks::<4>();
        let fg_pixels = chunks
            .iter()
            .filter(|px| px[0] != 0x28 || px[1] != 0x1f || px[2] != 0x1f)
            .count();
        assert!(fg_pixels > 50, "expected shaped Vietnamese/Emoji pixels");
        renderer.trim_caches(true, &HashSet::new());
        assert!(!renderer.has_rich_text_engine());
    }

    #[test]
    fn theme_icon_decodes_svg_via_resvg_lazily_and_clears_on_trim() {
        let dir = std::env::temp_dir().join(format!("kaze-ui-svg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let svg_path = dir.join("sample.svg");
        std::fs::write(
            &svg_path,
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><circle cx='12' cy='12' r='10' fill='#ff3322'/></svg>",
        )
        .expect("write svg");

        let mut renderer = Renderer::new("sans-serif");
        assert_eq!(renderer.theme_icon_cache_len(), 0);
        let mut spec = make_spec(vec![PaintCmd::theme_icon(
            Rect::new(10.0, 10.0, 28.0, 28.0),
            svg_path.to_string_lossy().into_owned(),
            Color::rgba(255, 255, 255, 255),
            None,
        )]);
        spec.background = Color::TRANSPARENT;
        spec.border_width = 0.0;
        let mut buf = vec![0u8; 240 * 60 * 4];
        renderer.render_spec(&spec, 240, 60, 1, &mut buf);
        assert_eq!(renderer.theme_icon_cache_len(), 1);

        // Center (24, 24) in BGRA must show red fill from SVG.
        let idx = (24 * 240 + 24) * 4;
        assert!(
            buf[idx + 2] > 200 && buf[idx] < 60,
            "expected SVG red fill, got {:?}",
            &buf[idx..idx + 4]
        );

        renderer.trim_caches(true, &HashSet::new());
        assert_eq!(renderer.theme_icon_cache_len(), 0);

        // Zero saturation must produce neutral grayscale even when app_icon_colorize is active.
        let mut gray_spec = make_spec(vec![PaintCmd::ThemeIcon {
            rect: Rect::new(10.0, 10.0, 28.0, 28.0),
            name: svg_path.to_string_lossy().into_owned(),
            fallback_color: Color::rgba(255, 255, 255, 255),
            fallback_kind: None,
            saturation: 0.0,
            colorize: Some(Color::rgba(64, 140, 240, 255)),
            shadow: false,
        }]);
        gray_spec.background = Color::TRANSPARENT;
        gray_spec.border_width = 0.0;
        let mut gray_buf = vec![0u8; 240 * 60 * 4];
        renderer.render_spec(&gray_spec, 240, 60, 1, &mut gray_buf);
        let gpx = &gray_buf[idx..idx + 4];
        let max_diff = gpx[0].abs_diff(gpx[1]).max(gpx[1].abs_diff(gpx[2]));
        assert!(
            max_diff <= 2,
            "expected neutral grayscale when saturation=0.0, got {gpx:?}"
        );

        renderer.trim_caches(true, &HashSet::new());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cjk_notifies_with_real_glyphs_when_noto_cjk_is_installed() {
        if !std::path::Path::new(ARCH_CJK_FONT).is_file() {
            eprintln!("install noto-fonts-cjk to exercise CJK pixels");
            return;
        }
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let mut draw = |text: &str| {
            let spec = make_spec(vec![PaintCmd::RichText {
                rect: Rect::new(8.0, 8.0, 224.0, 44.0),
                text: text.into(),
                color: Color::rgba(255, 255, 255, 255),
                size: 18.0,
                bold: true,
                align: TextAlign::Left,
                max_lines: 1,
            }]);
            let mut buf = vec![0; 240 * 60 * 4];
            renderer.render_spec(&spec, 240, 60, 1, &mut buf);
            buf
        };
        let tofu = draw("\u{fffd}\u{fffd}\u{fffd}");
        let han = draw("\u{6f22}\u{5b57}\u{6587}");
        let kana = draw("\u{304b}\u{306a}\u{8a9e}");
        let hangul = draw("\u{c548}\u{b155}\u{d558}\u{c138}\u{c694}");
        for rendered in [&han, &kana, &hangul] {
            assert!(rendered
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[0] > 0x60));
            assert_ne!(*rendered, tofu);
        }
        assert_ne!(han, draw("\u{5c71}\u{6c34}\u{98a8}"));
    }

    #[test]
    fn notch_pill_renders_concave_ears_with_transparent_lower_outer_corners() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let mut spec = make_spec(vec![PaintCmd::NotchPill {
            rect: Rect::new(0.0, 0.0, 240.0, 44.0),
            bottom_radius: 18.0,
            flare_radius: 12.0,
            fill: Color::rgba(0x1f, 0x1f, 0x28, 0xff),
            stroke: None,
            stroke_width: 0.0,
            specular: Color::TRANSPARENT,
        }]);
        spec.height = 44;
        spec.background = Color::TRANSPARENT;
        spec.border_width = 0.0;
        let mut buf = vec![0u8; 240 * 44 * 4];
        renderer.render_spec(&spec, 240, 44, 1, &mut buf);

        // Center of notch body must be opaque.
        let center_idx = (22 * 240 + 120) * 4;
        assert_eq!(buf[center_idx + 3], 255);
        // Bottom-left outside the flare (x=2, y=38) must remain transparent.
        let outside_idx = (38 * 240 + 2) * 4;
        assert_eq!(buf[outside_idx + 3], 0);
    }

    #[test]
    fn accessibility_font_scale_redraws_text_and_bar_numbers_in_place() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let mut draw = |scale_factor| {
            assert!(renderer.set_accessibility(scale_factor, true));
            assert!(!renderer.set_accessibility(scale_factor, true));
            let mut spec = make_spec(vec![
                PaintCmd::TabularText {
                    rect: Rect::new(4.0, 4.0, 120.0, 24.0),
                    text: "12:34".into(),
                    color: Color::rgba(0xdc, 0xd7, 0xba, 0xff),
                    size: 14.0,
                    bold: true,
                    align: TextAlign::Left,
                },
                PaintCmd::RichText {
                    rect: Rect::new(4.0, 30.0, 220.0, 26.0),
                    text: "Ti\u{1ebf}ng Vi\u{1ec7}t".into(),
                    color: Color::rgba(0xdc, 0xd7, 0xba, 0xff),
                    size: 14.0,
                    bold: false,
                    align: TextAlign::Left,
                    max_lines: 1,
                },
            ]);
            spec.border_width = 0.0;
            let mut buf = vec![0u8; 240 * 60 * 4];
            renderer.render_spec(&spec, 240, 60, 1, &mut buf);
            assert!(buf[0] >= 0xb0, "high contrast draws a border");
            buf
        };
        let small = draw(0.75);
        let large = draw(2.0);
        let row = 240 * 4;
        assert_ne!(small[4 * row..28 * row], large[4 * row..28 * row]);
        assert_ne!(small[30 * row..56 * row], large[30 * row..56 * row]);
    }

    #[test]
    fn text_input_field_renders_bidi_selection_and_preedit_without_panic() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let spec = make_spec(vec![PaintCmd::TextInputField {
            rect: Rect::new(8.0, 14.0, 224.0, 28.0),
            text: "Xin ch\u{e0}o \u{645}\u{631}\u{62d}\u{628}\u{627} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466} 123".into(),
            preedit: "\u{111}ang".into(),
            cursor_byte: 4,
            selection: Some((0, 3)),
            placeholder: "Type...".into(),
            password_mode: false,
            color: Color::rgba(0xdc, 0xd7, 0xba, 0xff),
            preedit_color: Color::rgba(0x7e, 0x9c, 0xd8, 0xff),
            selection_color: Color::rgba(0x2d, 0x4f, 0x67, 0xc0),
            placeholder_color: Color::rgba(0x72, 0x71, 0x69, 0xff),
            size: 13.5,
        }]);
        let mut buf = vec![0u8; 240 * 60 * 4];
        renderer.render_spec(&spec, 240, 60, 1, &mut buf);
        let (chunks, _) = buf.as_chunks::<4>();
        assert!(chunks.iter().any(|px| px[3] == 255 && px[0] != 0x28));
    }

    #[test]
    fn tabular_digits_keep_identical_pixel_width_across_varying_numbers() {
        let mut renderer = Renderer::new("DejaVu Sans");
        assert_eq!(
            renderer.measure_tabular_width("11:11:11", 13.0, true),
            renderer.measure_tabular_width("23:58:58", 13.0, true)
        );
        assert_eq!(
            renderer.measure_tabular_width("11%", 13.0, false),
            renderer.measure_tabular_width("98%", 13.0, false)
        );
    }

    #[test]
    fn transformed_group_styled_image_and_concave_corner_render_without_rb_swap_or_panic() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        // Pure red premul RGBA pixel (R=255, G=0, B=0, A=255)
        let red_px: std::sync::Arc<[u8]> = std::sync::Arc::from([255, 0, 0, 255].repeat(16));
        let mut spec = make_spec(vec![
            PaintCmd::StyledImage {
                rect: Rect::new(10.0, 10.0, 24.0, 24.0),
                width: 4,
                height: 4,
                rgba_premul: red_px,
                saturation: 1.0,
                colorize: None,
                shadow: true,
                opacity: 1.0,
                rotation_deg: 45.0,
                flip_x: true,
                flip_y: false,
            },
            PaintCmd::TransformedGroup {
                rect: Rect::new(60.0, 10.0, 40.0, 40.0),
                scale: 0.92,
                rotation_deg: 30.0,
                flip_x: true,
                flip_y: true,
                opacity: 0.9,
                commands: vec![PaintCmd::RoundedRect {
                    rect: Rect::new(4.0, 4.0, 32.0, 32.0),
                    radius: 4.0,
                    fill: Some(Color::rgba(0x20, 0x80, 0xe0, 0xff)),
                    stroke: None,
                    stroke_width: 0.0,
                }],
            },
            // Zero/degenerate group must never panic
            PaintCmd::TransformedGroup {
                rect: Rect::new(0.0, 0.0, 0.0, 0.0),
                scale: 1.0,
                rotation_deg: f32::NAN,
                flip_x: false,
                flip_y: false,
                opacity: 1.0,
                commands: vec![],
            },
            PaintCmd::ConcaveCorner {
                corner: CornerPos::TopLeft,
                radius: 12.0,
                color: Color::rgba(0, 0, 0, 255),
            },
        ]);
        spec.background = Color::TRANSPARENT;
        spec.border_width = 0.0;
        let mut buf = vec![0u8; 240 * 60 * 4];
        renderer.render_spec(&spec, 240, 60, 1, &mut buf);

        // Center of rotated red StyledImage (x=22, y=22) in BGRA must have R > B
        let idx = (22 * 240 + 22) * 4;
        assert!(
            buf[idx + 2] > 200 && buf[idx] < 40,
            "expected red channel preserved, got {:?}",
            &buf[idx..idx + 4]
        );
        // Top-left pixel (0,0) of ConcaveCorner must be opaque black, (11,11) transparent
        assert_eq!(buf[3], 255);
        assert_eq!(buf[(11 * 240 + 11) * 4 + 3], 0);
    }

    #[test]
    fn single_line_rich_text_and_text_input_center_vertically() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let mean_fg_y = |cmd: PaintCmd, renderer: &mut Renderer| -> f32 {
            let mut spec = make_spec(vec![cmd]);
            spec.border_width = 0.0;
            let mut buf = vec![0u8; 240 * 60 * 4];
            renderer.render_spec(&spec, 240, 60, 1, &mut buf);
            let (mut sum_y, mut cnt) = (0.0f64, 0u64);
            for y in 0..60 {
                for x in 0..240 {
                    let i = (y * 240 + x) * 4;
                    if buf[i] != 0x28 || buf[i + 1] != 0x1f || buf[i + 2] != 0x1f {
                        sum_y += y as f64;
                        cnt += 1;
                    }
                }
            }
            assert!(cnt > 10, "expected rendered glyph pixels");
            (sum_y / cnt as f64) as f32
        };

        let btn_y = mean_fg_y(
            PaintCmd::RichText {
                rect: Rect::new(20.0, 10.0, 160.0, 40.0),
                text: "Log in".into(),
                color: Color::rgba(255, 255, 255, 255),
                size: 13.0,
                bold: true,
                align: TextAlign::Center,
                max_lines: 1,
            },
            &mut renderer,
        );
        assert!(
            (btn_y - 30.0).abs() <= 4.0,
            "expected button label vertically centered near y=30, got {btn_y}"
        );

        let pwd_y = mean_fg_y(
            PaintCmd::TextInputField {
                rect: Rect::new(20.0, 10.0, 160.0, 40.0),
                text: "******".into(),
                preedit: String::new(),
                cursor_byte: 18,
                selection: None,
                placeholder: String::new(),
                password_mode: true,
                color: Color::rgba(255, 255, 255, 255),
                preedit_color: Color::rgba(122, 162, 247, 255),
                selection_color: Color::rgba(45, 79, 103, 192),
                placeholder_color: Color::rgba(114, 113, 105, 255),
                size: 15.0,
            },
            &mut renderer,
        );
        assert!(
            (pwd_y - 30.0).abs() <= 4.0,
            "expected password bullets vertically centered near y=30, got {pwd_y}"
        );
    }

    #[test]
    fn rich_text_defers_emoji_and_rtl_until_needed_and_reuses_base_font_paths() {
        let mut renderer = Renderer::new("JetBrainsMono Nerd Font");
        let ascii_spec = make_spec(vec![PaintCmd::RichText {
            rect: Rect::new(4.0, 4.0, 180.0, 28.0),
            text: "dmenu item Vi\u{1ec7}t".into(),
            color: Color::rgba(255, 255, 255, 255),
            size: 13.0,
            bold: false,
            align: TextAlign::Left,
            max_lines: 1,
        }]);
        let mut buf = vec![0u8; 240 * 60 * 4];
        renderer.render_spec(&ascii_spec, 240, 60, 1, &mut buf);
        assert!(renderer.rich_base_fonts.is_some());
        let rt = renderer.rich_text.as_ref().expect("rich text initialized");
        assert!(!rt.emoji_checked);
        assert!(!rt.rtl_checked);
        assert!(!rt.cjk_checked);

        // Dropping rich_text on popup close keeps cached base font paths so reopen avoids fc-match.
        renderer.trim_caches(true, &HashSet::new());
        assert!(renderer.rich_text.is_none());
        assert!(renderer.rich_base_fonts.is_some());

        let intl_spec = make_spec(vec![PaintCmd::RichText {
            rect: Rect::new(4.0, 4.0, 180.0, 28.0),
            text: "\u{645}\u{631}\u{62d}\u{628}\u{627} \u{1f680}".into(),
            color: Color::rgba(255, 255, 255, 255),
            size: 13.0,
            bold: false,
            align: TextAlign::Left,
            max_lines: 1,
        }]);
        renderer.render_spec(&intl_spec, 240, 60, 1, &mut buf);
        let rt2 = renderer
            .rich_text
            .as_ref()
            .expect("rich text reinitialized");
        assert!(rt2.emoji_checked);
        assert!(rt2.rtl_checked);
    }

    #[test]
    fn static_mono_medium_draws_more_ink_than_regular() {
        if !FsPath::new(ARCH_CASKAYDIA_REGULAR).is_file()
            || !FsPath::new(ARCH_CASKAYDIA_SEMIBOLD).is_file()
        {
            return;
        }
        let mut renderer = Renderer::new("CaskaydiaCove Nerd Font");
        let mut coverage = |weight| {
            let font = renderer
                .select_fast_font(FastFace {
                    family: FastFamily::Mono,
                    weight,
                })
                .expect("static mono face");
            let font = font.as_font_ref().expect("valid mono font");
            rasterize_glyph(&font, font.glyph_id('8'), 12.0)
                .alpha
                .into_iter()
                .map(u32::from)
                .sum::<u32>()
        };
        assert!(coverage(FontWeight::Medium) > coverage(FontWeight::Regular));
        assert!(!renderer.has_rich_text_engine());
    }

    #[test]
    fn variable_sans_weight_and_reload_produce_distinct_glyphs() {
        let mut renderer = Renderer::with_fonts("CaskaydiaCove Nerd Font", "Rubik", "Rubik");
        let draw_sample = |r: &mut Renderer, bold: bool| {
            let mut spec = make_spec(vec![PaintCmd::TabularText {
                rect: Rect::new(4.0, 4.0, 140.0, 40.0),
                text: "12:34".into(),
                color: Color::rgba(255, 255, 255, 255),
                size: 24.0,
                bold,
                align: TextAlign::Center,
            }]);
            spec.border_width = 0.0;
            let mut buf = vec![0u8; 160 * 48 * 4];
            r.render_spec(&spec, 160, 48, 1, &mut buf);
            buf
        };
        let reg = draw_sample(&mut renderer, false);
        let bold = draw_sample(&mut renderer, true);
        assert_ne!(reg, bold);
        assert!(!renderer.reload_fonts_if_needed("CaskaydiaCove Nerd Font", "Rubik", "Rubik"));
        assert!(renderer.reload_fonts_if_needed(
            "CaskaydiaCove Nerd Font",
            "Rubik",
            "CaskaydiaCove Nerd Font"
        ));
        let clock_mono = draw_sample(&mut renderer, true);
        assert_ne!(bold, clock_mono);
    }
}
