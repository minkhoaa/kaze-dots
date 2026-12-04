use crate::{calendar_cache::EventsByAccount, CalendarEvent};
use kaze_core::util::string_utils::window_title_single_line;
use std::{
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
    fn pcre2_substitute_8(
        code: *mut c_void,
        subject: *const u8,
        len: usize,
        start: usize,
        options: u32,
        matches: *mut c_void,
        context: *mut c_void,
        replacement: *const u8,
        replacement_len: usize,
        output: *mut u8,
        output_len: *mut usize,
    ) -> c_int;
    fn pcre2_match_context_create_8(context: *mut c_void) -> *mut c_void;
    fn pcre2_match_context_free_8(context: *mut c_void);
    fn pcre2_set_match_limit_8(context: *mut c_void, limit: u32) -> c_int;
}

struct Pattern(NonNull<c_void>);

impl Pattern {
    fn new(pattern: &str) -> Option<Self> {
        if pattern.is_empty() || pattern.len() > 4096 {
            return None;
        }
        NonNull::new(unsafe {
            pcre2_compile_8(
                pattern.as_ptr(),
                pattern.len(),
                8,
                &mut 0,
                &mut 0,
                ptr::null_mut(),
            )
        })
        .map(Self)
    }
    fn remove(&self, text: &str) -> Option<String> {
        if text.len() > 8192 {
            return None;
        }
        let mut out = vec![0; text.len() * 2 + 2];
        let mut size = out.len();
        let status = unsafe {
            let context = NonNull::new(pcre2_match_context_create_8(ptr::null_mut()))?;
            pcre2_set_match_limit_8(context.as_ptr(), 20_000);
            let status = pcre2_substitute_8(
                self.0.as_ptr(),
                text.as_ptr(),
                text.len(),
                0,
                0x100,
                ptr::null_mut(),
                context.as_ptr(),
                b" ".as_ptr(),
                1,
                out.as_mut_ptr(),
                &mut size,
            );
            pcre2_match_context_free_8(context.as_ptr());
            status
        };
        if status < 0 || size > out.len() {
            return None;
        }
        out.truncate(size);
        String::from_utf8(out).ok()
    }
}

impl Drop for Pattern {
    fn drop(&mut self) {
        unsafe { pcre2_code_free_8(self.0.as_ptr()) };
    }
}

fn richness(event: &CalendarEvent) -> (usize, usize) {
    (
        [&event.color_hex, &event.url, &event.location]
            .into_iter()
            .filter(|s| !s.is_empty())
            .count(),
        event.title.len(),
    )
}

pub fn merge_events(
    accounts: &EventsByAccount,
    dedupe: bool,
    ignore: &[String],
) -> Vec<CalendarEvent> {
    if !dedupe {
        let mut events: Vec<_> = accounts.values().flatten().cloned().collect();
        events.sort_by_key(|e| e.start);
        return events;
    }
    let patterns: Vec<_> = ignore.iter().filter_map(|p| Pattern::new(p)).collect();
    let mut keyed: Vec<_> = accounts
        .values()
        .flatten()
        .map(|event| {
            let mut title = event.title.clone();
            for pattern in &patterns {
                if let Some(stripped) = pattern.remove(&title) {
                    title = stripped;
                }
            }
            let title = window_title_single_line(&title);
            (event.start, event.end, event.all_day, title, event)
        })
        .collect();
    keyed.sort_by(|a, b| (a.0, a.1, a.2, &a.3, &a.4.id).cmp(&(b.0, b.1, b.2, &b.3, &b.4.id)));
    let mut output: Vec<CalendarEvent> = Vec::new();
    let mut previous = None;
    for (start, end, all_day, title, event) in keyed {
        let key = (start, end, all_day, title);
        if previous.as_ref() == Some(&key) {
            if let Some(last) = output.last_mut() {
                let declined = last.declined && event.declined;
                if richness(event) > richness(last) {
                    last.clone_from(event);
                }
                last.declined = declined;
            }
        } else {
            output.push(event.clone());
            previous = Some(key);
        }
    }
    output
}
