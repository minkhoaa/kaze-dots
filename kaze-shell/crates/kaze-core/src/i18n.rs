use std::env;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Locale {
    #[default]
    En,
    Vi,
}

impl Locale {
    pub const ALL: &'static [Self] = &[Self::En, Self::Vi];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Vi => "vi",
        }
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let base = trimmed
            .split(['.', '@', '_', '-'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match base.as_str() {
            "en" => Some(Self::En),
            "vi" => Some(Self::Vi),
            _ => None,
        }
    }

    pub fn resolve(config_locale: &str) -> Self {
        let lc_all = env::var("LC_ALL").ok();
        let lc_msg = env::var("LC_MESSAGES").ok();
        let lang = env::var("LANG").ok();
        Self::resolve_from(
            config_locale,
            lc_all.as_deref(),
            lc_msg.as_deref(),
            lang.as_deref(),
        )
    }

    pub fn resolve_from(
        config_locale: &str,
        lc_all: Option<&str>,
        lc_messages: Option<&str>,
        lang: Option<&str>,
    ) -> Self {
        for candidate in [Some(config_locale), lc_all, lc_messages, lang]
            .into_iter()
            .flatten()
        {
            let c = candidate.trim();
            if c.is_empty() || c.eq_ignore_ascii_case("C") || c.eq_ignore_ascii_case("POSIX") {
                continue;
            }
            return Self::from_code(c).unwrap_or_default();
        }
        Self::En
    }
}

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_keys_have_non_empty_en_and_vi_translations() {
        for &key in I18nKey::ALL {
            for &locale in Locale::ALL {
                assert!(
                    !t(locale, key).trim().is_empty(),
                    "empty {locale:?} for {key:?}"
                );
            }
            assert!(
                t(Locale::En, key).is_ascii(),
                "non-ASCII English for {key:?}"
            );
        }
        assert_eq!(t(Locale::En, I18nKey::SettingsTitle), "Kaze Settings");
        assert_eq!(
            t(Locale::Vi, I18nKey::SettingsTitle),
            "C\u{e0}i \u{111}\u{1eb7}t Kaze"
        );
    }

    #[test]
    fn omitted_locale_is_english_even_on_a_vietnamese_system() {
        for (raw, expected) in [
            ("", Locale::En),
            ("[general]", Locale::En),
            ("[general]\nlocale = 'vi'", Locale::Vi),
            ("[general]\nlocale = ''", Locale::Vi),
        ] {
            let cfg = crate::Config::parse_toml(raw).expect("language config");
            assert_eq!(
                Locale::resolve_from(&cfg.general.locale, None, None, Some("vi_VN.UTF-8")),
                expected,
                "{raw:?}"
            );
        }
    }

    #[test]
    fn locale_resolution_precedence_and_unknown_fallback() {
        assert_eq!(
            Locale::resolve_from("vi_VN.UTF-8", Some("en_US.UTF-8"), None, None),
            Locale::Vi
        );
        assert_eq!(
            Locale::resolve_from("", Some("vi_VN.UTF-8"), Some("en_US.UTF-8"), None),
            Locale::Vi
        );
        assert_eq!(
            Locale::resolve_from("", Some("C"), Some("vi"), Some("en_US.UTF-8")),
            Locale::Vi
        );
        assert_eq!(
            Locale::resolve_from("xx_YY", Some("vi_VN.UTF-8"), None, None),
            Locale::En
        );
    }
}
