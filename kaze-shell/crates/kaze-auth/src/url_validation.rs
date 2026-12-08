use std::path::Path;

pub fn accepts_url(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

pub fn accepts_file_path(value: &str) -> bool {
    !value.is_empty() && Path::new(value).is_absolute() && !value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_urls_and_file_paths() {
        assert!(accepts_url("https:\x2f\x2fexample.org/path?q=1"));
        assert!(accepts_url("mailto:user@example.org"));
        assert!(!accepts_url(""));
        assert!(!accepts_url("   \t "));
        assert!(!accepts_url("https:\x2f\x2fexample.org\nfoo"));
        assert!(!accepts_url("https:\x2f\x2fexample.org\r\n"));
        assert!(!accepts_url("https:\x2f\x2fexample.org\0"));
        assert!(!accepts_url("https:\x2f\x2fexample.org\x1b[31m"));

        assert!(accepts_file_path("/tmp/example.txt"));
        assert!(accepts_file_path("/home/user/my file.png"));
        assert!(!accepts_file_path(""));
        assert!(!accepts_file_path("relative/path.txt"));
        assert!(!accepts_file_path("/tmp/bad\0path"));
        assert!(!accepts_file_path("/tmp/bad\npath"));
        assert!(!accepts_file_path("/tmp/bad\x1bpath"));
    }
}
