use kaze_core::layout::xdg_state_home;
use kaze_core::theme::write_atomic;
use kaze_core::I18nKey::*;
use kaze_core::{t, I18nKey, Locale};
use std::fs;
use std::path::{Path, PathBuf};

const BUILTIN_EMOJIS: &[(&str, I18nKey)] = &[
    ("\u{1f600}", EmojiGrin),
    ("\u{1f602}", EmojiJoy),
    ("\u{1f979}", EmojiGrateful),
    ("\u{1f60a}", EmojiBlush),
    ("\u{1f60d}", EmojiHeartEyes),
    ("\u{1f970}", EmojiLove),
    ("\u{1f60e}", EmojiSunglasses),
    ("\u{1f914}", EmojiThink),
    ("\u{1fae1}", EmojiSalute),
    ("\u{1f634}", EmojiSleep),
    ("\u{1f62d}", EmojiCry),
    ("\u{1f621}", EmojiAngry),
    ("\u{1f92f}", EmojiShock),
    ("\u{1f973}", EmojiCelebrate),
    ("\u{1f64f}", EmojiThanks),
    ("\u{1f44d}", EmojiThumbsUp),
    ("\u{1f44e}", EmojiThumbsDown),
    ("\u{1f44f}", EmojiClap),
    ("\u{1f91d}", EmojiHandshake),
    ("\u{270c}\u{fe0f}", EmojiPeace),
    ("\u{2764}\u{fe0f}", EmojiHeart),
    ("\u{1f494}", EmojiBrokenHeart),
    ("\u{1f525}", EmojiFire),
    ("\u{2728}", EmojiSparkles),
    ("\u{2b50}", EmojiStar),
    ("\u{1f389}", EmojiConfetti),
    ("\u{1f680}", EmojiRocket),
    ("\u{26a1}", EmojiLightning),
    ("\u{1f4a1}", EmojiBulb),
    ("\u{1f512}", EmojiLock),
    ("\u{1f513}", EmojiUnlock),
    ("\u{1f511}", EmojiKey),
    ("\u{1f4bb}", EmojiLaptop),
    ("\u{1f5a5}\u{fe0f}", EmojiDesktop),
    ("\u{2328}\u{fe0f}", EmojiKeyboard),
    ("\u{1f5b1}\u{fe0f}", EmojiMouse),
    ("\u{1f4f1}", EmojiPhone),
    ("\u{1f4f7}", EmojiCamera),
    ("\u{1f3a5}", EmojiVideo),
    ("\u{1f399}\u{fe0f}", EmojiMicrophone),
    ("\u{1f50a}", EmojiSpeaker),
    ("\u{1f507}", EmojiMute),
    ("\u{1f514}", EmojiBell),
    ("\u{1f4cb}", EmojiClipboard),
    ("\u{1f4c1}", EmojiFolder),
    ("\u{1f4c4}", EmojiFile),
    ("\u{2699}\u{fe0f}", EmojiGear),
    ("\u{1f6e0}\u{fe0f}", EmojiTools),
    ("\u{1f41b}", EmojiBug),
    ("\u{2705}", EmojiCheck),
    ("\u{274c}", EmojiCross),
    ("\u{26a0}\u{fe0f}", EmojiWarning),
    ("\u{2600}\u{fe0f}", EmojiSun),
    ("\u{1f319}", EmojiMoon),
    ("\u{1f327}\u{fe0f}", EmojiRain),
    ("\u{1f308}", EmojiRainbow),
    ("\u{2615}", EmojiCoffee),
    ("\u{1f375}", EmojiTea),
    ("\u{1f35c}", EmojiNoodles),
    ("\u{1f355}", EmojiPizza),
    ("\u{1f3a7}", EmojiHeadphones),
    ("\u{1f3b5}", EmojiMusic),
    ("\u{1f3ae}", EmojiGame),
    ("\u{1f1fb}\u{1f1f3}", EmojiVietnam),
    (
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}",
        EmojiFamily,
    ),
];

pub fn recent_emoji_path() -> Option<PathBuf> {
    xdg_state_home().ok().map(|d| d.join("recent_emoji.toml"))
}

pub fn load_recent_emojis(path: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    #[derive(serde::Deserialize)]
    struct RecentDoc {
        #[serde(default)]
        recent: Vec<String>,
    }
    toml::from_str::<RecentDoc>(&raw)
        .map(|d| d.recent)
        .unwrap_or_default()
}

pub fn record_recent_emoji(path: &Path, glyph: &str) {
    let mut recent = load_recent_emojis(path);
    recent.retain(|g| g != glyph);
    recent.insert(0, glyph.to_string());
    recent.truncate(24);
    let items = toml::Value::Array(recent.into_iter().map(toml::Value::String).collect());
    let _ = write_atomic(path, &format!("recent = {items}\n"));
}

pub fn search_emojis(
    query: &str,
    recent: &[String],
    locale: Locale,
) -> Vec<(&'static str, &'static str, i32)> {
    let q = query.trim().to_ascii_lowercase();
    let mut results = Vec::new();
    for &(glyph, key) in BUILTIN_EMOJIS {
        let recent_bonus = recent
            .iter()
            .position(|g| g == glyph)
            .map(|pos| 1000 - (pos as i32) * 10)
            .unwrap_or(0);
        let label = t(locale, key);
        if q.is_empty() {
            results.push((glyph, label, recent_bonus));
            continue;
        }
        let words = Locale::ALL.iter().map(|&lang| t(lang, key));
        let tokens_match = q
            .split_whitespace()
            .all(|tok| glyph == tok || words.clone().any(|s| s.contains(tok)));
        if tokens_match {
            let prefix_bonus = if words
                .flat_map(str::split_whitespace)
                .any(|w| w.starts_with(&q))
            {
                200
            } else {
                0
            };
            results.push((glyph, label, recent_bonus + prefix_bonus + 50));
        }
    }
    results.sort_by_key(|row| std::cmp::Reverse(row.2));
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_both_catalogs_but_only_displays_the_selected_language() {
        let en = search_emojis("LUA", &[], Locale::En);
        assert!(en
            .iter()
            .any(|&(glyph, label, _)| glyph == "\u{1f525}" && label == "fire hot lit"));

        let vi = search_emojis("rocket", &[], Locale::Vi);
        assert!(vi
            .iter()
            .any(|&(glyph, label, _)| glyph == "\u{1f680}" && label == t(Locale::Vi, EmojiRocket)));

        let recent = search_emojis("", &["\u{2615}".into()], Locale::En);
        assert_eq!(recent.first().map(|row| row.0), Some("\u{2615}"));
    }
}
