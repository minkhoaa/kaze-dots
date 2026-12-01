use crate::config::WallpaperTransition as Effect;
use std::f32::consts::TAU;

pub const MAX_IMAGE_DIMENSION: u32 = 16_384;
pub const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;

pub fn validate_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > MAX_IMAGE_DIMENSION
        || height > MAX_IMAGE_DIMENSION
        || u64::from(width) * u64::from(height) * 4 > MAX_IMAGE_BYTES
    {
        return Err(format!(
            "unsupported wallpaper dimensions: {width}x{height}"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewBackdrop {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl OverviewBackdrop {
    pub fn from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Option<Self> {
        validate_dimensions(width, height).ok()?;
        let expected_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        (bgra.len() == expected_len).then_some(Self {
            width,
            height,
            bgra,
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.bgra
    }
}

const SPIRAL_TILE: usize = 6;
const MELT_COLUMN: usize = 4;
const ROTATION_STEPS: usize = 128;
const FIXED_SHIFT: i32 = 14;
const FIXED_ONE: i32 = 1 << FIXED_SHIFT;

/// State and scratch storage for one wallpaper transition. The caller provides
/// the render target, normally the next wl_shm slot, and drives the frame clock.
pub struct TransitionRenderer {
    effect: Effect,
    width: usize,
    height: usize,
    origin: (f32, f32),
    angle_deg: f32,
    spiral: Vec<u8>,
    columns: Vec<usize>,
}

impl TransitionRenderer {
    /// `origin` is a normalized point on this output, with the center as fallback.
    pub fn new(
        effect: Effect,
        width: u32,
        height: u32,
        angle_deg: f32,
        origin: Option<(f32, f32)>,
    ) -> Self {
        let (width, height) = if validate_dimensions(width, height).is_ok() {
            (width, height)
        } else {
            (0, 0)
        };
        let (ox, oy) = origin
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .unwrap_or((0.5, 0.5));
        let origin = (
            ox.clamp(0.0, 1.0) * width.saturating_sub(1) as f32,
            oy.clamp(0.0, 1.0) * height.saturating_sub(1) as f32,
        );
        let (width, height) = (width as usize, height as usize);
        let spiral = if effect == Effect::Golden {
            spiral_thresholds(width, height)
        } else {
            Vec::new()
        };
        let scratch = match effect {
            Effect::Zoom => width,
            Effect::Melt => width.div_ceil(MELT_COLUMN),
            _ => 0,
        };
        let angle_deg = if angle_deg.is_finite() {
            angle_deg.rem_euclid(360.0)
        } else {
            0.0
        };
        Self {
            effect,
            width,
            height,
            origin,
            angle_deg,
            spiral,
            columns: vec![0; scratch],
        }
    }

    pub fn render(&mut self, from: &[u8], to: &[u8], output: &mut [u8], progress: f32) -> bool {
        let Some(len) = self
            .width
            .checked_mul(self.height)
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            return false;
        };
        if len == 0
            || from.len() != len
            || to.len() != len
            || output.len() != len
            || !progress.is_finite()
        {
            return false;
        }
        if progress >= 1.0 || self.effect == Effect::None {
            output.copy_from_slice(to);
            return true;
        }
        if progress <= 0.0 {
            output.copy_from_slice(from);
            return true;
        }
        let frames = Frames {
            from,
            to,
            output,
            stride: self.width * 4,
        };
        match self.effect {
            Effect::None => (),
            Effect::Fade => blend(
                frames.from,
                frames.to,
                frames.output,
                blend_weight(progress),
            ),
            Effect::Wipe => self.wipe(frames, progress),
            Effect::Disc => self.disc(frames, progress),
            Effect::Stripes => self.stripes(frames, progress),
            Effect::Zoom => self.zoom(frames, progress),
            Effect::Honeycomb => self.cells(frames, progress, true),
            Effect::Vortex => self.vortex(frames, progress),
            Effect::Pixel => self.pixelate(frames, progress),
            Effect::Diamond => self.cells(frames, progress, false),
            Effect::Golden => self.golden(frames, progress),
            Effect::Melt => self.melt(frames, progress),
            Effect::Crt => self.crt(frames, progress),
        }
        true
    }

    fn wipe(&self, mut frames: Frames<'_>, progress: f32) {
        let (y_slope, x_slope) = self.angle_deg.to_radians().sin_cos();
        let x_range = x_slope * self.width as f32;
        let y_range = y_slope * self.height as f32;
        let start = x_range.min(0.0) + y_range.min(0.0);
        let end = x_range.max(0.0) + y_range.max(0.0);
        let edge = start + (end - start) * progress;
        for y in 0..self.height {
            let relative = edge - y as f32 * y_slope;
            if x_slope.abs() < 0.0001 {
                frames.row_with_reveal(y, if relative >= 0.0 { 0..self.width } else { 0..0 });
                continue;
            }
            let split = (relative / x_slope).round().clamp(0.0, self.width as f32) as usize;
            frames.row_with_reveal(
                y,
                if x_slope > 0.0 {
                    0..split
                } else {
                    split..self.width
                },
            );
        }
    }

    fn disc(&self, mut frames: Frames<'_>, progress: f32) {
        let (ox, oy) = self.origin;
        let far_x = ox.max(self.width.saturating_sub(1) as f32 - ox);
        let far_y = oy.max(self.height.saturating_sub(1) as f32 - oy);
        let radius_sq = (far_x * far_x + far_y * far_y) * progress * progress;
        for y in 0..self.height {
            let dy = y as f32 - oy;
            let remaining = radius_sq - dy * dy;
            if remaining < 0.0 {
                frames.row_with_reveal(y, 0..0);
                continue;
            }
            let half = remaining.sqrt();
            let start = (ox - half).ceil().max(0.0) as usize;
            let end = ((ox + half).floor() as usize + 1).min(self.width);
            frames.row_with_reveal(y, start..end.max(start));
        }
    }

    fn stripes(&self, mut frames: Frames<'_>, progress: f32) {
        let band_height = self.height.div_ceil(16);
        for y in 0..self.height {
            let band = y / band_height;
            let delay = (band % 4) as f32 * 0.07;
            let reveal =
                (self.width as f32 * (progress * 1.21 - delay).clamp(0.0, 1.0)).round() as usize;
            frames.row_with_reveal(
                y,
                if band.is_multiple_of(2) {
                    0..reveal
                } else {
                    self.width - reveal..self.width
                },
            );
        }
    }

    fn zoom(&mut self, frames: Frames<'_>, progress: f32) {
        let scale = 1.0 + (1.0 - progress) * 0.44;
        let center_x = self.width.saturating_sub(1) as f32 * 0.5;
        let center_y = self.height.saturating_sub(1) as f32 * 0.5;
        for (x, index) in self.columns.iter_mut().enumerate() {
            *index = scaled_coordinate(x, center_x, scale, self.width) * 4;
        }
        let weight = blend_weight(progress);
        for (y, output) in frames.output.chunks_exact_mut(frames.stride).enumerate() {
            let source_y = scaled_coordinate(y, center_y, scale, self.height) * frames.stride;
            let start = y * frames.stride;
            let from = &frames.from[start..start + frames.stride];
            let to = &frames.to[source_y..source_y + frames.stride];
            for (x, (out, old)) in output
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(from.as_chunks::<4>().0)
                .enumerate()
            {
                let col = self.columns[x];
                blend(old, &to[col..col + 4], out, weight);
            }
        }
    }

    fn cells(&self, mut frames: Frames<'_>, progress: f32, hex: bool) {
        frames.output.copy_from_slice(frames.from);
        let cell = (self.width.min(self.height) as i32 / 10).clamp(12, 120) / 4 * 4;
        let half = cell / 2;
        let pitch = if hex { cell * 3 / 4 } else { half };
        let cx = self.width as f32 * 0.5;
        let cy = self.height as f32 * 0.5;
        for y in 0..self.height {
            let row = y as i32 / pitch;
            for band in row..=row + 1 {
                let distance_y = (y as i32 - band * pitch).abs();
                if distance_y > half {
                    continue;
                }
                let shift = band.rem_euclid(2) * half;
                let mut x = shift - cell;
                while x - half < self.width as i32 {
                    let dist = ((x as f32 - cx).abs() / cx
                        + (band as f32 * pitch as f32 - cy).abs() / cy)
                        * 0.5;
                    let local = (progress * 1.32 - dist.min(1.0) * 0.32).clamp(0.0, 1.0);
                    let radius = if hex {
                        let base = (cell - (distance_y * 2).max(half)).min(half);
                        (base as f32 * local).ceil() as i32
                    } else {
                        (half as f32 * local).ceil() as i32 - distance_y
                    };
                    if radius > 0 {
                        let start = (x - radius).clamp(0, self.width as i32) as usize;
                        let end = (x + radius).clamp(0, self.width as i32) as usize;
                        frames.write_reveal(y, start..end);
                    }
                    x += cell;
                }
            }
        }
    }

    fn vortex(&self, frames: Frames<'_>, progress: f32) {
        let ox = (self.width.saturating_sub(1) / 2) as i32;
        let oy = (self.height.saturating_sub(1) / 2) as i32;
        let max_radius_sq = ((ox as i64 + 1).pow(2) + (oy as i64 + 1).pow(2)).max(1);
        let phase = (4.0 * progress * (1.0 - progress)) * TAU * 0.48;
        let rotations: [(i32, i32); ROTATION_STEPS] = std::array::from_fn(|ring| {
            let radius = (ring as f32 / (ROTATION_STEPS - 1) as f32).sqrt();
            let (sin, cos) = (phase * (1.0 - radius).powi(2)).sin_cos();
            (
                (sin * FIXED_ONE as f32).round() as i32,
                (cos * FIXED_ONE as f32).round() as i32,
            )
        });
        let weight = blend_weight(progress);
        let width_end = self.width as i32 - 1;
        let height_end = self.height as i32 - 1;
        let ring_multiplier = ((ROTATION_STEPS - 1) as i64 * (1 << 22) / max_radius_sq).max(1);
        for (y, output) in frames.output.chunks_exact_mut(frames.stride).enumerate() {
            let dy = y as i32 - oy;
            let y_radius = i64::from(dy).pow(2);
            let start = y * frames.stride;
            let from = &frames.from[start..start + frames.stride];
            for (x, (out, old)) in output
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(from.as_chunks::<4>().0)
                .enumerate()
            {
                let dx = x as i32 - ox;
                let ring = (((i64::from(dx).pow(2) + y_radius) * ring_multiplier) >> 22) as usize;
                let (sin, cos) = rotations[ring.min(ROTATION_STEPS - 1)];
                let src_x =
                    (ox + ((dx * cos - dy * sin) >> FIXED_SHIFT)).clamp(0, width_end) as usize;
                let src_y =
                    (oy + ((dx * sin + dy * cos) >> FIXED_SHIFT)).clamp(0, height_end) as usize;
                let index = src_y * frames.stride + src_x * 4;
                blend(old, &frames.to[index..index + 4], out, weight);
            }
        }
    }

    fn pixelate(&self, frames: Frames<'_>, progress: f32) {
        let block = (1.0
            + (1.0 - (2.0 * progress - 1.0).abs()).powi(2)
                * (self.width.min(self.height) as f32 / 22.0))
            .round() as usize;
        let weight = blend_weight(progress);
        for (y, row) in frames.output.chunks_exact_mut(frames.stride).enumerate() {
            let source_y = ((y / block) * block + block / 2).min(self.height - 1);
            for (x, pixels) in row.chunks_mut(block * 4).enumerate() {
                let source_x = (x * block + block / 2).min(self.width - 1);
                let index = source_y * frames.stride + source_x * 4;
                let mut mixed = [0; 4];
                blend(
                    &frames.from[index..index + 4],
                    &frames.to[index..index + 4],
                    &mut mixed,
                    weight,
                );
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    *pixel = mixed;
                }
            }
        }
    }

    fn golden(&self, mut frames: Frames<'_>, progress: f32) {
        let cols = self.width.div_ceil(SPIRAL_TILE);
        let step = (progress * 255.0) as u8;
        frames.output.copy_from_slice(frames.from);
        for (y, cells) in self.spiral.chunks_exact(cols).enumerate() {
            let top = y * SPIRAL_TILE;
            let height = SPIRAL_TILE.min(self.height - top);
            for (x, threshold) in cells.iter().enumerate() {
                if *threshold >= step {
                    continue;
                }
                let left = x * SPIRAL_TILE;
                let right = (left + SPIRAL_TILE).min(self.width);
                for row in top..top + height {
                    frames.write_reveal(row, left..right);
                }
            }
        }
    }

    fn melt(&mut self, frames: Frames<'_>, progress: f32) {
        for (x, head) in self.columns.iter_mut().enumerate() {
            let hash = |seed: u32| {
                let mixed = seed.wrapping_mul(2_654_435_761);
                ((mixed ^ (mixed >> 13)) & 255) as f32 / 255.0
            };
            let noise = hash(x as u32 + 1) * 0.30 + hash((x / 9) as u32 + 31) * 0.70;
            *head = (self.height as f32 * (progress * 1.42 - noise * 0.42).clamp(0.0, 1.0)).round()
                as usize;
        }
        for (y, row) in frames.output.chunks_exact_mut(frames.stride).enumerate() {
            for (column, pixels) in row.chunks_mut(MELT_COLUMN * 4).enumerate() {
                let head = self.columns[column];
                let x = column * MELT_COLUMN * 4;
                let (source, source_y) = if y < head {
                    (frames.to, y)
                } else {
                    (frames.from, y - head)
                };
                let offset = source_y * frames.stride + x;
                pixels.copy_from_slice(&source[offset..offset + pixels.len()]);
            }
        }
    }

    fn crt(&self, frames: Frames<'_>, progress: f32) {
        let opening = progress >= 0.5;
        let spread = (2.0 * progress - 1.0).abs();
        let lines = (self.height as f32 * spread.powf(1.45)).round().max(1.0) as usize;
        let top = (self.height - lines) / 2;
        let source = if opening { frames.to } else { frames.from };
        for (y, row) in frames.output.chunks_exact_mut(frames.stride).enumerate() {
            if y < top || y >= top + lines {
                for pixel in row.as_chunks_mut::<4>().0 {
                    *pixel = [0, 0, 0, 255];
                }
                continue;
            }
            let source_y = ((2 * (y - top) + 1) * self.height / (2 * lines)).min(self.height - 1);
            let offset = source_y * frames.stride;
            row.copy_from_slice(&source[offset..offset + frames.stride]);
            if !y.is_multiple_of(2) {
                let gain = blend_weight(0.58 + 0.42 * spread);
                for pixel in row.as_chunks_mut::<4>().0 {
                    for channel in &mut pixel[..3] {
                        *channel = ((u16::from(*channel) * gain) >> 8) as u8;
                    }
                }
            }
        }
    }
}

struct Frames<'a> {
    from: &'a [u8],
    to: &'a [u8],
    output: &'a mut [u8],
    stride: usize,
}

impl Frames<'_> {
    fn row_with_reveal(&mut self, row: usize, range: std::ops::Range<usize>) {
        let start = row * self.stride;
        let end = start + self.stride;
        let reveal_start = start + range.start * 4;
        let reveal_end = start + range.end * 4;
        self.output[start..reveal_start].copy_from_slice(&self.from[start..reveal_start]);
        self.output[reveal_start..reveal_end].copy_from_slice(&self.to[reveal_start..reveal_end]);
        self.output[reveal_end..end].copy_from_slice(&self.from[reveal_end..end]);
    }

    fn write_reveal(&mut self, row: usize, range: std::ops::Range<usize>) {
        let start = row * self.stride + range.start * 4;
        let end = row * self.stride + range.end * 4;
        self.output[start..end].copy_from_slice(&self.to[start..end]);
    }
}

fn scaled_coordinate(point: usize, center: f32, scale: f32, end: usize) -> usize {
    (center + (point as f32 - center) / scale)
        .round()
        .clamp(0.0, (end - 1) as f32) as usize
}

fn blend_weight(progress: f32) -> u16 {
    (progress * 256.0).round() as u16
}

fn blend(from: &[u8], to: &[u8], out: &mut [u8], weight: u16) {
    let inverse = 256 - weight;
    for ((out, &from), &to) in out.iter_mut().zip(from).zip(to) {
        *out = ((u16::from(from) * inverse + u16::from(to) * weight + 128) >> 8) as u8;
    }
}

fn spiral_thresholds(width: usize, height: usize) -> Vec<u8> {
    let half_width = width as f32 * 0.5;
    let half_height = height as f32 * 0.5;
    let max_radius = half_width.hypot(half_height).max(1.0);
    let golden_ratio = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let growth = (4.0 * golden_ratio.ln()).recip();
    let columns = width.div_ceil(SPIRAL_TILE);
    let rows = height.div_ceil(SPIRAL_TILE);
    let mut thresholds = Vec::with_capacity(columns * rows);
    for y in 0..rows {
        let dy = (y * SPIRAL_TILE + SPIRAL_TILE / 2) as f32 - half_height;
        for x in 0..columns {
            let dx = (x * SPIRAL_TILE + SPIRAL_TILE / 2) as f32 - half_width;
            let radius = (dx.hypot(dy) / max_radius).clamp(0.0001, 1.0);
            let angle = dy.atan2(dx) / TAU;
            let turn = (angle - radius.ln() * growth).rem_euclid(1.0);
            thresholds.push((turn * 0.74 + radius * 0.26).mul_add(254.0, 0.0) as u8);
        }
    }
    thresholds
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_effects_render_distinct_intermediate_frames_and_exact_endpoints() {
        let effects = [
            Effect::Fade,
            Effect::Wipe,
            Effect::Disc,
            Effect::Stripes,
            Effect::Zoom,
            Effect::Honeycomb,
            Effect::Vortex,
            Effect::Pixel,
            Effect::Diamond,
            Effect::Golden,
            Effect::Melt,
            Effect::Crt,
        ];
        let (width, height) = (257, 143);
        let pixels = width * height;
        let from: Vec<u8> = (0..pixels)
            .flat_map(|i| [35, (i / width) as u8, (i % width) as u8, 255])
            .collect();
        let to: Vec<u8> = (0..pixels)
            .flat_map(|i| [199, (i % width) as u8, (i / width) as u8, 255])
            .collect();
        let mut output = vec![0; from.len()];
        let mut midpoints = HashSet::new();
        for effect in effects {
            let mut renderer = TransitionRenderer::new(effect, width, height, 35.0, None);
            assert!(renderer.render(&from, &to, &mut output, 0.0));
            assert_eq!(output, from);
            let frames: HashSet<_> = [0.19, 0.50, 0.81]
                .into_iter()
                .map(|p| {
                    assert!(renderer.render(&from, &to, &mut output, p));
                    assert!(output != from && output != to, "{effect:?} at {p}");
                    assert!(output
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|pixel| pixel[3] == 255));
                    if p == 0.5 {
                        assert!(
                            midpoints.insert(output.clone()),
                            "same effect at midpoint: {effect:?}"
                        );
                    }
                    output.clone()
                })
                .collect();
            assert_eq!(frames.len(), 3, "{effect:?}");
            assert!(renderer.render(&from, &to, &mut output, 1.0));
            assert_eq!(output, to);
        }
    }

    #[test]
    fn disc_origin_and_wipe_angle_change_their_reveal_directions() {
        let (width, height) = (15, 11);
        let len = width as usize * height as usize * 4;
        let mut output = vec![0; len];
        let from = vec![0; len];
        let to = vec![255; len];
        let mut disc = TransitionRenderer::new(Effect::Disc, width, height, 0.0, Some((0.0, 0.0)));
        assert!(disc.render(&from, &to, &mut output, 0.18));
        assert_eq!(output[0], 255);
        assert_eq!(output[len - 4], 0);

        let mut wipe = TransitionRenderer::new(Effect::Wipe, width, height, 90.0, None);
        assert!(wipe.render(&from, &to, &mut output, 0.5));
        assert!(output[..width as usize * 4]
            .iter()
            .all(|value| *value == 255));
        assert!(output[len - width as usize * 4..]
            .iter()
            .all(|value| *value == 0));
        let mut reverse = TransitionRenderer::new(Effect::Wipe, width, height, -90.0, None);
        assert!(reverse.render(&from, &to, &mut output, 0.5));
        assert!(output[..width as usize * 4].iter().all(|value| *value == 0));
        assert!(output[len - width as usize * 4..]
            .iter()
            .all(|value| *value == 255));
    }

    #[test]
    fn none_snaps_to_the_target_and_bad_canvas_is_ignored() {
        let mut renderer = TransitionRenderer::new(Effect::None, 1, 1, 0.0, None);
        let mut output = [0; 4];
        assert!(renderer.render(&[5; 4], &[7; 4], &mut output, 0.0));
        assert_eq!(output, [7; 4]);
        assert!(!renderer.render(&[5; 3], &[7; 4], &mut output, 0.0));
        assert!(!renderer.render(&[5; 4], &[7; 4], &mut output, f32::NAN));
        assert_eq!(output, [7; 4]);
    }
}
