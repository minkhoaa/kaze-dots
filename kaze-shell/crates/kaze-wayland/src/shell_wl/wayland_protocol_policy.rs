#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompositorKind {
    Niri,
    Hyprland,
    Kde,
    Umbriel,
    Labwc,
    Mango,
    Sway,
    Dwl,
    Wayfire,
    Gnome,
    #[default]
    Unknown,
}

pub const fn should_bind_ext_foreign_toplevel_list(compositor: CompositorKind) -> bool {
    matches!(
        compositor,
        CompositorKind::Niri
            | CompositorKind::Hyprland
            | CompositorKind::Kde
            | CompositorKind::Umbriel
            | CompositorKind::Labwc
            | CompositorKind::Mango
            | CompositorKind::Sway
            | CompositorKind::Unknown
    )
}
