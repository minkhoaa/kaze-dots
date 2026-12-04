use std::collections::HashMap;

use crate::color::{adjust_surface, hue_distance, shift_hue, Color, Hct};
use crate::contrast::ensure_contrast;
use crate::fixed_palette::{set_generated_hover_tokens, synthesize_terminal_palette_tokens};
use crate::palette::{GeneratedPalette, TokenMap};
use crate::scheme::Scheme;

const WHITE_X: f64 = 95.047;
const WHITE_Y: f64 = 100.0;
const WHITE_Z: f64 = 108.883;

#[derive(Clone, Copy, Debug, Default)]
struct LabColor {
    l: f64,
    a: f64,
    b: f64,
}

fn linearize(c: i32) -> f64 {
    let n = c as f64 / 255.0;
    if n <= 0.04045 {
        n / 12.92
    } else {
        ((n + 0.055) / 1.055).powf(2.4)
    }
}

fn delinearize(v: f64) -> i32 {
    let n = if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (n * 255.0).round().clamp(0.0, 255.0) as i32
}

fn lab_f(t: f64) -> f64 {
    if t > 0.008856 {
        t.cbrt()
    } else {
        (903.3 * t + 16.0) / 116.0
    }
}

fn lab_f_inv(t: f64) -> f64 {
    if t > 0.206893 {
        t * t * t
    } else {
        (116.0 * t - 16.0) / 903.3
    }
}

fn rgb_to_lab(c: Color) -> LabColor {
    let lr = linearize(c.r);
    let lg = linearize(c.g);
    let lb = linearize(c.b);
    let x = (0.4124564 * lr + 0.3575761 * lg + 0.1804375 * lb) * 100.0;
    let y = (0.2126729 * lr + 0.7151522 * lg + 0.0721750 * lb) * 100.0;
    let z = (0.0193339 * lr + 0.1191920 * lg + 0.9503041 * lb) * 100.0;
    let fx = lab_f(x / WHITE_X);
    let fy = lab_f(y / WHITE_Y);
    let fz = lab_f(z / WHITE_Z);
    LabColor {
        l: 116.0 * fy - 16.0,
        a: 500.0 * (fx - fy),
        b: 200.0 * (fy - fz),
    }
}

fn lab_to_rgb(lab: LabColor) -> Color {
    let fy = (lab.l + 16.0) / 116.0;
    let fx = lab.a / 500.0 + fy;
    let fz = fy - lab.b / 200.0;
    let x = WHITE_X * lab_f_inv(fx) / 100.0;
    let y = WHITE_Y * lab_f_inv(fy) / 100.0;
    let z = WHITE_Z * lab_f_inv(fz) / 100.0;
    let lr = (3.2404542 * x - 1.5371385 * y - 0.4985314 * z).clamp(0.0, 1.0);
    let lg = (-0.9692660 * x + 1.8760108 * y + 0.0415560 * z).clamp(0.0, 1.0);
    let lb = (0.0556434 * x - 0.2040259 * y + 1.0572252 * z).clamp(0.0, 1.0);
    Color::new(delinearize(lr), delinearize(lg), delinearize(lb))
}

fn lab_distance(a: LabColor, b: LabColor) -> f64 {
    let dl = a.l - b.l;
    let da = a.a - b.a;
    let db = a.b - b.b;
    (dl * dl + da * da + db * db).sqrt()
}

fn color_to_hct(c: Color) -> (f64, f64, f64) {
    let h = Hct::from_argb(c.to_argb());
    (h.hue(), h.chroma(), h.tone())
}

fn downsample_pixels(rgb: &[u8], factor: usize) -> Vec<Color> {
    let step = factor * factor;
    let npix = rgb.len() / 3;
    let mut out = Vec::with_capacity(npix / step + 1);
    let mut i = 0;
    while i < npix {
        out.push(Color::new(
            rgb[i * 3] as i32,
            rgb[i * 3 + 1] as i32,
            rgb[i * 3 + 2] as i32,
        ));
        i += step;
    }
    out
}

#[derive(Clone, Copy)]
struct Cluster {
    centroid: Color,
    representative: Color,
    count: usize,
}

fn kmeans_cluster(colors: &[Color], k: usize, iterations: usize) -> Vec<Cluster> {
    let n = colors.len();
    if n < k {
        let mut counts: HashMap<u32, usize> = HashMap::new();
        let mut order: Vec<u32> = Vec::new();
        for &c in colors {
            let argb = c.to_argb();
            let entry = counts.entry(argb).or_insert_with(|| {
                order.push(argb);
                0
            });
            *entry += 1;
        }
        return order
            .into_iter()
            .take(k)
            .map(|argb| {
                let c = Color::from_argb(argb);
                Cluster {
                    centroid: c,
                    representative: c,
                    count: counts.get(&argb).copied().unwrap_or(0),
                }
            })
            .collect();
    }

    let labs: Vec<LabColor> = colors.iter().map(|&c| rgb_to_lab(c)).collect();
    let mut sorted_idx: Vec<usize> = (0..n).collect();
    sorted_idx.sort_by(|&a, &b| labs[a].l.total_cmp(&labs[b].l));

    let step = n / k;
    let mut centroids: Vec<LabColor> = (0..k).map(|i| labs[sorted_idx[i * step]]).collect();
    let mut assignments = vec![0_usize; n];

    for _ in 0..iterations {
        for idx in 0..n {
            let mut min_dist = f64::INFINITY;
            let mut min_cluster = 0;
            for (ci, &centroid) in centroids.iter().enumerate() {
                let d = lab_distance(labs[idx], centroid);
                if d < min_dist {
                    min_dist = d;
                    min_cluster = ci;
                }
            }
            assignments[idx] = min_cluster;
        }

        let mut acc = vec![LabColor::default(); k];
        let mut cnt = vec![0_usize; k];
        for idx in 0..n {
            let ci = assignments[idx];
            acc[ci].l += labs[idx].l;
            acc[ci].a += labs[idx].a;
            acc[ci].b += labs[idx].b;
            cnt[ci] += 1;
        }
        for ci in 0..k {
            if cnt[ci] > 0 {
                let nd = cnt[ci] as f64;
                centroids[ci] = LabColor {
                    l: acc[ci].l / nd,
                    a: acc[ci].a / nd,
                    b: acc[ci].b / nd,
                };
            }
        }
    }

    let mut cluster_counts = vec![0_usize; k];
    let mut reps = vec![(Color::new(0, 0, 0), f64::INFINITY); k];
    for idx in 0..n {
        let ci = assignments[idx];
        cluster_counts[ci] += 1;
        let d = lab_distance(labs[idx], centroids[ci]);
        if d < reps[ci].1 {
            reps[ci] = (colors[idx], d);
        }
    }

    let mut results = Vec::new();
    for ci in 0..k {
        if cluster_counts[ci] > 0 {
            results.push(Cluster {
                centroid: lab_to_rgb(centroids[ci]),
                representative: reps[ci].0,
                count: cluster_counts[ci],
            });
        }
    }
    results.sort_by_key(|a| std::cmp::Reverse(a.count));
    results
}

fn hue_to_family(hue: f64) -> usize {
    if !(30.0..330.0).contains(&hue) {
        0
    } else if hue < 60.0 {
        1
    } else if hue < 105.0 {
        2
    } else if hue < 190.0 {
        3
    } else if hue < 270.0 {
        4
    } else {
        5
    }
}

