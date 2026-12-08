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

    pub(crate) fn push_str(&mut self, value: &str) {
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

pub(crate) fn push_secret_str(target: &mut String, value: &str) {
    if value.is_empty() {
        return;
    }
    let needed = target.len().saturating_add(value.len());
    if needed > target.capacity() {
        let next_cap = needed.next_power_of_two().max(64);
        let mut next = String::with_capacity(next_cap);
        next.push_str(target);
        next.push_str(value);
        zeroize_string_capacity(target);
        *target = next;
    } else {
        target.push_str(value);
    }
}

pub(crate) fn push_secret_filtered(target: &mut String, value: &str) {
    let extra_len: usize = value
        .chars()
        .filter(|ch| !ch.is_ascii_control())
        .map(char::len_utf8)
        .sum();
    if extra_len == 0 {
        return;
    }
    let needed = target.len().saturating_add(extra_len);
    if needed > target.capacity() {
        let next_cap = needed.next_power_of_two().max(64);
        let mut next = String::with_capacity(next_cap);
        next.push_str(target);
        for ch in value.chars().filter(|ch| !ch.is_ascii_control()) {
            next.push(ch);
        }
        zeroize_string_capacity(target);
        *target = next;
    } else {
        for ch in value.chars().filter(|ch| !ch.is_ascii_control()) {
            target.push(ch);
        }
    }
}
