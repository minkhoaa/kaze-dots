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
    fn clamped_user_index(&self) -> Option<usize> {
        (!self.users.is_empty()).then(|| self.user.min(self.users.len() - 1))
    }
    fn clamped_session_index(&self) -> Option<usize> {
        (!self.sessions.is_empty()).then(|| self.session.min(self.sessions.len() - 1))
    }
    pub fn set_password(&mut self, value: &str) {
        self.password.set(value);
    }
    pub fn push_password_str(&mut self, value: &str) {
        self.password.push_filtered(value);
    }
    pub fn pop_password_char(&mut self) {
        self.password.pop();
    }
    pub fn password_len(&self) -> usize {
        self.password.chars_count()
    }
    pub fn current_user(&self) -> &str {
        self.clamped_user_index()
            .and_then(|idx| self.users.get(idx))
            .map_or("", String::as_str)
    }
    pub fn current_session(&self) -> &str {
        self.clamped_session_index()
            .and_then(|idx| self.sessions.get(idx))
            .map_or("", String::as_str)
    }
    pub fn selected_session_index(&self) -> usize {
        self.clamped_session_index().unwrap_or(0)
    }
    pub fn cycle_user(&mut self, delta: isize) {
        if let Some(cur) = self.clamped_user_index() {
            let len = self.users.len() as i128;
            self.user = (cur as i128 + delta as i128).rem_euclid(len) as usize;
        } else {
            self.user = 0;
        }
    }
    pub fn cycle_session(&mut self, delta: isize) {
        if let Some(cur) = self.clamped_session_index() {
            let len = self.sessions.len() as i128;
            self.session = (cur as i128 + delta as i128).rem_euclid(len) as usize;
        } else {
            self.session = 0;
        }
    }
    pub fn password_mask(&self) -> String {
        "*".repeat(self.password.chars_count())
    }
    pub fn submit(&mut self) -> Option<GreeterAction> {
        let Some(user_idx) = self.clamped_user_index() else {
            self.password.clear();
            return None;
        };
        let Some(session_idx) = self.clamped_session_index() else {
            self.password.clear();
            return None;
        };
        self.user = user_idx;
        self.session = session_idx;
        let user = self.users[user_idx].clone();
        let session = self.sessions[session_idx].clone();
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

    #[test]
    fn greeter_filters_control_chars_clamps_indices_and_zeroizes_failed_submit() {
        let mut view = GreeterView {
            users: vec!["alice".to_owned(), "bob".to_owned()],
            sessions: vec!["Hyprland".to_owned(), "Sway".to_owned()],
            ..GreeterView::default()
        };
        assert!(view.select_user(1));
        assert!(view.select_session(1));
        view.push_password_str("pass\r\n\0word\x1b");
        view.users.truncate(1);
        view.sessions.truncate(1);
        assert_eq!(view.current_user(), "alice");
        assert_eq!(view.current_session(), "Hyprland");
        assert_eq!(view.selected_session_index(), 0);
        assert_eq!(
            view.submit(),
            Some(GreeterAction::Login {
                user: "alice".to_owned(),
                session: "Hyprland".to_owned(),
                password: "password".to_owned(),
            })
        );

        view.users = vec!["alice".to_owned(), "bob".to_owned()];
        view.sessions = vec!["Hyprland".to_owned(), "Sway".to_owned()];
        assert!(view.select_user(1));
        assert!(view.select_session(1));
        view.cycle_user(isize::MAX);
        view.cycle_session(isize::MIN);
        assert!(view.current_user() == "alice" || view.current_user() == "bob");
        assert!(view.current_session() == "Hyprland" || view.current_session() == "Sway");

        view.users.clear();
        view.set_password("orphan-secret");
        assert_eq!(view.submit(), None);
        assert_eq!(view.password_len(), 0);
        view.password.assert_spare_capacity_zeroed();
    }
}
