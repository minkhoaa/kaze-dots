use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::Value;

use crate::palette::{GeneratedPalette, TokenMap};
use crate::scheme::Scheme;
use crate::tokens::{TOKENS, TOKEN_COUNT};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    Dark,
    Light,
    #[default]
    Both,
}

pub fn palette_json(palette: &GeneratedPalette) -> Value {
    Value::Object(
        [("dark", &palette.dark), ("light", &palette.light)]
            .into_iter()
            .map(|(name, tokens)| {
                let object = colors(tokens)
                    .map(|(token, color)| {
                        let value =
                            color.map_or(Value::Null, |rgb| Value::String(format!("#{rgb:06x}")));
                        (token.to_owned(), value)
                    })
                    .collect();
                (name.to_owned(), Value::Object(object))
            })
            .collect(),
    )
}

pub fn to_json(
    palette: &GeneratedPalette,
    _scheme: Scheme,
    variant: Variant,
) -> serde_json::Result<String> {
    match variant {
        Variant::Dark => serde_json::to_string_pretty(&OrderedTokens(&palette.dark)),
        Variant::Light => serde_json::to_string_pretty(&OrderedTokens(&palette.light)),
        Variant::Both => serde_json::to_string_pretty(&OrderedPalette {
            dark: OrderedTokens(&palette.dark),
            light: OrderedTokens(&palette.light),
        }),
    }
}

fn colors(tokens: &TokenMap) -> impl Iterator<Item = (&'static str, Option<u32>)> + '_ {
    TOKENS
        .iter()
        .map(|&token| (token, tokens.get(token).map(|argb| argb & 0x00ff_ffff)))
}

#[derive(Serialize)]
struct OrderedPalette<'a> {
    dark: OrderedTokens<'a>,
    light: OrderedTokens<'a>,
}

struct OrderedTokens<'a>(&'a TokenMap);

impl Serialize for OrderedTokens<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(TOKEN_COUNT))?;
        for (token, color) in colors(self.0) {
            map.serialize_entry(token, &color.map(HexColor))?;
        }
        map.end()
    }
}

struct HexColor(u32);

impl Serialize for HexColor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("#{:06x}", self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> GeneratedPalette {
        GeneratedPalette {
            dark: [
                ("primary".into(), 0x8001_abcd),
                ("custom".into(), 0xff00_ff00),
            ]
            .into(),
            light: [("primary".into(), 0x0000_0004)].into(),
        }
    }

    #[test]
    fn emits_canonical_tokens_and_drops_alpha_and_unknown_keys() {
        let value = palette_json(&palette());
        assert_eq!(value["dark"]["primary"], "#01abcd");
        assert_eq!(value["light"]["primary"], "#000004");
        assert_eq!(value["dark"].get("on_primary"), Some(&Value::Null));
        assert_eq!(value["dark"].get("custom"), None);
    }

    #[test]
    fn writes_pretty_variants_in_upstream_order() -> serde_json::Result<()> {
        let palette = palette();
        let scheme = Scheme::TonalSpot;
        let both = to_json(&palette, scheme, Variant::Both)?;
        assert!(both.starts_with(
            "{\n  \"dark\": {\n    \"source_color\": null,\n    \"primary\": \"#01abcd\","
        ));
        assert!(both.ends_with("    \"terminal_bright_white\": null\n  }\n}"));
        assert_eq!(
            serde_json::from_str::<Value>(&both)?,
            palette_json(&palette)
        );
        for (variant, key) in [(Variant::Dark, "dark"), (Variant::Light, "light")] {
            let flat = to_json(&palette, scheme, variant)?;
            assert!(flat.starts_with("{\n  \"source_color\": null,"));
            assert_eq!(
                serde_json::from_str::<Value>(&flat)?,
                palette_json(&palette)[key]
            );
        }
        Ok(())
    }
}