fn family_center_hue(family: usize) -> f64 {
    const CENTERS: [f64; 6] = [0.0, 45.0, 82.5, 147.5, 230.0, 300.0];
    CENTERS[family.min(5)]
}

#[derive(Clone, Copy)]
struct Scored {
    color: Color,
    score: f64,
}

fn score_chroma(input: &[(Color, usize)]) -> Vec<Scored> {
    let mut out: Vec<Scored> = input
        .iter()
        .map(|&(color, count)| {
            let (hue, chroma, tone) = color_to_hct(color);
            let tone_penalty = if tone < 20.0 {
                (20.0 - tone) * 2.0
            } else if tone > 80.0 {
                (tone - 80.0) * 1.5
            } else if tone < 40.0 {
                (40.0 - tone) * 0.5
            } else if tone > 60.0 {
                (tone - 60.0) * 0.3
            } else {
                0.0
            };
            let hue_penalty = if hue > 80.0 && hue < 110.0 { 5.0 } else { 0.0 };
            let score = (chroma - tone_penalty - hue_penalty) * (count as f64).powf(0.3);
            Scored { color, score }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

#[derive(Clone, Copy)]
struct FamilyEntry {
    color: Color,
    chroma: f64,
    count: usize,
}

fn score_count(input: &[(Color, usize)]) -> Vec<Scored> {
    let mut families: [Vec<FamilyEntry>; 6] = Default::default();
    let mut any_colorful = false;
    for &(color, count) in input {
        let (hue, chroma, _) = color_to_hct(color);
        if chroma >= 10.0 {
            families[hue_to_family(hue)].push(FamilyEntry {
                color,
                chroma,
                count,
            });
            any_colorful = true;
        }
    }

    if !any_colorful {
        let mut result: Vec<Scored> = input
            .iter()
            .map(|&(color, count)| Scored {
                color,
                score: count as f64,
            })
            .collect();
        result.sort_by(|a, b| b.score.total_cmp(&a.score));
        return result;
    }

    let mut family_totals: Vec<(usize, usize)> = families
        .iter()
        .enumerate()
        .filter(|(_, entries)| !entries.is_empty())
        .map(|(fam, entries)| (fam, entries.iter().map(|e| e.count).sum()))
        .collect();
    family_totals.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut result = Vec::new();
    let total_families = family_totals.len();
    for (rank, &(fam, _)) in family_totals.iter().enumerate() {
        let entries = &mut families[fam];
        entries.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| b.chroma.total_cmp(&a.chroma))
        });
        for e in entries.iter() {
            let score =
                (total_families - rank) as f64 * 1_000_000.0 + e.count as f64 * 1000.0 + e.chroma;
            result.push(Scored {
                color: e.color,
                score,
            });
        }
    }
    result.sort_by(|a, b| b.score.total_cmp(&a.score));
    result
}

fn score_dysfunctional(input: &[(Color, usize)]) -> Vec<Scored> {
    let mut families: [Vec<FamilyEntry>; 6] = Default::default();
    let mut any_colorful = false;
    for &(color, count) in input {
        let (hue, chroma, _) = color_to_hct(color);
        if chroma >= 10.0 {
            families[hue_to_family(hue)].push(FamilyEntry {
                color,
                chroma,
                count,
            });
            any_colorful = true;
        }
    }

    if !any_colorful {
        let mut result: Vec<Scored> = input
            .iter()
            .map(|&(color, count)| Scored {
                color,
                score: count as f64,
            })
            .collect();
        result.sort_by(|a, b| b.score.total_cmp(&a.score));
        return result;
    }

    let mut family_totals: Vec<(usize, usize)> = families
        .iter()
        .enumerate()
        .filter(|(_, entries)| !entries.is_empty())
        .map(|(fam, entries)| (fam, entries.iter().map(|e| e.count).sum()))
        .collect();
    family_totals.sort_by_key(|a| std::cmp::Reverse(a.1));

    let dominant_family = family_totals[0].0;
    let dominant_center = family_center_hue(dominant_family);
    let total_colorful: usize = family_totals.iter().map(|&(_, c)| c).sum();
    let min_count = total_colorful as f64 * 0.02;

    let mut distant: Vec<(usize, f64, f64)> = Vec::new();
    let mut close = vec![dominant_family];
    for &(fam, cnt) in family_totals.iter().skip(1) {
        let hue_diff = hue_distance(dominant_center, family_center_hue(fam));
        if hue_diff >= 45.0 && cnt as f64 >= min_count {
            let max_chroma = families[fam]
                .iter()
                .map(|e| e.chroma)
                .fold(0.0_f64, f64::max);
            distant.push((fam, hue_diff, max_chroma));
        } else {
            close.push(fam);
        }
    }
    distant.sort_by(|a, b| (b.1 * b.2).total_cmp(&(a.1 * a.2)));

    let mut result = Vec::new();
    let distant_len = distant.len();
    for (rank, &(fam, _, _)) in distant.iter().enumerate() {
        let entries = &mut families[fam];
        entries.sort_by(|a, b| {
            b.chroma
                .total_cmp(&a.chroma)
                .then_with(|| b.count.cmp(&a.count))
        });
        for e in entries.iter() {
            let score =
                (distant_len - rank) as f64 * 1_000_000.0 + e.chroma * 1000.0 + e.count as f64;
            result.push(Scored {
                color: e.color,
                score,
            });
        }
    }
    for fam in close {
        let entries = &mut families[fam];
        entries.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| b.chroma.total_cmp(&a.chroma))
        });
        for e in entries.iter() {
            let score = e.count as f64 * 1000.0 + e.chroma;
            result.push(Scored {
                color: e.color,
                score,
            });
        }
    }
    result.sort_by(|a, b| b.score.total_cmp(&a.score));
    result
}

