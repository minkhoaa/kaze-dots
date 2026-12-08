use crate::day_night_schedule::{self, GeoCoordinates, LocationConfig as ScheduleLocationConfig};
use crate::night_light_temperature_override::NightLightTemperatureOverride;
use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, SystemTime};

pub const TEMPERATURE_MIN: i32 = 1000;
pub const TEMPERATURE_MAX: i32 = 10000;
const RAMP_DURATION: Duration = Duration::from_secs(60 * 60);
const SCHEDULE_RECHECK_INTERVAL: Duration = Duration::from_secs(60);
const TARGET_STEP_KELVIN: i32 = 50;
const MIN_TICK_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NightLightConfig {
    pub enabled: bool,
    pub force: bool,
    pub day_temperature: i32,
    pub night_temperature: i32,
}

impl Default for NightLightConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            force: false,
            day_temperature: 6500,
            night_temperature: 4000,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct GammaLocationConfig {
    pub schedule: ScheduleLocationConfig,
    pub auto_locate: bool,
    pub address: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GammaTarget {
    pub kelvin: Option<i32>,
    pub transitioning: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbMultipliers {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Default for RgbMultipliers {
    fn default() -> Self {
        Self {
            r: 1.0,
            g: 1.0,
            b: 1.0,
        }
    }
}

pub fn kelvin_to_rgb(kelvin: i32) -> RgbMultipliers {
    let temp = f64::from(kelvin.clamp(TEMPERATURE_MIN, TEMPERATURE_MAX)) / 100.0;
    if temp <= 66.0 {
        let g = ((99.470_802_586_1 * temp.ln() - 161.119_568_166_1) / 255.0).clamp(0.0, 1.0);
        let b = if temp <= 19.0 {
            0.0
        } else {
            ((138.517_731_223_1 * (temp - 10.0).ln() - 305.044_792_730_7) / 255.0).clamp(0.0, 1.0)
        };
        RgbMultipliers { r: 1.0, g, b }
    } else {
        let r = (329.698_727_446 * (temp - 60.0).powf(-0.133_204_759_2) / 255.0).clamp(0.0, 1.0);
        let g = (288.122_169_528_3 * (temp - 60.0).powf(-0.075_514_849_2) / 255.0).clamp(0.0, 1.0);
        RgbMultipliers { r, g, b: 1.0 }
    }
}

pub fn fill_gamma_ramp(size: u32, mul: RgbMultipliers) -> Vec<u16> {
    if size == 0 {
        return Vec::new();
    }
    let count = size as usize;
    let mut ramp = vec![0u16; count * 3];
    let scale = if size > 1 {
        65535.0 / f64::from(size - 1)
    } else {
        65535.0
    };
    for i in 0..count {
        let base = i as f64 * scale;
        ramp[i] = (mul.r * base).clamp(0.0, 65535.0) as u16;
        ramp[count + i] = (mul.g * base).clamp(0.0, 65535.0) as u16;
        ramp[2 * count + i] = (mul.b * base).clamp(0.0, 65535.0) as u16;
    }
    ramp
}

pub fn create_gamma_memfd(size: u32, kelvin: i32) -> io::Result<OwnedFd> {
    if size == 0 {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    let name = CString::new("gamma").map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let raw_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if raw_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let ramp = fill_gamma_ramp(size, kelvin_to_rgb(kelvin));
    let bytes: Vec<u8> = ramp.iter().flat_map(|v| v.to_ne_bytes()).collect();
    if unsafe { libc::ftruncate(fd.as_raw_fd(), bytes.len() as libc::off_t) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut written = 0usize;
    while written < bytes.len() {
        let n = unsafe {
            libc::write(
                fd.as_raw_fd(),
                bytes[written..].as_ptr().cast(),
                bytes.len() - written,
            )
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        written += n as usize;
    }
    unsafe {
        libc::lseek(fd.as_raw_fd(), 0, libc::SEEK_SET);
    }
    Ok(fd)
}

#[derive(Default)]
pub struct GammaService {
    config: NightLightConfig,
    location: GammaLocationConfig,
    enabled_override: Option<bool>,
    force_override: Option<bool>,
    temperature_override: NightLightTemperatureOverride,
    location_resolving: bool,
    resolved: GeoCoordinates,
    transitioning: bool,
    current_kelvin: Option<i32>,
    target_kelvin: Option<i32>,
    gamma_available: bool,
    change_callback: Option<Box<dyn FnMut() + Send>>,
    state_feedback: Option<Box<dyn FnMut() + Send>>,
    state_snapshot: Option<Box<dyn FnMut() + Send>>,
}

impl GammaService {
    pub fn new(gamma_available: bool) -> Self {
        Self {
            gamma_available,
            ..Self::default()
        }
    }

    pub fn set_gamma_available(&mut self, available: bool) {
        self.gamma_available = available;
    }

    pub fn set_change_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.change_callback = Some(Box::new(callback));
    }

    pub fn set_state_feedback_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.state_feedback = Some(Box::new(callback));
    }

    pub fn set_state_snapshot_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.state_snapshot = Some(Box::new(callback));
    }

    pub fn day_temperature(&self) -> i32 {
        self.config
            .day_temperature
            .clamp(TEMPERATURE_MIN, TEMPERATURE_MAX)
    }

    pub fn night_temperature(&self) -> i32 {
        self.config
            .night_temperature
            .clamp(TEMPERATURE_MIN, TEMPERATURE_MAX)
    }

    pub fn reload(&mut self, config: NightLightConfig, location: GammaLocationConfig) {
        self.reload_at(config, location, SystemTime::now());
    }

    pub fn reload_at(
        &mut self,
        config: NightLightConfig,
        location: GammaLocationConfig,
        now: SystemTime,
    ) {
        if config.enabled != self.config.enabled {
            self.enabled_override = None;
        }
        if config.force != self.config.force {
            self.force_override = None;
        }
        if config.enabled != self.config.enabled || config.force != self.config.force {
            self.temperature_override.reset();
        }
        self.config = config;
        self.location = location;
        self.apply_at(now);
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.set_enabled_at(enabled, SystemTime::now());
    }

    pub fn set_enabled_at(&mut self, enabled: bool, now: SystemTime) {
        self.enabled_override = Some(enabled);
        self.temperature_override.reset();
        self.apply_at(now);
        self.notify_state_feedback();
    }

    pub fn toggle_enabled(&mut self) {
        self.toggle_enabled_at(SystemTime::now());
    }

    pub fn toggle_enabled_at(&mut self, now: SystemTime) {
        if self.effective_force() {
            self.force_override = None;
            self.set_enabled_at(true, now);
            return;
        }
        let next = !self.enabled();
        self.set_enabled_at(next, now);
    }

    pub fn set_location_resolving(&mut self, resolving: bool) {
        if self.location_resolving == resolving {
            return;
        }
        self.location_resolving = resolving;
        self.apply_at(SystemTime::now());
    }

    pub fn set_resolved_coordinates(&mut self, latitude: Option<f64>, longitude: Option<f64>) {
        let next = GeoCoordinates {
            latitude: latitude.filter(|v| v.is_finite()),
            longitude: longitude.filter(|v| v.is_finite()),
        };
        if self.resolved == next {
            return;
        }
        self.resolved = next;
        self.apply_at(SystemTime::now());
    }

    pub fn set_force_enabled(&mut self, enabled: bool) {
        self.set_force_enabled_at(enabled, SystemTime::now());
    }

    pub fn set_force_enabled_at(&mut self, enabled: bool, now: SystemTime) {
        self.force_override = Some(enabled);
        self.temperature_override.reset();
        self.apply_at(now);
        self.notify_state_feedback();
    }

    pub fn toggle_force_enabled(&mut self) {
        let next = !self.force_enabled();
        self.set_force_enabled(next);
    }

    pub fn set_temperature_override(&mut self, kelvin: Option<i32>, owner: Option<u64>) {
        let clamped = kelvin.map(|k| k.clamp(TEMPERATURE_MIN, TEMPERATURE_MAX));
        if self.temperature_override.set(clamped, owner) {
            self.apply_at(SystemTime::now());
        }
    }

    pub fn release_temperature_override(&mut self, owner: u64) {
        if self.temperature_override.release(owner) {
            self.apply_at(SystemTime::now());
        }
    }

    pub fn enabled(&self) -> bool {
        self.effective_configured_enabled()
    }

    pub fn force_enabled(&self) -> bool {
        self.effective_force()
    }

    pub fn active(&self) -> bool {
        self.active_at(SystemTime::now())
    }

    pub fn active_at(&self, now: SystemTime) -> bool {
        if !self.effective_enabled() {
            return false;
        }
        if let Some(kelvin) = self.temperature_override.kelvin() {
            return kelvin != self.day_temperature();
        }
        if self.effective_force() {
            return true;
        }
        self.night_phase_at(now)
    }

    pub fn night_phase(&self) -> bool {
        self.night_phase_at(SystemTime::now())
    }

    pub fn night_phase_at(&self, now: SystemTime) -> bool {
        day_night_schedule::evaluate(&self.location.schedule, self.resolved, now).night
    }

    pub fn transitioning(&self) -> bool {
        self.transitioning
    }

    pub fn current_kelvin(&self) -> Option<i32> {
        self.current_kelvin
    }

    pub fn target_kelvin(&self) -> Option<i32> {
        self.target_kelvin
    }

    pub fn temperature_override(&self) -> Option<i32> {
        self.temperature_override.kelvin()
    }

    pub fn transition_tick_interval(&self) -> Duration {
        let swing = (self.day_temperature() - self.night_temperature()).max(1);
        let uploads = (swing / TARGET_STEP_KELVIN).max(1) as u32;
        let tick = RAMP_DURATION / uploads;
        tick.clamp(MIN_TICK_INTERVAL, RAMP_DURATION / 4)
    }

    pub fn next_schedule_delay(&self, now: SystemTime) -> Option<Duration> {
        if !self.effective_enabled() {
            return None;
        }
        let manual = day_night_schedule::is_manual_mode(&self.location.schedule);
        if !manual {
            if self.effective_force() {
                return None;
            }
            let coords =
                day_night_schedule::resolve_coordinates(&self.location.schedule, self.resolved);
            if coords.latitude.is_none() || coords.longitude.is_none() {
                return None;
            }
        }
        let eval = day_night_schedule::evaluate(&self.location.schedule, self.resolved, now);
        Some(eval.until_boundary.min(SCHEDULE_RECHECK_INTERVAL))
    }

    pub fn compute_target(&self, now: SystemTime) -> GammaTarget {
        if let Some(kelvin) = self.temperature_override.kelvin() {
            return GammaTarget {
                kelvin: Some(kelvin),
                transitioning: false,
            };
        }

        let day_temp = self.day_temperature();
        let night_temp = self.night_temperature();
        if day_temp <= night_temp {
            return GammaTarget::default();
        }

        if self.effective_force() {
            return GammaTarget {
                kelvin: Some(night_temp),
                transitioning: false,
            };
        }

        let manual = day_night_schedule::is_manual_mode(&self.location.schedule);
        if !manual {
            let coords =
                day_night_schedule::resolve_coordinates(&self.location.schedule, self.resolved);
            if coords.latitude.is_none() || coords.longitude.is_none() {
                return GammaTarget::default();
            }
        }

        let eval = day_night_schedule::evaluate(&self.location.schedule, self.resolved, now);
        let current_phase = if eval.night { night_temp } else { day_temp };
        let other_phase = if eval.night { day_temp } else { night_temp };
        let fade = RAMP_DURATION.as_millis() as f64;
        let half = fade / 2.0;
        let since = eval.since_boundary.as_millis() as f64;
        let until = eval.until_boundary.as_millis() as f64;

        let (from, to, progress, transitioning) = if since < half {
            (other_phase, current_phase, 0.5 + since / fade, true)
        } else if until < half {
            (current_phase, other_phase, 0.5 - until / fade, true)
        } else {
            (current_phase, current_phase, 0.0, false)
        };

        let interpolated = f64::from(from) + (f64::from(to) - f64::from(from)) * progress;
        GammaTarget {
            kelvin: Some(interpolated.round() as i32),
            transitioning,
        }
    }

    pub fn apply_at(&mut self, now: SystemTime) -> Option<i32> {
        if !self.gamma_available {
            self.notify_state_snapshot();
            self.notify_changed();
            return None;
        }
        if !self.effective_enabled() {
            self.restore_all();
            self.notify_state_snapshot();
            self.notify_changed();
            return None;
        }
        let target = self.compute_target(now);
        let Some(kelvin) = target.kelvin else {
            self.restore_all();
            self.notify_state_snapshot();
            self.notify_changed();
            return None;
        };
        self.target_kelvin = Some(kelvin);
        self.transitioning = target.transitioning;
        let changed = self.current_kelvin != Some(kelvin);
        self.current_kelvin = Some(kelvin);
        self.notify_state_snapshot();
        self.notify_changed();
        changed.then_some(kelvin)
    }

    pub fn tick_gamma_at(&mut self, now: SystemTime) -> Option<i32> {
        let target = self.compute_target(now);
        let Some(kelvin) = target.kelvin else {
            self.restore_all();
            self.notify_state_snapshot();
            return None;
        };
        self.target_kelvin = Some(kelvin);
        self.transitioning = target.transitioning;
        let changed = self.current_kelvin != Some(kelvin);
        self.current_kelvin = Some(kelvin);
        self.notify_state_snapshot();
        changed.then_some(kelvin)
    }

    pub fn restore_all(&mut self) {
        self.transitioning = false;
        self.current_kelvin = None;
        self.target_kelvin = None;
    }

    pub fn handle_ipc_command(&mut self, command: &str, args: &str) -> String {
        match command {
            "nightlight-enable" => {
                self.set_enabled(true);
                "ok\n".to_string()
            }
            "nightlight-disable" => {
                self.set_enabled(false);
                "ok\n".to_string()
            }
            "nightlight-toggle" => {
                self.toggle_enabled();
                "ok\n".to_string()
            }
            "nightlight-force-toggle" => {
                self.toggle_force_enabled();
                "ok\n".to_string()
            }
            "nightlight-temperature-set" => {
                let usage =
                    "error: nightlight-temperature-set requires <kelvin> between 1000 and 10000\n";
                let parts: Vec<&str> = args.split_whitespace().collect();
                if parts.len() != 1 {
                    return usage.to_string();
                }
                let Ok(kelvin) = parts[0].parse::<i32>() else {
                    return usage.to_string();
                };
                if !(TEMPERATURE_MIN..=TEMPERATURE_MAX).contains(&kelvin) {
                    return usage.to_string();
                }
                self.set_temperature_override(Some(kelvin), None);
                "ok\n".to_string()
            }
            "nightlight-temperature-clear" => {
                self.set_temperature_override(None, None);
                "ok\n".to_string()
            }
            _ => format!("error: unknown command {command}\n"),
        }
    }

    fn effective_configured_enabled(&self) -> bool {
        self.enabled_override.unwrap_or(self.config.enabled)
    }

    fn effective_enabled(&self) -> bool {
        self.effective_configured_enabled() || self.force_override.unwrap_or(false)
    }

    fn effective_force(&self) -> bool {
        self.force_override.unwrap_or(self.config.force)
    }

    fn notify_changed(&mut self) {
        if let Some(cb) = self.change_callback.as_mut() {
            cb();
        }
    }

    fn notify_state_feedback(&mut self) {
        if let Some(cb) = self.state_feedback.as_mut() {
            cb();
        }
    }

    fn notify_state_snapshot(&mut self) {
        if let Some(cb) = self.state_snapshot.as_mut() {
            cb();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_kelvin_rgb_ramps_and_memfd() {
        let warm = kelvin_to_rgb(3500);
        assert_eq!(warm.r, 1.0);
        assert!(warm.g > warm.b);
        let neutral = kelvin_to_rgb(6500);
        assert_eq!(neutral.r, 1.0);
        assert!(neutral.b > 0.9);

        let ramp = fill_gamma_ramp(
            4,
            RgbMultipliers {
                r: 1.0,
                g: 0.5,
                b: 0.0,
            },
        );
        assert_eq!(ramp.len(), 12);
        assert_eq!(ramp[3], 65535);
        assert_eq!(ramp[7], 32767);
        assert_eq!(ramp[11], 0);

        let fd = create_gamma_memfd(256, 4000).expect("memfd");
        assert!(fd.as_raw_fd() >= 0);
    }

    #[test]
    fn toggles_force_and_temperature_override_cleanly() {
        let mut service = GammaService::new(true);
        service.reload(
            NightLightConfig {
                enabled: true,
                force: false,
                day_temperature: 6500,
                night_temperature: 4000,
            },
            GammaLocationConfig::default(),
        );
        assert_eq!(service.transition_tick_interval(), Duration::from_secs(72));
        service.set_force_enabled(true);
        assert_eq!(service.current_kelvin(), Some(4000));
        assert!(service.active());

        service.set_temperature_override(Some(5000), Some(7));
        assert_eq!(service.current_kelvin(), Some(5000));
        service.release_temperature_override(7);
        assert_eq!(service.current_kelvin(), Some(4000));

        service.toggle_enabled();
        assert!(!service.force_enabled());
        assert!(service.enabled());
    }
}
