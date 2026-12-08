use std::fmt;
use std::sync::OnceLock;
use std::time::Instant;

use super::application_identity::application_env_var;
use super::log::{LogLevel, Logger};

pub fn elapsed_since(start: Instant) -> f32 {
    start.elapsed().as_secs_f32() * 1000.0
}

fn slow_level(ms: f32) -> Option<LogLevel> {
    if ms >= 1000.0 {
        Some(LogLevel::Warn)
    } else if ms >= 50.0 {
        Some(LogLevel::Debug)
    } else {
        None
    }
}

pub fn log_slow_operation(log: Logger<'_>, ms: f32, message: fmt::Arguments<'_>) {
    if let Some(level) = slow_level(ms) {
        log.message(level, message);
    }
}

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os(application_env_var("PROFILE")).is_some_and(|value| !value.is_empty())
    })
}

pub struct StopWatch(Instant);

impl Default for StopWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl StopWatch {
    pub fn new() -> Self {
        Self(Instant::now())
    }

    pub fn elapsed_ms(&self) -> f64 {
        self.0.elapsed().as_secs_f64() * 1000.0
    }

    pub fn reset(&mut self) {
        self.0 = Instant::now();
    }
}

#[must_use]
pub struct ScopedTimer<'a> {
    log: Logger<'a>,
    label: String,
    watch: Option<StopWatch>,
}

impl<'a> ScopedTimer<'a> {
    pub fn new(log: Logger<'a>, label: impl Into<String>) -> Self {
        Self {
            log,
            label: label.into(),
            watch: enabled().then(StopWatch::new),
        }
    }
}

impl Drop for ScopedTimer<'_> {
    fn drop(&mut self) {
        if let Some(watch) = &self.watch {
            self.log
                .info(format_args!("{}: {:.1} ms", self.label, watch.elapsed_ms()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn classifies_slow_operations_and_resets_stopwatch() {
        assert_eq!(slow_level(49.9), None);
        assert_eq!(slow_level(50.0), Some(LogLevel::Debug));
        assert_eq!(slow_level(1000.0), Some(LogLevel::Warn));
        let start = Instant::now() - Duration::from_secs(1);
        assert!(elapsed_since(start) >= 1000.0);
        let mut watch = StopWatch(start);
        assert!(watch.elapsed_ms() >= 1000.0);
        watch.reset();
        assert!(watch.0 > start);
    }
}