fn score_muted(input: &[(Color, usize)]) -> Vec<Scored> {
    let mut out: Vec<Scored> = input
        .iter()
        .map(|&(color, count)| Scored {
            color,
            score: count as f64,
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

fn extract_palette(rgb112: &[u8], scheme: Scheme, k: usize) -> Vec<Color> {
    let sampled = downsample_pixels(rgb112, 4);
    let (cluster_count, filtered) = match scheme {
        Scheme::Vibrant => {
            let count = 20;
            let kept: Vec<Color> = sampled
                .iter()
                .copied()
                .filter(|&c| color_to_hct(c).1 >= 5.0)
                .collect();
            if kept.len() >= count * 2 {
                (count, kept)
            } else {
                (count, sampled)
            }
        }
        Scheme::Faithful | Scheme::Soft | Scheme::Dysfunctional => (48, sampled),
        Scheme::Muted => (24, sampled),
        _ => (20, sampled),
    };

    let clusters = kmeans_cluster(&filtered, cluster_count, 10);
    let scoring_input: Vec<(Color, usize)> = if scheme == Scheme::Vibrant {
        clusters.iter().map(|c| (c.centroid, c.count)).collect()
    } else {
        clusters
            .iter()
            .map(|c| (c.representative, c.count))
            .collect()
    };

    let scored = match scheme {
        Scheme::Vibrant => score_chroma(&scoring_input),
        Scheme::Faithful | Scheme::Soft => score_count(&scoring_input),
        Scheme::Dysfunctional => score_dysfunctional(&scoring_input),
        _ => score_muted(&scoring_input),
    };

    let mut final_colors: Vec<Color> = scored.into_iter().map(|s| s.color).collect();
    while final_colors.len() < k {
        if final_colors.is_empty() {
            final_colors.push(Color::new(0x67, 0x50, 0xa4));
            continue;
        }
        let base = final_colors[0];
        let offset = final_colors.len() as f64 * 60.0;
        final_colors.push(shift_hue(base, offset));
    }
    final_colors.truncate(k);
    final_colors
}

fn find_error_color(palette: &[Color]) -> Color {
    for &c in palette {
        let (h, s, l) = c.to_hsl();
        if (h <= 30.0 || h >= 330.0) && s > 0.4 && l > 0.3 && l < 0.7 {
            return c;
        }
    }
    Color::new(0xfd, 0x46, 0x63)
}

fn pick_accent_triplet(palette: &[Color], fallback_primary: Color) -> (Color, Color, Color) {
    let primary = palette.first().copied().unwrap_or(fallback_primary);
    let (primary_h, _, _) = primary.to_hsl();

    let mut secondary = shift_hue(primary, 30.0);
    if let Some(&p1) = palette.get(1) {
        let (sh, _, _) = p1.to_hsl();
        if hue_distance(primary_h, sh) > 30.0 {
            secondary = p1;
        }
    }
    let mut tertiary = shift_hue(primary, 60.0);
    if let Some(&p2) = palette.get(2) {
        let (th, _, _) = p2.to_hsl();
        let (sh, _, _) = secondary.to_hsl();
        if hue_distance(primary_h, th) > 30.0 && hue_distance(sh, th) > 30.0 {
            tertiary = p2;
        }
    }
    (primary, secondary, tertiary)
}

#[allow(clippy::too_many_arguments)]
fn build_hsl_token_map(
    primary: Color,
    on_primary: Color,
    primary_container: Color,
    on_primary_container: Color,
    primary_fixed: Color,
    primary_fixed_dim: Color,
    on_primary_fixed: Color,
    on_primary_fixed_variant: Color,
    secondary: Color,
    on_secondary: Color,
    secondary_container: Color,
    on_secondary_container: Color,
    secondary_fixed: Color,
    secondary_fixed_dim: Color,
    on_secondary_fixed: Color,
    on_secondary_fixed_variant: Color,
    tertiary: Color,
    on_tertiary: Color,
    tertiary_container: Color,
    on_tertiary_container: Color,
    tertiary_fixed: Color,
    tertiary_fixed_dim: Color,
    on_tertiary_fixed: Color,
    on_tertiary_fixed_variant: Color,
    error: Color,
    on_error: Color,
    error_container: Color,
    on_error_container: Color,
    surface: Color,
    on_surface: Color,
    surface_variant: Color,
    on_surface_variant: Color,
    surface_dim: Color,
    surface_bright: Color,
    surface_container_lowest: Color,
    surface_container_low: Color,
    surface_container: Color,
    surface_container_high: Color,
    surface_container_highest: Color,
    outline: Color,
    outline_variant: Color,
    shadow: Color,
    scrim: Color,
    inverse_surface: Color,
    inverse_on_surface: Color,
    inverse_primary: Color,
) -> TokenMap {
    let mut m = TokenMap::new();
    let pairs = [
        ("primary", primary),
        ("on_primary", on_primary),
        ("primary_container", primary_container),
        ("on_primary_container", on_primary_container),
        ("primary_fixed", primary_fixed),
        ("primary_fixed_dim", primary_fixed_dim),
        ("on_primary_fixed", on_primary_fixed),
        ("on_primary_fixed_variant", on_primary_fixed_variant),
        ("surface_tint", primary),
        ("secondary", secondary),
        ("on_secondary", on_secondary),
        ("secondary_container", secondary_container),
        ("on_secondary_container", on_secondary_container),
        ("secondary_fixed", secondary_fixed),
        ("secondary_fixed_dim", secondary_fixed_dim),
        ("on_secondary_fixed", on_secondary_fixed),
        ("on_secondary_fixed_variant", on_secondary_fixed_variant),
        ("tertiary", tertiary),
        ("on_tertiary", on_tertiary),
        ("tertiary_container", tertiary_container),
        ("on_tertiary_container", on_tertiary_container),
        ("tertiary_fixed", tertiary_fixed),
        ("tertiary_fixed_dim", tertiary_fixed_dim),
        ("on_tertiary_fixed", on_tertiary_fixed),
        ("on_tertiary_fixed_variant", on_tertiary_fixed_variant),
        ("error", error),
        ("on_error", on_error),
        ("error_container", error_container),
        ("on_error_container", on_error_container),
        ("surface", surface),
        ("on_surface", on_surface),
        ("surface_variant", surface_variant),
        ("on_surface_variant", on_surface_variant),
        ("surface_dim", surface_dim),
        ("surface_bright", surface_bright),
        ("surface_container_lowest", surface_container_lowest),
        ("surface_container_low", surface_container_low),
        ("surface_container", surface_container),
        ("surface_container_high", surface_container_high),
        ("surface_container_highest", surface_container_highest),
        ("outline", outline),
        ("outline_variant", outline_variant),
        ("shadow", shadow),
        ("scrim", scrim),
        ("inverse_surface", inverse_surface),
        ("inverse_on_surface", inverse_on_surface),
        ("inverse_primary", inverse_primary),
        ("background", surface),
        ("on_background", on_surface),
    ];
    for (k, c) in pairs {
        m.insert(k.to_owned(), c.to_argb());
    }
    m
}

fn generate_normal_dark(palette: &[Color]) -> TokenMap {
    let (primary, secondary, tertiary) = pick_accent_triplet(palette, Color::new(255, 245, 155));
    let error = find_error_color(palette);
    let (primary_h, primary_s, primary_l) = primary.to_hsl();
    let (sh2, ss2, sl2) = secondary.to_hsl();
    let (th2, ts2, tl2) = tertiary.to_hsl();

    let primary_adjusted = Color::from_hsl(primary_h, primary_s.max(0.7), primary_l.max(0.65));
    let secondary_adjusted = Color::from_hsl(sh2, ss2.max(0.6), sl2.max(0.60));
    let tertiary_adjusted = Color::from_hsl(th2, ts2.max(0.5), tl2.max(0.60));

    let make_container_dark = |base: Color| {
        let (h, s, l) = base.to_hsl();
        Color::from_hsl(h, s + 0.15 * (1.0 - s), (l - 0.35).max(0.15))
    };
    let primary_container = make_container_dark(primary_adjusted);
    let secondary_container = make_container_dark(secondary_adjusted);
    let tertiary_container = make_container_dark(tertiary_adjusted);
    let error_container = make_container_dark(error);

    let p0 = palette.first().copied().unwrap_or(primary);
    let (mut surface_hue, ssurf, _) = p0.to_hsl();
    if (160.0..=200.0).contains(&surface_hue) {
        surface_hue = (surface_hue + 10.0) % 360.0;
    }
    let surface_sat_cap = if !(60.0..=300.0).contains(&surface_hue) {
        0.35
    } else if surface_hue < 120.0 {
        0.50
    } else {
        0.90
    };

    let base_surface = Color::from_hsl(surface_hue, ssurf.min(surface_sat_cap), 0.5);
    let surface = adjust_surface(base_surface, surface_sat_cap, 0.12);
    let surface_variant = adjust_surface(base_surface, surface_sat_cap.min(0.80), 0.16);
    let surface_container_lowest = adjust_surface(base_surface, 0.85, 0.06);
    let surface_container_low = adjust_surface(base_surface, 0.85, 0.14);
    let surface_container = adjust_surface(base_surface, 0.70, 0.16);
    let surface_container_high = adjust_surface(base_surface, 0.75, 0.20);
    let surface_container_highest = adjust_surface(base_surface, 0.70, 0.24);

    let (text_h, _, _) = p0.to_hsl();
    let on_surface = ensure_contrast(Color::from_hsl(text_h, 0.05, 0.95), surface, 4.5, 0);
    let on_surface_variant =
        ensure_contrast(Color::from_hsl(text_h, 0.05, 0.70), surface_variant, 4.5, 0);

    let outline = ensure_contrast(adjust_surface(p0, 0.10, 0.30), surface, 3.0, 0);
    let outline_variant = ensure_contrast(adjust_surface(p0, 0.10, 0.40), surface, 3.0, 0);

    let dark_fg = Color::from_hsl(text_h, 0.20, 0.12);
    let on_primary = ensure_contrast(dark_fg, primary_adjusted, 4.5, 0);
    let on_secondary = ensure_contrast(dark_fg, secondary_adjusted, 4.5, 0);
    let on_tertiary = ensure_contrast(dark_fg, tertiary_adjusted, 4.5, 0);
    let on_error = ensure_contrast(dark_fg, error, 4.5, 0);

    let on_primary_container = ensure_contrast(
        Color::from_hsl(primary_h, primary_s, 0.90),
        primary_container,
        4.5,
        1,
    );
    let (sec_h, sec_s, _) = secondary.to_hsl();
    let on_secondary_container = ensure_contrast(
        Color::from_hsl(sec_h, sec_s, 0.90),
        secondary_container,
        4.5,
        1,
    );
    let (ter_h, ter_s, _) = tertiary.to_hsl();
    let on_tertiary_container = ensure_contrast(
        Color::from_hsl(ter_h, ter_s, 0.90),
        tertiary_container,
        4.5,
        1,
    );
    let (err_h, err_s, _) = error.to_hsl();
    let on_error_container =
        ensure_contrast(Color::from_hsl(err_h, err_s, 0.90), error_container, 4.5, 1);

    let make_fixed = |base: Color| {
        let (h, s, _) = base.to_hsl();
        (
            Color::from_hsl(h, s.max(0.70), 0.85),
            Color::from_hsl(h, s.max(0.65), 0.75),
        )
    };
    let (primary_fixed, primary_fixed_dim) = make_fixed(primary_adjusted);
    let (secondary_fixed, secondary_fixed_dim) = make_fixed(secondary_adjusted);
    let (tertiary_fixed, tertiary_fixed_dim) = make_fixed(tertiary_adjusted);

    let on_primary_fixed = ensure_contrast(
        Color::from_hsl(primary_h, 0.15, 0.15),
        primary_fixed,
        4.5,
        0,
    );
    let on_primary_fixed_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.15, 0.20),
        primary_fixed_dim,
        4.5,
        0,
    );
    let on_secondary_fixed =
        ensure_contrast(Color::from_hsl(sec_h, 0.15, 0.15), secondary_fixed, 4.5, 0);
    let on_secondary_fixed_variant = ensure_contrast(
        Color::from_hsl(sec_h, 0.15, 0.20),
        secondary_fixed_dim,
        4.5,
        0,
    );
    let on_tertiary_fixed =
        ensure_contrast(Color::from_hsl(ter_h, 0.15, 0.15), tertiary_fixed, 4.5, 0);
    let on_tertiary_fixed_variant = ensure_contrast(
        Color::from_hsl(ter_h, 0.15, 0.20),
        tertiary_fixed_dim,
        4.5,
        0,
    );

    build_hsl_token_map(
        primary_adjusted,
        on_primary,
        primary_container,
        on_primary_container,
        primary_fixed,
        primary_fixed_dim,
        on_primary_fixed,
        on_primary_fixed_variant,
        secondary_adjusted,
        on_secondary,
        secondary_container,
        on_secondary_container,
        secondary_fixed,
        secondary_fixed_dim,
        on_secondary_fixed,
        on_secondary_fixed_variant,
        tertiary_adjusted,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        tertiary_fixed,
        tertiary_fixed_dim,
        on_tertiary_fixed,
        on_tertiary_fixed_variant,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        adjust_surface(base_surface, 0.85, 0.08),
        adjust_surface(base_surface, 0.75, 0.24),
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        outline,
        outline_variant,
        surface,
        Color::new(0, 0, 0),
        Color::from_hsl(text_h, 0.08, 0.90),
        Color::from_hsl(text_h, 0.05, 0.15),
        Color::from_hsl(primary_h, (primary_s * 0.8).max(0.5), 0.40),
    )
}

fn generate_normal_light(palette: &[Color]) -> TokenMap {
    let (primary, secondary, tertiary) = pick_accent_triplet(palette, Color::new(93, 101, 245));
    let error = find_error_color(palette);
    let (primary_h, primary_s, primary_l) = primary.to_hsl();
    let (sh2, ss2, sl2) = secondary.to_hsl();
    let (th2, ts2, tl2) = tertiary.to_hsl();

    let primary_adjusted =
        Color::from_hsl(primary_h, primary_s.max(0.7), primary_l.clamp(0.25, 0.45));
    let secondary_adjusted = Color::from_hsl(sh2, ss2.max(0.6), sl2.clamp(0.22, 0.40));
    let tertiary_adjusted = Color::from_hsl(th2, ts2.max(0.5), tl2.clamp(0.20, 0.35));

    let make_container_light = |base: Color| {
        let (h, s, l) = base.to_hsl();
        Color::from_hsl(h, (s - 0.20).max(0.30), (l + 0.35).min(0.85))
    };
    let primary_container = make_container_light(primary_adjusted);
    let secondary_container = make_container_light(secondary_adjusted);
    let tertiary_container = make_container_light(tertiary_adjusted);
    let error_container = make_container_light(error);

    let p0 = palette.first().copied().unwrap_or(primary);
    let surface = adjust_surface(p0, 0.90, 0.90);
    let surface_variant = adjust_surface(p0, 0.80, 0.78);
    let surface_container_lowest = adjust_surface(p0, 0.85, 0.96);
    let surface_container_low = adjust_surface(p0, 0.85, 0.88);
    let surface_container = adjust_surface(p0, 0.80, 0.86);
    let surface_container_high = adjust_surface(p0, 0.75, 0.84);
    let surface_container_highest = adjust_surface(p0, 0.70, 0.80);

    let (text_h, surface_s, _) = p0.to_hsl();
    let on_surface = ensure_contrast(Color::from_hsl(text_h, 0.05, 0.10), surface, 4.5, 0);
    let on_surface_variant =
        ensure_contrast(Color::from_hsl(text_h, 0.05, 0.35), surface_variant, 4.5, 0);

    let light_fg = Color::from_hsl(text_h, 0.1, 0.98);
    let on_primary = ensure_contrast(light_fg, primary_adjusted, 4.5, 0);
    let on_secondary = ensure_contrast(light_fg, secondary_adjusted, 4.5, 0);
    let on_tertiary = ensure_contrast(light_fg, tertiary_adjusted, 4.5, 0);
    let on_error = ensure_contrast(light_fg, error, 4.5, 0);

    let on_primary_container = ensure_contrast(
        Color::from_hsl(primary_h, primary_s, 0.15),
        primary_container,
        4.5,
        -1,
    );
    let (sec_h, sec_s, _) = secondary.to_hsl();
    let on_secondary_container = ensure_contrast(
        Color::from_hsl(sec_h, sec_s, 0.15),
        secondary_container,
        4.5,
        -1,
    );
    let (ter_h, ter_s, _) = tertiary.to_hsl();
    let on_tertiary_container = ensure_contrast(
        Color::from_hsl(ter_h, ter_s, 0.15),
        tertiary_container,
        4.5,
        -1,
    );
    let (err_h, err_s, _) = error.to_hsl();
    let on_error_container = ensure_contrast(
        Color::from_hsl(err_h, err_s, 0.15),
        error_container,
        4.5,
        -1,
    );

    let make_fixed = |base: Color| {
        let (h, s, _) = base.to_hsl();
        (
            Color::from_hsl(h, s.max(0.70), 0.40),
            Color::from_hsl(h, s.max(0.65), 0.30),
        )
    };
    let (primary_fixed, primary_fixed_dim) = make_fixed(primary_adjusted);
    let (secondary_fixed, secondary_fixed_dim) = make_fixed(secondary_adjusted);
    let (tertiary_fixed, tertiary_fixed_dim) = make_fixed(tertiary_adjusted);

    let on_primary_fixed = ensure_contrast(
        Color::from_hsl(primary_h, 0.15, 0.90),
        primary_fixed,
        4.5,
        0,
    );
    let on_primary_fixed_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.15, 0.85),
        primary_fixed_dim,
        4.5,
        0,
    );
    let on_secondary_fixed =
        ensure_contrast(Color::from_hsl(sec_h, 0.15, 0.90), secondary_fixed, 4.5, 0);
    let on_secondary_fixed_variant = ensure_contrast(
        Color::from_hsl(sec_h, 0.15, 0.85),
        secondary_fixed_dim,
        4.5,
        0,
    );
    let on_tertiary_fixed =
        ensure_contrast(Color::from_hsl(ter_h, 0.15, 0.90), tertiary_fixed, 4.5, 0);
    let on_tertiary_fixed_variant = ensure_contrast(
        Color::from_hsl(ter_h, 0.15, 0.85),
        tertiary_fixed_dim,
        4.5,
        0,
    );

    let outline = ensure_contrast(
        Color::from_hsl(text_h, (surface_s * 0.4).max(0.25), 0.65),
        surface,
        3.0,
        0,
    );
    let outline_variant = ensure_contrast(
        Color::from_hsl(text_h, (surface_s * 0.3).max(0.20), 0.75),
        surface,
        3.0,
        0,
    );

    build_hsl_token_map(
        primary_adjusted,
        on_primary,
        primary_container,
        on_primary_container,
        primary_fixed,
        primary_fixed_dim,
        on_primary_fixed,
        on_primary_fixed_variant,
        secondary_adjusted,
        on_secondary,
        secondary_container,
        on_secondary_container,
        secondary_fixed,
        secondary_fixed_dim,
        on_secondary_fixed,
        on_secondary_fixed_variant,
        tertiary_adjusted,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        tertiary_fixed,
        tertiary_fixed_dim,
        on_tertiary_fixed,
        on_tertiary_fixed_variant,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        adjust_surface(p0, 0.85, 0.82),
        adjust_surface(p0, 0.90, 0.95),
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        outline,
        outline_variant,
        Color::from_hsl(text_h, (surface_s * 0.3).max(0.15), 0.80),
        Color::new(0, 0, 0),
        Color::from_hsl(text_h, 0.08, 0.15),
        Color::from_hsl(text_h, 0.05, 0.90),
        Color::from_hsl(primary_h, (primary_s * 0.8).max(0.5), 0.70),
    )
}

