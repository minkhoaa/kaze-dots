use std::path::PathBuf;

pub const BUILTIN_PROVIDERS: [&str; 6] = [
    "calculator",
    "emoji",
    "panels",
    "session",
    "wallpaper",
    "windows",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LauncherResult {
    pub id: String,
    pub provider_id: String,
    pub title: String,
    pub origin: String,
    pub origin_glyph: String,
    pub subtitle: String,
    pub glyph_name: String,
    pub icon_name: String,
    pub icon_path: PathBuf,
    pub app_icon: bool,
    pub badge: String,
    pub desktop_entry_path: PathBuf,
    pub desktop_action_id: String,
    pub category: String,
    pub presentation: String,
    pub query: Option<String>,
    pub score: f64,
    pub recently_used_index: usize,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherCategory {
    pub label: String,
    pub glyph_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activation {
    Copy(String),
    Select(String),
    FocusWindow(String),
    OpenPanel(String),
    SetWallpaper(PathBuf),
    Session(crate::session_provider::SessionAction),
    LaunchDesktop {
        path: PathBuf,
        action: String,
    },
    RunCommand(String),
    SetQuery(String),
    Plugin {
        provider: String,
        result: String,
        query: Option<String>,
    },
}

pub trait LauncherProvider {
    fn id(&self) -> &str;
    fn default_prefix(&self) -> &str;
    fn query(&self, text: &str) -> Vec<LauncherResult>;
    fn activate(&self, result: &LauncherResult) -> Option<Activation>;

    fn track_usage(&self) -> bool {
        false
    }
    fn supports_grid(&self) -> bool {
        false
    }
    fn supports_auto_paste(&self) -> bool {
        false
    }
    fn include_in_global_search(&self) -> bool {
        self.default_prefix().is_empty()
    }

    fn query_prefixed(&self, text: &str) -> Vec<LauncherResult> {
        self.query(text)
    }
}

pub(crate) fn rank(results: &mut Vec<LauncherResult>, limit: usize) {
    results.sort_by(|a, b| b.score.total_cmp(&a.score));
    results.truncate(limit);
}
