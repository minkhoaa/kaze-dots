use zeroize::Zeroize;

#[derive(Debug, PartialEq, Eq)]
pub enum GreeterAction {
    Login {
        user: String,
        session: String,
        password: String,
    },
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
        self.password.zeroize();
        self.password.push_str(value);
    }
    pub fn push_password_str(&mut self, value: &str) {
        self.password.push_str(value);
    }
    pub fn pop_password_char(&mut self) {
        self.password.pop();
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
        let password = self.password.clone();
        self.password.zeroize();
        self.password.clear();
        Some(GreeterAction::Login {
            user,
            session,
            password,
        })
    }
    pub fn clear(&mut self) {
        self.password.zeroize();
        self.password.clear();
    }
}

impl Drop for GreeterView {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}
