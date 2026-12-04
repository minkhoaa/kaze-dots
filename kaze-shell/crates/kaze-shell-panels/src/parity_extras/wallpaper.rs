use super::*;
use crate::wallpaper_panel::fill_mode_label;
use kaze_render::codecs::load_image_file_conformance;
use kaze_render::core::styles::{ImageFitMode, ImageStyle};
use kaze_render::core::Texture;
use kaze_ui::kit_controls::{Segment, Segmented, Toggle, ToggleSize};

#[derive(Clone, Debug, Default)]
pub struct WallpaperTile<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub thumbnail: Option<&'a Texture>,
    pub color: Option<ColorF>,
    pub active: bool,
    pub favorite: bool,
    pub directory: bool,
    pub loading: bool,
}

const WALLPAPER_PANEL_WIDTH: f32 = 980.0;
const WALLPAPER_PANEL_HEIGHT: f32 = 700.0;
const UNFAVORITED_STAR_COLOR: ColorF = ColorF::rgba(1.0, 1.0, 1.0, 0.94);

#[derive(Clone, Debug)]
pub struct WallpaperState<'a> {
    pub tiles: &'a [WallpaperTile<'a>],
    pub filter: &'a str,
    pub flatten: bool,
    pub monitor: &'a str,
    pub palette_name: &'a str,
    pub source: usize,
    pub crop: &'a str,
    pub mode: usize,
    pub sort_glyph: &'a str,
    pub selected: Option<usize>,
    pub current_favorite: bool,
    pub show_names: bool,
    pub scroll_offset: f32,
    pub interaction: Interaction<'a>,
}

impl Default for WallpaperState<'_> {
    fn default() -> Self {
        Self {
            tiles: &[],
            filter: "",
            flatten: false,
            monitor: "ALL",
            palette_name: "Kanagawa",
            source: 0,
            crop: "Crop",
            mode: 0,
            sort_glyph: "sort-a-z",
            selected: None,
            current_favorite: false,
            show_names: true,
            scroll_offset: 0.0,
            interaction: Interaction::default(),
        }
    }
}

