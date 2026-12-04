pub use kaze_config::config_types::{
    is_valid_plugin_entry_id, is_valid_plugin_id,
    is_valid_plugin_source_name as is_valid_plugin_id_segment,
};

pub fn plugin_subdir_from_id(id: &str) -> Option<&str> {
    if !is_valid_plugin_id(id) {
        return None;
    }
    id.split_once('/').map(|(_, plugin)| plugin)
}

pub fn plugin_website_page_url(source: &str, id: &str) -> Option<String> {
    if !matches!(source, "official" | "community") {
        return None;
    }
    Some(format!(
        "https:\x2f\x2fkaze-shell.dev/plugins/{source}/{}",
        plugin_subdir_from_id(id)?
    ))
}
