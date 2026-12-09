#![deny(clippy::unwrap_used)]

pub mod desktop_widgets;
pub mod dialogs;
pub mod greeter;
pub mod lockscreen;
pub mod parity_session;
pub mod plugin_layer;
pub mod polkit_dialog;
pub mod session_menu;
pub mod settings_window;
pub mod setup_wizard;

#[derive(Default)]
pub(crate) struct SecretString(String);

impl SecretString {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn is_char_boundary(&self, index: usize) -> bool {
        self.0.is_char_boundary(index)
    }

    pub(crate) fn chars_count(&self) -> usize {
        self.0.chars().count()
    }

    pub(crate) fn set(&mut self, value: &str) {
        zeroize_string_capacity(&mut self.0);
        push_secret_str(&mut self.0, value);
    }

    pub(crate) fn push_filtered(&mut self, value: &str) {
        push_secret_filtered(&mut self.0, value);
    }

    pub(crate) fn pop(&mut self) -> Option<char> {
        let ch = self.0.pop()?;
        zeroize_spare_capacity(&mut self.0);
        Some(ch)
    }

    pub(crate) fn truncate(&mut self, new_len: usize) {
        self.0.truncate(new_len);
        zeroize_spare_capacity(&mut self.0);
    }

    pub(crate) fn clear(&mut self) {
        zeroize_string_capacity(&mut self.0);
    }

    pub(crate) fn take(&mut self) -> String {
        zeroize_spare_capacity(&mut self.0);
        std::mem::take(&mut self.0)
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.0.capacity()
    }

    #[cfg(test)]
    pub(crate) fn assert_spare_capacity_zeroed(&mut self) {
        let vec = unsafe { self.0.as_mut_vec() };
        for slot in vec.spare_capacity_mut() {
            assert_eq!(unsafe { slot.assume_init_read() }, 0);
        }
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        zeroize_string_capacity(&mut self.0);
    }
}

pub(crate) fn zeroize_spare_capacity(text: &mut String) {
    let vec = unsafe { text.as_mut_vec() };
    for slot in vec.spare_capacity_mut() {
        unsafe {
            std::ptr::write_volatile(slot.as_mut_ptr(), 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

pub(crate) fn zeroize_string_capacity(text: &mut String) {
    zeroize::Zeroize::zeroize(text);
    zeroize_spare_capacity(text);
}

pub(crate) const MAX_SECRET_BYTES: usize = 64 * 1024;

pub(crate) fn push_secret_str(target: &mut String, value: &str) {
    let remaining = MAX_SECRET_BYTES.saturating_sub(target.len());
    if value.is_empty() || remaining == 0 {
        return;
    }
    let mut take_len = 0;
    for ch in value.chars() {
        let len = ch.len_utf8();
        if take_len + len > remaining {
            break;
        }
        take_len += len;
    }
    if take_len == 0 {
        return;
    }
    let slice = &value[..take_len];
    let needed = target.len().saturating_add(slice.len());
    if needed > target.capacity() {
        let next_cap = needed.next_power_of_two().max(64);
        let mut next = String::with_capacity(next_cap);
        next.push_str(target);
        next.push_str(slice);
        zeroize_string_capacity(target);
        *target = next;
    } else {
        target.push_str(slice);
    }
}

pub(crate) fn push_secret_filtered(target: &mut String, value: &str) {
    let remaining = MAX_SECRET_BYTES.saturating_sub(target.len());
    if value.is_empty() || remaining == 0 {
        return;
    }
    let mut extra_len = 0;
    let mut count = 0;
    for ch in value.chars().filter(|ch| !ch.is_ascii_control()) {
        let len = ch.len_utf8();
        if extra_len + len > remaining {
            break;
        }
        extra_len += len;
        count += 1;
    }
    if extra_len == 0 {
        return;
    }
    let needed = target.len().saturating_add(extra_len);
    if needed > target.capacity() {
        let next_cap = needed.next_power_of_two().max(64);
        let mut next = String::with_capacity(next_cap);
        next.push_str(target);
        for ch in value
            .chars()
            .filter(|ch| !ch.is_ascii_control())
            .take(count)
        {
            next.push(ch);
        }
        zeroize_string_capacity(target);
        *target = next;
    } else {
        for ch in value
            .chars()
            .filter(|ch| !ch.is_ascii_control())
            .take(count)
        {
            target.push(ch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_string_caps_at_max_secret_bytes_on_utf8_boundary() {
        let mut secret = SecretString::default();
        let mut payload = "a".repeat(MAX_SECRET_BYTES - 2);
        payload.push_str("\u{00e9}\u{20ac}");
        secret.set(&payload);
        assert_eq!(secret.len(), MAX_SECRET_BYTES);
        assert!(secret.as_str().ends_with('\u{00e9}'));
        push_secret_str(&mut secret.0, "overflow");
        assert_eq!(secret.len(), MAX_SECRET_BYTES);
        secret.clear();
        assert!(secret.is_empty());
        secret.assert_spare_capacity_zeroed();

        let mut filtered = SecretString::default();
        filtered.push_filtered(&"b".repeat(MAX_SECRET_BYTES - 1));
        filtered.push_filtered("\n\r\0\u{00e9}z");
        assert_eq!(filtered.len(), MAX_SECRET_BYTES - 1);
        filtered.push_filtered("\x1bz");
        assert_eq!(filtered.len(), MAX_SECRET_BYTES);
        assert!(filtered.as_str().ends_with('z'));
        filtered.clear();
        filtered.assert_spare_capacity_zeroed();
    }
}
