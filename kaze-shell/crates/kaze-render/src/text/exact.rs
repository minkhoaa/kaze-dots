use cosmic_text::{
    Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping,
    Style, SwashCache, Weight, Wrap,
};
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FontKey {
    pub size_q: u32,
    pub scale_q: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FontMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub logical_height: f32,
    pub cap_height: f32,
    pub cap_top: f32,
    pub cap_bottom: f32,
}

pub fn is_single_pua_scalar(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    let value = u32::from(ch);
    (chars.next().is_none()
        && ((0xe000..=0xf8ff).contains(&value)
            || (0xf0000..=0xffffd).contains(&value)
            || (0x100000..=0x10fffd).contains(&value)))
    .then_some(ch)
}

#[derive(Clone, Debug)]
pub struct TextSpec {
    pub text: String,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub scale: f32,
    pub max_width: Option<f32>,
    pub max_lines: u32,
    pub wrap: bool,
    pub word_wrap: bool,
    pub ellipsis: bool,
    pub single_pua_ink_center: bool,
}

impl Default for TextSpec {
    fn default() -> Self {
        Self {
            text: String::new(),
            font_family: String::new(),
            font_size: 14.0,
            font_weight: 600,
            italic: false,
            scale: 1.0,
            max_width: None,
            max_lines: 0,
            wrap: false,
            word_wrap: true,
            ellipsis: false,
            single_pua_ink_center: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeasuredText {
    pub width: f32,
    pub height: f32,
    pub logical_height: f32,
    pub ascent: f32,
    pub descent: f32,
    pub cap_height: f32,
    pub ink_left: f32,
    pub ink_top: f32,
    pub ink_width: f32,
    pub ink_height: f32,
    pub line_count: usize,
    pub is_single_pua: bool,
}

pub fn cap_centered_baseline(box_height: f32, cap_height: f32, fallback_ascent: f32) -> f32 {
    if cap_height > 0.0 {
        (box_height + cap_height) * 0.5
    } else {
        fallback_ascent
    }
}

pub fn single_pua_layout(box_w: f32, _box_h: f32, m: &MeasuredText) -> (f32, f32, f32) {
    let resolved_box_h = m.logical_height.max(m.ink_height).round();
    let baseline = -m.ink_top + (resolved_box_h - m.ink_height) * 0.5;
    let x = (box_w - m.ink_width) * 0.5 - m.ink_left;
    (x, baseline, resolved_box_h)
}

pub fn glyph_ink_origin(
    box_w: f32,
    box_h: f32,
    ink_l: f32,
    ink_t: f32,
    ink_r: f32,
    ink_b: f32,
) -> (f32, f32) {
    (
        box_w * 0.5 - (ink_l + ink_r) * 0.5,
        box_h * 0.5 - (ink_t + ink_b) * 0.5,
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RasterizedRun {
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub is_rgba: bool,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy)]
struct InkBounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

const MAX_TEXT_RASTER_DIM: i64 = 8192;
const MAX_TEXT_RASTER_BYTES: usize = 16 * 1024 * 1024;

fn normalize_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.01, 16.0)
    } else {
        1.0
    }
}

fn sanitize_box_dim(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 65536.0)
    } else {
        0.0
    }
}

impl InkBounds {
    fn center_offset(self, width: f32, height: f32) -> (f32, f32) {
        glyph_ink_origin(
            width,
            height,
            self.left as f32,
            self.top as f32,
            self.right as f32,
            self.bottom as f32,
        )
    }

    fn include(&mut self, x: i32, y: i32) {
        self.left = self.left.min(x);
        self.top = self.top.min(y);
        self.right = self.right.max(x.saturating_add(1));
        self.bottom = self.bottom.max(y.saturating_add(1));
    }

    fn at(x: i32, y: i32) -> Self {
        Self {
            left: x,
            top: y,
            right: x.saturating_add(1),
            bottom: y.saturating_add(1),
        }
    }
}

#[derive(Default)]
struct SystemFont {
    family: String,
    size_px: Option<f32>,
}

impl SystemFont {
    fn read() -> Self {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
        config_dir.map_or_else(Self::default, |dir| Self::read_from(&dir))
    }

    fn read_from(config_dir: &Path) -> Self {
        ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"]
            .into_iter()
            .filter_map(|name| std::fs::read_to_string(config_dir.join(name)).ok())
            .find_map(|ini| Self::from_gtk_ini(&ini))
            .unwrap_or_default()
    }

    fn from_gtk_ini(ini: &str) -> Option<Self> {
        let mut settings = false;
        let mut value = None;
        for line in ini.lines().map(str::trim) {
            if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                settings = section == "Settings";
            } else if let Some((_, name)) = line
                .split_once('=')
                .filter(|(key, _)| settings && key.trim() == "gtk-font-name")
            {
                value = Some(name.trim());
            }
        }
        let name = value?;
        let name = name.split(['#', ';']).next().unwrap_or(name).trim();
        let name = name
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| name.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(name)
            .trim();
        if name.is_empty() {
            return None;
        }
        let (raw_family, size_px) = name
            .rsplit_once(char::is_whitespace)
            .and_then(|(family, size)| {
                let (size, factor) = size
                    .strip_suffix("px")
                    .map_or((size, 96.0 / 72.0), |px| (px, 1.0));
                let px = size.parse::<f32>().ok()? * factor;
                (px.is_finite() && px > 0.0)
                    .then_some((family.trim_end(), Some(px.clamp(6.0, 96.0))))
            })
            .unwrap_or((name, None));
        let family = strip_pango_style_tokens(raw_family);
        Some(Self {
            family: family.to_owned(),
            size_px,
        })
    }
}