pub fn render_wallpaper_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &WallpaperState<'_>,
) -> ParitySurface {
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    render_popup(
        palette,
        style,
        px(WALLPAPER_PANEL_WIDTH),
        px(WALLPAPER_PANEL_HEIGHT),
        panel_frame(style),
        |canvas, bounds| {
            let inner = inset(bounds, px(Style::PANEL_PADDING), px(Style::PANEL_PADDING));
            let gap = px(Style::SPACE_SM);
            let side = px(Style::CONTROL_HEIGHT_SM);
            let end = right(inner);
            let y = inner.y;
            let title = draw.label(
                canvas,
                "Wallpaper",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            );
            let title_width = title.measure(canvas, None).width;
            title.draw(canvas, rect(inner.x, y, title_width, side));
            draw.search(
                canvas,
                rect(inner.x + title_width + gap, y, px(210.0), side),
                state.filter,
                "Filter\u{2026}",
                true,
                !state.filter.is_empty(),
            );
            let sort_glyph = if state.sort_glyph.is_empty() {
                "sort-a-z"
            } else {
                state.sort_glyph
            };
            let mut x = end;
            for (id, glyph) in [
                ("close", "close"),
                ("refresh", "refresh"),
                ("sort", sort_glyph),
                ("color", "color-picker"),
            ] {
                x -= side;
                draw.icon(
                    canvas,
                    id,
                    glyph,
                    rect(x, y, side, side),
                    ButtonVariant::Tonal,
                    Style::FONT_SIZE_BODY,
                );
                x -= gap;
            }
            x -= px(136.0);
            select(
                canvas,
                draw,
                "monitor",
                state.monitor,
                rect(x, y, px(136.0), side),
            );
            x -= gap + px(40.0);
            Toggle::new(ToggleSize::Md, state.flatten).draw(
                canvas,
                "flatten",
                Point { x, y: y + px(4.0) },
                draw.input.control("flatten"),
            );
            let flatten = draw.label(
                canvas,
                "Flatten",
                Style::FONT_SIZE_BODY,
                400,
                ColorRole::OnSurfaceVariant,
            );
            let w = flatten.measure(canvas, None).width;
            flatten.draw(canvas, rect(x - gap - w, y, w, side));

            let y = y + side + gap;
            let modes = ["Dark", "Light", "Auto"];
            let sources = ["Built-In", "Wallpaper", "Custom"];
            let mode_w = segments_width(canvas, draw, &modes);
            let source_w = segments_width(canvas, draw, &sources);
            segments(
                canvas,
                draw,
                "theme-mode",
                &modes,
                state.mode,
                rect(end - mode_w, y, mode_w, side),
            );
            select(
                canvas,
                draw,
                "crop",
                fill_mode_label(state.crop),
                rect(end - mode_w - gap - px(80.0), y, px(80.0), side),
            );
            segments(
                canvas,
                draw,
                "palette-source",
                &sources,
                state.source,
                rect(inner.x, y, source_w, side),
            );
            let mut x = inner.x + source_w + gap;
            if !state.palette_name.is_empty() {
                let palette_w = (draw
                    .label(
                        canvas,
                        state.palette_name,
                        Style::FONT_SIZE_BODY,
                        400,
                        ColorRole::OnSurface,
                    )
                    .measure(canvas, None)
                    .width
                    + 2.0 * gap)
                    .clamp(px(96.0), px(160.0));
                draw.button(
                    canvas,
                    Button {
                        align: TextAlign::Start,
                        padding_x: Some(gap),
                        ..Button::new("palette", state.palette_name, ButtonVariant::Tonal)
                    },
                    rect(x, y, palette_w, side),
                );
                x += palette_w + gap;
            }
            draw.icon(
                canvas,
                "favorite-current",
                if state.current_favorite {
                    "star-filled"
                } else {
                    "star"
                },
                rect(x, y, side, side),
                ButtonVariant::Tonal,
                Style::FONT_SIZE_BODY,
            );
            let top = y + side + gap;
            paint_grid(
                canvas,
                draw,
                rect(inner.x, top, inner.width, bottom(inner) - top),
                state,
            );
        },
    )
}

fn select(canvas: &mut ControlCanvas<'_>, draw: Draw<'_>, id: &str, value: &str, bounds: Rect) {
    let state = draw.input.control(id);
    let paint = ButtonVariant::Tonal.colors(canvas.palette, canvas.theme, state, Some(true));
    canvas.frame(
        bounds,
        Radii::uniform(canvas.theme.radius(Style::RADIUS_MD)),
        paint.fill,
        Some((paint.border, paint.border_width)),
    );
    canvas.hit(id, bounds, state);
    let pad = draw.px(Style::SPACE_SM);
    let chevron = draw.px(Style::FONT_SIZE_CAPTION);
    let text_w = (bounds.width - pad * 2.5 - chevron).max(0.0);
    let mut text = draw.label(
        canvas,
        value,
        Style::FONT_SIZE_BODY,
        400,
        ColorRole::OnSurface,
    );
    text.color = Some(paint.content);
    text.draw(
        canvas,
        rect(bounds.x + pad, bounds.y, text_w, bounds.height),
    );
    canvas.glyph(
        rect(
            right(bounds) - pad - chevron,
            bounds.y,
            chevron,
            bounds.height,
        ),
        "chevron-down",
        chevron,
        paint.content,
    );
}

fn segments_width(canvas: &mut ControlCanvas<'_>, draw: Draw<'_>, values: &[&str]) -> f32 {
    values
        .iter()
        .map(|text| {
            draw.label(
                canvas,
                text,
                Style::FONT_SIZE_BODY,
                400,
                ColorRole::OnSurface,
            )
            .measure(canvas, None)
            .width
                + draw.px(2.0 * Style::SPACE_SM)
        })
        .sum()
}

