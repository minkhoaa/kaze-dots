use crate::process::command_exists;

#[derive(Debug)]
pub struct DependencyService {
    ddcutil: bool,
}

impl Default for DependencyService {
    fn default() -> Self {
        Self {
            ddcutil: command_exists("ddcutil"),
        }
    }
}

impl DependencyService {
    pub fn has(&self, name: &str) -> bool {
        name == "ddcutil" && self.ddcutil
    }

    pub fn has_ddcutil(&self) -> bool {
        self.ddcutil
    }

    pub fn rescan(&mut self) {
        *self = Self::default();
    }
}
