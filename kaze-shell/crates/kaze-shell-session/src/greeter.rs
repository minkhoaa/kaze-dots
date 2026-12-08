use crate::SecretString;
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

#[derive(Default)]
pub struct GreeterView {
    pub users: Vec<String>,
    pub sessions: Vec<String>,
    user: usize,
    session: usize,
    password: SecretString,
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
        self.password.set(value);
    }
    pub fn push_password_str(&mut self, value: &str) {
        self.password.push_str(value);
    }
    pub fn pop_password_char(&mut self) {
        self.password.pop();
    }
    pub fn password_len(&self) -> usize {
        self.password.chars_count()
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
        "*".repeat(self.password.chars_count())
    }
    pub fn submit(&mut self) -> Option<GreeterAction> {
        let user = self.users.get(self.user)?.clone();
        let session = self.sessions.get(self.session)?.clone();
        let password = self.password.take();
        Some(GreeterAction::Login {
            user,
            session,
            password,
        })
    }
    pub fn clear(&mut self) {
        self.password.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeter_redacts_action_debug_and_zeroizes_password_capacity() {
        let mut view = GreeterView {
            users: vec!["alice".to_owned()],
            sessions: vec!["Hyprland".to_owned()],
            ..GreeterView::default()
        };
        view.set_password("hunter2-secret!");
        view.pop_password_char();
        view.password.assert_spare_capacity_zeroed();

        let action = view.submit().expect("login action");
        let debug = format!("{action:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("hunter2-secret"));
        assert_eq!(view.password_len(), 0);

        view.set_password("second-passphrase");
        for _ in 0..24 {
            view.push_password_str("xyz");
        }
        let cap = view.password.capacity();
        assert!(cap >= "second-passphrase".len() + 72);
        view.clear();
        assert_eq!(view.password.capacity(), cap);
        view.password.assert_spare_capacity_zeroed();
    }
}