fn strip_pango_style_tokens(raw: &str) -> &str {
    let mut cur = raw.trim();
    while let Some((head, tail)) = cur.rsplit_once(char::is_whitespace) {
        let lower = tail.to_ascii_lowercase();
        let is_style = matches!(
            lower.as_str(),
            "regular"
                | "normal"
                | "bold"
                | "semibold"
                | "semi-bold"
                | "demibold"
                | "demi-bold"
                | "extrabold"
                | "extra-bold"
                | "ultrabold"
                | "ultra-bold"
                | "black"
                | "heavy"
                | "medium"
                | "light"
                | "extralight"
                | "extra-light"
                | "ultralight"
                | "ultra-light"
                | "thin"
                | "italic"
                | "oblique"
                | "condensed"
                | "expanded"
                | "semi-condensed"
                | "semi-expanded"
        );
        if is_style && !head.trim().is_empty() {
            cur = head.trim_end();
        } else {
            break;
        }
    }
    cur
}

const FONT_METRICS_CACHE_CAP: usize = 64;
const MEASURE_CACHE_CAP: usize = 256;
const RASTER_CACHE_CAP: usize = 128;

struct LruCache<K, V> {
    capacity: usize,
    map: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K: Clone + Eq + Hash, V> LruCache<K, V> {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn get(&mut self, key: &K) -> Option<&V> {
        if !self.map.contains_key(key) {
            return None;
        }
        if let Some(pos) = self.order.iter().position(|entry| entry == key) {
            if let Some(moved) = self.order.remove(pos) {
                self.order.push_back(moved);
            }
        }
        self.map.get(key)
    }

    fn insert(&mut self, key: K, value: V) {
        if self.capacity == 0 {
            return;
        }
        if self.map.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|entry| entry == &key) {
                if let Some(moved) = self.order.remove(pos) {
                    self.order.push_back(moved);
                }
            }
            self.map.insert(key, value);
            return;
        }
        while self.map.len() >= self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.map.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }

    fn trim_to(&mut self, max_len: usize) {
        while self.map.len() > max_len {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.map.remove(&oldest);
        }
        self.map.shrink_to_fit();
        self.order.shrink_to_fit();
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct MeasureCacheKey {
    text: String,
    family: String,
    weight: u16,
    italic: bool,
    size_q: u32,
    scale_q: u32,
    max_width_q: Option<u32>,
    max_lines: u32,
    wrap: bool,
    word_wrap: bool,
    ellipsis: bool,
    single_pua_ink_center: bool,
    system_font_sig: Option<(String, Option<u32>)>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct RasterCacheKey {
    text: String,
    family: String,
    weight: u16,
    italic: bool,
    size_q: u32,
    scale_q: u32,
    max_width_q: Option<u32>,
    box_w_q: u32,
    box_h_q: u32,
    align: u8,
    baseline_mode: u8,
    max_lines: u32,
    wrap: bool,
    word_wrap: bool,
    ellipsis: bool,
    single_pua_ink_center: bool,
    color_u32: u32,
    system_font_sig: Option<(String, Option<u32>)>,
}

type SystemFontSig = Option<(String, Option<u32>)>;
type FontMetricsKey = (String, u16, bool, FontKey, SystemFontSig);

pub struct ExactTextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    swash_ops: u32,
    font_metrics: LruCache<FontMetricsKey, FontMetrics>,
    measure_cache: LruCache<MeasureCacheKey, MeasuredText>,
    raster_cache: LruCache<RasterCacheKey, RasterizedRun>,
    system_font: SystemFont,
}

impl Default for ExactTextEngine {
    fn default() -> Self {
        Self::new()
    }
}

fn canonical_ui_family(name: &str) -> &str {
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case("googlesansflex") {
        "Google Sans Flex"
    } else {
        trimmed
    }
}

fn is_thin_or_variable_ui_family(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "inter variable" | "adwaita sans" | "cantarell"
    )
}

fn is_monospace_ui_family(db: &cosmic_text::fontdb::Database, name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case("monospace") {
        return true;
    }
    db.query(&cosmic_text::fontdb::Query {
        families: &[Family::Name(trimmed)],
        ..Default::default()
    })
    .and_then(|id| db.face(id))
    .is_some_and(|face| face.monospaced)
}

impl ExactTextEngine {
    pub fn new() -> Self {
        let mut font_system = FontSystem::new();
        super::configure_default_families(font_system.db_mut());
        let mut system_font = SystemFont::read();
        let canonical = canonical_ui_family(&system_font.family).to_owned();
        if canonical != system_font.family {
            system_font.family = canonical;
        }
        let reject_system_family = !system_font.family.is_empty()
            && (is_thin_or_variable_ui_family(&system_font.family)
                || is_monospace_ui_family(font_system.db(), &system_font.family)
                || (!matches!(system_font.family.as_str(), "sans-serif" | "serif")
                    && font_system
                        .db()
                        .query(&cosmic_text::fontdb::Query {
                            families: &[Family::Name(system_font.family.as_str())],
                            ..Default::default()
                        })
                        .is_none()));
        if reject_system_family {
            system_font.family.clear();
            system_font.size_px = None;
        }
        Self {
            font_system,
            swash_cache: SwashCache::new(),
            swash_ops: 0,
            font_metrics: LruCache::new(FONT_METRICS_CACHE_CAP),
            measure_cache: LruCache::new(MEASURE_CACHE_CAP),
            raster_cache: LruCache::new(RASTER_CACHE_CAP),
            system_font,
        }
    }

    pub fn cache_lengths(&self) -> (usize, usize, usize) {
        (
            self.measure_cache.len(),
            self.raster_cache.len(),
            self.font_metrics.len(),
        )
    }

