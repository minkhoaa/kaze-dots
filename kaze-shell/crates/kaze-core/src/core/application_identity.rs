use std::sync::{LazyLock, RwLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplicationIdentity {
    pub name: String,
    pub env_prefix: String,
}

static IDENTITY: LazyLock<RwLock<Option<ApplicationIdentity>>> =
    LazyLock::new(|| RwLock::new(None));

pub fn set_application_identity(identity: ApplicationIdentity) {
    *IDENTITY.write().expect("application identity lock") = Some(identity);
}

pub fn application_identity() -> ApplicationIdentity {
    IDENTITY
        .read()
        .expect("application identity lock")
        .clone()
        .unwrap_or_else(|| {
            eprintln!("kaze-ui: setApplicationIdentity() must be called before using the library");
            std::process::abort();
        })
}

pub fn application_env_var(suffix: &str) -> String {
    format!("{}_{suffix}", application_identity().env_prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_prefix_comes_from_identity() {
        set_application_identity(ApplicationIdentity {
            name: "kaze-shell".into(),
            env_prefix: "KAZE_SHELL".into(),
        });
        assert_eq!(application_env_var("PROFILE"), "KAZE_SHELL_PROFILE");
    }
}
