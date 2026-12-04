pub const SCALE_NUMERATOR_BASE: i32 = 120;
pub const SCALE_AXIS_TOLERANCE: f64 = 0.02;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DetectedScale {
    pub scale: f64,
    pub rotated: bool,
    pub available: bool,
}

pub const fn is_valid_scale_numerator(numerator: i32) -> bool {
    numerator > 0
}

pub fn scale_numerator_from_factor(factor: f64) -> i32 {
    if !factor.is_finite() || factor <= 0.0 {
        return 0;
    }
    let scaled = (factor * f64::from(SCALE_NUMERATOR_BASE)).round();
    if !scaled.is_finite() || scaled <= 0.0 || scaled > f64::from(i32::MAX) {
        return 0;
    }
    let numerator = scaled as i32;
    if numerator > 0 {
        numerator
    } else {
        0
    }
}

pub fn detect_scale_from_dimensions(
    phys_w: i32,
    phys_h: i32,
    logical_w: i32,
    logical_h: i32,
) -> DetectedScale {
    if phys_w <= 0 || phys_h <= 0 || logical_w <= 0 || logical_h <= 0 {
        return DetectedScale::default();
    }
    let pw = f64::from(phys_w);
    let ph = f64::from(phys_h);
    let lw = f64::from(logical_w);
    let lh = f64::from(logical_h);

    let normal_x = pw / lw;
    let normal_y = ph / lh;
    let rotated_x = pw / lh;
    let rotated_y = ph / lw;
    let normal_delta = (normal_x - normal_y).abs();
    let rotated_delta = (rotated_x - rotated_y).abs();

    let rotated = rotated_delta < normal_delta;
    let (sel_x, sel_y, delta) = if rotated {
        (rotated_x, rotated_y, rotated_delta)
    } else {
        (normal_x, normal_y, normal_delta)
    };
    let scale = (sel_x + sel_y) * 0.5;
    if scale <= 0.0 || delta > SCALE_AXIS_TOLERANCE * scale {
        return DetectedScale::default();
    }
    DetectedScale {
        scale,
        rotated,
        available: true,
    }
}

pub fn resolve_configured_scale_numerator(
    head_scale_factor: f64,
    detected_scale_factor: f64,
    wl_output_scale: i32,
) -> i32 {
    let head = scale_numerator_from_factor(head_scale_factor);
    if is_valid_scale_numerator(head) {
        return head;
    }
    let detected = scale_numerator_from_factor(detected_scale_factor);
    if is_valid_scale_numerator(detected) {
        return detected;
    }
    let integer_scale = if wl_output_scale > 0 {
        wl_output_scale
    } else {
        1
    };
    integer_scale.saturating_mul(SCALE_NUMERATOR_BASE)
}

pub fn logical_to_physical_ceil(logical: f32, numerator: i32) -> i32 {
    let effective = if is_valid_scale_numerator(numerator) {
        numerator
    } else {
        SCALE_NUMERATOR_BASE
    };
    let scale = effective as f32 / SCALE_NUMERATOR_BASE as f32;
    (logical * scale).ceil() as i32
}

pub fn physical_to_logical(physical: f32, numerator: i32) -> f32 {
    let effective = if is_valid_scale_numerator(numerator) {
        numerator
    } else {
        SCALE_NUMERATOR_BASE
    };
    let scale = effective as f32 / SCALE_NUMERATOR_BASE as f32;
    physical / scale
}

pub fn scaled_extent_for_numerator(logical: u32, numerator: u32) -> u32 {
    if logical == 0 {
        return 0;
    }
    let denom = SCALE_NUMERATOR_BASE as u64;
    let safe_num = u64::from(numerator.max(SCALE_NUMERATOR_BASE as u32));
    let pixels = (u64::from(logical) * safe_num).div_ceil(denom);
    pixels.clamp(1, u64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_scale_factors_to_120ths() {
        assert_eq!(scale_numerator_from_factor(1.0), 120);
        assert_eq!(scale_numerator_from_factor(1.25), 150);
        assert_eq!(scale_numerator_from_factor(1.5), 180);
        assert_eq!(scale_numerator_from_factor(2.0), 240);
        assert_eq!(scale_numerator_from_factor(0.0), 0);
        assert_eq!(scale_numerator_from_factor(-1.5), 0);
        assert_eq!(scale_numerator_from_factor(f64::NAN), 0);
        assert_eq!(scale_numerator_from_factor(f64::INFINITY), 0);
    }

    #[test]
    fn detects_normal_rotated_and_rejects_anisotropic_dimensions() {
        let normal = detect_scale_from_dimensions(3840, 2160, 2560, 1440);
        assert!(normal.available);
        assert!(!normal.rotated);
        assert!((normal.scale - 1.5).abs() < 1e-6);

        let rotated = detect_scale_from_dimensions(2560, 1440, 960, 1707);
        assert!(rotated.available);
        assert!(rotated.rotated);
        assert!((rotated.scale - 1.5).abs() < 0.01);

        let bad = detect_scale_from_dimensions(1920, 1080, 1920, 540);
        assert!(!bad.available);

        assert!(!detect_scale_from_dimensions(0, 1080, 1920, 1080).available);
    }

    #[test]
    fn resolves_configured_scale_in_capability_order() {
        assert_eq!(resolve_configured_scale_numerator(1.25, 1.5, 2), 150);
        assert_eq!(resolve_configured_scale_numerator(0.0, 1.5, 2), 180);
        assert_eq!(resolve_configured_scale_numerator(0.0, 0.0, 2), 240);
        assert_eq!(resolve_configured_scale_numerator(0.0, 0.0, 0), 120);
    }

    #[test]
    fn converts_logical_and_physical_extents() {
        assert_eq!(scaled_extent_for_numerator(0, 150), 0);
        assert_eq!(scaled_extent_for_numerator(100, 150), 125);
        assert_eq!(scaled_extent_for_numerator(101, 150), 127);
        assert_eq!(scaled_extent_for_numerator(100, 60), 100);
        assert_eq!(logical_to_physical_ceil(100.0, 150), 125);
        assert!((physical_to_logical(150.0, 180) - 100.0).abs() < 1e-4);
    }
}
