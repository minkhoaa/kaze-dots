use libc::{c_int, c_void};
use std::ptr::{self, NonNull};

#[link(name = "pcre2-8")]
unsafe extern "C" {
    fn pcre2_compile_8(
        pattern: *const u8,
        len: usize,
        options: u32,
        error: *mut c_int,
        offset: *mut usize,
        context: *mut c_void,
    ) -> *mut c_void;
    fn pcre2_code_free_8(code: *mut c_void);
    fn pcre2_match_data_create_from_pattern_8(
        code: *mut c_void,
        context: *mut c_void,
    ) -> *mut c_void;
    fn pcre2_match_data_free_8(data: *mut c_void);
    fn pcre2_match_context_create_8(context: *mut c_void) -> *mut c_void;
    fn pcre2_match_context_free_8(context: *mut c_void);
    fn pcre2_set_match_limit_8(context: *mut c_void, limit: u32) -> c_int;
    fn pcre2_set_depth_limit_8(context: *mut c_void, limit: u32) -> c_int;
    fn pcre2_match_8(
        code: *mut c_void,
        subject: *const u8,
        len: usize,
        start: usize,
        options: u32,
        data: *mut c_void,
        context: *mut c_void,
    ) -> c_int;
}

struct Regex(NonNull<c_void>);

impl Drop for Regex {
    fn drop(&mut self) {
        unsafe { pcre2_code_free_8(self.0.as_ptr()) };
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid privacy expression (error {code} at byte {offset})")]
pub struct RegexError {
    code: c_int,
    offset: usize,
}

#[derive(Default)]
pub struct PrivacyFilter {
    pattern: String,
    regex: Option<Regex>,
    error: Option<RegexError>,
}

const MAX_PATTERN_BYTES: usize = 4096;
const MAX_SUBJECT_BYTES: usize = 8192;
const MATCH_LIMIT: u32 = 20_000;
const DEPTH_LIMIT: u32 = 100;

impl PrivacyFilter {
    pub fn update(&mut self, pattern: &str) -> Result<(), RegexError> {
        if self.pattern != pattern {
            self.pattern = pattern.to_owned();
            self.regex = None;
            self.error = None;
            if pattern.len() > MAX_PATTERN_BYTES {
                self.error = Some(RegexError {
                    code: -1,
                    offset: MAX_PATTERN_BYTES,
                });
            } else if !pattern.is_empty() {
                let (mut code, mut offset) = (0, 0);
                let raw = unsafe {
                    pcre2_compile_8(
                        pattern.as_ptr(),
                        pattern.len(),
                        0,
                        &mut code,
                        &mut offset,
                        ptr::null_mut(),
                    )
                };
                self.regex = NonNull::new(raw).map(Regex);
                if self.regex.is_none() {
                    self.error = Some(RegexError { code, offset });
                }
            }
        }
        self.error.clone().map_or(Ok(()), Err)
    }

    pub fn matches(&self, subject: &str) -> bool {
        let Some(code) = &self.regex else {
            return false;
        };
        if subject.len() > MAX_SUBJECT_BYTES {
            return false;
        }
        unsafe {
            let data = pcre2_match_data_create_from_pattern_8(code.0.as_ptr(), ptr::null_mut());
            if data.is_null() {
                return false;
            }
            let context = pcre2_match_context_create_8(ptr::null_mut());
            if context.is_null() {
                pcre2_match_data_free_8(data);
                return false;
            }
            pcre2_set_match_limit_8(context, MATCH_LIMIT);
            pcre2_set_depth_limit_8(context, DEPTH_LIMIT);
            let match_result = pcre2_match_8(
                code.0.as_ptr(),
                subject.as_ptr(),
                subject.len(),
                0,
                0,
                data,
                context,
            );
            pcre2_match_context_free_8(context);
            pcre2_match_data_free_8(data);
            match_result >= 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_expression_clears_preceding_filter() -> Result<(), RegexError> {
        let mut filter = PrivacyFilter::default();
        filter.update("(?i:firefox)")?;
        assert!(filter.matches("Mozilla Firefox"));
        assert!(filter.update("[").is_err());
        assert!(!filter.matches("Mozilla Firefox"));
        Ok(())
    }

    #[test]
    fn catastrophic_backtracking_is_bounded_by_match_limit() -> Result<(), RegexError> {
        let mut filter = PrivacyFilter::default();
        filter.update("(a+)+b")?;
        let subject = format!("{}c", "a".repeat(64));
        let started = std::time::Instant::now();
        assert!(!filter.matches(&subject));
        assert!(started.elapsed() < std::time::Duration::from_millis(250));
        Ok(())
    }
}
