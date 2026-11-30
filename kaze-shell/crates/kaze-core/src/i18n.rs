include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_plain_english_labels() {
        assert!(I18nKey::ALL
            .iter()
            .all(|&key| t(key).is_ascii() && !t(key).trim().is_empty()));
        assert_eq!(t(I18nKey::SettingsTitle), "Kaze Settings");
    }
}