fn generate_soft_dark(palette: &[Color]) -> TokenMap {
    let (primary, secondary, tertiary) = pick_accent_triplet(palette, Color::new(255, 245, 155));
    let error = find_error_color(palette);
    let (primary_h, primary_s, primary_l) = primary.to_hsl();
    let (sh2, ss2, sl2) = secondary.to_hsl();
    let (th2, ts2, tl2) = tertiary.to_hsl();

    let primary_adjusted =
        Color::from_hsl(primary_h, primary_s.clamp(0.30, 0.55), primary_l.max(0.65));
    let secondary_adjusted = Color::from_hsl(sh2, ss2.clamp(0.24, 0.45), sl2.max(0.60));
    let tertiary_adjusted = Color::from_hsl(th2, ts2.clamp(0.20, 0.40), tl2.max(0.60));

    let make_container_dark = |base: Color| {
        let (h, s, l) = base.to_hsl();
        Color::from_hsl(h, (s + 0.08).min(0.60), (l - 0.35).max(0.15))
    };
    let primary_container = make_container_dark(primary_adjusted);
    let secondary_container = make_container_dark(secondary_adjusted);
    let tertiary_container = make_container_dark(tertiary_adjusted);
    let error_container = make_container_dark(error);

    let base_surface = Color::from_hsl(primary_h, primary_s.min(0.22), 0.5);
    let surface = adjust_surface(base_surface, 0.16, 0.12);
    let surface_variant = adjust_surface(base_surface, 0.18, 0.16);
    let surface_container_lowest = adjust_surface(base_surface, 0.12, 0.06);
    let surface_container_low = adjust_surface(base_surface, 0.14, 0.14);
    let surface_container = adjust_surface(base_surface, 0.16, 0.16);
    let surface_container_high = adjust_surface(base_surface, 0.18, 0.20);
    let surface_container_highest = adjust_surface(base_surface, 0.20, 0.24);

    let on_surface = ensure_contrast(Color::from_hsl(primary_h, 0.04, 0.95), surface, 4.5, 0);
    let on_surface_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.70),
        surface_variant,
        4.5,
        0,
    );

    let outline = ensure_contrast(Color::from_hsl(primary_h, 0.10, 0.30), surface, 3.0, 0);
    let outline_variant = ensure_contrast(Color::from_hsl(primary_h, 0.12, 0.40), surface, 3.0, 0);

    let dark_fg = Color::from_hsl(primary_h, 0.12, 0.12);
    let on_primary = ensure_contrast(dark_fg, primary_adjusted, 4.5, 0);
    let on_secondary = ensure_contrast(dark_fg, secondary_adjusted, 4.5, 0);
    let on_tertiary = ensure_contrast(dark_fg, tertiary_adjusted, 4.5, 0);
    let on_error = ensure_contrast(dark_fg, error, 4.5, 0);

    let on_primary_container = ensure_contrast(
        Color::from_hsl(primary_h, 0.20, 0.90),
        primary_container,
        4.5,
        1,
    );
    let (sec_h, sec_s, _) = secondary.to_hsl();
    let on_secondary_container = ensure_contrast(
        Color::from_hsl(sec_h, sec_s.min(0.20), 0.90),
        secondary_container,
        4.5,
        1,
    );
    let (ter_h, ter_s, _) = tertiary.to_hsl();
    let on_tertiary_container = ensure_contrast(
        Color::from_hsl(ter_h, ter_s.min(0.20), 0.90),
        tertiary_container,
        4.5,
        1,
    );
    let (err_h, err_s, _) = error.to_hsl();
    let on_error_container = ensure_contrast(
        Color::from_hsl(err_h, err_s.min(0.25), 0.90),
        error_container,
        4.5,
        1,
    );

    let make_fixed = |base: Color| {
        let (h, s, _) = base.to_hsl();
        (
            Color::from_hsl(h, s.clamp(0.30, 0.55), 0.85),
            Color::from_hsl(h, s.clamp(0.26, 0.48), 0.75),
        )
    };
    let (primary_fixed, primary_fixed_dim) = make_fixed(primary_adjusted);
    let (secondary_fixed, secondary_fixed_dim) = make_fixed(secondary_adjusted);
    let (tertiary_fixed, tertiary_fixed_dim) = make_fixed(tertiary_adjusted);

    let on_primary_fixed = ensure_contrast(
        Color::from_hsl(primary_h, 0.10, 0.15),
        primary_fixed,
        4.5,
        0,
    );
    let on_primary_fixed_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.10, 0.20),
        primary_fixed_dim,
        4.5,
        0,
    );
    let on_secondary_fixed =
        ensure_contrast(Color::from_hsl(sec_h, 0.10, 0.15), secondary_fixed, 4.5, 0);
    let on_secondary_fixed_variant = ensure_contrast(
        Color::from_hsl(sec_h, 0.10, 0.20),
        secondary_fixed_dim,
        4.5,
        0,
    );
    let on_tertiary_fixed =
        ensure_contrast(Color::from_hsl(ter_h, 0.10, 0.15), tertiary_fixed, 4.5, 0);
    let on_tertiary_fixed_variant = ensure_contrast(
        Color::from_hsl(ter_h, 0.10, 0.20),
        tertiary_fixed_dim,
        4.5,
        0,
    );

    build_hsl_token_map(
        primary_adjusted,
        on_primary,
        primary_container,
        on_primary_container,
        primary_fixed,
        primary_fixed_dim,
        on_primary_fixed,
        on_primary_fixed_variant,
        secondary_adjusted,
        on_secondary,
        secondary_container,
        on_secondary_container,
        secondary_fixed,
        secondary_fixed_dim,
        on_secondary_fixed,
        on_secondary_fixed_variant,
        tertiary_adjusted,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        tertiary_fixed,
        tertiary_fixed_dim,
        on_tertiary_fixed,
        on_tertiary_fixed_variant,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        adjust_surface(base_surface, 0.14, 0.08),
        adjust_surface(base_surface, 0.20, 0.24),
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        outline,
        outline_variant,
        surface,
        Color::new(0, 0, 0),
        Color::from_hsl(primary_h, 0.05, 0.90),
        Color::from_hsl(primary_h, 0.04, 0.15),
        Color::from_hsl(primary_h, (primary_s * 0.65).clamp(0.25, 0.45), 0.40),
    )
}

