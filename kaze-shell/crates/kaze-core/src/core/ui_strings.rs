use std::sync::{Arc, RwLock};

pub type KeyNameProvider = Arc<dyn Fn(&str) -> String + Send + Sync>;
pub type SelectPlaceholderProvider = Arc<dyn Fn() -> String + Send + Sync>;

#[derive(Clone, Default)]
pub struct UiStrings {
    pub key_name: Option<KeyNameProvider>,
    pub select_placeholder: Option<SelectPlaceholderProvider>,
}

static STRINGS: RwLock<UiStrings> = RwLock::new(UiStrings {
    key_name: None,
    select_placeholder: None,
});

pub fn set_ui_strings(strings: UiStrings) {
    let previous = std::mem::replace(&mut *STRINGS.write().expect("UI strings lock"), strings);
    drop(previous);
}

pub fn ui_strings() -> UiStrings {
    STRINGS.read().expect("UI strings lock").clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_are_called_at_point_of_use() {
        let value = Arc::new(RwLock::new(String::from("Choose")));
        let provider = Arc::clone(&value);
        set_ui_strings(UiStrings {
            key_name: None,
            select_placeholder: Some(Arc::new(move || provider.read().expect("value").clone())),
        });
        let placeholder = ui_strings().select_placeholder.expect("provider");
        assert_eq!(placeholder(), "Choose");
        *value.write().expect("value") = "Select".into();
        assert_eq!(placeholder(), "Select");
    }
}
