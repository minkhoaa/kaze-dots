mod colors;
mod metrics;
mod overrides;

pub use colors::{
    contrast_ratio, AccentPart, AccentRole, BackgroundRole, BorderRole, CaptureRole, ColorRole,
    ColorTokens, DataRole, ForegroundRole, TextColorRole, ThemeSeed,
};
pub use metrics::*;
pub use overrides::DesignOverrides;

use crate::{Color, LayoutPreset, ThemeMode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlState {
    pub hovered: bool,
    pub pressed: bool,
    pub selected: bool,
    pub keyboard_focus: bool,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlPhase {
    #[default]
    Rest,
    Hover,
    Pressed,
}

impl ControlState {
    pub const fn phase(self) -> ControlPhase {
        if self.disabled {
            ControlPhase::Rest
        } else if self.pressed {
            ControlPhase::Pressed
        } else if self.hovered {
            ControlPhase::Hover
        } else {
            ControlPhase::Rest
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesignTokens {
    pub mode: ThemeMode,
    pub high_contrast: bool,
    pub colors: ColorTokens,
    pub space: SpaceTokens,
    pub typography: TypeTokens,
    pub radius: RadiusTokens,
    pub elevation: ElevationTokens,
    pub motion: MotionTokens,
    pub icons: IconTokens,
    pub geometry: GeometryProfile,
    pub components: ComponentTokens,
}

impl Default for DesignTokens {
    fn default() -> Self {
        Self::resolve(
            ThemeMode::default(),
            LayoutPreset::default(),
            ThemeSeed::Default,
            false,
            &DesignOverrides::default(),
        )
    }
}

impl DesignTokens {
    pub fn resolve(
        mode: ThemeMode,
        preset: LayoutPreset,
        seed: ThemeSeed,
        high_contrast: bool,
        overrides: &DesignOverrides,
    ) -> Self {
        let geometry = GeometryProfile::for_preset(preset);
        let elevation = ElevationTokens::resolve(mode, geometry, high_contrast, overrides);
        Self {
            mode,
            high_contrast,
            colors: ColorTokens::resolve(seed, overrides),
            space: SpaceTokens::DEFAULT,
            typography: TypeTokens,
            radius: RadiusTokens::DEFAULT,
            elevation,
            motion: MotionTokens::DEFAULT,
            icons: IconTokens,
            geometry,
            components: ComponentTokens::resolve(geometry, overrides),
        }
    }

    pub fn without_compositor_blur(mut self) -> Self {
        self.elevation.disable_blur();
        self
    }

    pub fn color(&self, role: ColorRole) -> Color {
        self.colors.for_mode(self.mode).color(role)
    }

    pub fn foreground_for(&self, role: ColorRole, bg: Color, threshold: f32) -> Color {
        self.colors
            .for_mode(self.mode)
            .foreground_for(role, bg, threshold)
    }

    pub fn tonal_background(
        &self,
        role: BackgroundRole,
        state: ControlState,
        tint: AccentRole,
    ) -> Color {
        self.colors
            .for_mode(self.mode)
            .tonal_background(role, state, tint)
    }

    pub fn solid_background(&self, role: AccentRole, state: ControlState) -> Color {
        self.colors
            .for_mode(self.mode)
            .solid_background(role, state)
    }

    pub fn foreground_meets_contrast(&self, ink: Color, bg: Color, threshold: f32) -> bool {
        colors::minimum_contrast(ink, bg) >= threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SettingEdit;
    use crate::Config;

    const SURFACES: [BackgroundRole; 9] = [
        BackgroundRole::Base,
        BackgroundRole::Bar,
        BackgroundRole::Panel,
        BackgroundRole::Card,
        BackgroundRole::Popover,
        BackgroundRole::Modal,
        BackgroundRole::Top,
        BackgroundRole::Inset,
        BackgroundRole::Track,
    ];

    fn tokens(mode: ThemeMode) -> DesignTokens {
        DesignTokens::resolve(
            mode,
            LayoutPreset::Island,
            ThemeSeed::Default,
            false,
            &DesignOverrides::default(),
        )
    }

    #[test]
    fn default_chips_match_the_approved_palette_in_both_modes() {
        let dark = [
            "#080a0d", "#0c0f12", "#0d1013", "#171a1d", "#1c1e22", "#15171b", "#1c1e22", "#06080b",
            "#06080b",
        ];
        let light = [
            "#e6eaef", "#edf0f5", "#edf0f5", "#f8fafd", "#fcfdff", "#f6f9fc", "#fcfdff", "#e1e5ea",
            "#e1e5ea",
        ];
        for (mode, hex) in [(ThemeMode::Dark, dark), (ThemeMode::Light, light)] {
            let tokens = tokens(mode);
            assert_eq!(
                SURFACES.map(|role| tokens.color(ColorRole::Background(role)).to_hex_rgb()),
                hex
            );
        }
        assert_eq!(
            tokens(ThemeMode::Dark)
                .color(ColorRole::Accent(AccentRole::Danger, AccentPart::Fill))
                .to_hex_rgb(),
            "#e26b5c"
        );
        assert_eq!(
            tokens(ThemeMode::Light)
                .color(ColorRole::Accent(AccentRole::Warning, AccentPart::Fill))
                .to_hex_rgb(),
            "#f2be61"
        );
    }

    #[test]
    fn elevation_uses_glass_only_on_blurred_shell_layers() {
        let levels = [
            (ElevationLevel::Level0, BackgroundRole::Bar),
            (ElevationLevel::Level1, BackgroundRole::Panel),
            (ElevationLevel::Level2, BackgroundRole::Popover),
        ];
        let defaults = DesignOverrides::default();
        for (preset, high_contrast, opacity) in [
            (LayoutPreset::Island, false, 0.90),
            (LayoutPreset::Island, true, 1.0),
            (LayoutPreset::Zentui, false, 1.0),
            (LayoutPreset::Swiss, false, 1.0),
        ] {
            let tokens = DesignTokens::resolve(
                ThemeMode::Dark,
                preset,
                ThemeSeed::Default,
                high_contrast,
                &defaults,
            );
            for (level, role) in levels {
                assert_eq!(tokens.elevation.style(level).background, role);
                assert_eq!(tokens.elevation.opacity(level, None), opacity);
                assert_eq!(
                    tokens
                        .clone()
                        .without_compositor_blur()
                        .elevation
                        .opacity(level, Some(0.90)),
                    1.0
                );
            }
            assert_eq!(tokens.elevation.opacity(ElevationLevel::Level3, None), 1.0);
        }
    }

    #[test]
    fn contrast_of_tonal_and_solid_controls_survives_state_composition() {
        let phases = [
            ControlState::default(),
            ControlState {
                hovered: true,
                ..ControlState::default()
            },
            ControlState {
                hovered: true,
                pressed: true,
                ..ControlState::default()
            },
        ];
        let seeds = [
            ThemeSeed::Default,
            ThemeSeed::Wallpaper(Color::rgba(255, 6, 128, 255)),
            ThemeSeed::Static(Color::rgba(0, 255, 4, 255)),
        ];
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for seed in seeds {
                let tokens = DesignTokens::resolve(
                    mode,
                    LayoutPreset::Island,
                    seed,
                    false,
                    &DesignOverrides::default(),
                );
                for tint in AccentRole::ALL {
                    for state in phases {
                        let solid = tokens.solid_background(tint, state);
                        let ink = tokens.color(ColorRole::Accent(tint, AccentPart::OnFill));
                        assert!(contrast_ratio(ink, solid) >= TEXT_CONTRAST);
                        for role in SURFACES {
                            for selected in [true, false] {
                                let bg = tokens.tonal_background(
                                    role,
                                    ControlState { selected, ..state },
                                    tint,
                                );
                                for role in [
                                    ColorRole::Foreground(ForegroundRole::Primary),
                                    ColorRole::Foreground(ForegroundRole::Muted),
                                    ColorRole::Accent(tint, AccentPart::Ink),
                                ] {
                                    let ink = tokens.foreground_for(role, bg, TEXT_CONTRAST);
                                    assert!(contrast_ratio(ink, bg) >= TEXT_CONTRAST);
                                }
                                let edge = tokens.foreground_for(
                                    ColorRole::Border(BorderRole::ControlEmphasis),
                                    bg,
                                    MARK_CONTRAST,
                                );
                                assert!(contrast_ratio(edge, bg) >= MARK_CONTRAST);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn design_overrides_validate_through_config_and_settings_preview() {
        let config = Config::parse_toml(
            r#"
[design.accent]
max_chroma = 0.085

[design.interactive]
selection_tint = "alpha_04"

[design.elevation]
blur_opacity = 0.94

[design.components.button.primary]
min_width = 72
"#,
        )
        .expect("design configuration");
        let preview = SettingEdit {
            key: ["design", "components", "button", "primary", "min_width"]
                .map(String::from)
                .into(),
            value: Some(toml::Value::Integer(84)),
        };
        let config = preview.preview(&config).expect("preview design widths");
        let tokens = DesignTokens::resolve(
            ThemeMode::Dark,
            LayoutPreset::Island,
            ThemeSeed::Default,
            false,
            &config.design,
        );
        assert_eq!(tokens.components.primary_min_width, LogicalPx(84.0));
        assert_eq!(
            tokens.elevation.style(ElevationLevel::Level2).blur_opacity,
            Alpha(0.94)
        );
        assert_eq!(
            tokens
                .color(ColorRole::Accent(AccentRole::Accent, AccentPart::Tint))
                .a,
            (255.0 * Alpha::A04.0).round() as u8
        );
        for invalid in [
            "[design.accent]\nmax_chroma = 0.2",
            "[design.elevation]\nblur_opacity = nan",
            "[design.interactive]\nselection_tint = 'alpha_16'",
            "[design.components.button.primary]\nmin_width = 23",
        ] {
            assert!(Config::parse_toml(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn profile_chrome_radii_and_dimensions_are_independent_of_motion_and_color() {
        let profiles = LayoutPreset::ALL.map(GeometryProfile::for_preset);
        assert_eq!(
            profiles.map(|p| p.panel_radius),
            [
                LogicalPx(16.0),
                LogicalPx(24.0),
                LogicalPx(0.0),
                LogicalPx(20.0)
            ]
        );
        assert_eq!(
            profiles.map(|p| p.control_radius),
            [
                LogicalPx(8.0),
                LogicalPx(8.0),
                LogicalPx(0.0),
                LogicalPx(8.0)
            ]
        );
        assert_eq!(
            profiles.map(|p| p.bar_thickness),
            [
                LogicalPx(42.0),
                LogicalPx(36.0),
                LogicalPx(30.0),
                LogicalPx(30.0)
            ]
        );
        let motion = MotionTokens::DEFAULT.fluid;
        let mut spring = motion.spring(0.0, true);
        spring.target = 1.0;
        for _ in 0..120 {
            if !spring.step(0.016) {
                break;
            }
        }
        assert!(spring.is_settled());
        assert_eq!(motion.fade(0.0, true, true), 1.0);
        assert_eq!(motion.fade(0.0, false, true), 0.0);
    }
}
