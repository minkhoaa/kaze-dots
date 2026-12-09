use crate::launcher_provider::{Activation, LauncherProvider, LauncherResult};
use kaze_core::core::inotify::{Inotify, WatchDescriptor};
use std::{
    ffi::{c_char, c_int, CString, OsString},
    os::unix::ffi::OsStringExt,
    path::PathBuf,
};

extern "C" {
    fn kaze_evaluate(
        input: *const c_char,
        output: *mut c_char,
        capacity: usize,
        user_data: c_int,
    ) -> usize;
    fn kaze_reset_calculator();
    fn kaze_qalculate_data_dir(output: *mut c_char, capacity: usize) -> usize;
}

#[derive(Default)]
pub struct MathProvider {
    definitions: PathBuf,
    inotify: Option<Inotify>,
    watch: Option<WatchDescriptor>,
    initialized: bool,
}

impl MathProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_launcher_opened(&mut self) {
        if !self.initialized {
            self.initialized = true;
            let mut path = [0; 4096];
            let len = unsafe { kaze_qalculate_data_dir(path.as_mut_ptr().cast(), path.len()) };
            if let Some(bytes) = path.get(..len).filter(|p| !p.is_empty()) {
                self.definitions =
                    PathBuf::from(OsString::from_vec(bytes.to_vec())).join("definitions");
                self.inotify = Inotify::new().ok();
            }
        }
        let Some(inotify) = &mut self.inotify else {
            return;
        };
        let mut changed = false;
        let mut watch_lost = false;
        let _ = inotify.drain(|event| {
            changed = true;
            watch_lost |=
                event.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_Q_OVERFLOW) != 0;
        });
        if watch_lost {
            if let Some(watch) = self.watch.take() {
                let _ = inotify.unwatch(watch);
            }
        }
        if self.watch.is_none() && self.definitions.is_dir() {
            self.watch = inotify
                .watch(
                    &self.definitions,
                    libc::IN_CLOSE_WRITE
                        | libc::IN_CREATE
                        | libc::IN_DELETE
                        | libc::IN_MOVED_FROM
                        | libc::IN_MOVED_TO
                        | libc::IN_DELETE_SELF
                        | libc::IN_MOVE_SELF,
                )
                .ok();
            changed |= self.watch.is_some();
        }
        if changed {
            self.reset();
        }
    }

    pub fn reset(&self) {
        unsafe { kaze_reset_calculator() }
    }

    pub fn evaluate(text: &str) -> Option<String> {
        let text = text.trim();
        if text.is_empty() || text.len() > 4096 {
            return None;
        }
        let input = CString::new(text).ok()?;
        let mut output = [0; 8192];
        let n = unsafe {
            kaze_evaluate(
                input.as_ptr(),
                output.as_mut_ptr().cast(),
                output.len(),
                c_int::from(!cfg!(test)),
            )
        };
        if n == 0 {
            return None;
        }
        String::from_utf8(output.get(..n)?.to_vec()).ok()
    }
}

impl LauncherProvider for MathProvider {
    fn id(&self) -> &str {
        "Calculator"
    }
    fn default_prefix(&self) -> &str {
        "calc"
    }
    fn include_in_global_search(&self) -> bool {
        true
    }
    fn supports_auto_paste(&self) -> bool {
        true
    }
    fn query(&self, text: &str) -> Vec<LauncherResult> {
        if !text.bytes().any(|b| b.is_ascii_digit()) {
            return Vec::new();
        }
        self.query_prefixed(text)
    }
    fn query_prefixed(&self, text: &str) -> Vec<LauncherResult> {
        Self::evaluate(text)
            .map(|value| LauncherResult {
                id: "math".into(),
                provider_id: self.id().into(),
                title: format!("= {value}"),
                subtitle: text.into(),
                glyph_name: "calculator".into(),
                score: 10000.0,
                ..Default::default()
            })
            .into_iter()
            .collect()
    }
    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        if result.provider_id != self.id() || result.id != "math" {
            return None;
        }
        Some(Activation::Copy(result.title.strip_prefix("= ")?.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_arithmetic_and_units_but_not_external_functions() -> std::io::Result<()> {
        assert_eq!(MathProvider::evaluate("2+2"), Some("4".into()));
        assert_eq!(MathProvider::evaluate("5"), None);
        assert!(MathProvider::evaluate("100 cm to m")
            .is_some_and(|s| s.starts_with('1') && s.ends_with('m')));
        let directory = tempfile::tempdir()?;
        let marker = directory.path().join("calculator-ran-command");
        let expression = format!("command(\"touch\", \"{}\")", marker.display());
        let _ = MathProvider::evaluate(&expression);
        assert!(!marker.exists());
        Ok(())
    }

    #[test]
    fn handles_null_ffi_buffers_and_adversarial_expressions_within_timeout() {
        assert_eq!(
            unsafe { kaze_evaluate(std::ptr::null(), std::ptr::null_mut(), 0, 0) },
            0
        );
        assert_eq!(
            unsafe { kaze_qalculate_data_dir(std::ptr::null_mut(), 0) },
            0
        );
        let deep = format!("{}1{}", "(".repeat(128), ")".repeat(128));
        for expr in ["1/0", "0/0", "10^10^10", "factorial(10000000)", &deep] {
            let start = std::time::Instant::now();
            let _ = MathProvider::evaluate(expr);
            assert!(
                start.elapsed() < std::time::Duration::from_secs(3),
                "expression took too long: {expr}"
            );
        }
    }
}