    pub fn trim_idle(&mut self) {
        self.raster_cache.trim_to(16);
        self.measure_cache.trim_to(64);
        if self.swash_ops > 0 {
            self.swash_cache = SwashCache::new();
            self.swash_ops = 0;
        }
        let has_shared_faces = self
            .font_system
            .db()
            .faces()
            .any(|face| matches!(face.source, cosmic_text::fontdb::Source::SharedFile(..)));
        if has_shared_faces {
            let empty = FontSystem::new_with_locale_and_db(
                String::new(),
                cosmic_text::fontdb::Database::new(),
            );
            let prev = std::mem::replace(&mut self.font_system, empty);
            let (locale, mut db) = prev.into_locale_and_db();
            let shared_ids: Vec<_> = db
                .faces()
                .filter(|face| matches!(face.source, cosmic_text::fontdb::Source::SharedFile(..)))
                .map(|face| face.id)
                .collect();
            for id in shared_ids {
                db.make_face_data_unshared(id);
            }
            self.font_system = FontSystem::new_with_locale_and_db(locale, db);
        }
    }

    fn system_font_sig(&self, family: &str) -> Option<(String, Option<u32>)> {
        if family.trim().is_empty() {
            Some((
                self.system_font.family.clone(),
                self.system_font.size_px.map(quantize_64),
            ))
        } else {
            None
        }
    }

    pub fn system_text_scale(&self) -> f32 {
        self.system_font.size_px.unwrap_or(14.0) / 14.0
    }

    pub fn measure_font(
        &mut self,
        family: &str,
        size: f32,
        weight: u16,
        italic: bool,
        scale: f32,
    ) -> FontMetrics {
        let scale = normalize_scale(scale);
        let key = font_key(size, scale);
        let cache_key = (
            family.to_owned(),
            weight,
            italic,
            key,
            self.system_font_sig(family),
        );
        if let Some(found) = self.font_metrics.get(&cache_key) {
            return *found;
        }
        let spec = TextSpec {
            text: "H".to_owned(),
            font_family: family.to_owned(),
            font_size: size,
            font_weight: weight,
            italic,
            scale,
            ..TextSpec::default()
        };
        let buffer = self.shape(&spec, None);
        let divisor = scale;
        let fallback_size = if size.is_finite() {
            size.clamp(1.0, 512.0)
        } else {
            14.0
        };
        let (baseline, ascent, height) = buffer.layout_runs().next().map_or(
            (0.0, fallback_size * 0.8 * divisor, fallback_size * divisor),
            |run| (run.line_y, run.line_y - run.line_top, run.line_height),
        );
        let bounds = self.ink_bounds(&buffer, 1);
        let cap_top = bounds.map_or(0.0, |ink| (ink.top as f32 - baseline) / divisor);
        let cap_bottom = bounds.map_or(0.0, |ink| (ink.bottom as f32 - baseline) / divisor);
        let metrics = FontMetrics {
            ascent: ascent / divisor,
            descent: (height - ascent) / divisor,
            logical_height: height / divisor,
            cap_height: (-cap_top).max(0.0),
            cap_top,
            cap_bottom,
        };
        self.font_metrics.insert(cache_key, metrics);
        metrics
    }

    pub fn measure_text(&mut self, spec: &TextSpec) -> MeasuredText {
        let scale = normalize_scale(spec.scale);
        let measure_key = MeasureCacheKey {
            text: spec.text.clone(),
            family: spec.font_family.clone(),
            weight: spec.font_weight,
            italic: spec.italic,
            size_q: quantize_64(spec.font_size),
            scale_q: quantize_64(scale),
            max_width_q: spec
                .max_width
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(quantize_64),
            max_lines: spec.max_lines,
            wrap: spec.wrap,
            word_wrap: spec.word_wrap,
            ellipsis: spec.ellipsis,
            single_pua_ink_center: spec.single_pua_ink_center,
            system_font_sig: self.system_font_sig(&spec.font_family),
        };
        if let Some(cached) = self.measure_cache.get(&measure_key) {
            return *cached;
        }
        let buffer = self.shape(
            spec,
            spec.max_width
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(|w| w * scale),
        );
        let cap = self.measure_font(
            &spec.font_family,
            spec.font_size,
            spec.font_weight,
            spec.italic,
            scale,
        );
        let mut width = 0.0_f32;
        let mut height = 0.0;
        let mut run_count = 0;
        for run in buffer.layout_runs().take(line_limit(spec)) {
            width = width.max(run.line_w / scale);
            height = (run.line_top + run.line_height) / scale;
            run_count += 1;
        }
        let baseline = buffer.layout_runs().next().map_or(0.0, |run| run.line_y);
        let bounds = self.ink_bounds(&buffer, line_limit(spec));
        let measured = MeasuredText {
            width: width.ceil(),
            height,
            logical_height: height,
            ascent: cap.ascent,
            descent: cap.descent,
            cap_height: cap.cap_height,
            ink_left: bounds.map_or(0.0, |b| b.left as f32 / scale),
            ink_top: bounds.map_or(0.0, |b| (b.top as f32 - baseline) / scale),
            ink_width: bounds.map_or(0.0, |b| (b.right - b.left) as f32 / scale),
            ink_height: bounds.map_or(0.0, |b| (b.bottom - b.top) as f32 / scale),
            line_count: run_count,
            is_single_pua: spec.single_pua_ink_center && is_single_pua_scalar(&spec.text).is_some(),
        };
        self.measure_cache.insert(measure_key, measured);
        measured
    }

