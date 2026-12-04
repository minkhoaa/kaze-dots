use std::borrow::Cow;

use thiserror::Error;

use super::key_modifiers::{ALT, CTRL, SHIFT, SUPER};
use super::keysym_data::{CANONICAL, NAMES, PRINTABLE};
use crate::core::ui_strings::ui_strings;
use crate::util::string_utils::trim_view;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyChord {
    pub sym: u32,
    pub modifiers: u32,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("modifier \"super/windows\" is not allowed")]
pub struct SuperModifier;

fn canonical_key_name(lower: &str) -> &str {
    match lower {
        "esc" => "escape",
        "del" => "delete",
        "enter" => "return",
        "spacebar" => "space",
        "shift_tab" => "iso_left_tab",
        _ => lower,
    }
}

fn keysym_from_name(name: &str) -> Option<u32> {
    let name = name.split('\0').next().unwrap_or_default();
    let alias = if let Some(suffix) = name.strip_prefix("xf86_") {
        Cow::Owned(format!("xf86{suffix}"))
    } else {
        Cow::Borrowed(name)
    };
    let sym = if let Ok(index) = NAMES.binary_search_by_key(&alias.as_ref(), |(name, _)| *name) {
        NAMES[index].1
    } else if let Some(hex) = name.strip_prefix("0x") {
        if hex.is_empty() || hex.len() > 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(hex, 16)
            .ok()
            .filter(|&value| value <= 0x1fff_ffff)?
    } else {
        let hex = name.strip_prefix('u')?;
        if hex.is_empty() || hex.len() > 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        match u32::from_str_radix(hex, 16).ok()? {
            0 => return None,
            value @ (0x20..=0x7e | 0xa0..=0xff) => value,
            value @ (0x08..=0x0b | 0x0d | 0x1b | 0x7f) => 0xff00 | value,
            value @ 1..=0x10ffff => 0x0100_0000 | value,
            _ => return None,
        }
    };
    (sym != 0).then_some(sym)
}

fn keysym_name(sym: u32) -> Cow<'static, str> {
    if sym == 0 || sym > 0x1fff_ffff {
        return Cow::Borrowed("");
    }
    if let Ok(index) = CANONICAL.binary_search_by_key(&sym, |(value, _)| *value) {
        return Cow::Borrowed(CANONICAL[index].1);
    }
    if (0x0100_0100..=0x0110_ffff).contains(&sym) {
        Cow::Owned(format!("U{:04X}", sym & 0x00ff_ffff))
    } else {
        Cow::Owned(format!("0x{sym:08x}"))
    }
}

pub fn parse_key_chord_spec(spec: &str) -> Result<Option<KeyChord>, SuperModifier> {
    let tokens: Vec<_> = spec.split('+').map(trim_view).collect();
    if tokens.iter().any(|token| token.is_empty()) {
        return Ok(None);
    }
    let Some((key, modifiers)) = tokens.split_last() else {
        return Ok(None);
    };
    let mut mask = 0;
    for modifier in modifiers {
        mask |= match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "ctl" => CTRL,
            "shift" => SHIFT,
            "alt" | "option" => ALT,
            "super" | "meta" | "logo" | "win" | "mod4" => return Err(SuperModifier),
            _ => return Ok(None),
        };
    }
    let lower = key.to_ascii_lowercase();
    Ok(
        keysym_from_name(canonical_key_name(&lower)).map(|sym| KeyChord {
            sym,
            modifiers: mask,
        }),
    )
}

fn format_chord(chord: &KeyChord, name: &str, separator: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (mask, label) in [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")] {
        if chord.modifiers & mask != 0 {
            out.push_str(label);
            out.push_str(separator);
        }
    }
    out.push_str(name);
    out
}

pub fn key_chord_to_string(chord: &KeyChord) -> String {
    format_chord(chord, &keysym_name(chord.sym), "+")
}

