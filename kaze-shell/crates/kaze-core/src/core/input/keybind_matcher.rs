use std::sync::{Arc, RwLock};

use super::key_chord::is_printable_key;
use super::keybind_action::KeybindAction;

pub type Matcher = Arc<dyn Fn(u32, u32) -> bool + Send + Sync>;

static MATCHERS: RwLock<[Option<Matcher>; KeybindAction::COUNT]> =
    RwLock::new([const { None }; KeybindAction::COUNT]);

pub fn set_matcher(action: KeybindAction, matcher: Option<Matcher>) {
    let previous = std::mem::replace(
        &mut MATCHERS.write().expect("keybind matcher lock")[action as usize],
        matcher,
    );
    drop(previous);
}

pub fn matches(action: KeybindAction, sym: u32, modifiers: u32) -> bool {
    if action != KeybindAction::Validate && is_printable_key(sym) && modifiers == 0 {
        return false;
    }
    let matcher = MATCHERS.read().expect("keybind matcher lock")[action as usize].clone();
    matcher.is_some_and(|matcher| matcher(sym, modifiers))
}

#[cfg(test)]
mod tests {
    use super::super::key_modifiers::CTRL;
    use super::*;
    use xkeysym::key;

    #[test]
    fn reserves_unmodified_text_keys_except_validate() {
        set_matcher(KeybindAction::Copy, Some(Arc::new(|sym, _| sym == key::c)));
        set_matcher(
            KeybindAction::Validate,
            Some(Arc::new(|sym, _| sym == key::space)),
        );
        assert!(!matches(KeybindAction::Copy, key::c, 0));
        assert!(matches(KeybindAction::Copy, key::c, CTRL));
        assert!(matches(KeybindAction::Validate, key::space, 0));
        set_matcher(KeybindAction::Copy, None);
        assert!(!matches(KeybindAction::Copy, key::c, CTRL));
        set_matcher(KeybindAction::Validate, None);
    }
}