fn segments(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    id: &str,
    values: &[&str],
    selected: usize,
    bounds: Rect,
) {
    let items: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(i, &text)| Segment {
            state: draw.input.control(&format!("{id}/{i}")),
            ..Segment::new(text)
        })
        .collect();
    let mut control = Segmented::new(&items);
    control.compact = true;
    control.equal_widths = false;
    control.surface_opacity = draw.style.card_opacity;
    control.select(selected);
    let start = canvas.ops.len();
    control.draw(canvas, id, bounds);
    for op in &mut canvas.ops[start..] {
        if let kaze_render::PaintOp::Text { payload, .. } = op {
            payload.font_family.clone_from(&draw.style.font_family);
        }
    }
}

fn paint_grid(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    view: Rect,
    state: &WallpaperState<'_>,
) {
    const COLUMNS: usize = 5;
    let px = |n| draw.px(n);
    let query = state.filter.to_lowercase();
    let list: Vec<_> = state
        .tiles
        .iter()
        .enumerate()
        .filter(|(_, tile)| {
            query.is_empty()
                || tile.name.to_lowercase().contains(&query)
                || tile.path.to_lowercase().contains(&query)
        })
        .collect();
    let gap = px(Style::SPACE_MD);
    let caption = px(Style::SPACE_XS + Style::FONT_SIZE_CAPTION * 1.4);
    let w = (view.width - gap * (COLUMNS - 1) as f32) / COLUMNS as f32;
    let h = px(180.0 * 0.78) - if state.show_names { 0.0 } else { caption };
    let stride = h + gap;
    let extent = list.len().div_ceil(COLUMNS) as f32 * stride - gap;
    draw.scroll(
        canvas,
        "wallpaper-scroll",
        view,
        extent.max(0.0),
        state.scroll_offset,
        |canvas, offset| {
            canvas.hit("wallpaper-grid", view, ControlState::default());
            let first_row = (offset / stride).floor() as usize;
            let rows = (view.height / stride).ceil() as usize + 1;
            for (pos, &(index, tile)) in list
                .iter()
                .enumerate()
                .skip(first_row * COLUMNS)
                .take(rows * COLUMNS)
            {
                let x = view.x + (pos % COLUMNS) as f32 * (w + gap);
                let y = view.y + (pos / COLUMNS) as f32 * stride - offset;
                let cell = rect(x, y, w, h);
                let photo = inset(
                    rect(x, y, w, h - if state.show_names { caption } else { 0.0 }),
                    px(4.0),
                    px(4.0),
                );
                paint_tile(
                    canvas,
                    draw,
                    cell,
                    photo,
                    index,
                    tile,
                    state.selected == Some(index),
                    state.show_names,
                );
            }
        },
    );
}

