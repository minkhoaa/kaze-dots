pub mod exact;

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, SwashCache};
use unicode_bidi::BidiInfo;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EllipsizeMode {
    None,
    Start,
    Middle,
    #[default]
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    pub width: f32,
    pub height: f32,
    pub lines: usize,
}

pub struct TextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn configure_default_families(db: &mut cosmic_text::fontdb::Database) {
    if let Some(xdg_data) = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        let default_local = std::env::var_os("HOME")
            .map(|home| std::path::PathBuf::from(home).join(".local/share"));
        if default_local.as_ref() != Some(&xdg_data) {
            let xdg_fonts = xdg_data.join("fonts");
            if xdg_fonts.is_dir() {
                db.load_fonts_dir(xdg_fonts);
            }
        }
    }
    const SANS: &[&str] = &[
        "Google Sans Flex",
        "Inter",
        "Rubik",
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
        "Roboto",
        "Open Sans",
        "Ubuntu",
    ];
    const SERIF: &[&str] = &[
        "Noto Serif",
        "DejaVu Serif",
        "Liberation Serif",
        "Droid Serif",
    ];
    const MONO: &[&str] = &[
        "JetBrainsMono Nerd Font Mono",
        "JetBrainsMono Nerd Font",
        "JetBrains Mono",
        "Noto Sans Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Adwaita Mono",
    ];
    let has = |db: &cosmic_text::fontdb::Database, name: &str| {
        db.query(&cosmic_text::fontdb::Query {
            families: &[cosmic_text::Family::Name(name)],
            ..Default::default()
        })
        .is_some()
    };
    if let Some(name) = SANS
        .iter()
        .copied()
        .find(|name| has(db, name))
        .map(str::to_owned)
        .or_else(|| {
            db.faces()
                .find(|face| {
                    !face.monospaced
                        && !face.post_script_name.contains("Emoji")
                        && !face.post_script_name.contains("Symbol")
                        && !face.families.is_empty()
                })
                .map(|face| face.families[0].0.clone())
        })
    {
        db.set_sans_serif_family(name);
    }
    if !has(db, "DejaVu Serif") {
        if let Some(name) = SERIF.iter().copied().find(|name| has(db, name)) {
            db.set_serif_family(name);
        }
    }
    if !has(db, "Noto Sans Mono") {
        if let Some(name) = MONO
            .iter()
            .copied()
            .find(|name| has(db, name))
            .map(str::to_owned)
            .or_else(|| {
                db.faces()
                    .find(|face| {
                        face.monospaced
                            && !face.post_script_name.contains("Emoji")
                            && !face.families.is_empty()
                    })
                    .map(|face| face.families[0].0.clone())
            })
        {
            db.set_monospace_family(name);
        }
    }
}

impl TextEngine {
    pub fn new() -> Self {
        let mut font_system = FontSystem::new();
        configure_default_families(font_system.db_mut());
        Self {
            font_system,
            swash_cache: SwashCache::new(),
        }
    }
    pub fn measure(&mut self, text: &str, size: f32, max_width: f32) -> TextMetrics {
        let size = if size.is_finite() {
            size.clamp(1.0, 512.0)
        } else {
            14.0
        };
        let max_width = if max_width.is_finite() {
            max_width.clamp(1.0, 1_000_000.0)
        } else {
            1_000_000.0
        };
        let metrics = Metrics::new(size, (size * 1.25).max(1.0));
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(Some(max_width), None);
        buffer.set_text(text, &Attrs::new(), Shaping::Advanced, None);
        let lines: Vec<_> = buffer.layout_runs().collect();
        let width = lines.iter().map(|line| line.line_w).fold(0.0_f32, f32::max);
        let height = lines
            .last()
            .map_or(0.0, |line| line.line_top + line.line_height);
        let _segments = text.graphemes(true).count();
        let _bidi = BidiInfo::new(text, None);
        let fallback_lines = text.lines().count().max(1);
        let fallback_width = text
            .lines()
            .map(|line| line.graphemes(true).count() as f32 * size.max(1.0) * 0.6)
            .fold(0.0_f32, f32::max)
            .min(max_width.max(1.0));
        TextMetrics {
            width: if width > 0.0 { width } else { fallback_width },
            height: if height > 0.0 {
                height
            } else {
                fallback_lines as f32 * size.max(1.0) * 1.25
            },
            lines: lines.len().max(fallback_lines),
        }
    }

