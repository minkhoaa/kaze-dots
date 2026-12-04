use std::sync::OnceLock;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompositorKind {
    #[default]
    Unknown,
    Umbriel,
    Labwc,
    Niri,
    Hyprland,
    Sway,
    Mango,
    Dwl,
    Kde,
}

impl CompositorKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Umbriel => "Umbriel",
            Self::Labwc => "Labwc",
            Self::Niri => "Niri",
            Self::Hyprland => "Hyprland",
            Self::Sway => "Sway",
            Self::Mango => "Mango",
            Self::Dwl => "dwl",
            Self::Kde => "KDE",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Umbriel => "umbriel",
            Self::Labwc => "labwc",
            Self::Niri => "niri",
            Self::Hyprland => "hyprland",
            Self::Sway => "sway",
            Self::Mango => "mango",
            Self::Dwl => "dwl",
            Self::Kde => "kde",
        }
    }
}

const DESKTOP_ENV: [&str; 3] = [
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "DESKTOP_SESSION",
];

pub fn detect_from(mut env: impl FnMut(&str) -> Option<String>) -> CompositorKind {
    use CompositorKind::*;
    for (var, kind) in [
        ("UMBRIEL_SOCKET", Umbriel),
        ("LABWC_PID", Labwc),
        ("NIRI_SOCKET", Niri),
        ("HYPRLAND_INSTANCE_SIGNATURE", Hyprland),
        ("SWAYSOCK", Sway),
        ("MANGO_INSTANCE_SIGNATURE", Mango),
    ] {
        if env(var).is_some_and(|v| !v.is_empty()) {
            return kind;
        }
    }
    let hint = DESKTOP_ENV
        .into_iter()
        .filter_map(env)
        .collect::<Vec<_>>()
        .join(":")
        .to_ascii_lowercase();
    for (token, kind) in [
        ("umbriel", Umbriel),
        ("niri", Niri),
        ("hypr", Hyprland),
        ("sway", Sway),
        ("mango", Mango),
        ("dwl", Dwl),
        ("labwc", Labwc),
        ("kde", Kde),
        ("plasma", Kde),
    ] {
        if hint.contains(token) {
            return kind;
        }
    }
    Unknown
}

pub fn detect() -> CompositorKind {
    static KIND: OnceLock<CompositorKind> = OnceLock::new();
    *KIND.get_or_init(|| detect_from(|key| std::env::var(key).ok()))
}

pub fn env_hint() -> &'static str {
    static HINT: OnceLock<String> = OnceLock::new();
    HINT.get_or_init(|| {
        DESKTOP_ENV
            .into_iter()
            .filter_map(|var| std::env::var(var).ok())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(":")
    })
}