fn cover_thumbnail(path: &str, frame: Rect, scale: f32) -> Option<Texture> {
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Mutex, OnceLock};

    #[derive(Clone, Debug, Eq, Hash, PartialEq)]
    struct ThumbKey(String, u128, u64, u32, u32);

    type ThumbCache = Mutex<(HashMap<ThumbKey, Texture>, VecDeque<ThumbKey>)>;

    static CACHE: OnceLock<ThumbCache> = OnceLock::new();
    if frame.width <= 0.0 || frame.height <= 0.0 {
        return None;
    }
    let out_w = (frame.width * scale).ceil().max(1.0) as u32;
    let out_h = (frame.height * scale).ceil().max(1.0) as u32;
    let meta = std::fs::metadata(path).ok();
    let (modified, bytes) = meta.map_or((0, 0), |m| {
        let nanos = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        (nanos, m.len())
    });
    let key = ThumbKey(path.to_owned(), modified, bytes, out_w, out_h);
    let cache = CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    if let Ok(mut guard) = cache.lock() {
        if let Some(hit) = guard.0.get(&key).cloned() {
            guard.1.retain(|entry| entry != &key);
            guard.1.push_back(key);
            return Some(hit);
        }
    }
    let (width, height, pixels) = load_image_file_conformance(path).ok()?;
    if width <= 0 || height <= 0 {
        return None;
    }
    let src_w = width as usize;
    let src_h = height as usize;
    let cover_scale = (out_w as f64 / src_w as f64).max(out_h as f64 / src_h as f64);
    let scaled_w = src_w as f64 * cover_scale;
    let scaled_h = src_h as f64 * cover_scale;
    let off_u = (scaled_w - out_w as f64) / scaled_w;
    let off_v = (scaled_h - out_h as f64) / scaled_h;
    let crop_x0 = (off_u * 0.5) * src_w as f64;
    let crop_y0 = (off_v * 0.5) * src_h as f64;
    let crop_w = (1.0 - off_u) * src_w as f64;
    let crop_h = (1.0 - off_v) * src_h as f64;
    let mut out = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    let step_x = crop_w / out_w as f64;
    let step_y = crop_h / out_h as f64;
    if step_x > 1.25 || step_y > 1.25 {
        for y in 0..out_h as usize {
            let sy0 = crop_y0 + y as f64 * step_y;
            let sy1 = (sy0 + step_y).min(src_h as f64);
            let iy0 = (sy0.floor() as usize).min(src_h - 1);
            let iy1 = ((sy1.ceil() as usize).max(iy0 + 1)).min(src_h);
            for x in 0..out_w as usize {
                let sx0 = crop_x0 + x as f64 * step_x;
                let sx1 = (sx0 + step_x).min(src_w as f64);
                let ix0 = (sx0.floor() as usize).min(src_w - 1);
                let ix1 = ((sx1.ceil() as usize).max(ix0 + 1)).min(src_w);
                let mut acc = [0.0_f64; 4];
                let mut wsum = 0.0_f64;
                for iy in iy0..iy1 {
                    let wy = ((iy + 1) as f64).min(sy1) - (iy as f64).max(sy0);
                    if wy <= 0.0 {
                        continue;
                    }
                    let row = iy * src_w;
                    for ix in ix0..ix1 {
                        let wx = ((ix + 1) as f64).min(sx1) - (ix as f64).max(sx0);
                        let w = wx * wy;
                        if w <= 0.0 {
                            continue;
                        }
                        let idx = (row + ix) * 4;
                        for c in 0..4 {
                            acc[c] += f64::from(pixels[idx + c]) * w;
                        }
                        wsum += w;
                    }
                }
                let dst = (y * out_w as usize + x) * 4;
                let inv = if wsum > 0.0 { 1.0 / wsum } else { 0.0 };
                for c in 0..4 {
                    out[dst + c] = (acc[c] * inv).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    } else {
        let max_x = (src_w - 1) as isize;
        let max_y = (src_h - 1) as isize;
        for y in 0..out_h as usize {
            let sy = crop_y0 + (y as f64 + 0.5) * step_y - 0.5;
            let y0 = (sy.floor() as isize).clamp(0, max_y) as usize;
            let y1 = ((sy.floor() as isize) + 1).clamp(0, max_y) as usize;
            let fy = sy - sy.floor();
            for x in 0..out_w as usize {
                let sx = crop_x0 + (x as f64 + 0.5) * step_x - 0.5;
                let x0 = (sx.floor() as isize).clamp(0, max_x) as usize;
                let x1 = ((sx.floor() as isize) + 1).clamp(0, max_x) as usize;
                let fx = sx - sx.floor();
                let i00 = (y0 * src_w + x0) * 4;
                let i10 = (y0 * src_w + x1) * 4;
                let i01 = (y1 * src_w + x0) * 4;
                let i11 = (y1 * src_w + x1) * 4;
                let dst = (y * out_w as usize + x) * 4;
                let w00 = (1.0 - fx) * (1.0 - fy);
                let w10 = fx * (1.0 - fy);
                let w01 = (1.0 - fx) * fy;
                let w11 = fx * fy;
                for c in 0..4 {
                    let val = f64::from(pixels[i00 + c]) * w00
                        + f64::from(pixels[i10 + c]) * w10
                        + f64::from(pixels[i01 + c]) * w01
                        + f64::from(pixels[i11 + c]) * w11;
                    out[dst + c] = val.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    let texture = Texture::new(out_w, out_h, out)?;
    if let Ok(mut guard) = cache.lock() {
        guard.0.insert(key.clone(), texture.clone());
        guard.1.push_back(key);
        while guard.0.len() > 64 {
            if let Some(oldest) = guard.1.pop_front() {
                guard.0.remove(&oldest);
            }
        }
    }
    Some(texture)
}

#[allow(clippy::too_many_arguments)]
fn paint_tile(
    canvas: &mut ControlCanvas<'_>,
    draw: Draw<'_>,
    cell: Rect,
    photo: Rect,
    index: usize,
    tile: &WallpaperTile<'_>,
    selected: bool,
    show_names: bool,
) {
    use ColorRole::*;
    let px = |n| draw.px(n);
    let id = format!("wallpaper:{index}");
    let control = draw.input.control(&id);
    canvas.hit(&id, cell, control);
    let active = tile.active || selected || control.focused;
    let highlighted = active || control.hovered;
    let zoom = if active {
        1.04
    } else if control.hovered {
        1.025
    } else {
        1.0
    };
    let height = photo.height * zoom - if active { px(2.0) } else { 0.0 };
    let frame = center(photo, photo.width * zoom, height);
    let radius = canvas.theme.radius(Style::RADIUS_LG);
    let decoded = if tile.thumbnail.is_none()
        && !tile.loading
        && !tile.directory
        && tile.color.is_none()
        && !tile.path.is_empty()
    {
        cover_thumbnail(tile.path, photo, canvas.text_scale)
    } else {
        None
    };
    let border = canvas.color(if selected {
        Primary
    } else if tile.active || control.focused {
        Secondary
    } else if control.hovered {
        Hover
    } else {
        OutlineVariant
    });
    let bw = px(if highlighted {
        Style::EMPHASIZED_BORDER_WIDTH
    } else {
        Style::BORDER_WIDTH
    });
    if let Some(texture) = tile.thumbnail.or(decoded.as_ref()) {
        canvas.image(
            frame,
            texture,
            ImageStyle {
                fit_mode: ImageFitMode::Cover,
                radius,
                border_color: border,
                border_width: bw,
                ..ImageStyle::default()
            },
        );
    } else {
        canvas.frame(
            frame,
            Radii::uniform(radius),
            tile.color.unwrap_or_else(|| {
                canvas
                    .color(SurfaceContainer)
                    .multiply_alpha(draw.style.card_opacity)
            }),
            Some((border, bw)),
        );
        if tile.color.is_none() {
            let glyph = if tile.directory {
                "folder"
            } else if tile.loading {
                "hourglass"
            } else {
                "photo"
            };
            let color = if tile.directory {
                canvas.color(Primary)
            } else {
                canvas.color(OnSurfaceVariant).multiply_alpha(0.5)
            };
            canvas.glyph(
                frame,
                glyph,
                frame.height * if tile.directory { 0.45 } else { 0.32 },
                color,
            );
        }
    }
    if !tile.directory {
        let star_id = format!("favorite:{index}");
        let state = draw.input.control(&star_id);
        let size = px(Style::CONTROL_HEIGHT_SM);
        let hit = rect(right(frame) - size, frame.y, size, size);
        let glyph = if tile.favorite { "star-filled" } else { "star" };
        let fg = if tile.favorite || state.hovered {
            canvas.color(Primary)
        } else {
            UNFAVORITED_STAR_COLOR
        };
        let icon = px(Style::FONT_SIZE_BODY) * zoom;
        canvas.glyph(
            rect(hit.x, hit.y + px(1.0), size, size),
            glyph,
            icon,
            canvas.color(Shadow).multiply_alpha(0.58),
        );
        canvas.glyph(hit, glyph, icon, fg);
        canvas.hit(&star_id, hit, state);
    }
    if show_names {
        let text = if tile.name.is_empty() {
            tile.path.rsplit('/').next().unwrap_or(tile.path)
        } else {
            tile.name
        };
        let role = if active { Secondary } else { OnSurfaceVariant };
        let label = centered(draw.label(canvas, text, Style::FONT_SIZE_CAPTION, 400, role));
        let height = label.measure(canvas, Some(photo.width)).height;
        label.draw(
            canvas,
            rect(
                photo.x,
                bottom(photo) + px(Style::SPACE_XS),
                photo.width,
                height,
            ),
        );
    }
}
