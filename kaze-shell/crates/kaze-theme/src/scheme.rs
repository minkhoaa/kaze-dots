use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Scheme {
    TonalSpot,
    Content,
    FruitSalad,
    Rainbow,
    Monochrome,
    Vibrant,
    Faithful,
    Soft,
    Dysfunctional,
    Muted,
}

pub const SCHEME_ENTRIES: [(&str, Scheme); 10] = [
    ("m3-tonal-spot", Scheme::TonalSpot),
    ("m3-content", Scheme::Content),
    ("m3-fruit-salad", Scheme::FruitSalad),
    ("m3-rainbow", Scheme::Rainbow),
    ("m3-monochrome", Scheme::Monochrome),
    ("vibrant", Scheme::Vibrant),
    ("faithful", Scheme::Faithful),
    ("soft", Scheme::Soft),
    ("dysfunctional", Scheme::Dysfunctional),
    ("muted", Scheme::Muted),
];

pub const SCHEME_NAMES: [&str; 10] = [
    "m3-tonal-spot",
    "m3-content",
    "m3-fruit-salad",
    "m3-rainbow",
    "m3-monochrome",
    "vibrant",
    "faithful",
    "soft",
    "dysfunctional",
    "muted",
];

pub const fn is_material_scheme(s: Scheme) -> bool {
    matches!(
        s,
        Scheme::TonalSpot
            | Scheme::Content
            | Scheme::FruitSalad
            | Scheme::Rainbow
            | Scheme::Monochrome
    )
}

pub fn scheme_from_str(s: &str) -> Option<Scheme> {
    SCHEME_ENTRIES
        .iter()
        .find_map(|&(name, scheme)| (name == s).then_some(scheme))
}

pub const fn scheme_to_str(s: Scheme) -> &'static str {
    match s {
        Scheme::TonalSpot => "m3-tonal-spot",
        Scheme::Content => "m3-content",
        Scheme::FruitSalad => "m3-fruit-salad",
        Scheme::Rainbow => "m3-rainbow",
        Scheme::Monochrome => "m3-monochrome",
        Scheme::Vibrant => "vibrant",
        Scheme::Faithful => "faithful",
        Scheme::Soft => "soft",
        Scheme::Dysfunctional => "dysfunctional",
        Scheme::Muted => "muted",
    }
}