    pub fn draw(
        &mut self,
        pixmap: &mut tiny_skia::Pixmap,
        text: &str,
        size: f32,
        width: f32,
        position: (i32, i32),
        color: crate::core::Color,
    ) {
        self.draw_family(
            pixmap,
            text,
            size,
            width,
            position,
            color,
            Attrs::new().family(cosmic_text::Family::SansSerif),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_family(
        &mut self,
        pixmap: &mut tiny_skia::Pixmap,
        text: &str,
        size: f32,
        width: f32,
        position: (i32, i32),
        color: crate::core::Color,
        attrs: Attrs<'_>,
    ) {
        let size = if size.is_finite() {
            size.clamp(1.0, 512.0)
        } else {
            14.0
        };
        let width = if width.is_finite() {
            width.clamp(1.0, 1_000_000.0)
        } else {
            1_000_000.0
        };
        let metrics = Metrics::new(size, (size * 1.25).max(1.0));
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(Some(width), None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        let base = cosmic_text::Color::rgba(color.r, color.g, color.b, color.a);
        let pixmap_width = pixmap.width();
        let pixmap_height = pixmap.height();
        let data = pixmap.data_mut();
        let stride = usize::try_from(pixmap_width).unwrap_or(0).saturating_mul(4);
        buffer.draw(
            &mut self.font_system,
            &mut self.swash_cache,
            base,
            |x, y, w, h, glyph_color| {
                let source = glyph_color.as_rgba();
                for row in 0..h {
                    for column in 0..w {
                        let px = i64::from(position.0) + i64::from(x) + i64::from(column);
                        let py = i64::from(position.1) + i64::from(y) + i64::from(row);
                        if px < 0
                            || py < 0
                            || px >= i64::from(pixmap_width)
                            || py >= i64::from(pixmap_height)
                        {
                            continue;
                        }
                        let offset = (py as usize)
                            .saturating_mul(stride)
                            .saturating_add((px as usize).saturating_mul(4));
                        if let Some(target) = data.get_mut(offset..offset.saturating_add(4)) {
                            let alpha = u16::from(source[3]);
                            for channel in 0..3 {
                                target[channel] = ((u16::from(source[channel]) * alpha
                                    + u16::from(target[channel]) * (255 - alpha)
                                    + 127)
                                    / 255) as u8;
                            }
                            target[3] = (alpha + (u16::from(target[3]) * (255 - alpha) + 127) / 255)
                                .min(255) as u8;
                        }
                    }
                }
            },
        );
    }

    pub fn draw_glyph(
        &mut self,
        pixmap: &mut tiny_skia::Pixmap,
        name: &str,
        rect: crate::core::Rect,
        color: crate::core::Color,
    ) {
        if !rect.is_finite() || rect.is_empty() {
            return;
        }
        if crate::icons::draw_icon_pixmap(pixmap, name, rect, color, 1.0) {
            return;
        }
        let glyph = name
            .chars()
            .find(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('?');
        let size = (rect.width.min(rect.height) * 0.85).max(1.0);
        let line_height = size * 1.25;
        let text = glyph.to_string();
        let attrs = Attrs::new().family(cosmic_text::Family::SansSerif);
        let y = rect.y + (rect.height - line_height) * 0.5;
        self.draw_family(
            pixmap,
            &text,
            size,
            rect.width,
            ((rect.x + (rect.width - size) * 0.5) as i32, y as i32),
            color,
            attrs,
        );
    }

    pub fn ellipsize(&mut self, text: &str, size: f32, max_width: f32) -> String {
        self.ellipsize_mode(text, size, max_width, EllipsizeMode::End)
    }

    pub fn ellipsize_mode(
        &mut self,
        text: &str,
        size: f32,
        max_width: f32,
        mode: EllipsizeMode,
    ) -> String {
        let width = f32::MAX / 4.0;
        if mode == EllipsizeMode::None || self.measure(text, size, width).width <= max_width {
            return text.to_owned();
        }
        let graphemes: Vec<_> = text.graphemes(true).collect();
        let mut low = 0;
        let mut high = graphemes.len();
        while low < high {
            let keep = (low + high).div_ceil(2);
            let candidate = match mode {
                EllipsizeMode::None => text.to_owned(),
                EllipsizeMode::Start => {
                    format!("...{}", graphemes[graphemes.len() - keep..].concat())
                }
                EllipsizeMode::Middle => {
                    let left = keep.div_ceil(2);
                    let right = keep / 2;
                    format!(
                        "{}...{}",
                        graphemes[..left].concat(),
                        graphemes[graphemes.len() - right..].concat()
                    )
                }
                EllipsizeMode::End => format!("{}...", graphemes[..keep].concat()),
            };
            if self.measure(&candidate, size, width).width <= max_width {
                low = keep;
            } else {
                high = keep - 1;
            }
        }
        match mode {
            EllipsizeMode::None => text.to_owned(),
            EllipsizeMode::Start => format!("...{}", graphemes[graphemes.len() - low..].concat()),
            EllipsizeMode::Middle => {
                let left = low.div_ceil(2);
                let right = low / 2;
                format!(
                    "{}...{}",
                    graphemes[..left].concat(),
                    graphemes[graphemes.len() - right..].concat()
                )
            }
            EllipsizeMode::End => format!("{}...", graphemes[..low].concat()),
        }
    }
}

pub fn bidi_visual_stops(line: &str, stops: &[usize]) -> Option<Vec<usize>> {
    if line.is_ascii() || stops.len() <= 1 {
        return None;
    }
    let bidi = BidiInfo::new(line, None);
    let has_rtl =
        bidi.paragraphs.iter().any(|p| p.level.is_rtl()) || bidi.levels.iter().any(|l| l.is_rtl());
    if !has_rtl {
        return None;
    }
    let para = bidi.paragraphs.first()?;
    let (levels, runs) = bidi.visual_runs(para, para.range.clone());
    let mut positions: Vec<(usize, usize)> = Vec::with_capacity(stops.len());
    let mut run_x = 0_usize;
    let mut end_pos: Option<usize> = None;
    for run in runs {
        let rtl = levels.get(run.start).is_some_and(|level| level.is_rtl());
        let mut run_stops: Vec<usize> = stops
            .iter()
            .copied()
            .filter(|&s| s >= run.start && s < run.end)
            .collect();
        run_stops.sort_unstable();
        run_stops.dedup();
        let count = run_stops.len();
        for (idx, stop) in run_stops.into_iter().enumerate() {
            let x = if rtl {
                run_x + (count - idx)
            } else {
                run_x + idx
            };
            positions.push((x, stop));
        }
        if run.end == line.len() {
            end_pos = Some(if rtl { run_x } else { run_x + count });
        }
        run_x += count + 1;
    }
    if let Some(last) = stops.last().copied().filter(|&s| s == line.len()) {
        let x = end_pos.unwrap_or(run_x);
        positions.push((x, last));
    }
    if positions.len() != stops.len() {
        for &s in stops {
            if !positions.iter().any(|&(_, existing)| existing == s) {
                positions.push((run_x, s));
                run_x += 1;
            }
        }
    }
    positions.sort_by_key(|&(x, s)| (x, s));
    Some(positions.into_iter().map(|(_, s)| s).collect())
}
