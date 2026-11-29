use ab_glyph::{point, Font, FontRef, ScaleFont};
use cosmic_text::{
    fontdb, Align as CosmicAlign, Attrs, Buffer as CosmicBuffer, Family, FontSystem, Metrics,
    Shaping, SwashCache, SwashContent, Weight, Wrap,
};
use kaze_core::{
    resolve_icon_path, system_icon_kind, Color, CornerPos, IconKind, PaintCmd, Rect, SurfaceSpec,
    TextAlign,
};
use memmap2::Mmap;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path as FsPath, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tiny_skia::{
    BlendMode, Color as SkiaColor, FillRule, FilterQuality, LineCap, LineJoin, Paint, Path,
    PathBuilder, Pixmap, PixmapMut, PixmapPaint, Rect as SkiaRect, Stroke, Transform,
};

const KAPPA: f32 = 0.552_284_8;
const ARCH_CJK_FONT: &str = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";
const ARCH_NOTO_REGULAR: &str = "/usr/share/fonts/noto/NotoSans-Regular.ttf";
const ARCH_NOTO_BOLD: &str = "/usr/share/fonts/noto/NotoSans-Bold.ttf";
const ARCH_JETBRAINS_REGULAR: &str = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf";
const ARCH_JETBRAINS_BOLD: &str = "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf";
const ARCH_EMOJI_FONT: &str = "/usr/share/fonts/noto/NotoColorEmoji.ttf";
const ARCH_ARABIC_FONT: &str = "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf";
const ARCH_HEBREW_FONT: &str = "/usr/share/fonts/noto/NotoSansHebrew-Regular.ttf";
const ARCH_DEJAVU_REGULAR: &str = "/usr/share/fonts/TTF/DejaVuSans.ttf";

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

fn resolve_rich_base_font_paths(font_hint: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |p: PathBuf| {
        if seen.insert(p.clone()) {
            paths.push(p);
        }
    };

    if let Some(p) = resolve_static_or_fc(ARCH_NOTO_REGULAR, "Noto Sans") {
        push(p);
    }
    if let Some(p) = resolve_static_or_fc(ARCH_NOTO_BOLD, "Noto Sans:weight=bold") {
        push(p);
    }
    if let Some(p) = resolve_static_or_fc(ARCH_JETBRAINS_REGULAR, "JetBrainsMono Nerd Font") {
        push(p);
    }
    if FsPath::new(ARCH_JETBRAINS_BOLD).is_file() {
        push(PathBuf::from(ARCH_JETBRAINS_BOLD));
    }
    let hint_trimmed = font_hint.trim();
    if !hint_trimmed.is_empty()
        && !hint_trimmed.eq_ignore_ascii_case("Noto Sans")
        && !hint_trimmed.eq_ignore_ascii_case("JetBrainsMono Nerd Font")
    {
        if let Some(p) = resolve_font_path(hint_trimmed) {
            push(p);
        }
    }
    if paths.is_empty() && FsPath::new(ARCH_DEJAVU_REGULAR).is_file() {
        paths.push(PathBuf::from(ARCH_DEJAVU_REGULAR));
    }
    paths
}

/// Read-only memory-mapped TTF/OTF font: zero eager outline unpacking and shared
/// clean file-backed pages so Nerd Fonts add <1 MiB PSS at T0.
struct MmappedFont {
    mmap: Mmap,
}

impl MmappedFont {
    fn open(path: &PathBuf) -> Option<Self> {
        let file = File::open(path).ok()?;
        // SAFETY: system font files under `/usr/share/fonts` are immutable read-only assets.
        let mmap = unsafe { Mmap::map(&file).ok()? };
        FontRef::try_from_slice(&mmap).ok()?;
        Some(Self { mmap })
    }

    fn as_font_ref(&self) -> Option<FontRef<'_>> {
        FontRef::try_from_slice(&self.mmap).ok()
    }
}

struct CachedGlyph {
    width: usize,
    height: usize,
    offset_x: f32,
    offset_y: f32,
    advance: f32,
    alpha: Vec<u8>,
}

/// Lazily initialized `cosmic-text` engine restricted to an explicit small font list
/// (no full-system font scan) for Vietnamese HarfBuzz shaping and Color Emoji bitmaps.
struct RichTextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    cjk_checked: bool,
    emoji_checked: bool,
    rtl_checked: bool,
}

impl RichTextEngine {
    fn from_paths(font_hint: &str, base_paths: &[PathBuf]) -> Self {
        let mut db = fontdb::Database::new();
        for path in base_paths {
            let _ = db.load_font_file(path);
        }
        db.set_sans_serif_family("Noto Sans");
        db.set_monospace_family(font_hint);

        Self {
            font_system: FontSystem::new_with_locale_and_db("en-US".to_string(), db),
            swash_cache: SwashCache::new(),
            cjk_checked: false,
            emoji_checked: false,
            rtl_checked: false,
        }
    }

    fn ensure_scripts(&mut self, text: &str) {
        self.ensure_cjk(text);
        self.ensure_emoji(text);
        self.ensure_rtl(text);
    }

    fn ensure_cjk(&mut self, text: &str) {
        if self.cjk_checked || !contains_cjk(text) {
            return;
        }
        self.cjk_checked = true;
        // Map the collection only on demand; never scan or load CJK fonts for idle Latin UI.
        if let Some(path) = resolve_static_or_fc(ARCH_CJK_FONT, "Noto Sans CJK SC:charset=4e00") {
            let _ = self.font_system.db_mut().load_font_file(path);
        }
    }

