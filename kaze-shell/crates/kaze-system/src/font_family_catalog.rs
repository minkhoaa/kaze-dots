use std::collections::BTreeSet;
use std::process::Command;
use std::sync::OnceLock;

pub fn parse_font_family_list(output: &str) -> Vec<String> {
    let mut families = BTreeSet::new();
    let mut token = String::new();
    let mut chars = output.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                if let Some(escaped) = chars.next() {
                    token.push(escaped);
                } else {
                    token.push(ch);
                }
            }
            ',' | '\n' => {
                let family = token.trim();
                if !family.is_empty() {
                    families.insert(family.to_owned());
                }
                token.clear();
            }
            _ => token.push(ch),
        }
    }
    let family = token.trim();
    if !family.is_empty() {
        families.insert(family.to_owned());
    }
    let mut families: Vec<_> = families.into_iter().collect();
    families.sort_by_key(|family| family.to_lowercase());
    families
}

pub fn discover_font_families() -> &'static [String] {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        Command::new("fc-list")
            .args([":", "family"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| parse_font_family_list(&String::from_utf8_lossy(&output.stdout)))
            .unwrap_or_default()
    })
}

pub fn build_font_family_select_options(default_label: &str) -> Vec<(String, String)> {
    std::iter::once((String::new(), default_label.to_owned()))
        .chain(
            discover_font_families()
                .iter()
                .map(|family| (family.clone(), family.clone())),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_font_family_list;

    #[test]
    fn parses_and_sorts_plain_families() {
        assert_eq!(
            parse_font_family_list("JetBrainsMono Nerd Font\n"),
            ["JetBrainsMono Nerd Font"]
        );
    }

    #[test]
    fn unescapes_punctuation_and_sorts() {
        assert_eq!(
            parse_font_family_list("FUNK\\-JIVE\n7\\-Segment\n"),
            ["7-Segment", "FUNK-JIVE"]
        );
        assert_eq!(
            parse_font_family_list("Foo\\, Bar,Baz\n"),
            ["Baz", "Foo, Bar"]
        );
    }

    #[test]
    fn deduplicates_and_trims() {
        assert_eq!(
            parse_font_family_list(" Foo,foo,Foo\n,  Bar  "),
            ["Bar", "Foo", "foo"]
        );
    }
}