fn generate_soft_light(palette: &[Color]) -> TokenMap {
    let (primary, secondary, tertiary) = pick_accent_triplet(palette, Color::new(93, 101, 245));
    let error = find_error_color(palette);
    let (primary_h, primary_s, primary_l) = primary.to_hsl();
    let (sh2, ss2, sl2) = secondary.to_hsl();
    let (th2, ts2, tl2) = tertiary.to_hsl();

    let primary_adjusted = Color::from_hsl(
        primary_h,
        primary_s.clamp(0.30, 0.55),
        primary_l.clamp(0.25, 0.45),
    );
    let secondary_adjusted = Color::from_hsl(sh2, ss2.clamp(0.24, 0.45), sl2.clamp(0.22, 0.40));
    let tertiary_adjusted = Color::from_hsl(th2, ts2.clamp(0.20, 0.40), tl2.clamp(0.20, 0.35));

    let make_container_light = |base: Color| {
        let (h, s, l) = base.to_hsl();
        Color::from_hsl(h, (s - 0.10).max(0.18), (l + 0.35).min(0.85))
    };
    let primary_container = make_container_light(primary_adjusted);
    let secondary_container = make_container_light(secondary_adjusted);
    let tertiary_container = make_container_light(tertiary_adjusted);
    let error_container = make_container_light(error);

    let base_surface = Color::from_hsl(primary_h, primary_s.min(0.22), 0.5);
    let surface = adjust_surface(base_surface, 0.16, 0.90);
    let surface_variant = adjust_surface(base_surface, 0.18, 0.78);
    let surface_container_lowest = adjust_surface(base_surface, 0.12, 0.96);
    let surface_container_low = adjust_surface(base_surface, 0.14, 0.88);
    let surface_container = adjust_surface(base_surface, 0.16, 0.86);
    let surface_container_high = adjust_surface(base_surface, 0.18, 0.84);
    let surface_container_highest = adjust_surface(base_surface, 0.20, 0.80);

    let on_surface = ensure_contrast(Color::from_hsl(primary_h, 0.04, 0.10), surface, 4.5, 0);
    let on_surface_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.35),
        surface_variant,
        4.5,
        0,
    );

    let light_fg = Color::from_hsl(primary_h, 0.08, 0.98);
    let on_primary = ensure_contrast(light_fg, primary_adjusted, 4.5, 0);
    let on_secondary = ensure_contrast(light_fg, secondary_adjusted, 4.5, 0);
    let on_tertiary = ensure_contrast(light_fg, tertiary_adjusted, 4.5, 0);
    let on_error = ensure_contrast(light_fg, error, 4.5, 0);

    let on_primary_container = ensure_contrast(
        Color::from_hsl(primary_h, 0.20, 0.15),
        primary_container,
        4.5,
        -1,
    );
    let (sec_h, sec_s, _) = secondary.to_hsl();
    let on_secondary_container = ensure_contrast(
        Color::from_hsl(sec_h, sec_s.min(0.20), 0.15),
        secondary_container,
        4.5,
        -1,
    );
    let (ter_h, ter_s, _) = tertiary.to_hsl();
    let on_tertiary_container = ensure_contrast(
        Color::from_hsl(ter_h, ter_s.min(0.20), 0.15),
        tertiary_container,
        4.5,
        -1,
    );
    let (err_h, err_s, _) = error.to_hsl();
    let on_error_container = ensure_contrast(
        Color::from_hsl(err_h, err_s.min(0.25), 0.15),
        error_container,
        4.5,
        -1,
    );

    let make_fixed = |base: Color| {
        let (h, s, _) = base.to_hsl();
        (
            Color::from_hsl(h, s.clamp(0.30, 0.55), 0.40),
            Color::from_hsl(h, s.clamp(0.26, 0.48), 0.30),
        )
    };
    let (primary_fixed, primary_fixed_dim) = make_fixed(primary_adjusted);
    let (secondary_fixed, secondary_fixed_dim) = make_fixed(secondary_adjusted);
    let (tertiary_fixed, tertiary_fixed_dim) = make_fixed(tertiary_adjusted);

    let on_primary_fixed = ensure_contrast(
        Color::from_hsl(primary_h, 0.10, 0.90),
        primary_fixed,
        4.5,
        0,
    );
    let on_primary_fixed_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.10, 0.85),
        primary_fixed_dim,
        4.5,
        0,
    );
    let on_secondary_fixed =
        ensure_contrast(Color::from_hsl(sec_h, 0.10, 0.90), secondary_fixed, 4.5, 0);
    let on_secondary_fixed_variant = ensure_contrast(
        Color::from_hsl(sec_h, 0.10, 0.85),
        secondary_fixed_dim,
        4.5,
        0,
    );
    let on_tertiary_fixed =
        ensure_contrast(Color::from_hsl(ter_h, 0.10, 0.90), tertiary_fixed, 4.5, 0);
    let on_tertiary_fixed_variant = ensure_contrast(
        Color::from_hsl(ter_h, 0.10, 0.85),
        tertiary_fixed_dim,
        4.5,
        0,
    );

    let outline = ensure_contrast(Color::from_hsl(primary_h, 0.12, 0.65), surface, 3.0, 0);
    let outline_variant = ensure_contrast(Color::from_hsl(primary_h, 0.10, 0.75), surface, 3.0, 0);

    build_hsl_token_map(
        primary_adjusted,
        on_primary,
        primary_container,
        on_primary_container,
        primary_fixed,
        primary_fixed_dim,
        on_primary_fixed,
        on_primary_fixed_variant,
        secondary_adjusted,
        on_secondary,
        secondary_container,
        on_secondary_container,
        secondary_fixed,
        secondary_fixed_dim,
        on_secondary_fixed,
        on_secondary_fixed_variant,
        tertiary_adjusted,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        tertiary_fixed,
        tertiary_fixed_dim,
        on_tertiary_fixed,
        on_tertiary_fixed_variant,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        adjust_surface(base_surface, 0.14, 0.82),
        adjust_surface(base_surface, 0.20, 0.95),
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        outline,
        outline_variant,
        Color::from_hsl(primary_h, 0.10, 0.80),
        Color::new(0, 0, 0),
        Color::from_hsl(primary_h, 0.05, 0.15),
        Color::from_hsl(primary_h, 0.04, 0.90),
        Color::from_hsl(primary_h, (primary_s * 0.65).clamp(0.25, 0.45), 0.70),
    )
}