    pub fn measure_cursor_x(&mut self, spec: &TextSpec, byte_index: usize) -> f32 {
        let buffer = self.shape(spec, None);
        let target = byte_index.min(spec.text.len());
        let mut x = 0.0;
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                if glyph.end <= target {
                    x = glyph.x + glyph.w;
                }
            }
        }
        x / normalize_scale(spec.scale)
    }

    pub fn nearest_cursor_x(
        &mut self,
        spec: &TextSpec,
        stops: impl IntoIterator<Item = usize>,
        pointer_x: f32,
    ) -> usize {
        let buffer = self.shape(spec, None);
        let mut glyphs: Vec<_> = buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter())
            .enumerate()
            .map(|(order, glyph)| (glyph.end, order, glyph.x + glyph.w))
            .collect();
        glyphs.sort_unstable_by_key(|&(end, _, _)| end);

        let scale = normalize_scale(spec.scale);
        let mut next = 0;
        let mut last_order = None;
        let mut x = 0.0;
        stops
            .into_iter()
            .map(|stop| {
                let target = stop.min(spec.text.len());
                while let Some(&(end, order, glyph_x)) = glyphs.get(next) {
                    if end > target {
                        break;
                    }
                    if last_order.is_none_or(|last| order > last) {
                        last_order = Some(order);
                        x = glyph_x;
                    }
                    next += 1;
                }
                (stop, (x / scale - pointer_x).abs())
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map_or(0, |(stop, _)| stop)
    }

    pub fn rasterize_text(
        &mut self,
        spec: &TextSpec,
        box_w: f32,
        box_h: f32,
        align: u8,
        baseline_mode: u8,
        color: crate::core::styles::ColorF,
    ) -> RasterizedRun {
        let scale = normalize_scale(spec.scale);
        let clean_box_w = sanitize_box_dim(box_w);
        let clean_box_h = sanitize_box_dim(box_h);
        let color_u32 = pack_color_u32(color);
        let raster_key = RasterCacheKey {
            text: spec.text.clone(),
            family: spec.font_family.clone(),
            weight: spec.font_weight,
            italic: spec.italic,
            size_q: quantize_64(spec.font_size),
            scale_q: quantize_64(scale),
            max_width_q: spec
                .max_width
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(quantize_64),
            box_w_q: quantize_64(clean_box_w),
            box_h_q: quantize_64(clean_box_h),
            align,
            baseline_mode,
            max_lines: spec.max_lines,
            wrap: spec.wrap,
            word_wrap: spec.word_wrap,
            ellipsis: spec.ellipsis,
            single_pua_ink_center: spec.single_pua_ink_center,
            color_u32,
            system_font_sig: self.system_font_sig(&spec.font_family),
        };
        if let Some(cached) = self.raster_cache.get(&raster_key) {
            return cached.clone();
        }
        let box_w = clean_box_w * scale;
        let box_h = clean_box_h * scale;
        let buffer = self.shape(
            spec,
            spec.max_width
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(|w| w * scale),
        );
        let line_y = buffer.layout_runs().next().map_or(0.0, |run| run.line_y);
        let center_ink = spec.single_pua_ink_center && is_single_pua_scalar(&spec.text).is_some();
        let base = Color::rgba(
            (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            255,
        );
        let mut pixels = Vec::new();
        let mut bounds = None;
        let mut is_rgba = false;
        self.visit_ink(
            &buffer,
            (box_w, if center_ink { 0 } else { align }),
            line_limit(spec),
            base,
            |x, y, color| {
                let [r, g, b, a] = color.as_rgba();
                is_rgba |= (r, g, b) != (base.r(), base.g(), base.b());
                include_pixel(&mut bounds, x, y);
                pixels.push((x, y, [r, g, b, a]));
            },
        );
        let Some(ink) = bounds else {
            let empty = RasterizedRun::default();
            self.raster_cache.insert(raster_key, empty.clone());
            return empty;
        };
        let (x_offset, y_offset) = if center_ink {
            ink.center_offset(box_w, box_h)
        } else {
            let y = match baseline_mode {
                0..=2 => {
                    let metrics = self.measure_font(
                        &spec.font_family,
                        spec.font_size,
                        spec.font_weight,
                        spec.italic,
                        scale,
                    );
                    let cap_height = metrics.cap_height * scale;
                    if baseline_mode == 2 {
                        if cap_height > 0.0 {
                            (box_h - cap_height) * 0.5 - ink.top as f32
                        } else {
                            ink.center_offset(box_w, box_h).1
                        }
                    } else {
                        cap_centered_baseline(box_h, cap_height, metrics.ascent * scale) - line_y
                    }
                }
                _ => 0.0,
            };
            (0.0, y)
        };
        let width_i64 = i64::from(ink.right) - i64::from(ink.left);
        let height_i64 = i64::from(ink.bottom) - i64::from(ink.top);
        let channels = if is_rgba { 4usize } else { 1usize };
        let Some(byte_len) = (width_i64 > 0
            && height_i64 > 0
            && width_i64 <= MAX_TEXT_RASTER_DIM
            && height_i64 <= MAX_TEXT_RASTER_DIM)
            .then(|| {
                usize::try_from(width_i64)
                    .ok()?
                    .checked_mul(usize::try_from(height_i64).ok()?)?
                    .checked_mul(channels)
            })
            .flatten()
            .filter(|&len| len <= MAX_TEXT_RASTER_BYTES)
        else {
            let empty = RasterizedRun::default();
            self.raster_cache.insert(raster_key, empty.clone());
            return empty;
        };
        let width = width_i64 as u32;
        let height = height_i64 as u32;
        let mut data = vec![0_u8; byte_len];
        let color_a = if color.a.is_finite() {
            color.a.clamp(0.0, 1.0)
        } else {
            0.0
        };
        for (x, y, rgba) in pixels {
            let dx = i64::from(x) - i64::from(ink.left);
            let dy = i64::from(y) - i64::from(ink.top);
            if dx < 0 || dy < 0 || dx >= width_i64 || dy >= height_i64 {
                continue;
            }
            let index = (dy as usize * width as usize + dx as usize) * channels;
            if is_rgba {
                let alpha = (f32::from(rgba[3]) * color_a).round() as u16;
                for (dst, src) in data[index..index + 4]
                    .iter_mut()
                    .zip([rgba[0], rgba[1], rgba[2], 255])
                {
                    *dst = ((u16::from(src) * alpha + u16::from(*dst) * (255 - alpha) + 127) / 255)
                        as u8;
                }
            } else {
                data[index] = data[index].max(rgba[3]);
            }
        }
        let snap = |v: f32| if v.is_finite() { v.round() as i32 } else { 0 };
        let run = RasterizedRun {
            width,
            height,
            offset_x: ink.left.saturating_add(snap(x_offset)),
            offset_y: ink.top.saturating_add(snap(y_offset)),
            is_rgba,
            data,
        };
        self.raster_cache.insert(raster_key, run.clone());
        run
    }

    fn ink_bounds(&mut self, buffer: &Buffer, limit: usize) -> Option<InkBounds> {
        let mut bounds = None;
        self.visit_ink(
            buffer,
            (0.0, 0),
            limit,
            Color::rgb(255, 255, 255),
            |x, y, _| {
                include_pixel(&mut bounds, x, y);
            },
        );
        bounds
    }

    fn visit_ink(
        &mut self,
        buffer: &Buffer,
        (width, align): (f32, u8),
        limit: usize,
        color: Color,
        mut visit: impl FnMut(i32, i32, Color),
    ) {
        self.swash_ops = self.swash_ops.wrapping_add(1);
        if self.swash_ops >= 1024 {
            self.swash_cache = SwashCache::new();
            self.swash_ops = 0;
        }
        let mut prev_line_i: Option<usize> = None;
        for run in buffer.layout_runs().take(limit) {
            let is_soft_wrap = prev_line_i == Some(run.line_i);
            prev_line_i = Some(run.line_i);
            let leading_ws = if is_soft_wrap && align == 0 {
                run.glyphs
                    .iter()
                    .take_while(|g| {
                        run.text
                            .get(g.start..g.end)
                            .is_some_and(|s| !s.is_empty() && s.chars().all(char::is_whitespace))
                    })
                    .map(|g| g.w)
                    .sum::<f32>()
            } else {
                0.0
            };
            let free = width - (run.line_w - leading_ws);
            let x = match align {
                1 => (free * 0.5).round(),
                2 => free.round(),
                _ => -leading_ws,
            };
            for glyph in run.glyphs {
                let physical = glyph.physical((x, run.line_y), 1.0);
                self.swash_cache.with_pixels(
                    &mut self.font_system,
                    physical.cache_key,
                    glyph.color_opt.unwrap_or(color),
                    |dx, dy, pixel| {
                        if pixel.a() > 0 {
                            visit(
                                physical.x.saturating_add(dx),
                                physical.y.saturating_add(dy),
                                pixel,
                            );
                        }
                    },
                );
            }
        }
    }

    fn shape(&mut self, spec: &TextSpec, width: Option<f32>) -> Buffer {
        let text_scale = if spec.font_family.trim().is_empty() {
            self.system_text_scale()
        } else {
            1.0
        };
        let font_size = if spec.font_size.is_finite() {
            spec.font_size.clamp(1.0, 512.0)
        } else {
            14.0
        };
        let scale = normalize_scale(spec.scale);
        let size = (font_size * text_scale * scale).max(1.0);
        let line_height = (size * 1.25).max(1.0);
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(size, line_height));
        buffer.set_wrap(if spec.wrap {
            if spec.word_wrap {
                Wrap::WordOrGlyph
            } else {
                Wrap::Glyph
            }
        } else {
            Wrap::None
        });
        let height = line_height * line_limit(spec) as f32;
        if spec.ellipsis && width.is_some() && (!spec.wrap || spec.max_lines > 0) {
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Height(height)));
        }
        buffer.set_size(width.filter(|w| *w > 0.0), Some(height));
        let family = match spec.font_family.trim() {
            "" => self.system_font.family.as_str(),
            family => family,
        };
        let family = canonical_ui_family(family);
        let family = match family {
            "" | "sans-serif" => Family::SansSerif,
            "serif" => Family::Serif,
            "monospace" => Family::Monospace,
            family if is_thin_or_variable_ui_family(family) => Family::SansSerif,
            family => {
                let exists = self
                    .font_system
                    .db()
                    .query(&cosmic_text::fontdb::Query {
                        families: &[Family::Name(family)],
                        ..Default::default()
                    })
                    .is_some();
                if exists {
                    Family::Name(family)
                } else {
                    Family::SansSerif
                }
            }
        };
        let attrs = Attrs::new()
            .family(family)
            .weight(Weight(spec.font_weight))
            .style(if spec.italic {
                Style::Italic
            } else {
                Style::Normal
            });
        buffer.set_text(&spec.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        buffer
    }
}