fn printable_glyph(sym: u32) -> Option<char> {
    let code = if (0x0100_0000..=0x0110_ffff).contains(&sym) {
        sym & 0x00ff_ffff
    } else if let Ok(index) = PRINTABLE.binary_search_by_key(&sym, |(value, _)| *value) {
        PRINTABLE[index].1
    } else {
        return None;
    };
    char::from_u32(code).filter(|&value| value > ' ' && value != '\x7f')
}

pub fn key_chord_display_label(chord: &KeyChord) -> String {
    if let Some(glyph) = printable_glyph(chord.sym) {
        return format_chord(
            chord,
            glyph.to_ascii_uppercase().encode_utf8(&mut [0; 4]),
            " + ",
        );
    }
    let name = keysym_name(chord.sym);
    if name.is_empty() {
        return String::new();
    }
    let localized = ui_strings()
        .key_name
        .map(|provider| provider(&name))
        .filter(|label| !label.is_empty());
    format_chord(chord, localized.as_deref().unwrap_or(&name), " + ")
}

pub const fn key_chord_matches(chord: &KeyChord, sym: u32, modifiers: u32) -> bool {
    chord.sym == sym && chord.modifiers == modifiers
}

pub const fn is_printable_key(sym: u32) -> bool {
    matches!(sym, 0x20..=0x7e)
}

pub const fn is_text_key_chord(chord: &KeyChord) -> bool {
    is_printable_key(chord.sym) && chord.modifiers & (CTRL | ALT | SUPER) == 0
}

pub const fn is_plain_printable_key(utf32: u32, modifiers: u32, preedit: bool) -> bool {
    !preedit && utf32 >= 0x20 && utf32 != 0x7f && modifiers & (CTRL | ALT | SUPER) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use xkeysym::key;

    #[test]
    fn aliases_masks_and_strict_matching() -> Result<(), SuperModifier> {
        let chord = parse_key_chord_spec(" Shift + ctl + Option + ESC ")?.expect("chord");
        assert_eq!(chord.sym, key::Escape);
        assert_eq!(chord.modifiers, SHIFT | CTRL | ALT);
        assert_eq!(key_chord_to_string(&chord), "Ctrl+Alt+Shift+Escape");
        assert!(key_chord_matches(&chord, key::Escape, SHIFT | CTRL | ALT));
        assert!(!key_chord_matches(&chord, key::Escape, SHIFT | CTRL));
        assert_eq!(parse_key_chord_spec("Ctrl++a")?, None);
        assert_eq!(parse_key_chord_spec("Ctrl+unknown-keysym")?, None);
        assert_eq!(parse_key_chord_spec("meh+a")?, None);
        for modifier in ["super", "meta", "LoGo", "win", "mod4"] {
            assert_eq!(
                parse_key_chord_spec(&format!("{modifier}+a")),
                Err(SuperModifier)
            );
        }
        Ok(())
    }

    #[test]
    fn handles_unicode_hex_and_named_keysyms() -> Result<(), SuperModifier> {
        let chord = parse_key_chord_spec("shift+U20AC")?.expect("Unicode chord");
        assert_eq!(key_chord_to_string(&chord), "Shift+U20AC");
        assert_eq!(key_chord_display_label(&chord), "Shift + \u{20ac}");
        assert_eq!(
            parse_key_chord_spec("XF86_AudioMute")?,
            parse_key_chord_spec("XF86AudioMute")?
        );
        assert_eq!(parse_key_chord_spec("0x0061")?, parse_key_chord_spec("A")?);
        let letter = parse_key_chord_spec("Shift+a")?.expect("letter");
        assert!(is_text_key_chord(&letter));
        assert_eq!(key_chord_display_label(&letter), "Shift + A");
        assert!(is_plain_printable_key(0x20, 0, false));
        assert!(!is_plain_printable_key(0x7f, 0, false));
        assert!(!is_plain_printable_key(0x20, 0, true));
        assert!(!is_plain_printable_key(0x20, SUPER, false));
        Ok(())
    }
}