fn generate_muted_dark(palette: &[Color]) -> TokenMap {
    let primary = palette
        .first()
        .copied()
        .unwrap_or(Color::new(128, 128, 128));
    let (primary_h, primary_s, primary_l) = primary.to_hsl();
    let secondary = shift_hue(primary, 15.0);
    let tertiary = shift_hue(primary, 30.0);
    let error = find_error_color(palette);

    const SAT_P: f64 = 0.15;
    const SAT_S: f64 = 0.12;
    const SAT_T: f64 = 0.10;
    const SAT_SURF: f64 = 0.08;

    let (sh2, ss2, sl2) = secondary.to_hsl();
    let (th2, ts2, tl2) = tertiary.to_hsl();
    let primary_adjusted = Color::from_hsl(primary_h, primary_s.min(SAT_P), primary_l.max(0.65));
    let secondary_adjusted = Color::from_hsl(sh2, ss2.min(SAT_S), sl2.max(0.60));
    let tertiary_adjusted = Color::from_hsl(th2, ts2.min(SAT_T), tl2.max(0.60));

    let make_container_dark = |base: Color| {
        let (h, s, l) = base.to_hsl();
        Color::from_hsl(h, (s + 0.05).min(SAT_P), (l - 0.35).max(0.15))
    };
    let primary_container = make_container_dark(primary_adjusted);
    let secondary_container = make_container_dark(secondary_adjusted);
    let tertiary_container = make_container_dark(tertiary_adjusted);
    let error_container = make_container_dark(error);

    let base_surface = Color::from_hsl(primary_h, SAT_SURF, 0.5);
    let surface = adjust_surface(base_surface, SAT_SURF, 0.12);
    let surface_variant = adjust_surface(base_surface, SAT_SURF, 0.16);
    let surface_container_lowest = adjust_surface(base_surface, SAT_SURF, 0.06);
    let surface_container_low = adjust_surface(base_surface, SAT_SURF, 0.14);
    let surface_container = adjust_surface(base_surface, SAT_SURF, 0.16);
    let surface_container_high = adjust_surface(base_surface, SAT_SURF, 0.20);
    let surface_container_highest = adjust_surface(base_surface, SAT_SURF, 0.24);

    let on_surface = ensure_contrast(Color::from_hsl(primary_h, 0.03, 0.95), surface, 4.5, 0);
    let on_surface_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.03, 0.70),
        surface_variant,
        4.5,
        0,
    );

    let outline = ensure_contrast(Color::from_hsl(primary_h, 0.05, 0.30), surface, 3.0, 0);
    let outline_variant = ensure_contrast(Color::from_hsl(primary_h, 0.05, 0.40), surface, 3.0, 0);

    let dark_fg = Color::from_hsl(primary_h, 0.10, 0.12);
    let on_primary = ensure_contrast(dark_fg, primary_adjusted, 4.5, 0);
    let on_secondary = ensure_contrast(dark_fg, secondary_adjusted, 4.5, 0);
    let on_tertiary = ensure_contrast(dark_fg, tertiary_adjusted, 4.5, 0);
    let on_error = ensure_contrast(dark_fg, error, 4.5, 0);

    let on_primary_container = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.90),
        primary_container,
        4.5,
        1,
    );
    let (sec_h, _, _) = secondary.to_hsl();
    let on_secondary_container = ensure_contrast(
        Color::from_hsl(sec_h, 0.05, 0.90),
        secondary_container,
        4.5,
        1,
    );
    let (ter_h, _, _) = tertiary.to_hsl();
    let on_tertiary_container = ensure_contrast(
        Color::from_hsl(ter_h, 0.05, 0.90),
        tertiary_container,
        4.5,
        1,
    );
    let (err_h, _, _) = error.to_hsl();
    let on_error_container =
        ensure_contrast(Color::from_hsl(err_h, 0.05, 0.90), error_container, 4.5, 1);

    let make_fixed = |base: Color| {
        let (h, s, _) = base.to_hsl();
        (
            Color::from_hsl(h, s.min(SAT_P), 0.85),
            Color::from_hsl(h, s.min(SAT_P), 0.75),
        )
    };
    let (primary_fixed, primary_fixed_dim) = make_fixed(primary_adjusted);
    let (secondary_fixed, secondary_fixed_dim) = make_fixed(secondary_adjusted);
    let (tertiary_fixed, tertiary_fixed_dim) = make_fixed(tertiary_adjusted);

    let on_primary_fixed = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.15),
        primary_fixed,
        4.5,
        0,
    );
    let on_primary_fixed_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.20),
        primary_fixed_dim,
        4.5,
        0,
    );
    let on_secondary_fixed =
        ensure_contrast(Color::from_hsl(sec_h, 0.05, 0.15), secondary_fixed, 4.5, 0);
    let on_secondary_fixed_variant = ensure_contrast(
        Color::from_hsl(sec_h, 0.05, 0.20),
        secondary_fixed_dim,
        4.5,
        0,
    );
    let on_tertiary_fixed =
        ensure_contrast(Color::from_hsl(ter_h, 0.05, 0.15), tertiary_fixed, 4.5, 0);
    let on_tertiary_fixed_variant = ensure_contrast(
        Color::from_hsl(ter_h, 0.05, 0.20),
        tertiary_fixed_dim,
        4.5,
        0,
    );

    build_hsl_token_map(
        primary_adjusted,
        on_primary,
        primary_container,
        on_primary_container,
        primary_fixed,
        primary_fixed_dim,
        on_primary_fixed,
        on_primary_fixed_variant,
        secondary_adjusted,
        on_secondary,
        secondary_container,
        on_secondary_container,
        secondary_fixed,
        secondary_fixed_dim,
        on_secondary_fixed,
        on_secondary_fixed_variant,
        tertiary_adjusted,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        tertiary_fixed,
        tertiary_fixed_dim,
        on_tertiary_fixed,
        on_tertiary_fixed_variant,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        adjust_surface(base_surface, SAT_SURF, 0.08),
        adjust_surface(base_surface, SAT_SURF, 0.24),
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        outline,
        outline_variant,
        surface,
        Color::new(0, 0, 0),
        Color::from_hsl(primary_h, 0.05, 0.90),
        Color::from_hsl(primary_h, 0.03, 0.15),
        Color::from_hsl(primary_h, (primary_s * 0.5).min(SAT_P), 0.40),
    )
}

