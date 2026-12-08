use std::fmt;

#[derive(PartialEq, Eq)]
pub enum GreeterAction {
    Login {
        user: String,
        session: String,
        password: String,
    },
}

impl fmt::Debug for GreeterAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Login { user, session, .. } => f
                .debug_struct("Login")
                .field("user", user)
                .field("session", session)
                .field("password", &"[REDACTED]")
                .finish(),
        }
    }
}

fn zeroize_spare_capacity(text: &mut String) {
    let vec = unsafe { text.as_mut_vec() };
    for slot in vec.spare_capacity_mut() {
        unsafe {
            std::ptr::write_volatile(slot.as_mut_ptr(), 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

fn zeroize_string_capacity(text: &mut String) {
    let vec = unsafe { text.as_mut_vec() };
    vec.clear();
    for slot in vec.spare_capacity_mut() {
        unsafe {
            std::ptr::write_volatile(slot.as_mut_ptr(), 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[derive(Default)]
pub struct GreeterView {
    pub users: Vec<String>,
    pub sessions: Vec<String>,
    user: usize,
    session: usize,
    password: String,
}

impl GreeterView {
    pub fn select_user(&mut self, index: usize) -> bool {
        if index < self.users.len() {
            self.user = index;
            true
        } else {
            false
        }
    }
    pub fn select_session(&mut self, index: usize) -> bool {
        if index < self.sessions.len() {
            self.session = index;
            true
        } else {
            false
        }
    }
    pub fn set_password(&mut self, value: &str) {
        zeroize_string_capacity(&mut self.password);
        self.password.push_str(value);
    }
    pub fn push_password_str(&mut self, value: &str) {
        self.password.push_str(value);
    }
    pub fn pop_password_char(&mut self) {
        if self.password.pop().is_some() {
            zeroize_spare_capacity(&mut self.password);
        }
    }
    pub fn password_len(&self) -> usize {
        self.password.chars().count()
    }
    pub fn current_user(&self) -> &str {
        self.users.get(self.user).map_or("", String::as_str)
    }
    pub fn current_session(&self) -> &str {
        self.sessions.get(self.session).map_or("", String::as_str)
    }
    pub fn selected_session_index(&self) -> usize {
        self.session
    }
    pub fn cycle_user(&mut self, delta: isize) {
        if !self.users.is_empty() {
            let len = self.users.len() as isize;
            self.user = (self.user as isize + delta).rem_euclid(len) as usize;
        }
    }
    pub fn cycle_session(&mut self, delta: isize) {
        if !self.sessions.is_empty() {
            let len = self.sessions.len() as isize;
            self.session = (self.session as isize + delta).rem_euclid(len) as usize;
        }
    }
    pub fn password_mask(&self) -> String {
        "*".repeat(self.password.chars().count())
    }
    pub fn submit(&mut self) -> Option<GreeterAction> {
        let user = self.users.get(self.user)?.clone();
        let session = self.sessions.get(self.session)?.clone();
        zeroize_spare_capacity(&mut self.password);
        let password = std::mem::take(&mut self.password);
        Some(GreeterAction::Login {
            user,
            session,
            password,
        })
    }
    pub fn clear(&mut self) {
        zeroize_string_capacity(&mut self.password);
    }
}

impl Drop for GreeterView {
    fn drop(&mut self) {
        zeroize_string_capacity(&mut self.password);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeter_redacts_action_debug_and_zeroizes_password_capacity() {
        let mut view = GreeterView::default();
        view.users = vec!["alice".to_owned()];
        view.sessions = vec!["Hyprland".to_owned()];
        view.set_password("hunter2-secret!");
        view.pop_password_char();
        {
            let vec = unsafe { view.password.as_mut_vec() };
            for slot in vec.spare_capacity_mut() {
                assert_eq!(unsafe { slot.assume_init_read() }, 0);
            }
        }

        let action = view.submit().expect("login action");
        let debug = format!("{action:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("hunter2-secret"));
        assert_eq!(view.password_len(), 0);

        view.set_password("second-passphrase");
        let cap = view.password.capacity();
        assert!(cap >= "second-passphrase".len());
        view.clear();
        assert_eq!(view.password.capacity(), cap);
        let vec = unsafe { view.password.as_mut_vec() };
        for slot in vec.spare_capacity_mut() {
            assert_eq!(unsafe { slot.assume_init_read() }, 0);
        }
    }
}
