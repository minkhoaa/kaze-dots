pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn revision() -> &'static str {
    option_env!("KAZE_SHELL_GIT_REVISION").unwrap_or("unknown")
}

pub fn display_version() -> String {
    let revision = revision();
    if revision == "unknown" || revision.is_empty() {
        version().to_owned()
    } else {
        format!("{} ({})", version(), revision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_nonempty_and_displayed() {
        assert!(!version().is_empty());
        assert!(display_version().starts_with(version()));
    }
}
