use crate::{
    fuzzy_match::{score, NO_MATCH_SCORE},
    launcher_provider::{rank, Activation, LauncherCategory, LauncherProvider, LauncherResult},
};
use kaze_system::desktop_entry::{DesktopAction, DesktopEntry, DesktopEntryOrigin};
use std::collections::HashSet;

#[derive(Default)]
pub struct AppProvider {
    pub entries: Vec<DesktopEntry>,
    pub pinned: HashSet<String>,
    pub hidden: HashSet<String>,
    pub show_app_actions: bool,
}

const CATEGORIES: &[(&str, &str, &[&str])] = &[
    ("Internet", "world", &["Network"]),
    (
        "Multimedia",
        "player-play",
        &["AudioVideo", "Audio", "Video"],
    ),
    ("Development", "code", &["Development"]),
    ("Games", "device-gamepad-2", &["Game"]),
    ("Graphics", "photo", &["Graphics"]),
    ("Office", "briefcase", &["Office"]),
    ("Education", "school", &["Education", "Science"]),
    ("System", "settings", &["System"]),
    ("Utilities", "tool", &["Utility", "Settings"]),
];

fn category(entry: &DesktopEntry) -> Option<usize> {
    entry.categories.iter().find_map(|category| {
        CATEGORIES
            .iter()
            .position(|(_, _, tokens)| tokens.contains(&category.as_str()))
    })
}

pub fn score_entry(pattern: &str, entry: &DesktopEntry) -> f64 {
    if pattern.is_empty() {
        return 0.0;
    }
    let name = score(pattern, &entry.name_lower) * 5.0;
    if name.is_finite() {
        return name
            + 3000.0
            + if entry.name_lower.starts_with(pattern) {
                500.0
            } else {
                0.0
            };
    }
    let local = entry
        .localized_names_lower
        .iter()
        .map(|name| score(pattern, name) * 5.0)
        .fold(NO_MATCH_SCORE, f64::max);
    if local.is_finite() {
        return local + 1500.0;
    }
    let list = |list: &str, weight: f64| {
        list.split(';')
            .filter(|s| !s.is_empty())
            .map(|word| score(pattern, word) * weight)
            .fold(NO_MATCH_SCORE, f64::max)
    };
    [
        score(pattern, &entry.generic_name_lower) * 2.0,
        list(&entry.keywords_lower, 0.8),
        list(&entry.categories_lower, 0.3),
        score(pattern, &entry.id_lower) * 1.5,
        score(pattern, &entry.exec_lower),
    ]
    .into_iter()
    .fold(NO_MATCH_SCORE, f64::max)
}

fn score_action(pattern: &str, action: &DesktopAction) -> f64 {
    let name = score(pattern, &action.name_lower) * 5.0;
    (name
        + if action.name_lower.starts_with(pattern) {
            500.0
        } else {
            0.0
        })
    .max(score(pattern, &action.exec_lower))
}

impl AppProvider {
    pub fn categories(&self) -> Vec<LauncherCategory> {
        let populated: HashSet<_> = self.entries.iter().filter_map(category).collect();
        CATEGORIES
            .iter()
            .enumerate()
            .filter(|(i, _)| populated.contains(i))
            .map(|(_, (label, glyph, _))| LauncherCategory {
                label: (*label).into(),
                glyph_name: (*glyph).into(),
            })
            .collect()
    }

