use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

pub const API_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionPoint {
    BarWidget,
    DesktopWidget,
    Panel,
    CcShortcut,
    LauncherProvider,
    BackgroundService,
}

impl ExtensionPoint {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BarWidget => "bar_widget",
            Self::DesktopWidget => "desktop_widget",
            Self::Panel => "panel",
            Self::CcShortcut => "cc_shortcut",
            Self::LauncherProvider => "launcher_provider",
            Self::BackgroundService => "background_service",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Ipc,
    Http,
    Exec,
    FsState,
}

impl Permission {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ipc" => Some(Self::Ipc),
            "http" => Some(Self::Http),
            "exec" => Some(Self::Exec),
            "fs_state" => Some(Self::FsState),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub id: String,
    pub version: String,
    pub api_version: u32,
    pub entry: PathBuf,
    pub extension_points: BTreeSet<ExtensionPoint>,
    #[serde(default)]
    pub permissions: BTreeSet<Permission>,
    #[serde(default)]
    pub prefix: Option<String>,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, b'-' | b'_'))
}

impl PluginManifest {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id) {
            return Err("plugin id must contain lowercase ASCII letters, digits, - or _".into());
        }
        if self.api_version != API_VERSION || self.version.is_empty() || self.version.len() > 48 {
            return Err(format!(
                "{}: expected a version and api_version = {API_VERSION}",
                self.id
            ));
        }
        if self.entry.extension().and_then(|value| value.to_str()) != Some("luau")
            || self.entry.components().count() != 1
        {
            return Err("plugin entry must be a single .luau file in the plugin directory".into());
        }
        if self.extension_points.is_empty() {
            return Err("plugin must declare an extension point".into());
        }
        if self
            .extension_points
            .contains(&ExtensionPoint::LauncherProvider)
            && !self
                .prefix
                .as_deref()
                .and_then(|prefix| prefix.strip_prefix('/'))
                .is_some_and(|prefix| {
                    valid_id(prefix) && !matches!(prefix, "emoji" | "pan" | "wall" | "calc")
                })
        {
            return Err(
                "launcher_provider requires a unique /prefix (not a built-in prefix)".into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginCard {
    pub text: String,
    pub icon: String,
    pub color: String,
    pub tooltip: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PluginStatus {
    Disabled,
    Loading,
    Running,
    Faulted { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<String>,
    #[serde(flatten)]
    pub status: PluginStatus,
    pub extension_points: BTreeSet<ExtensionPoint>,
    pub permissions: BTreeSet<Permission>,
    pub granted: BTreeSet<Permission>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginUi {
    pub bar: Option<PluginCard>,
    pub desktop: Option<PluginCard>,
    pub panel: Option<PluginCard>,
    pub shortcut: Option<PluginCard>,
    pub prefix: Option<String>,
}
