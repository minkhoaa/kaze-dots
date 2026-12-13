use super::keysym_data::LATIN_LOWER;

pub trait Keymap {
    fn num_layouts_for_key(&self, keycode: u32) -> u32;
    fn first_keysym_by_level(&self, keycode: u32, layout: u32, level: u32) -> Option<u32>;
}

pub fn latin_shortcut_keysym(keymap: Option<&dyn Keymap>, keycode: u32) -> Option<u32> {
    let keymap = keymap?;
    (0..keymap.num_layouts_for_key(keycode)).find_map(|layout| {
        let sym = keymap.first_keysym_by_level(keycode, layout, 0)?;
        let lower = LATIN_LOWER
            .binary_search_by_key(&sym, |(value, _)| *value)
            .map_or(sym, |index| LATIN_LOWER[index].1);
        (u32::from(b'a')..=u32::from(b'z'))
            .contains(&lower)
            .then_some(lower)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use xkeysym::key;

    struct Map;
    impl Keymap for Map {
        fn num_layouts_for_key(&self, keycode: u32) -> u32 {
            assert_eq!(keycode, 32);
            4
        }

        fn first_keysym_by_level(&self, _: u32, layout: u32, level: u32) -> Option<u32> {
            assert_eq!(level, 0);
            match layout {
                0 => None,
                1 => Some(key::Cyrillic_ef),
                2 => Some(key::A),
                _ => Some(key::B),
            }
        }
    }

    #[test]
    fn finds_first_latin_primary_symbol_in_layout_order() {
        assert_eq!(latin_shortcut_keysym(None, 32), None);
        assert_eq!(latin_shortcut_keysym(Some(&Map), 32), Some(key::a));
    }
}