fn generate_muted_light(palette: &[Color]) -> TokenMap {
    let primary = palette
        .first()
        .copied()
        .unwrap_or(Color::new(128, 128, 128));
    let (primary_h, primary_s, primary_l) = primary.to_hsl();
    let secondary = shift_hue(primary, 15.0);
    let tertiary = shift_hue(primary, 30.0);
    let error = find_error_color(palette);

    const SAT_P: f64 = 0.15;
    const SAT_S: f64 = 0.12;
    const SAT_T: f64 = 0.10;
    const SAT_SURF: f64 = 0.08;

    let (sh2, ss2, sl2) = secondary.to_hsl();
    let (th2, ts2, tl2) = tertiary.to_hsl();
    let primary_adjusted = Color::from_hsl(primary_h, primary_s.min(SAT_P), primary_l.min(0.45));
    let secondary_adjusted = Color::from_hsl(sh2, ss2.min(SAT_S), sl2.min(0.40));
    let tertiary_adjusted = Color::from_hsl(th2, ts2.min(SAT_T), tl2.min(0.35));

    let make_container_light = |base: Color| {
        let (h, s, l) = base.to_hsl();
        Color::from_hsl(h, (s - 0.05).max(0.05), (l + 0.35).min(0.85))
    };
    let primary_container = make_container_light(primary_adjusted);
    let secondary_container = make_container_light(secondary_adjusted);
    let tertiary_container = make_container_light(tertiary_adjusted);
    let error_container = make_container_light(error);

    let surface = adjust_surface(primary, SAT_SURF, 0.90);
    let surface_variant = adjust_surface(primary, SAT_SURF, 0.78);
    let surface_container_lowest = adjust_surface(primary, SAT_SURF, 0.96);
    let surface_container_low = adjust_surface(primary, SAT_SURF, 0.88);
    let surface_container = adjust_surface(primary, SAT_SURF, 0.86);
    let surface_container_high = adjust_surface(primary, SAT_SURF, 0.84);
    let surface_container_highest = adjust_surface(primary, SAT_SURF, 0.80);

    let on_surface = ensure_contrast(Color::from_hsl(primary_h, 0.03, 0.10), surface, 4.5, 0);
    let on_surface_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.03, 0.35),
        surface_variant,
        4.5,
        0,
    );

    let light_fg = Color::from_hsl(primary_h, 0.05, 0.98);
    let on_primary = ensure_contrast(light_fg, primary_adjusted, 4.5, 0);
    let on_secondary = ensure_contrast(light_fg, secondary_adjusted, 4.5, 0);
    let on_tertiary = ensure_contrast(light_fg, tertiary_adjusted, 4.5, 0);
    let on_error = ensure_contrast(light_fg, error, 4.5, 0);

    let on_primary_container = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.15),
        primary_container,
        4.5,
        -1,
    );
    let (sec_h, _, _) = secondary.to_hsl();
    let on_secondary_container = ensure_contrast(
        Color::from_hsl(sec_h, 0.05, 0.15),
        secondary_container,
        4.5,
        -1,
    );
    let (ter_h, _, _) = tertiary.to_hsl();
    let on_tertiary_container = ensure_contrast(
        Color::from_hsl(ter_h, 0.05, 0.15),
        tertiary_container,
        4.5,
        -1,
    );
    let (err_h, _, _) = error.to_hsl();
    let on_error_container =
        ensure_contrast(Color::from_hsl(err_h, 0.05, 0.15), error_container, 4.5, -1);

    let make_fixed = |base: Color| {
        let (h, s, _) = base.to_hsl();
        (
            Color::from_hsl(h, s.min(SAT_P), 0.40),
            Color::from_hsl(h, s.min(SAT_P), 0.30),
        )
    };
    let (primary_fixed, primary_fixed_dim) = make_fixed(primary_adjusted);
    let (secondary_fixed, secondary_fixed_dim) = make_fixed(secondary_adjusted);
    let (tertiary_fixed, tertiary_fixed_dim) = make_fixed(tertiary_adjusted);

    let on_primary_fixed = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.90),
        primary_fixed,
        4.5,
        0,
    );
    let on_primary_fixed_variant = ensure_contrast(
        Color::from_hsl(primary_h, 0.05, 0.85),
        primary_fixed_dim,
        4.5,
        0,
    );
    let on_secondary_fixed =
        ensure_contrast(Color::from_hsl(sec_h, 0.05, 0.90), secondary_fixed, 4.5, 0);
    let on_secondary_fixed_variant = ensure_contrast(
        Color::from_hsl(sec_h, 0.05, 0.85),
        secondary_fixed_dim,
        4.5,
        0,
    );
    let on_tertiary_fixed =
        ensure_contrast(Color::from_hsl(ter_h, 0.05, 0.90), tertiary_fixed, 4.5, 0);
    let on_tertiary_fixed_variant = ensure_contrast(
        Color::from_hsl(ter_h, 0.05, 0.85),
        tertiary_fixed_dim,
        4.5,
        0,
    );

    let outline = ensure_contrast(Color::from_hsl(primary_h, 0.05, 0.65), surface, 3.0, 0);
    let outline_variant = ensure_contrast(Color::from_hsl(primary_h, 0.05, 0.75), surface, 3.0, 0);

    build_hsl_token_map(
        primary_adjusted,
        on_primary,
        primary_container,
        on_primary_container,
        primary_fixed,
        primary_fixed_dim,
        on_primary_fixed,
        on_primary_fixed_variant,
        secondary_adjusted,
        on_secondary,
        secondary_container,
        on_secondary_container,
        secondary_fixed,
        secondary_fixed_dim,
        on_secondary_fixed,
        on_secondary_fixed_variant,
        tertiary_adjusted,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        tertiary_fixed,
        tertiary_fixed_dim,
        on_tertiary_fixed,
        on_tertiary_fixed_variant,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        surface_variant,
        on_surface_variant,
        adjust_surface(primary, SAT_SURF, 0.82),
        adjust_surface(primary, SAT_SURF, 0.95),
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        outline,
        outline_variant,
        Color::from_hsl(primary_h, 0.05, 0.80),
        Color::new(0, 0, 0),
        Color::from_hsl(primary_h, 0.05, 0.15),
        Color::from_hsl(primary_h, 0.03, 0.90),
        Color::from_hsl(primary_h, (primary_s * 0.5).min(SAT_P), 0.70),
    )
}

pub fn generate_custom(rgb112: &[u8], scheme: Scheme) -> GeneratedPalette {
    let palette = extract_palette(rgb112, scheme, 5);
    let mut out = match scheme {
        Scheme::Soft => GeneratedPalette {
            dark: generate_soft_dark(&palette),
            light: generate_soft_light(&palette),
        },
        Scheme::Muted => GeneratedPalette {
            dark: generate_muted_dark(&palette),
            light: generate_muted_light(&palette),
        },
        _ => GeneratedPalette {
            dark: generate_normal_dark(&palette),
            light: generate_normal_light(&palette),
        },
    };
    if let Some(&first) = palette.first() {
        out.dark.insert("source_color".to_owned(), first.to_argb());
        out.light.insert("source_color".to_owned(), first.to_argb());
    }
    set_generated_hover_tokens(&mut out);
    synthesize_terminal_palette_tokens(&mut out);
    out
}