    fn ensure_emoji(&mut self, text: &str) {
        if self.emoji_checked || !contains_emoji(text) {
            return;
        }
        self.emoji_checked = true;
        // Avoid reading the 11 MiB NotoColorEmoji.ttf during plain ASCII/Latin popup opens.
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

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        rect: Rect,
        text: &str,
        color: Color,
        px_size: f32,
        bold: bool,
        align: TextAlign,
        max_lines: u8,
        scale: f32,
    ) {
        let rx = rect.x * scale;
        let ry = rect.y * scale;
        let rw = (rect.w * scale).max(1.0);
        let rh = (rect.h * scale).max(1.0);
        let line_height = (px_size * 1.32).max(px_size + 2.0);
        self.ensure_scripts(text);

        let mut buffer =
            CosmicBuffer::new(&mut self.font_system, Metrics::new(px_size, line_height));
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(Some(rw), Some(rh));

        let mut attrs = Attrs::new().family(Family::SansSerif);
        if bold {
            attrs = attrs.weight(Weight::BOLD);
        }
        let cosmic_align = match align {
            TextAlign::Left => CosmicAlign::Left,
            TextAlign::Center => CosmicAlign::Center,
            TextAlign::Right => CosmicAlign::Right,
        };
        buffer.set_text(text, &attrs, Shaping::Advanced, Some(cosmic_align));
        buffer.shape_until_scroll(&mut self.font_system, false);

        let pm_w = pixmap.width() as i32;
        let pm_h = pixmap.height() as i32;
        let clip_x0 = rx.floor() as i32;
        let clip_y0 = ry.floor() as i32;
        let clip_x1 = (rx + rw).ceil() as i32;
        let clip_y1 = (ry + rh).ceil() as i32;
        let data = pixmap.data_mut();

        let limit = if max_lines == 0 {
            usize::MAX
        } else {
            usize::from(max_lines)
        };
        let y_off = if limit == 1 {
            ((rh - line_height) * 0.5).max(0.0)
        } else {
            0.0
        };

        for (line_idx, run) in buffer.layout_runs().enumerate() {
            if line_idx >= limit {
                break;
            }
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((rx, ry + y_off + run.line_y), 1.0);
                let Some(image) = self
                    .swash_cache
                    .get_image_uncached(&mut self.font_system, physical.cache_key)
                else {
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
                                blend_pixel_premul(data, (py * pm_w + px) as usize * 4, color, cov);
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
                                blend_pixel_premul(data, (py * pm_w + px) as usize * 4, color, cov);
                            }
                        }
                    }
                }
            }
        }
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
        scale: f32,
    ) {
        let rx = rect.x * scale;
        let ry = rect.y * scale;
        let rw = (rect.w * scale).max(1.0);
        let rh = (rect.h * scale).max(1.0);
        let line_height = (px_size * 1.32).max(px_size + 2.0);
        let y_off = ((rh - line_height) * 0.5).max(0.0);
        let caret_h = line_height.min((rh - 4.0 * scale).max(6.0));
        let caret_y = ry + ((rh - caret_h) * 0.5).max(2.0 * scale);

        if text.is_empty() && preedit.is_empty() {
            if !placeholder.is_empty() {
                self.draw(
                    pixmap,
                    rect,
                    placeholder,
                    placeholder_color,
                    px_size,
                    false,
                    TextAlign::Left,
                    1,
                    scale,
                );
            }
            if let Some(caret) = SkiaRect::from_xywh(rx, caret_y, (2.0 * scale).max(1.0), caret_h) {
                let mut paint = Paint::default();
                paint.set_color(to_skia_color(color));
                pixmap.fill_rect(caret, &paint, Transform::identity(), None);
            }
            return;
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
                display.push('•');
            }
            if sel_start_orig == safe_cursor {
                d_sel_s = display.len();
            }
            if sel_end_orig == safe_cursor {
                d_sel_e = display.len();
            }
            pre_start_disp = display.len();
            for _ in preedit.chars() {
                display.push('•');
            }
            pre_end_disp = display.len();
            let post_base = display.len();
            for (rel_idx, _) in text[safe_cursor..].char_indices() {
                let orig = safe_cursor + rel_idx;
                if orig == sel_start_orig {
                    d_sel_s = post_base + rel_idx * '•'.len_utf8();
                }
                if orig == sel_end_orig {
                    d_sel_e = display.len();
                }
                display.push('•');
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
        buffer.set_size(Some(rw * 4.0), Some(rh));

        let attrs = Attrs::new().family(Family::SansSerif);
        buffer.set_text(&display, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let pm_w = pixmap.width() as i32;
        let pm_h = pixmap.height() as i32;
        let clip_x0 = rx.floor() as i32;
        let clip_y0 = ry.floor() as i32;
        let clip_x1 = (rx + rw).ceil() as i32;
        let clip_y1 = (ry + rh).ceil() as i32;

        // First pass: selection highlights & preedit underlines + compute visual caret X.
        let mut caret_x = rx;
        if let Some(run) = buffer.layout_runs().next() {
            let baseline_y = ry + y_off + run.line_y;
            let caret_target = pre_end_disp;
            for glyph in run.glyphs.iter() {
                let gx = rx + glyph.x;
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
                            (baseline_y + 2.0 * scale).min(ry + rh - 2.0),
                            gw.min(max_w),
                            (1.5 * scale).max(1.0),
                        ) {
                            let mut paint = Paint::default();
                            paint.set_color(to_skia_color(preedit_color));
                            pixmap.fill_rect(ur, &paint, Transform::identity(), None);
                        }
                    }
                }
                if glyph.end <= caret_target {
                    caret_x = (gx + gw).min(rx + rw - 2.0 * scale);
                }
            }
        }

        // Second pass: rasterize shaped glyphs with color discrimination for preedit.
        let data = pixmap.data_mut();
        if let Some(run) = buffer.layout_runs().next() {
            for glyph in run.glyphs.iter() {
                let is_preedit = !preedit.is_empty()
                    && glyph.start >= pre_start_disp
                    && glyph.end <= pre_end_disp;
                let glyph_color = if is_preedit { preedit_color } else { color };
                let physical = glyph.physical((rx, ry + y_off + run.line_y), 1.0);
                let Some(image) = self
                    .swash_cache
                    .get_image_uncached(&mut self.font_system, physical.cache_key)
                else {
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
                                    blend_pixel_premul(
                                        data,
                                        (py * pm_w + px) as usize * 4,
                                        glyph_color,
                                        cov,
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
                                    blend_pixel_premul(
                                        data,
                                        (py * pm_w + px) as usize * 4,
                                        glyph_color,
                                        cov,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        // Third pass: draw vertical caret bar.
        if let Some(caret) = SkiaRect::from_xywh(
            caret_x.clamp(rx, (rx + rw - 2.0).max(rx)),
            caret_y,
            (2.0 * scale).max(1.0),
            caret_h,
        ) {
            let mut paint = Paint::default();
            paint.set_color(to_skia_color(color));
            pixmap.fill_rect(caret, &paint, Transform::identity(), None);
        }
    }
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
    regular_font: Option<MmappedFont>,
    bold_font: Option<MmappedFont>,
    glyph_cache: HashMap<(bool, char, u16), CachedGlyph>,
    theme_icon_cache: HashMap<(String, u32), CachedThemeIcon>,
    theme_icon_use_seq: u64,
    rich_base_fonts: Option<Vec<PathBuf>>,
    rich_text: Option<RichTextEngine>,
    font_scale: f32,
    high_contrast: bool,
}

impl Renderer {
    pub fn new(font_hint: &str) -> Self {
        let regular_font = load_system_font(font_hint, false);
        let bold_font = load_system_font(font_hint, true);
        Self {
            font_hint: font_hint.to_string(),
            regular_font,
            bold_font,
            glyph_cache: HashMap::new(),
            theme_icon_cache: HashMap::new(),
            theme_icon_use_seq: 0,
            rich_base_fonts: None,
            rich_text: None,
            font_scale: 1.0,
            high_contrast: false,
        }
    }

    fn rich_text_engine(&mut self) -> &mut RichTextEngine {
        let hint = &self.font_hint;
        let paths = self
            .rich_base_fonts
            .get_or_insert_with(|| resolve_rich_base_font_paths(hint));
        self.rich_text
            .get_or_insert_with(|| RichTextEngine::from_paths(hint, paths))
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
        let mut renderer = Self::new(&self.font_hint);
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
        if drop_rich_text {
            self.rich_text = None;
        } else if let Some(ref mut rt) = self.rich_text {
            rt.swash_cache = SwashCache::new();
        }
    }

    pub fn reload_font_if_needed(&mut self, font_hint: &str) {
        if self.font_hint == font_hint {
            return;
        }
        self.font_hint = font_hint.to_string();
        self.regular_font = load_system_font(font_hint, false);
        self.bold_font = load_system_font(font_hint, true);
        self.glyph_cache.clear();
        self.rich_base_fonts = None;
        self.rich_text = None;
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
        (px_w, px_h): (u32, u32),
        s: f32,
        out_argb8888: &mut [u8],
    ) {
        // Paint into the caller's buffer instead of retaining a second full-size raster.
        let len = u64::from(px_w) * u64::from(px_h);
        let pixels = usize::try_from(len).ok().and_then(|n| n.checked_mul(4));
        let Some(mut pixmap) = pixels
            .and_then(|n| out_argb8888.get_mut(..n))
            .and_then(|dst| PixmapMut::from_bytes(dst, px_w, px_h))
        else {
            out_argb8888.fill(0);
            return;
        };

        pixmap.fill(SkiaColor::TRANSPARENT);

        let w = px_w as f32;
        let h = px_h as f32;
        let radius = (spec.corner_radius * s).min(w * 0.5).min(h * 0.5);

        // Background frame
        if let Some(bg_path) = rounded_rect_path(0.0, 0.0, w, h, radius) {
            let mut paint = Paint::default();
            paint.set_color(to_skia_color(spec.background));
            paint.anti_alias = radius > 0.0;
            pixmap.fill_path(
                &bg_path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }

        // Border frame (inset by half stroke width so edges stay crisp and unclipped)
        let eff_border_w = if self.high_contrast && spec.background.a > 0 {
            spec.border_width.max(2.0)
        } else {
            spec.border_width
        };
        let eff_border_color = if self.high_contrast && spec.background.a > 0 {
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
            let bw = eff_border_w * s;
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

        // Extension paint commands
        self.render_commands(&mut pixmap, &spec.commands, s);

        // Convert tiny-skia premultiplied RGBA -> Wayland ARGB8888 (little-endian BGRA).
        for px in pixmap.data_mut().as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }

    fn render_commands(&mut self, pixmap: &mut PixmapMut<'_>, commands: &[PaintCmd], s: f32) {
        for cmd in commands {
            match cmd {
                PaintCmd::RoundedRect {
                    rect,
                    radius,
                    fill,
                    stroke,
                    stroke_width,
                } => {
                    let rx = rect.x * s;
                    let ry = rect.y * s;
                    let rw = rect.w * s;
                    let rh = rect.h * s;
                    let rr = (*radius * s).min(rw * 0.5).min(rh * 0.5);

                    if let Some(fill_col) = fill {
                        if let Some(path) = rounded_rect_path(rx, ry, rw, rh, rr) {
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
                            let sw = *stroke_width * s;
                            let inset = sw * 0.5;
                            if rw > sw && rh > sw {
                                if let Some(path) = rounded_rect_path(
                                    rx + inset,
                                    ry + inset,
                                    rw - sw,
                                    rh - sw,
                                    (rr - inset).max(0.0),
                                ) {
                                    let mut paint = Paint::default();
                                    paint.set_color(to_skia_color(*stroke_col));
                                    paint.anti_alias = rr > 0.0;
                                    let st = Stroke {
                                        width: sw,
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
                } => {
                    let rx = rect.x * s;
                    let ry = rect.y * s;
                    let rw = rect.w * s;
                    let rh = rect.h * s;
                    let br = (*bottom_radius * s).min(rh * 0.85).min(rw * 0.4);
                    let fr = (*flare_radius * s).min(rh * 0.5).min(rw * 0.25);
                    if let Some(path) = notch_pill_path(rx, ry, rw, rh, br, fr) {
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
                        if let Some(stroke_col) = stroke {
                            if *stroke_width > 0.0 {
                                let mut spaint = Paint::default();
                                spaint.set_color(to_skia_color(*stroke_col));
                                spaint.anti_alias = true;
                                let st = Stroke {
                                    width: *stroke_width * s,
                                    ..Stroke::default()
                                };
                                pixmap.stroke_path(
                                    &path,
                                    &spaint,
                                    &st,
                                    Transform::identity(),
                                    None,
                                );
                            }
                        }
                    }
                }
                PaintCmd::Circle {
                    cx,
                    cy,
                    radius,
                    fill,
                } => {
                    if let Some(path) = PathBuilder::from_circle(*cx * s, *cy * s, *radius * s) {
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
                    pb.move_to(*x1 * s, *y1 * s);
                    pb.line_to(*x2 * s, *y2 * s);
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(to_skia_color(*color));
                        paint.anti_alias = false;
                        let st = Stroke {
                            width: (*width * s).max(1.0),
                            ..Stroke::default()
                        };
                        pixmap.stroke_path(&path, &paint, &st, Transform::identity(), None);
                    }
                }
                PaintCmd::MonitorIcon {
                    rect,
                    color,
                    stroke_width,
                } => {
                    draw_icon(
                        pixmap,
                        IconKind::Display,
                        *rect,
                        *color,
                        *stroke_width,
                        None,
                        s,
                    );
                }
                PaintCmd::Icon {
                    rect,
                    kind,
                    color,
                    stroke_width,
                    level,
                } => {
                    draw_icon(pixmap, *kind, *rect, *color, *stroke_width, *level, s);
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
                    rotation_deg,
                    flip_x,
                    flip_y,
                    opacity,
                    commands: children,
                } => {
                    self.draw_transformed_group(
                        pixmap,
                        *rect,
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
                    draw_concave_corner(pixmap, *corner, *radius * s, *color);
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
                    let eff_size = (*size * self.font_scale * s)
                        .clamp(6.0 * s, (rect.h * s * 0.92).max(6.0 * s));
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
                    let eff_size = (*size * self.font_scale * s)
                        .clamp(6.0 * s, (rect.h * s * 0.92).max(6.0 * s));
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
                    let eff_size = (*size * self.font_scale * s)
                        .clamp(6.0 * s, (rect.h * s * 0.92).max(6.0 * s));
                    let engine = self.rich_text_engine();
                    engine.draw(
                        pixmap, *rect, text, *color, eff_size, *bold, *align, *max_lines, s,
                    );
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
                    let eff_size = (*size * self.font_scale * s)
                        .clamp(6.0 * s, (rect.h * s * 0.92).max(6.0 * s));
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
        s: f32,
    ) {
        if rect.w <= 0.5 || rect.h <= 0.5 {
            return;
        }
        let key = name.trim();
        if let Some(kind) = (!key.is_empty()).then(|| system_icon_kind(key)).flatten() {
            draw_icon(pixmap, kind, rect, fallback_color, 1.5, None, s);
            return;
        }
        let target_px = snap_icon_px(rect.w.max(rect.h), s);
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
            draw_icon(pixmap, kind, rect, fallback_color, 1.5, None, s);
            return;
        }

        let rx = rect.x * s;
        let ry = rect.y * s;
        let rw = rect.w * s;
        let rh = rect.h * s;
        let rr = (rw.min(rh) * 0.24).clamp(2.0 * s, 10.0 * s);
        if let Some(path) = rounded_rect_path(rx, ry, rw, rh, rr) {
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
                width: (1.0 * s).max(1.0),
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
        let text_sz = (rect.w.min(rect.h) * 0.46 * s).clamp(8.0 * s, 22.0 * s);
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

    #[allow(clippy::too_many_arguments)]
    fn draw_transformed_group(
        &mut self,
        parent: &mut PixmapMut<'_>,
        rect: Rect,
        rotation_deg: f32,
        flip_x: bool,
        flip_y: bool,
        opacity: f32,
        children: &[PaintCmd],
        s: f32,
    ) {
        if !rect.w.is_finite()
            || !rect.h.is_finite()
            || !rect.x.is_finite()
            || !rect.y.is_finite()
            || rect.w <= 0.5
            || rect.h <= 0.5
            || opacity <= 0.01
        {
            return;
        }
        let pw = (rect.w * s).ceil().clamp(1.0, 4096.0) as u32;
        let ph = (rect.h * s).ceil().clamp(1.0, 4096.0) as u32;
        let Some(mut local) = Pixmap::new(pw, ph) else {
            return;
        };
        local.fill(SkiaColor::TRANSPARENT);
        self.render_commands(&mut local.as_mut(), children, s);

        let cx = (rect.x + rect.w * 0.5) * s;
        let cy = (rect.y + rect.h * 0.5) * s;
        let sx = if flip_x { -1.0 } else { 1.0 };
        let sy = if flip_y { -1.0 } else { 1.0 };
        let rad = if rotation_deg.is_finite() {
            rotation_deg
        } else {
            0.0
        };
        let transform = Transform::from_translate(-(pw as f32) * 0.5, -(ph as f32) * 0.5)
            .post_scale(sx, sy)
            .post_rotate(rad)
            .post_translate(cx, cy);
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
            blend_mode: BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        parent.draw_pixmap(0, 0, local.as_ref(), &paint, transform, None);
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
        scale: f32,
    ) {
        let rx = rect.x * scale;
        let ry = rect.y * scale;
        let rw = rect.w * scale;
        let rh = rect.h * scale;

        if contains_cjk(text) {
            let engine = self.rich_text_engine();
            engine.draw(pixmap, rect, text, color, px_size, bold, align, 1, scale);
            return;
        }

        let font_available = if bold {
            self.bold_font.is_some() || self.regular_font.is_some()
        } else {
            self.regular_font.is_some()
        };

        if !font_available {
            draw_bitmap_fallback_text(pixmap, Rect::new(rx, ry, rw, rh), text, color, scale);
            return;
        }

        let size_key = (px_size * 4.0).round().clamp(16.0, 2000.0) as u16;
        let mut total_advance = 0.0f32;
        let mut ascent = px_size * 0.78;
        let mut descent = px_size * 0.22;

        if let Some(font) = self.select_font(bold).and_then(MmappedFont::as_font_ref) {
            let scaled = font.as_scaled(px_size);
            ascent = scaled.ascent();
            descent = (-scaled.descent()).max(0.0);
        }

        let mut digit_advance = 0.0f32;
        if tabular {
            for d in '0'..='9' {
                let key = (bold, d, size_key);
                if !self.glyph_cache.contains_key(&key) {
                    if let Some(cached) = self.rasterize_glyph(bold, d, px_size) {
                        if self.glyph_cache.len() > 256 {
                            self.glyph_cache.clear();
                        }
                        self.glyph_cache.insert(key, cached);
                    }
                }
                if let Some(g) = self.glyph_cache.get(&key) {
                    digit_advance = digit_advance.max(g.advance);
                }
            }
        }

        for ch in text.chars() {
            let key = (bold, ch, size_key);
            if !self.glyph_cache.contains_key(&key) {
                if let Some(cached) = self.rasterize_glyph(bold, ch, px_size) {
                    if self.glyph_cache.len() > 256 {
                        self.glyph_cache.clear();
                    }
                    self.glyph_cache.insert(key, cached);
                }
            }
            if let Some(g) = self.glyph_cache.get(&key) {
                if tabular && ch.is_ascii_digit() && digit_advance > 0.0 {
                    total_advance += digit_advance;
                } else {
                    total_advance += g.advance;
                }
            }
        }

        let text_height = (ascent + descent).max(px_size * 0.7);
        let mut pen_x = match align {
            TextAlign::Left => rx,
            TextAlign::Center => rx + (rw - total_advance) * 0.5,
            TextAlign::Right => rx + rw - total_advance,
        };
        let baseline_y = ry + (rh - text_height) * 0.5 + ascent;

        let pm_w = pixmap.width() as i32;
        let pm_h = pixmap.height() as i32;
        let data = pixmap.data_mut();

        for ch in text.chars() {
            let key = (bold, ch, size_key);
            let Some(g) = self.glyph_cache.get(&key) else {
                continue;
            };
            let cell_adv = if tabular && ch.is_ascii_digit() && digit_advance > 0.0 {
                digit_advance
            } else {
                g.advance
            };
            let cell_offset = (cell_adv - g.advance) * 0.5;
            let gx = (pen_x + cell_offset + g.offset_x).round() as i32;
            let gy = (baseline_y + g.offset_y).round() as i32;
            for row in 0..g.height {
                let py = gy + row as i32;
                if py < 0 || py >= pm_h {
                    continue;
                }
                for col in 0..g.width {
                    let px = gx + col as i32;
                    if px < 0 || px >= pm_w {
                        continue;
                    }
                    let cov = g.alpha[row * g.width + col];
                    if cov == 0 {
                        continue;
                    }
                    blend_pixel_premul(data, (py * pm_w + px) as usize * 4, color, cov);
                }
            }
            pen_x += cell_adv;
        }
    }

    pub fn measure_tabular_width(&mut self, text: &str, px_size: f32, bold: bool) -> f32 {
        let size_key = (px_size * 4.0).round().clamp(16.0, 2000.0) as u16;
        let mut digit_advance = 0.0f32;
        for d in '0'..='9' {
            let key = (bold, d, size_key);
            if !self.glyph_cache.contains_key(&key) {
                if let Some(cached) = self.rasterize_glyph(bold, d, px_size) {
                    self.glyph_cache.insert(key, cached);
                }
            }
            if let Some(g) = self.glyph_cache.get(&key) {
                digit_advance = digit_advance.max(g.advance);
            }
        }
        let mut total = 0.0f32;
        for ch in text.chars() {
            if ch.is_ascii_digit() && digit_advance > 0.0 {
                total += digit_advance;
                continue;
            }
            let key = (bold, ch, size_key);
            if !self.glyph_cache.contains_key(&key) {
                if let Some(cached) = self.rasterize_glyph(bold, ch, px_size) {
                    self.glyph_cache.insert(key, cached);
                }
            }
            if let Some(g) = self.glyph_cache.get(&key) {
                total += g.advance;
            }
        }
        total
    }

    fn select_font(&self, bold: bool) -> Option<&MmappedFont> {
        if bold {
            self.bold_font.as_ref().or(self.regular_font.as_ref())
        } else {
            self.regular_font.as_ref()
        }
    }

    fn rasterize_glyph(&self, bold: bool, ch: char, px_size: f32) -> Option<CachedGlyph> {
        let font = self.select_font(bold)?.as_font_ref()?;
        let scaled = font.as_scaled(px_size);
        let glyph_id = font.glyph_id(ch);
        let advance = scaled.h_advance(glyph_id);
        let glyph = glyph_id.with_scale_and_position(px_size, point(0.0, 0.0));

        let Some(outlined) = font.outline_glyph(glyph) else {
            return Some(CachedGlyph {
                width: 0,
                height: 0,
                offset_x: 0.0,
                offset_y: 0.0,
                advance,
                alpha: Vec::new(),
            });
        };

        let bounds = outlined.px_bounds();
        let width = bounds.width().ceil().max(0.0) as usize;
        let height = bounds.height().ceil().max(0.0) as usize;
        let mut alpha = vec![0u8; width.saturating_mul(height)];
        outlined.draw(|x, y, cov| {
            let ux = x as usize;
            let uy = y as usize;
            if ux < width && uy < height {
                alpha[uy * width + ux] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });

        Some(CachedGlyph {
            width,
            height,
            offset_x: bounds.min.x,
            offset_y: bounds.min.y,
            advance,
            alpha,
        })
    }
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

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    if r <= 0.01 {
        return SkiaRect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    let r = r.min(w * 0.5).min(h * 0.5);
    let k = r * KAPPA;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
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

fn draw_icon(
    pixmap: &mut PixmapMut<'_>,
    kind: IconKind,
    rect: Rect,
    color: Color,
    stroke_width: f32,
    level: Option<u8>,
    s: f32,
) {
    let x = rect.x * s;
    let y = rect.y * s;
    let w = rect.w * s;
    let h = rect.h * s;
    let sw = (stroke_width * s).max(1.0);

    let mut paint = Paint::default();
    paint.set_color(to_skia_color(color));
    paint.anti_alias = true;

    let round_stroke = Stroke {
        width: sw,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    match kind {
        IconKind::Display => {
            let screen_h = (h * 0.72).max(4.0);
            if let Some(screen) = rounded_rect_path(
                x + sw * 0.5,
                y + sw * 0.5,
                (w - sw).max(2.0),
                (screen_h - sw).max(2.0),
                1.2 * s,
            ) {
                pixmap.stroke_path(&screen, &paint, &round_stroke, Transform::identity(), None);
            }
            let cx = x + w * 0.5;
            let base_y = y + h - sw * 0.5;
            let mut pb = PathBuilder::new();
            pb.move_to(cx, y + screen_h);
            pb.line_to(cx, base_y);
            pb.move_to(cx - w * 0.28, base_y);
            pb.line_to(cx + w * 0.28, base_y);
            if let Some(stand) = pb.finish() {
                pixmap.stroke_path(&stand, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Wifi | IconKind::WifiOff => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.82;
            let strength = level.unwrap_or(100);
            if let Some(dot) = PathBuilder::from_circle(cx, cy, (1.4 * s).max(1.2)) {
                pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
            }
            let arcs = [(0.28f32, 20u8), (0.50, 55), (0.72, 80)];
            for (frac, threshold) in arcs {
                if kind == IconKind::Wifi && strength < threshold {
                    continue;
                }
                let r = w * frac;
                let mut pb = PathBuilder::new();
                pb.move_to(cx - r * 0.72, cy - r * 0.52);
                pb.quad_to(cx, cy - r * 1.15, cx + r * 0.72, cy - r * 0.52);
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
                }
            }
            if kind == IconKind::WifiOff {
                let mut pb = PathBuilder::new();
                pb.move_to(x + sw, y + sw);
                pb.line_to(x + w - sw, y + h - sw);
                if let Some(slash) = pb.finish() {
                    pixmap.stroke_path(&slash, &paint, &round_stroke, Transform::identity(), None);
                }
            }
        }
        IconKind::Ethernet => {
            let mut pb = PathBuilder::new();
            let mid_y = y + h * 0.54;
            pb.move_to(x + w * 0.5, y + h * 0.34);
            pb.line_to(x + w * 0.5, mid_y);
            pb.move_to(x + w * 0.22, mid_y);
            pb.line_to(x + w * 0.78, mid_y);
            pb.move_to(x + w * 0.22, mid_y);
            pb.line_to(x + w * 0.22, y + h * 0.72);
            pb.move_to(x + w * 0.78, mid_y);
            pb.line_to(x + w * 0.78, y + h * 0.72);
            if let Some(lines) = pb.finish() {
                pixmap.stroke_path(&lines, &paint, &round_stroke, Transform::identity(), None);
            }
            for (bx, by) in [
                (x + w * 0.34, y + h * 0.08),
                (x + w * 0.06, y + h * 0.72),
                (x + w * 0.62, y + h * 0.72),
            ] {
                if let Some(box_rect) = SkiaRect::from_xywh(bx, by, w * 0.32, h * 0.26) {
                    pixmap.fill_rect(box_rect, &paint, Transform::identity(), None);
                }
            }
        }
        IconKind::Volume | IconKind::VolumeMuted => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.08, y + h * 0.36);
            pb.line_to(x + w * 0.30, y + h * 0.36);
            pb.line_to(x + w * 0.54, y + h * 0.14);
            pb.line_to(x + w * 0.54, y + h * 0.86);
            pb.line_to(x + w * 0.30, y + h * 0.64);
            pb.line_to(x + w * 0.08, y + h * 0.64);
            pb.close();
            if let Some(body) = pb.finish() {
                pixmap.fill_path(
                    &body,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if kind == IconKind::VolumeMuted {
                let mut xp = PathBuilder::new();
                xp.move_to(x + w * 0.68, y + h * 0.32);
                xp.line_to(x + w * 0.94, y + h * 0.68);
                xp.move_to(x + w * 0.94, y + h * 0.32);
                xp.line_to(x + w * 0.68, y + h * 0.68);
                if let Some(cross) = xp.finish() {
                    pixmap.stroke_path(&cross, &paint, &round_stroke, Transform::identity(), None);
                }
            } else {
                let vol = level.unwrap_or(60);
                if vol > 0 {
                    let mut wp = PathBuilder::new();
                    wp.move_to(x + w * 0.68, y + h * 0.34);
                    wp.quad_to(x + w * 0.82, y + h * 0.50, x + w * 0.68, y + h * 0.66);
                    if vol >= 50 {
                        wp.move_to(x + w * 0.80, y + h * 0.20);
                        wp.quad_to(x + w * 1.00, y + h * 0.50, x + w * 0.80, y + h * 0.80);
                    }
                    if let Some(waves) = wp.finish() {
                        pixmap.stroke_path(
                            &waves,
                            &paint,
                            &round_stroke,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
        }
        IconKind::MicMuted => {
            if let Some(capsule) =
                rounded_rect_path(x + w * 0.34, y + h * 0.10, w * 0.32, h * 0.48, w * 0.16)
            {
                pixmap.stroke_path(&capsule, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.22, y + h * 0.48);
            pb.quad_to(x + w * 0.50, y + h * 0.84, x + w * 0.78, y + h * 0.48);
            pb.move_to(x + w * 0.50, y + h * 0.72);
            pb.line_to(x + w * 0.50, y + h * 0.90);
            pb.move_to(x + w * 0.12, y + h * 0.12);
            pb.line_to(x + w * 0.88, y + h * 0.88);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Battery | IconKind::BatteryCharging => {
            let body_w = (w * 0.84).max(4.0);
            let body_h = (h * 0.66).max(4.0);
            let by = y + (h - body_h) * 0.5;
            if let Some(outline) = rounded_rect_path(
                x + sw * 0.5,
                by + sw * 0.5,
                (body_w - sw).max(2.0),
                (body_h - sw).max(2.0),
                1.0 * s,
            ) {
                pixmap.stroke_path(&outline, &paint, &round_stroke, Transform::identity(), None);
            }
            // Battery positive terminal nub
            if let Some(nub) = SkiaRect::from_xywh(
                x + body_w + 0.5 * s,
                by + body_h * 0.26,
                (w - body_w - 0.5 * s).max(1.5 * s),
                body_h * 0.48,
            ) {
                pixmap.fill_rect(nub, &paint, Transform::identity(), None);
            }
            // Inner charge fill
            let pct = f32::from(level.unwrap_or(50).min(100)) / 100.0;
            let pad = sw + 1.0 * s;
            let fill_max_w = (body_w - pad * 2.0).max(0.0);
            let fill_w = (fill_max_w * pct).max(if pct > 0.0 { 1.5 * s } else { 0.0 });
            if fill_w > 0.0 && body_h > pad * 2.0 {
                if let Some(inner) =
                    SkiaRect::from_xywh(x + pad, by + pad, fill_w, body_h - pad * 2.0)
                {
                    pixmap.fill_rect(inner, &paint, Transform::identity(), None);
                }
            }
        }
        IconKind::Brightness => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            let core_r = w.min(h) * 0.22;
            if let Some(c) = PathBuilder::from_circle(cx, cy, core_r) {
                pixmap.fill_path(&c, &paint, FillRule::Winding, Transform::identity(), None);
            }
            let r_in = w.min(h) * 0.34;
            let r_out = w.min(h) * 0.48;
            let mut pb = PathBuilder::new();
            for i in 0..8 {
                let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (sin_a, cos_a) = angle.sin_cos();
                pb.move_to(cx + cos_a * r_in, cy + sin_a * r_in);
                pb.line_to(cx + cos_a * r_out, cy + sin_a * r_out);
            }
            if let Some(rays) = pb.finish() {
                pixmap.stroke_path(&rays, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Bell | IconKind::BellOff => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.22, y + h * 0.68);
            pb.line_to(x + w * 0.22, y + h * 0.42);
            pb.cubic_to(
                x + w * 0.22,
                y + h * 0.14,
                x + w * 0.78,
                y + h * 0.14,
                x + w * 0.78,
                y + h * 0.42,
            );
            pb.line_to(x + w * 0.78, y + h * 0.68);
            pb.line_to(x + w * 0.90, y + h * 0.78);
            pb.line_to(x + w * 0.10, y + h * 0.78);
            pb.close();
            if let Some(bell) = pb.finish() {
                pixmap.stroke_path(&bell, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(clapper) =
                PathBuilder::from_circle(x + w * 0.50, y + h * 0.88, (1.4 * s).max(1.2))
            {
                pixmap.fill_path(
                    &clapper,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if kind == IconKind::BellOff {
                let mut slash = PathBuilder::new();
                slash.move_to(x + w * 0.12, y + h * 0.14);
                slash.line_to(x + w * 0.88, y + h * 0.86);
                if let Some(p) = slash.finish() {
                    pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
                }
            }
        }
        IconKind::Play => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.22, y + h * 0.14);
            pb.line_to(x + w * 0.86, y + h * 0.50);
            pb.line_to(x + w * 0.22, y + h * 0.86);
            pb.close();
            if let Some(tri) = pb.finish() {
                pixmap.fill_path(&tri, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        IconKind::Pause => {
            let bw = (w * 0.24).max(2.0);
            if let Some(r1) = SkiaRect::from_xywh(x + w * 0.20, y + h * 0.16, bw, h * 0.68) {
                pixmap.fill_rect(r1, &paint, Transform::identity(), None);
            }
            if let Some(r2) = SkiaRect::from_xywh(x + w * 0.58, y + h * 0.16, bw, h * 0.68) {
                pixmap.fill_rect(r2, &paint, Transform::identity(), None);
            }
        }
        IconKind::Prev => {
            if let Some(bar) =
                SkiaRect::from_xywh(x + w * 0.14, y + h * 0.20, (w * 0.14).max(1.8), h * 0.60)
            {
                pixmap.fill_rect(bar, &paint, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.84, y + h * 0.18);
            pb.line_to(x + w * 0.34, y + h * 0.50);
            pb.line_to(x + w * 0.84, y + h * 0.82);
            pb.close();
            if let Some(tri) = pb.finish() {
                pixmap.fill_path(&tri, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        IconKind::Next => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.16, y + h * 0.18);
            pb.line_to(x + w * 0.66, y + h * 0.50);
            pb.line_to(x + w * 0.16, y + h * 0.82);
            pb.close();
            if let Some(tri) = pb.finish() {
                pixmap.fill_path(&tri, &paint, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(bar) =
                SkiaRect::from_xywh(x + w * 0.72, y + h * 0.20, (w * 0.14).max(1.8), h * 0.60)
            {
                pixmap.fill_rect(bar, &paint, Transform::identity(), None);
            }
        }
        IconKind::Record => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            if let Some(ring) = PathBuilder::from_circle(cx, cy, w.min(h) * 0.42) {
                pixmap.stroke_path(&ring, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(dot) = PathBuilder::from_circle(cx, cy, w.min(h) * 0.22) {
                pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        IconKind::Cast => {
            if let Some(frame) = rounded_rect_path(
                x + sw * 0.5,
                y + sw * 0.5,
                (w - sw).max(2.0),
                (h - sw).max(2.0),
                1.5 * s,
            ) {
                pixmap.stroke_path(&frame, &paint, &round_stroke, Transform::identity(), None);
            }
            for frac in [0.24f32, 0.46] {
                let mut pb = PathBuilder::new();
                pb.move_to(x + sw, y + h - h * frac);
                pb.quad_to(x + w * frac, y + h - h * frac, x + w * frac, y + h - sw);
                if let Some(arc) = pb.finish() {
                    pixmap.stroke_path(&arc, &paint, &round_stroke, Transform::identity(), None);
                }
            }
        }
        IconKind::Close => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.20, y + h * 0.20);
            pb.line_to(x + w * 0.80, y + h * 0.80);
            pb.move_to(x + w * 0.80, y + h * 0.20);
            pb.line_to(x + w * 0.20, y + h * 0.80);
            if let Some(x_path) = pb.finish() {
                pixmap.stroke_path(&x_path, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Bluetooth => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.28, y + h * 0.30);
            pb.line_to(x + w * 0.74, y + h * 0.70);
            pb.line_to(x + w * 0.50, y + h * 0.90);
            pb.line_to(x + w * 0.50, y + h * 0.10);
            pb.line_to(x + w * 0.74, y + h * 0.30);
            pb.line_to(x + w * 0.28, y + h * 0.70);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::NightLight | IconKind::ThemeMode => {
            let cx = x + w * 0.52;
            let cy = y + h * 0.50;
            let r = w.min(h) * 0.38;
            let mut pb = PathBuilder::new();
            pb.move_to(cx + r * 0.35, cy - r * 0.85);
            pb.cubic_to(
                cx - r * 0.95,
                cy - r * 0.65,
                cx - r * 0.95,
                cy + r * 0.65,
                cx + r * 0.35,
                cy + r * 0.85,
            );
            pb.cubic_to(
                cx - r * 0.25,
                cy + r * 0.45,
                cx - r * 0.25,
                cy - r * 0.45,
                cx + r * 0.35,
                cy - r * 0.85,
            );
            pb.close();
            if let Some(moon) = pb.finish() {
                pixmap.fill_path(
                    &moon,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        IconKind::Caffeine => {
            if let Some(cup) =
                rounded_rect_path(x + w * 0.16, y + h * 0.36, w * 0.54, h * 0.48, 1.8 * s)
            {
                pixmap.stroke_path(&cup, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.70, y + h * 0.44);
            pb.quad_to(x + w * 0.92, y + h * 0.56, x + w * 0.70, y + h * 0.68);
            pb.move_to(x + w * 0.34, y + h * 0.14);
            pb.line_to(x + w * 0.34, y + h * 0.26);
            pb.move_to(x + w * 0.52, y + h * 0.14);
            pb.line_to(x + w * 0.52, y + h * 0.26);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Sliders => {
            let mut pb = PathBuilder::new();
            for row in [0.28f32, 0.50, 0.72] {
                pb.move_to(x + w * 0.14, y + h * row);
                pb.line_to(x + w * 0.86, y + h * row);
            }
            if let Some(lines) = pb.finish() {
                pixmap.stroke_path(&lines, &paint, &round_stroke, Transform::identity(), None);
            }
            for (kx, ky) in [(0.34f32, 0.28f32), (0.68, 0.50), (0.42, 0.72)] {
                if let Some(knob) = PathBuilder::from_circle(x + w * kx, y + h * ky, 2.2 * s) {
                    pixmap.fill_path(
                        &knob,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
        IconKind::Lock => {
            if let Some(body) =
                rounded_rect_path(x + w * 0.20, y + h * 0.46, w * 0.60, h * 0.42, 1.5 * s)
            {
                pixmap.stroke_path(&body, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.32, y + h * 0.46);
            pb.line_to(x + w * 0.32, y + h * 0.30);
            pb.cubic_to(
                x + w * 0.32,
                y + h * 0.10,
                x + w * 0.68,
                y + h * 0.10,
                x + w * 0.68,
                y + h * 0.30,
            );
            pb.line_to(x + w * 0.68, y + h * 0.46);
            if let Some(shackle) = pb.finish() {
                pixmap.stroke_path(&shackle, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Suspend => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.24, y + h * 0.24);
            pb.line_to(x + w * 0.76, y + h * 0.24);
            pb.line_to(x + w * 0.24, y + h * 0.76);
            pb.line_to(x + w * 0.76, y + h * 0.76);
            if let Some(z) = pb.finish() {
                pixmap.stroke_path(&z, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Hibernate => {
            let cx = x + w * 0.50;
            let cy = y + h * 0.50;
            let r = w.min(h) * 0.38;
            let mut pb = PathBuilder::new();
            for i in 0..3 {
                let angle = (i as f32) * std::f32::consts::FRAC_PI_3;
                let (sa, ca) = angle.sin_cos();
                pb.move_to(cx - ca * r, cy - sa * r);
                pb.line_to(cx + ca * r, cy + sa * r);
            }
            if let Some(axes) = pb.finish() {
                pixmap.stroke_path(&axes, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(core) = PathBuilder::from_circle(cx, cy, w.min(h) * 0.13) {
                pixmap.fill_path(
                    &core,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        IconKind::Logout => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.52, y + h * 0.16);
            pb.line_to(x + w * 0.20, y + h * 0.16);
            pb.line_to(x + w * 0.20, y + h * 0.84);
            pb.line_to(x + w * 0.52, y + h * 0.84);
            pb.move_to(x + w * 0.40, y + h * 0.50);
            pb.line_to(x + w * 0.84, y + h * 0.50);
            pb.move_to(x + w * 0.68, y + h * 0.34);
            pb.line_to(x + w * 0.84, y + h * 0.50);
            pb.line_to(x + w * 0.68, y + h * 0.66);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Reboot => {
            let cx = x + w * 0.50;
            let cy = y + h * 0.50;
            let r = w.min(h) * 0.34;
            let mut pb = PathBuilder::new();
            pb.move_to(cx + r, cy);
            pb.cubic_to(cx + r, cy + r, cx - r, cy + r, cx - r, cy);
            pb.cubic_to(
                cx - r,
                cy - r,
                cx + r * 0.5,
                cy - r,
                cx + r * 0.85,
                cy - r * 0.45,
            );
            if let Some(arc) = pb.finish() {
                pixmap.stroke_path(&arc, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut tip = PathBuilder::new();
            tip.move_to(cx + r * 0.55, cy - r * 0.62);
            tip.line_to(cx + r * 0.88, cy - r * 0.42);
            tip.line_to(cx + r * 0.88, cy - r * 0.78);
            if let Some(arr) = tip.finish() {
                pixmap.stroke_path(&arr, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Uefi => {
            if let Some(chip) =
                rounded_rect_path(x + w * 0.22, y + h * 0.22, w * 0.56, h * 0.56, 1.5 * s)
            {
                pixmap.stroke_path(&chip, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.36, y + h * 0.40);
            pb.line_to(x + w * 0.50, y + h * 0.50);
            pb.line_to(x + w * 0.36, y + h * 0.60);
            pb.move_to(x + w * 0.54, y + h * 0.60);
            pb.line_to(x + w * 0.66, y + h * 0.60);
            for p in [0.38f32, 0.62] {
                pb.move_to(x + w * p, y + h * 0.08);
                pb.line_to(x + w * p, y + h * 0.20);
                pb.move_to(x + w * p, y + h * 0.80);
                pb.line_to(x + w * p, y + h * 0.92);
            }
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::FileText => {
            if let Some(doc) =
                rounded_rect_path(x + w * 0.20, y + h * 0.12, w * 0.60, h * 0.76, 1.4 * s)
            {
                pixmap.stroke_path(&doc, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            for row in [0.34f32, 0.52, 0.70] {
                pb.move_to(x + w * 0.34, y + h * row);
                pb.line_to(x + w * 0.66, y + h * row);
            }
            if let Some(lines) = pb.finish() {
                pixmap.stroke_path(&lines, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Photo => {
            if let Some(frame) =
                rounded_rect_path(x + w * 0.14, y + h * 0.18, w * 0.72, h * 0.64, 1.5 * s)
            {
                pixmap.stroke_path(&frame, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(sun) = PathBuilder::from_circle(x + w * 0.34, y + h * 0.38, w.min(h) * 0.08)
            {
                pixmap.fill_path(&sun, &paint, FillRule::Winding, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.20, y + h * 0.72);
            pb.line_to(x + w * 0.44, y + h * 0.50);
            pb.line_to(x + w * 0.58, y + h * 0.64);
            pb.line_to(x + w * 0.70, y + h * 0.48);
            pb.line_to(x + w * 0.80, y + h * 0.72);
            if let Some(hills) = pb.finish() {
                pixmap.stroke_path(&hills, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::PowerOff => {
            let cx = x + w * 0.50;
            let cy = y + h * 0.54;
            let r = w.min(h) * 0.34;
            let mut pb = PathBuilder::new();
            pb.move_to(cx, y + h * 0.14);
            pb.line_to(cx, cy);
            pb.move_to(cx - r * 0.72, cy - r * 0.62);
            pb.cubic_to(
                cx - r * 1.15,
                cy + r * 0.95,
                cx + r * 1.15,
                cy + r * 0.95,
                cx + r * 0.72,
                cy - r * 0.62,
            );
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Settings => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            if let Some(c) = PathBuilder::from_circle(cx, cy, w.min(h) * 0.24) {
                pixmap.stroke_path(&c, &paint, &round_stroke, Transform::identity(), None);
            }
            let r_in = w.min(h) * 0.32;
            let r_out = w.min(h) * 0.44;
            let mut pb = PathBuilder::new();
            for i in 0..6 {
                let angle = (i as f32) * std::f32::consts::FRAC_PI_3;
                let (sa, ca) = angle.sin_cos();
                pb.move_to(cx + ca * r_in, cy + sa * r_in);
                pb.line_to(cx + ca * r_out, cy + sa * r_out);
            }
            if let Some(teeth) = pb.finish() {
                pixmap.stroke_path(&teeth, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Layout => {
            if let Some(outer) = rounded_rect_path(
                x + sw * 0.5,
                y + sw * 0.5,
                (w - sw).max(2.0),
                (h - sw).max(2.0),
                1.2 * s,
            ) {
                pixmap.stroke_path(&outer, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.38, y + sw);
            pb.line_to(x + w * 0.38, y + h - sw);
            if let Some(div) = pb.finish() {
                pixmap.stroke_path(&div, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Calendar => {
            if let Some(outer) = rounded_rect_path(
                x + sw,
                y + h * 0.18,
                (w - sw * 2.0).max(2.0),
                h * 0.74,
                1.5 * s,
            ) {
                pixmap.stroke_path(&outer, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + sw, y + h * 0.40);
            pb.line_to(x + w - sw, y + h * 0.40);
            pb.move_to(x + w * 0.32, y + h * 0.08);
            pb.line_to(x + w * 0.32, y + h * 0.24);
            pb.move_to(x + w * 0.68, y + h * 0.08);
            pb.line_to(x + w * 0.68, y + h * 0.24);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Weather => {
            if let Some(sun) = PathBuilder::from_circle(x + w * 0.36, y + h * 0.38, w.min(h) * 0.18)
            {
                pixmap.fill_path(&sun, &paint, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(cloud) =
                rounded_rect_path(x + w * 0.24, y + h * 0.46, w * 0.62, h * 0.34, h * 0.17)
            {
                pixmap.fill_path(
                    &cloud,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        IconKind::Cpu => {
            if let Some(core) =
                rounded_rect_path(x + w * 0.24, y + h * 0.24, w * 0.52, h * 0.52, 1.2 * s)
            {
                pixmap.stroke_path(&core, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            for p in [0.36f32, 0.64] {
                pb.move_to(x + w * p, y + h * 0.08);
                pb.line_to(x + w * p, y + h * 0.22);
                pb.move_to(x + w * p, y + h * 0.78);
                pb.line_to(x + w * p, y + h * 0.92);
                pb.move_to(x + w * 0.08, y + h * p);
                pb.line_to(x + w * 0.22, y + h * p);
                pb.move_to(x + w * 0.78, y + h * p);
                pb.line_to(x + w * 0.92, y + h * p);
            }
            if let Some(pins) = pb.finish() {
                pixmap.stroke_path(&pins, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Clock => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            let r = w.min(h) * 0.40;
            if let Some(c) = PathBuilder::from_circle(cx, cy, r) {
                pixmap.stroke_path(&c, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx, cy);
            pb.line_to(cx, cy - r * 0.55);
            pb.move_to(cx, cy);
            pb.line_to(cx + r * 0.45, cy + r * 0.15);
            if let Some(hands) = pb.finish() {
                pixmap.stroke_path(&hands, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Keyboard => {
            if let Some(body) = rounded_rect_path(
                x + sw,
                y + h * 0.22,
                (w - sw * 2.0).max(2.0),
                h * 0.56,
                1.5 * s,
            ) {
                pixmap.stroke_path(&body, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.28, y + h * 0.62);
            pb.line_to(x + w * 0.72, y + h * 0.62);
            if let Some(bar) = pb.finish() {
                pixmap.stroke_path(&bar, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::LockKey => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.50, y + h * 0.16);
            pb.line_to(x + w * 0.24, y + h * 0.46);
            pb.line_to(x + w * 0.38, y + h * 0.46);
            pb.line_to(x + w * 0.38, y + h * 0.82);
            pb.line_to(x + w * 0.62, y + h * 0.82);
            pb.line_to(x + w * 0.62, y + h * 0.46);
            pb.line_to(x + w * 0.76, y + h * 0.46);
            pb.close();
            if let Some(arr) = pb.finish() {
                pixmap.stroke_path(&arr, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Camera => {
            if let Some(body) = rounded_rect_path(
                x + sw,
                y + h * 0.26,
                (w - sw * 2.0).max(2.0),
                h * 0.58,
                1.8 * s,
            ) {
                pixmap.stroke_path(&body, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(lens) =
                PathBuilder::from_circle(x + w * 0.50, y + h * 0.55, w.min(h) * 0.16)
            {
                pixmap.stroke_path(&lens, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Clipboard => {
            if let Some(board) =
                rounded_rect_path(x + w * 0.18, y + h * 0.18, w * 0.64, h * 0.72, 1.5 * s)
            {
                pixmap.stroke_path(&board, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(clip) = SkiaRect::from_xywh(x + w * 0.34, y + h * 0.08, w * 0.32, h * 0.16)
            {
                pixmap.fill_rect(clip, &paint, Transform::identity(), None);
            }
        }
        IconKind::ColorPicker => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.20, y + h * 0.80);
            pb.line_to(x + w * 0.68, y + h * 0.32);
            pb.move_to(x + w * 0.54, y + h * 0.22);
            pb.line_to(x + w * 0.78, y + h * 0.46);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Search => {
            let r = w.min(h) * 0.28;
            if let Some(c) = PathBuilder::from_circle(x + w * 0.42, y + h * 0.42, r) {
                pixmap.stroke_path(&c, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.62, y + h * 0.62);
            pb.line_to(x + w * 0.86, y + h * 0.86);
            if let Some(hndl) = pb.finish() {
                pixmap.stroke_path(&hndl, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Windows | IconKind::Grid => {
            let cw = w * 0.34;
            let ch = h * 0.34;
            for (ox, oy) in [(0.12, 0.12), (0.54, 0.12), (0.12, 0.54), (0.54, 0.54)] {
                if let Some(r) = rounded_rect_path(x + w * ox, y + h * oy, cw, ch, 1.0 * s) {
                    pixmap.stroke_path(&r, &paint, &round_stroke, Transform::identity(), None);
                }
            }
        }
        IconKind::Shield | IconKind::Vpn => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.50, y + h * 0.10);
            pb.line_to(x + w * 0.84, y + h * 0.24);
            pb.line_to(x + w * 0.78, y + h * 0.64);
            pb.line_to(x + w * 0.50, y + h * 0.90);
            pb.line_to(x + w * 0.22, y + h * 0.64);
            pb.line_to(x + w * 0.16, y + h * 0.24);
            pb.close();
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::PowerProfile => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.56, y + h * 0.10);
            pb.line_to(x + w * 0.24, y + h * 0.54);
            pb.line_to(x + w * 0.50, y + h * 0.54);
            pb.line_to(x + w * 0.44, y + h * 0.90);
            pb.line_to(x + w * 0.76, y + h * 0.46);
            pb.line_to(x + w * 0.50, y + h * 0.46);
            pb.close();
            if let Some(bolt) = pb.finish() {
                pixmap.fill_path(
                    &bolt,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        IconKind::Music => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.42, y + h * 0.74);
            pb.line_to(x + w * 0.42, y + h * 0.20);
            pb.line_to(x + w * 0.80, y + h * 0.14);
            pb.line_to(x + w * 0.80, y + h * 0.66);
            if let Some(stem) = pb.finish() {
                pixmap.stroke_path(&stem, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(n1) = PathBuilder::from_circle(x + w * 0.30, y + h * 0.76, w.min(h) * 0.14)
            {
                pixmap.fill_path(&n1, &paint, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(n2) = PathBuilder::from_circle(x + w * 0.68, y + h * 0.68, w.min(h) * 0.14)
            {
                pixmap.fill_path(&n2, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        IconKind::Plus => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.5, y + h * 0.18);
            pb.line_to(x + w * 0.5, y + h * 0.82);
            pb.move_to(x + w * 0.18, y + h * 0.5);
            pb.line_to(x + w * 0.82, y + h * 0.5);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Undo | IconKind::Refresh => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            let r = w.min(h) * 0.32;
            draw_arc(
                pixmap,
                rect.x + rect.w * 0.5,
                rect.y + rect.h * 0.5,
                rect.w.min(rect.h) * 0.32,
                30.0,
                270.0,
                color,
                stroke_width,
                s,
            );
            let mut pb = PathBuilder::new();
            pb.move_to(cx - r * 0.4, cy - r);
            pb.line_to(cx - r, cy - r * 0.5);
            pb.line_to(cx - r * 0.3, cy - r * 0.2);
            if let Some(tip) = pb.finish() {
                pixmap.stroke_path(&tip, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Redo => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            let r = w.min(h) * 0.32;
            draw_arc(
                pixmap,
                rect.x + rect.w * 0.5,
                rect.y + rect.h * 0.5,
                rect.w.min(rect.h) * 0.32,
                -120.0,
                270.0,
                color,
                stroke_width,
                s,
            );
            let mut pb = PathBuilder::new();
            pb.move_to(cx + r * 0.4, cy - r);
            pb.line_to(cx + r, cy - r * 0.5);
            pb.line_to(cx + r * 0.3, cy - r * 0.2);
            if let Some(tip) = pb.finish() {
                pixmap.stroke_path(&tip, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Trash => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.18, y + h * 0.24);
            pb.line_to(x + w * 0.82, y + h * 0.24);
            pb.move_to(x + w * 0.38, y + h * 0.14);
            pb.line_to(x + w * 0.62, y + h * 0.14);
            if let Some(top) = pb.finish() {
                pixmap.stroke_path(&top, &paint, &round_stroke, Transform::identity(), None);
            }
            if let Some(bin) =
                rounded_rect_path(x + w * 0.24, y + h * 0.28, w * 0.52, h * 0.58, 1.0 * s)
            {
                pixmap.stroke_path(&bin, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Pin => {
            if let Some(head) = PathBuilder::from_circle(x + w * 0.5, y + h * 0.34, w.min(h) * 0.20)
            {
                pixmap.stroke_path(&head, &paint, &round_stroke, Transform::identity(), None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.5, y + h * 0.54);
            pb.line_to(x + w * 0.5, y + h * 0.88);
            if let Some(needle) = pb.finish() {
                pixmap.stroke_path(&needle, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::FlipH => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.5, y + h * 0.12);
            pb.line_to(x + w * 0.5, y + h * 0.88);
            pb.move_to(x + w * 0.14, y + h * 0.5);
            pb.line_to(x + w * 0.38, y + h * 0.26);
            pb.line_to(x + w * 0.38, y + h * 0.74);
            pb.close();
            pb.move_to(x + w * 0.86, y + h * 0.5);
            pb.line_to(x + w * 0.62, y + h * 0.26);
            pb.line_to(x + w * 0.62, y + h * 0.74);
            pb.close();
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::FlipV => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.12, y + h * 0.5);
            pb.line_to(x + w * 0.88, y + h * 0.5);
            pb.move_to(x + w * 0.5, y + h * 0.14);
            pb.line_to(x + w * 0.26, y + h * 0.38);
            pb.line_to(x + w * 0.74, y + h * 0.38);
            pb.close();
            pb.move_to(x + w * 0.5, y + h * 0.86);
            pb.line_to(x + w * 0.26, y + h * 0.62);
            pb.line_to(x + w * 0.74, y + h * 0.62);
            pb.close();
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &round_stroke, Transform::identity(), None);
            }
        }
        IconKind::Rotate => {
            draw_arc(
                pixmap,
                rect.x + rect.w * 0.5,
                rect.y + rect.h * 0.5,
                rect.w.min(rect.h) * 0.34,
                -60.0,
                290.0,
                color,
                stroke_width,
                s,
            );
        }
    }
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
    scale: f32,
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

    let dst_sx = (rect.w * scale) / (src_w as f32);
    let dst_sy = (rect.h * scale) / (src_h as f32);
    let fx = if flip_x { -1.0 } else { 1.0 };
    let fy = if flip_y { -1.0 } else { 1.0 };
    let cx = (rect.x + rect.w * 0.5) * scale;
    let cy = (rect.y + rect.h * 0.5) * scale;
    let rad = if rotation_deg.is_finite() {
        rotation_deg
    } else {
        0.0
    };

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
            let sh_tr = Transform::from_translate(-(src_w as f32) * 0.5, -(src_h as f32) * 0.5)
                .post_scale(dst_sx * fx, dst_sy * fy)
                .post_rotate(rad)
                .post_translate(cx + 1.0 * scale, cy + 2.0 * scale);
            let sh_paint = PixmapPaint {
                opacity: opacity.clamp(0.0, 1.0),
                blend_mode: BlendMode::SourceOver,
                quality: FilterQuality::Bilinear,
            };
            pixmap.draw_pixmap(0, 0, sh_pm.as_ref(), &sh_paint, sh_tr, None);
        }
    }

    let transform = Transform::from_translate(-(src_w as f32) * 0.5, -(src_h as f32) * 0.5)
        .post_scale(dst_sx * fx, dst_sy * fy)
        .post_rotate(rad)
        .post_translate(cx, cy);
    let paint = PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    pixmap.draw_pixmap(0, 0, src_pm.as_ref(), &paint, transform, None);
}

fn draw_concave_corner(pixmap: &mut PixmapMut<'_>, corner: CornerPos, r: f32, color: Color) {
    if !r.is_finite() || r <= 0.5 || color.a == 0 {
        return;
    }
    let w = pixmap.width() as f32;
    let h = pixmap.height() as f32;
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
            Transform::identity(),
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
    scale: f32,
) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.move_to(first.0 * scale, first.1 * scale);
    for &(px, py) in rest {
        if px.is_finite() && py.is_finite() {
            pb.line_to(px * scale, py * scale);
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
                width: (width * scale).max(1.0),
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
    scale: f32,
) {
    if radius <= 0.5 || sweep_deg.abs() < 0.5 || color.a == 0 {
        return;
    }
    let steps = ((sweep_deg.abs() / 6.0).ceil() as usize).clamp(4, 96);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let frac = i as f32 / steps as f32;
        let rad = (start_deg + sweep_deg * frac).to_radians();
        let px = (cx + radius * rad.cos()) * scale;
        let py = (cy + radius * rad.sin()) * scale;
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
            width: (width * scale).max(1.0),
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
    scale: f32,
) {
    if src_w == 0 || src_h == 0 || rgba_premul.len() < (src_w as usize) * (src_h as usize) * 4 {
        return;
    }
    let dst_x0 = (rect.x * scale).round() as i32;
    let dst_y0 = (rect.y * scale).round() as i32;
    let dst_w = (rect.w * scale).round().max(1.0) as i32;
    let dst_h = (rect.h * scale).round().max(1.0) as i32;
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

fn resolve_font_path(query: &str) -> Option<PathBuf> {
    let out = Command::new("fc-match")
        .args(["-f", "%{file}", query])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if p.is_empty() {
        None
    } else {
        Some(PathBuf::from(p))
    }
}

fn load_system_font(hint: &str, bold: bool) -> Option<MmappedFont> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let query = if bold {
        format!("{hint}:weight=bold")
    } else {
        hint.to_string()
    };
    if let Some(p) = resolve_font_path(&query) {
        candidates.push(p);
    }

    let static_paths = if bold {
        [
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/noto/NotoSansMono-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        ]
    } else {
        [
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
            "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ]
    };
    for p in static_paths {
        candidates.push(PathBuf::from(p));
    }

    for path in candidates {
        if let Some(font) = MmappedFont::open(&path) {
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
            text: "󰐕  Thông báo tiếng Việt ệ ơ ư đ 🔔✅".into(),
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
        let han = draw("漢字文");
        let kana = draw("かな語");
        let hangul = draw("안녕하세요");
        for rendered in [&han, &kana, &hangul] {
            assert!(rendered
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[0] > 0x60));
            assert_ne!(*rendered, tofu);
        }
        assert_ne!(han, draw("山水風"));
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
                    text: "Tiếng Việt".into(),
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
            text: "Xin chào مرحبا 👨\u{200d}👩\u{200d}👧\u{200d}👦 123".into(),
            preedit: "đang".into(),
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
                text: "••••••".into(),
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
            text: "dmenu item Việt".into(),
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
            text: "مرحبا 🚀".into(),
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
}