    fn result(
        &self,
        entry: &DesktopEntry,
        action: Option<&DesktopAction>,
        score: f64,
    ) -> LauncherResult {
        let action_id = action.map_or("", |a| &a.id);
        let icon = entry.icon.as_str();
        let path = entry.path.to_string_lossy();
        LauncherResult {
            id: if action_id.is_empty() {
                path.into_owned()
            } else {
                format!("desktop-action:{}:{path}:{action_id}", path.len())
            },
            provider_id: self.id().into(),
            title: action.map_or_else(|| entry.name.clone(), |a| a.name.clone()),
            subtitle: if action.is_some() {
                entry.name.clone()
            } else if !entry.generic_name.is_empty() {
                entry.generic_name.clone()
            } else {
                entry.comment.clone()
            },
            origin: match entry.origin {
                DesktopEntryOrigin::Unknown => "",
                DesktopEntryOrigin::User => "User",
                DesktopEntryOrigin::System => "System",
                DesktopEntryOrigin::Flatpak => "Flatpak",
                DesktopEntryOrigin::Snap => "Snap",
                DesktopEntryOrigin::Nix => "Nix",
                DesktopEntryOrigin::AppImage => "AppImage",
            }
            .into(),
            origin_glyph: match entry.origin {
                DesktopEntryOrigin::Flatpak | DesktopEntryOrigin::Snap => "package",
                DesktopEntryOrigin::AppImage => "settings-automation",
                _ => "",
            }
            .into(),
            category: category(entry).map_or(String::new(), |i| CATEGORIES[i].0.into()),
            glyph_name: "app-window".into(),
            desktop_entry_path: entry.path.clone(),
            desktop_action_id: action_id.into(),
            icon_name: if icon.is_empty() {
                "application-x-executable"
            } else {
                icon
            }
            .into(),
            app_icon: true,
            pinned: action.is_none() && self.pinned.contains(&entry.id),
            score,
            ..Default::default()
        }
    }
}

impl LauncherProvider for AppProvider {
    fn id(&self) -> &str {
        "Applications"
    }
    fn default_prefix(&self) -> &str {
        ""
    }
    fn track_usage(&self) -> bool {
        true
    }
    fn supports_grid(&self) -> bool {
        true
    }
    fn query(&self, text: &str) -> Vec<LauncherResult> {
        let pattern = text.to_ascii_lowercase();
        let mut results = Vec::new();
        for entry in self
            .entries
            .iter()
            .filter(|e| !e.no_display && !self.hidden.contains(&e.id))
        {
            let s = score_entry(&pattern, entry);
            if s.is_finite() {
                results.push(self.result(entry, None, s));
            }
            if self.show_app_actions && !pattern.is_empty() {
                for action in &entry.actions {
                    let s = score_action(&pattern, action);
                    if s.is_finite() {
                        results.push(self.result(entry, Some(action), s));
                    }
                }
            }
        }
        if pattern.is_empty() {
            results.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(a.title.cmp(&b.title)));
        } else {
            rank(&mut results, 50);
        }
        results
    }
    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.path == result.desktop_entry_path)?;
        (result.provider_id == self.id()
            && (result.desktop_action_id.is_empty()
                || entry
                    .actions
                    .iter()
                    .any(|a| a.id == result.desktop_action_id)))
        .then(|| Activation::LaunchDesktop {
            path: entry.path.clone(),
            action: result.desktop_action_id.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage_tracker::UsageTracker;
    use std::path::PathBuf;

    fn entry(id: &str, name: &str, keywords: &str, exec: &str) -> DesktopEntry {
        DesktopEntry {
            id: id.into(),
            id_lower: id.to_ascii_lowercase(),
            name: name.into(),
            name_lower: name.to_ascii_lowercase(),
            keywords_lower: keywords.to_ascii_lowercase(),
            exec: exec.into(),
            exec_lower: exec.to_ascii_lowercase(),
            path: PathBuf::from(format!("/usr/share/applications/{id}")),
            actions: vec![DesktopAction {
                id: "new-window".into(),
                name: "New Window".into(),
                name_lower: "new window".into(),
                exec: format!("{exec} --new-window"),
                exec_lower: format!("{exec} --new-window"),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn filters_keywords_hidden_actions_and_ranks_with_frecency() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut tracker = UsageTracker::load(dir.path());
        let mut provider = AppProvider {
            entries: vec![
                entry("alpha.desktop", "Alpha", "browser;web", "alpha-bin"),
                entry("beta.desktop", "Beta", "web;mail", "beta-bin"),
                entry("hidden.desktop", "Hidden", "web", "hidden-bin"),
            ],
            hidden: HashSet::from(["hidden.desktop".to_owned()]),
            show_app_actions: true,
            ..Default::default()
        };
        let mut results = provider.query("web");
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|r| r.title != "Hidden"));

        tracker.record("Applications", &results[1].id)?;
        tracker.record("Applications", &results[1].id)?;
        tracker.annotate(&mut results, true, true);
        rank(&mut results, 50);
        assert_eq!(results[0].title, "Beta");

        provider.show_app_actions = true;
        let action_hits = provider.query("new window");
        assert!(action_hits
            .iter()
            .any(|r| r.desktop_action_id == "new-window"));
        Ok(())
    }
}
