use super::TrayItemInfo;

pub fn resolve_input_method(items: &[TrayItemInfo]) -> Option<&str> {
    let item = items.iter().find(|item| {
        item.item_name.eq_ignore_ascii_case("fcitx")
            || item.process_name.eq_ignore_ascii_case("fcitx5")
    })?;
    (!item.title.is_empty()).then_some(item.title.as_str())
}

#[derive(Default)]
pub struct FcitxInputMethodTracker {
    current: Option<String>,
}

impl FcitxInputMethodTracker {
    pub fn update(&mut self, items: &[TrayItemInfo]) -> Option<&str> {
        let next = resolve_input_method(items);
        let changed = self.current.is_some() && self.current.as_deref() != next;
        self.current = next.map(str::to_owned);
        if changed {
            self.current.as_deref()
        } else {
            None
        }
    }

    pub fn available(&self) -> bool {
        self.current.is_some()
    }
}
