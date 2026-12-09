use crate::{NotificationRequest, Urgency};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    ffi::{c_int, c_void},
    ptr::{self, NonNull},
};

#[link(name = "pcre2-8")]
extern "C" {
    fn pcre2_compile_8(
        pattern: *const u8,
        length: usize,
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
    fn pcre2_match_8(
        code: *mut c_void,
        subject: *const u8,
        length: usize,
        start: usize,
        options: u32,
        data: *mut c_void,
        context: *mut c_void,
    ) -> c_int;
    fn pcre2_match_context_create_8(context: *mut c_void) -> *mut c_void;
    fn pcre2_match_context_free_8(context: *mut c_void);
    fn pcre2_set_match_limit_8(context: *mut c_void, limit: u32) -> c_int;
    fn pcre2_set_depth_limit_8(context: *mut c_void, limit: u32) -> c_int;
}

struct Pattern(NonNull<c_void>);

impl Pattern {
    fn compile(pattern: &str) -> Option<Self> {
        if pattern.len() > 4096 {
            return None;
        }
        let code = unsafe {
            pcre2_compile_8(
                pattern.as_ptr(),
                pattern.len(),
                8,
                &mut 0,
                &mut 0,
                ptr::null_mut(),
            )
        };
        NonNull::new(code).map(Self)
    }

    fn matches(&self, subject: &str) -> bool {
        unsafe {
            let data = pcre2_match_data_create_from_pattern_8(self.0.as_ptr(), ptr::null_mut());
            let context = pcre2_match_context_create_8(ptr::null_mut());
            let result = if data.is_null() || context.is_null() {
                false
            } else {
                pcre2_set_match_limit_8(context, 20_000);
                pcre2_set_depth_limit_8(context, 100);
                let len = subject.floor_char_boundary(4096);
                pcre2_match_8(self.0.as_ptr(), subject.as_ptr(), len, 0, 0, data, context) >= 0
            };
            pcre2_match_context_free_8(context);
            pcre2_match_data_free_8(data);
            result
        }
    }
}

impl Drop for Pattern {
    fn drop(&mut self) {
        unsafe { pcre2_code_free_8(self.0.as_ptr()) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FilterRule {
    pub name: String,
    pub enabled: bool,
    #[serde(rename = "match")]
    pub match_token: String,
    pub match_content: String,
    pub show_toast: bool,
    pub save_history: bool,
    pub play_sound: bool,
    pub bypass_dnd: bool,
    pub allow_permanent: bool,
    pub override_duration: Option<i32>,
    pub allowed_urgencies: Vec<Urgency>,
}

impl Default for FilterRule {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            match_token: String::new(),
            match_content: String::new(),
            show_toast: true,
            save_history: true,
            play_sound: true,
            bypass_dnd: false,
            allow_permanent: true,
            override_duration: None,
            allowed_urgencies: Vec::new(),
        }
    }
}

pub fn normalize_match_token(token: &str) -> String {
    token
        .trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'))
        .to_ascii_lowercase()
}

pub fn matches_token(token: &str, request: &NotificationRequest) -> bool {
    notification_matches_tokens(
        &[token.to_owned()],
        &request.app_name,
        request.category.as_deref(),
        request.desktop_entry.as_deref(),
    )
}

pub fn normalize_match_tokens(tokens: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    tokens
        .iter()
        .map(|token| normalize_match_token(token))
        .filter(|token| !token.is_empty() && seen.insert(token.clone()))
        .collect()
}

pub fn notification_matches_tokens(
    tokens: &[String],
    app_name: &str,
    category: Option<&str>,
    desktop_entry: Option<&str>,
) -> bool {
    let app_name = normalize_match_token(app_name);
    let category = category.map(normalize_match_token).unwrap_or_default();
    let desktop_entry = desktop_entry.map(normalize_match_token).unwrap_or_default();
    tokens.iter().any(|raw| {
        let token = normalize_match_token(raw);
        !token.is_empty()
            && (token == app_name
                || (!category.is_empty() && token == category)
                || (!desktop_entry.is_empty() && token == desktop_entry)
                || (!app_name.is_empty() && app_name.contains(&token)))
    })
}

pub fn normalize_allowed_urgencies(values: &[String]) -> Vec<Urgency> {
    let mut allowed = Vec::new();
    for value in values {
        let urgency = match normalize_match_token(value).as_str() {
            "low" => Some(Urgency::Low),
            "normal" => Some(Urgency::Normal),
            "critical" => Some(Urgency::Critical),
            _ => None,
        };
        if let Some(urgency) = urgency {
            if !allowed.contains(&urgency) {
                allowed.push(urgency);
            }
        }
    }
    allowed
}

pub fn urgency_is_allowed(allowed: &[Urgency], urgency: Urgency) -> bool {
    allowed.is_empty() || allowed.contains(&urgency)
}

#[derive(Default)]
pub struct NotificationFilters(Vec<(FilterRule, Option<Pattern>)>);

impl NotificationFilters {
    pub fn new(rules: Vec<FilterRule>) -> Self {
        let mut names = HashSet::new();
        Self(
            rules
                .into_iter()
                .map(|mut rule| {
                    rule.match_token = normalize_match_token(&rule.match_token);
                    let mut base = String::new();
                    for ch in (if rule.name.is_empty() {
                        &rule.match_token
                    } else {
                        &rule.name
                    })
                    .chars()
                    {
                        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                            base.push(ch);
                        } else if (ch.is_ascii_whitespace() || matches!(ch, '.' | '/'))
                            && !base.is_empty()
                            && !base.ends_with('-')
                        {
                            base.push('-');
                        }
                    }
                    let base = base.trim_end_matches('-');
                    let base = if base.is_empty() { "filter" } else { base };
                    rule.name = base.into();
                    for suffix in 2.. {
                        if names.insert(rule.name.clone()) {
                            break;
                        }
                        rule.name = format!("{base}-{suffix}");
                    }
                    let pattern = if rule.match_content.is_empty() {
                        None
                    } else {
                        Pattern::compile(&rule.match_content)
                    };
                    (rule, pattern)
                })
                .collect(),
        )
    }

    pub fn resolve(&self, request: &NotificationRequest) -> Option<&FilterRule> {
        self.0.iter().find_map(|(rule, pattern)| {
            if !rule.enabled || (rule.match_token.is_empty() && rule.match_content.is_empty()) {
                return None;
            }
            if !rule.match_token.is_empty() && !matches_token(&rule.match_token, request) {
                return None;
            }
            (rule.match_content.is_empty()
                || pattern
                    .as_ref()
                    .is_some_and(|p| p.matches(&request.summary) || p.matches(&request.body)))
            .then_some(rule)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_enforces_depth_limit_and_utf8_subject_boundary() {
        let recursive = Pattern::compile(r"^(a(?1)?b)$").expect("valid recursive regex");
        let deep = format!("{}{}", "a".repeat(200), "b".repeat(200));
        assert!(!recursive.matches(&deep));
        assert!(recursive.matches("aabb"));

        let needle = Pattern::compile(r"needle").expect("valid regex");
        let mut long_utf8 = "a".repeat(4095);
        long_utf8.push('\u{00E9}');
        long_utf8.push_str("needle");
        assert!(!needle.matches(&long_utf8));
        assert!(needle.matches(&format!("{}needle", "\u{00E9}".repeat(100))));
    }
}