fn line_limit(spec: &TextSpec) -> usize {
    if spec.max_lines == 0 {
        500
    } else {
        spec.max_lines.min(500) as usize
    }
}

fn include_pixel(bounds: &mut Option<InkBounds>, x: i32, y: i32) {
    match bounds {
        Some(bounds) => bounds.include(x, y),
        None => *bounds = Some(InkBounds::at(x, y)),
    }
}

fn quantize_64(value: f32) -> u32 {
    if value.is_finite() {
        (value.clamp(0.0, 65536.0) * 64.0 + 0.5) as u32
    } else {
        0
    }
}

fn pack_color_u32(color: crate::core::styles::ColorF) -> u32 {
    let clamp8 = |v: f32| -> u32 {
        if v.is_finite() {
            (v.clamp(0.0, 1.0) * 255.0).round() as u32
        } else {
            0
        }
    };
    (clamp8(color.r) << 24) | (clamp8(color.g) << 16) | (clamp8(color.b) << 8) | clamp8(color.a)
}

fn font_key(size: f32, scale: f32) -> FontKey {
    FontKey {
        size_q: quantize_64(size),
        scale_q: quantize_64(scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batched_cursor_hit_matches_individually_measured_stops() {
        let mut engine = ExactTextEngine::new();
        for text in [
            "",
            "Office ffi + fi",
            "\u{110}\u{e3} s\u{1eed}a r\u{1ed3}i",
            "a\u{0301} \u{1f388} \u{754c}",
            "abc \u{5d0}\u{5d1}\u{5d2} def",
            "\u{645}\u{631}\u{62d}\u{628}\u{627}",
        ] {
            for scale in [1.0, 1.25, 2.0] {
                let spec = TextSpec {
                    text: text.into(),
                    font_family: "DejaVu Sans".into(),
                    scale,
                    ..TextSpec::default()
                };
                let stops: Vec<_> = text
                    .char_indices()
                    .map(|(i, _)| i)
                    .chain(std::iter::once(text.len()))
                    .collect();
                let xs: Vec<_> = stops
                    .iter()
                    .map(|&stop| engine.measure_cursor_x(&spec, stop))
                    .collect();
                let probes = [-10.0, 15.75, 1200.0]
                    .into_iter()
                    .chain(xs.iter().copied())
                    .chain(xs.windows(2).map(|p| (p[0] + p[1]) * 0.5));
                for x in probes {
                    let expected = stops
                        .iter()
                        .copied()
                        .zip(&xs)
                        .min_by(|(_, a), (_, b)| (**a - x).abs().total_cmp(&(**b - x).abs()))
                        .expect("at least the zero stop")
                        .0;
                    assert_eq!(
                        engine.nearest_cursor_x(&spec, stops.iter().copied(), x),
                        expected,
                        "{text:?}, {scale}x, pointer {x}"
                    );
                }
            }
        }
    }

    #[test]
    fn pua_scalar_ranges() {
        assert!(is_single_pua_scalar("\u{e000}").is_some());
        assert!(is_single_pua_scalar("\u{f8ff}").is_some());
        assert!(is_single_pua_scalar("\u{f0000}").is_some());
        assert!(is_single_pua_scalar("\u{ffffd}").is_some());
        assert!(is_single_pua_scalar("\u{100000}").is_some());
        assert!(is_single_pua_scalar("\u{10fffd}").is_some());
        assert!(is_single_pua_scalar("ab").is_none());
        assert!(is_single_pua_scalar("A").is_none());
    }

    #[test]
    fn cap_baseline_math() {
        assert!((cap_centered_baseline(20.0, 8.0, 7.0) - 14.0).abs() < 0.001);
        assert_eq!(cap_centered_baseline(20.0, 0.0, 7.0), 7.0);
    }

    #[test]
    fn glyph_origin_math() {
        let (x, y) = glyph_ink_origin(40.0, 30.0, 2.0, -8.0, 18.0, 12.0);
        assert!((x - 10.0).abs() < 0.001);
        assert!((y - 13.0).abs() < 0.001);
    }

    #[test]
    fn gtk_font_name_keeps_multiword_family_and_converts_points() {
        let ini = "[Ignored]\ngtk-font-name=Serif 40\n[Settings]\n gtk-font-name = \"JetBrainsMono Nerd Font 10\"\n";
        let system_font = SystemFont::from_gtk_ini(ini).expect("GTK font");
        assert_eq!(system_font.family, "JetBrainsMono Nerd Font");
        assert!((system_font.size_px.expect("font size") - 40.0 / 3.0).abs() < 0.001);
        let mut engine = ExactTextEngine::new();
        engine.system_font = system_font;
        assert!((engine.system_text_scale() - (40.0 / 3.0) / 14.0).abs() < 0.001);
        assert_eq!(
            SystemFont::from_gtk_ini("[Settings]\ngtk-font-name=Sans 13px")
                .expect("absolute font")
                .size_px,
            Some(13.0)
        );
    }

    #[test]
    fn system_text_scale_applies_only_to_default_family() {
        let mut engine = ExactTextEngine::new();
        engine.system_font =
            SystemFont::from_gtk_ini("[Settings]\ngtk-font-name=monospace 10").expect("GTK font");
        let spec = TextSpec {
            text: "No entries in the clipboard history.".to_owned(),
            ..TextSpec::default()
        };
        let explicit = TextSpec {
            font_family: "monospace".to_owned(),
            ..spec.clone()
        };
        let scaled_explicit = TextSpec {
            font_size: 14.0 * engine.system_text_scale(),
            ..explicit.clone()
        };
        assert!((scaled_explicit.font_size - 40.0 / 3.0).abs() < 0.001);
        let scaled = engine.measure_text(&spec);
        assert_eq!(scaled, engine.measure_text(&scaled_explicit));
        assert!(scaled.width > 0.0 && scaled.width < engine.measure_text(&explicit).width);
    }

    #[test]
    fn shaped_text_has_metrics_and_centered_cap_ink() {
        let mut engine = ExactTextEngine::new();
        let white = crate::core::styles::ColorF::white();
        for scale in [1.0, 1.5, 2.0] {
            let mut spec = TextSpec {
                text: "Theme".to_owned(),
                scale,
                ..TextSpec::default()
            };
            let measured = engine.measure_text(&spec);
            assert_eq!(measured.line_count, 1);
            assert!(measured.width > 0.0 && measured.cap_height > 0.0);
            assert!(engine.measure_cursor_x(&spec, 3) > 0.0);
            spec.text = "H".to_owned();
            for baseline_mode in 0..=2 {
                let run = engine.rasterize_text(&spec, 50.0, 24.0, 1, baseline_mode, white);
                assert!(run.data.iter().any(|a| *a > 0));
                let center_y = run.offset_y as f32 + run.height as f32 * 0.5;
                assert!((center_y - 12.0 * scale).abs() <= 1.0, "{center_y}");
            }
        }
    }

    #[test]
    fn multiline_alignment_uses_each_lines_advance() {
        let mut engine = ExactTextEngine::new();
        let spec = TextSpec {
            text: "TALL\nT".to_owned(),
            ..TextSpec::default()
        };
        let white = crate::core::styles::ColorF::white();
        let run = |engine: &mut ExactTextEngine, align| {
            let raster = engine.rasterize_text(&spec, 100.0, 70.0, align, 3, white);
            let stride = raster.width as usize;
            let right = |rows: std::ops::Range<usize>| {
                raster
                    .data
                    .chunks_exact(stride)
                    .enumerate()
                    .filter(|(y, _)| rows.contains(&(*y + raster.offset_y as usize)))
                    .filter_map(|(_, row)| row.iter().rposition(|a| *a > 0))
                    .max()
                    .expect("line has ink") as i32
                    + raster.offset_x
            };
            (raster.offset_y, right(0..18), right(18..40))
        };
        let (top, first, second) = run(&mut engine, 2);
        assert!(top < 10, "multiline text must stay top-aligned");
        assert!((first - second).abs() <= 2);
        let (_, first, second) = run(&mut engine, 1);
        assert!(first - second > 5);
    }

    #[test]
    fn material_icons_center_ink_even_in_tight_boxes() {
        let mut masks = Vec::new();
        for name in [
            "x",
            "search",
            "power",
            "chevron-down",
            "home",
            "volume",
            "bell",
            "kaze-shell",
        ] {
            assert!(crate::icons::has_icon_glyph(name), "missing icon: {name}");
            for size in [24.0, 17.0, 16.0, 6.0] {
                let run =
                    crate::icons::rasterize_icon_mask(name, 16.0, 1.0, size, size).expect(name);
                assert!(!run.is_rgba);
                assert!(run.width > 0 && run.height > 0);
                assert!(run.data.iter().any(|a| *a > 0));
                let center_x = run.offset_x as f32 + run.width as f32 * 0.5;
                let center_y = run.offset_y as f32 + run.height as f32 * 0.5;
                assert!(
                    (center_x - size * 0.5).abs() <= 0.6,
                    "{name}@{size}: center_x={center_x}"
                );
                assert!(
                    (center_y - size * 0.5).abs() <= 0.6,
                    "{name}@{size}: center_y={center_y}"
                );
                if size == 24.0 {
                    assert!(!masks.contains(&run.data), "duplicate icon: {name}");
                    masks.push(run.data);
                }
            }
        }
    }

    #[test]
    fn unconstrained_wrap_has_five_hundred_line_cap() {
        let mut engine = ExactTextEngine::new();
        let spec = TextSpec {
            text: (0..700).map(|_| "x\n").collect(),
            wrap: true,
            ..TextSpec::default()
        };
        assert!(engine.measure_text(&spec).line_count <= 500);
    }

    #[test]
    fn ellipsis_truncates_long_text() {
        let mut engine = ExactTextEngine::new();
        let spec = TextSpec {
            text: "one two three four five six".to_owned(),
            font_size: 12.0,
            max_width: Some(24.0),
            max_lines: 1,
            wrap: true,
            ellipsis: true,
            ..TextSpec::default()
        };
        let measured = engine.measure_text(&spec);
        assert!(measured.line_count <= 1);
        assert!(measured.width.is_finite());
    }

    #[test]
    fn bounded_lru_caches_enforce_capacities_and_promote_hits() {
        let mut engine = ExactTextEngine::new();
        let white = crate::core::styles::ColorF::white();
        for i in 0..550 {
            let spec = TextSpec {
                text: format!("measure-{i}"),
                font_size: 12.0,
                ..TextSpec::default()
            };
            let first = engine.measure_text(&spec);
            let second = engine.measure_text(&spec);
            assert_eq!(first, second);
        }
        for i in 0..290 {
            let spec = TextSpec {
                text: format!("raster-{i}"),
                font_size: 12.0,
                ..TextSpec::default()
            };
            let first = engine.rasterize_text(&spec, 120.0, 24.0, 0, 0, white);
            let second = engine.rasterize_text(&spec, 120.0, 24.0, 0, 0, white);
            assert_eq!(first, second);
        }
        for i in 0..80 {
            let _ = engine.measure_font("sans-serif", 10.0 + i as f32 * 0.25, 400, false, 1.0);
        }
        assert_eq!(
            engine.cache_lengths(),
            (MEASURE_CACHE_CAP, RASTER_CACHE_CAP, FONT_METRICS_CACHE_CAP)
        );

        let hot = TextSpec {
            text: "measure-40".to_owned(),
            font_size: 12.0,
            ..TextSpec::default()
        };
        let _ = engine.measure_text(&hot);
        assert_eq!(
            engine.measure_cache.order.back().map(|k| k.text.as_str()),
            Some("measure-40")
        );
        for i in 600..650 {
            let spec = TextSpec {
                text: format!("evict-{i}"),
                font_size: 12.0,
                ..TextSpec::default()
            };
            let _ = engine.measure_text(&spec);
        }
        assert!(engine
            .measure_cache
            .order
            .iter()
            .any(|k| k.text == "measure-40"));
        assert_eq!(engine.cache_lengths().0, MEASURE_CACHE_CAP);
    }

    #[test]
    fn trim_idle_trims_caches_and_preserves_subsequent_rasterization() {
        let mut engine = ExactTextEngine::new();
        let white = crate::core::styles::ColorF::white();
        for i in 0..200 {
            let spec = TextSpec {
                text: format!("idle-trim-{i}"),
                font_size: 12.0,
                ..TextSpec::default()
            };
            let _ = engine.measure_text(&spec);
            let _ = engine.rasterize_text(&spec, 120.0, 24.0, 0, 0, white);
        }
        assert!(engine.cache_lengths().0 > 128);
        assert!(engine.cache_lengths().1 > 48);
        engine.trim_idle();
        assert!(engine.cache_lengths().0 <= 64);
        assert!(engine.cache_lengths().1 <= 16);
        assert!(
            !engine
                .font_system
                .db()
                .faces()
                .any(|face| matches!(face.source, cosmic_text::fontdb::Source::SharedFile(..))),
            "trim_idle must unmap shared font files"
        );
        let check = TextSpec {
            text: "AfterTrim".to_owned(),
            font_size: 12.0,
            ..TextSpec::default()
        };
        let measured = engine.measure_text(&check);
        assert!(measured.width > 0.0);
        let raster = engine.rasterize_text(&check, 120.0, 24.0, 0, 0, white);
        assert!(raster.data.iter().any(|a| *a > 0));
    }

    #[test]
    fn sans_serif_fallback_stays_proportional_across_weights() {
        let mut engine = ExactTextEngine::new();
        engine.system_font = SystemFont {
            family: "MissingFontFamilyXYZ".to_owned(),
            size_px: None,
        };
        for weight in [400_u16, 500, 600, 700] {
            let spec = TextSpec {
                text: "Thunar File Manager".to_owned(),
                font_weight: weight,
                ..TextSpec::default()
            };
            let buffer = engine.shape(&spec, Some(300.0));
            let glyph = buffer
                .layout_runs()
                .flat_map(|run| run.glyphs.iter())
                .next()
                .expect("shaped glyph");
            assert!(
                !engine.font_system.is_monospace(glyph.font_id),
                "weight {weight} resolved to monospace font"
            );
        }
    }

    #[test]
    fn default_ui_font_rejects_monospace_and_thin_variable_families_with_real_bold_weight() {
        let mut engine = ExactTextEngine::new();
        assert!(!is_monospace_ui_family(
            engine.font_system.db(),
            &engine.system_font.family
        ));
        assert!(!is_thin_or_variable_ui_family(&engine.system_font.family));

        for requested in ["", "Inter Variable", "Adwaita Sans", "Cantarell"] {
            for weight in [600_u16, 700] {
                let spec = TextSpec {
                    text: "123456 Wi-Fi Recording".to_owned(),
                    font_family: requested.to_owned(),
                    font_weight: weight,
                    ..TextSpec::default()
                };
                let buffer = engine.shape(&spec, Some(300.0));
                let glyph = buffer
                    .layout_runs()
                    .flat_map(|run| run.glyphs.iter())
                    .next()
                    .expect("shaped glyph");
                assert!(
                    !engine.font_system.is_monospace(glyph.font_id),
                    "family {requested:?} at weight {weight} resolved to monospace"
                );
            }
        }
    }

    #[test]
    fn bundled_google_sans_flex_renders_bold_variable_weight_and_vietnamese() {
        let font_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../assets/fonts/google-sans-flex/GoogleSansFlex-VariableFont_GRAD,ROND,opsz,slnt,wdth,wght.ttf");
        assert!(font_path.is_file(), "missing bundled Google Sans Flex font");

        let mut engine = ExactTextEngine::new();
        engine
            .font_system
            .db_mut()
            .load_font_file(&font_path)
            .expect("load Google Sans Flex");
        crate::text::configure_default_families(engine.font_system.db_mut());
        engine.system_font = SystemFont::default();

        let white = crate::core::styles::ColorF::white();
        let ink_sum = |engine: &mut ExactTextEngine, family: &str, weight: u16| -> u64 {
            let spec = TextSpec {
                text: "123456 Wi-Fi Recording Ti\u{1ebf}ng Vi\u{1ec7}t".to_owned(),
                font_family: family.to_owned(),
                font_size: 16.0,
                font_weight: weight,
                ..TextSpec::default()
            };
            let buffer = engine.shape(&spec, Some(400.0));
            for glyph in buffer.layout_runs().flat_map(|run| run.glyphs.iter()) {
                assert!(!engine.font_system.is_monospace(glyph.font_id));
                let face = engine.font_system.db().face(glyph.font_id).expect("face");
                assert!(
                    face.families
                        .iter()
                        .any(|(name, _)| name == "Google Sans Flex"),
                    "unexpected family: {:?}",
                    face.families
                );
            }
            let raster = engine.rasterize_text(&spec, 400.0, 32.0, 0, 0, white);
            raster.data.iter().map(|&a| u64::from(a)).sum()
        };

        let w400 = ink_sum(&mut engine, "", 400);
        let w600 = ink_sum(&mut engine, "", 600);
        let w700 = ink_sum(&mut engine, "", 700);
        assert!(
            w400 > 0 && w600 > w400 && w700 > w600,
            "{w400} < {w600} < {w700}"
        );
        let alias_700 = ink_sum(&mut engine, "GoogleSansFlex", 700);
        assert_eq!(alias_700, w700);
    }

    #[test]
    fn non_finite_scale_and_box_bounds_stay_consistent_and_never_overflow() {
        let mut engine = ExactTextEngine::new();
        let white = crate::core::styles::ColorF::white();
        let base_one = TextSpec {
            text: "Hello".to_owned(),
            font_size: 14.0,
            scale: 1.0,
            ..TextSpec::default()
        };
        let nan_scale = TextSpec {
            scale: f32::NAN,
            ..base_one.clone()
        };
        let inf_scale = TextSpec {
            scale: f32::INFINITY,
            ..base_one.clone()
        };
        assert_eq!(
            engine.measure_text(&nan_scale),
            engine.measure_text(&base_one)
        );
        assert_eq!(
            engine.measure_text(&inf_scale),
            engine.measure_text(&base_one)
        );
        let cursor_base = engine.measure_cursor_x(&base_one, 3);
        let cursor_inf = engine.measure_cursor_x(&inf_scale, 3);
        assert!((cursor_base - cursor_inf).abs() < 0.01);

        let run_inf_box = engine.rasterize_text(&inf_scale, f32::INFINITY, f32::NAN, 1, 0, white);
        assert!(run_inf_box.width <= MAX_TEXT_RASTER_DIM as u32);
        assert!(run_inf_box.height <= MAX_TEXT_RASTER_DIM as u32);
        assert!(run_inf_box.data.len() <= MAX_TEXT_RASTER_BYTES);

        let huge_scale = TextSpec {
            scale: 64.0,
            ..base_one.clone()
        };
        let max_scale = TextSpec {
            scale: 16.0,
            ..base_one
        };
        assert_eq!(
            engine.measure_text(&huge_scale),
            engine.measure_text(&max_scale)
        );
    }
}
