use std::path::Path;

pub fn accepts_url(value: &str) -> bool {
    !value.is_empty()
}

pub fn accepts_file_path(value: &str) -> bool {
    !value.is_empty() && Path::new(value).is_absolute()
}
