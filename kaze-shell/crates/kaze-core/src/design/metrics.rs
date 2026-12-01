use crate::{BarPosition, CornerRadii, LayoutPreset, Rect, Spring, ThemeMode};

use super::{BackgroundRole, DesignOverrides};

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct LogicalPx(pub f32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct DevicePx(pub u8);

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Alpha(pub f32);

impl Alpha {
    pub const CLEAR: Self = Self(0.0);
    pub const A04: Self = Self(0.04);
    pub const A06: Self = Self(0.06);
    pub const A08: Self = Self(0.08);
    pub const A12: Self = Self(0.12);
    pub const A16: Self = Self(0.16);
    pub const A24: Self = Self(0.24);
    pub const A40: Self = Self(0.40);
    pub const A65: Self = Self(0.65);
    pub const A88: Self = Self(0.88);
    pub const OPAQUE: Self = Self(1.0);
}

pub const MIN_TARGET: LogicalPx = LogicalPx(24.0);
pub const FOCUS_GAP: LogicalPx = LogicalPx(2.0);
pub const TRACK: LogicalPx = LogicalPx(4.0);
pub const THUMB: LogicalPx = LogicalPx(12.0);
pub const STATUS_DOT: LogicalPx = LogicalPx(4.0);
pub const SCROLL_TRACK: LogicalPx = LogicalPx(4.0);
pub const MENU_ROW_GAP: LogicalPx = LogicalPx(2.0);
pub const ACTIVE_PILL_CLEARANCE: LogicalPx = LogicalPx(13.0);
pub const POPOVER_GAP: i32 = 8;
pub const EDGE_MARGIN: i32 = 12;
pub const HAIRLINE: DevicePx = DevicePx(1);
pub const FOCUS_LINE: DevicePx = DevicePx(2);
pub const GRAPH_LINE: LogicalPx = LogicalPx(1.5);
pub const TEXT_CONTRAST: f32 = 4.5;
pub const MARK_CONTRAST: f32 = 3.0;
pub const HIGH_TEXT_CONTRAST: f32 = 7.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceTokens {
    pub scale: [LogicalPx; 12],
}

impl SpaceTokens {
    pub const DEFAULT: Self = Self {
        scale: [
            LogicalPx(0.0),
            LogicalPx(2.0),
            LogicalPx(4.0),
            LogicalPx(6.0),
            LogicalPx(8.0),
            LogicalPx(10.0),
            LogicalPx(12.0),
            LogicalPx(16.0),
            LogicalPx(20.0),
            LogicalPx(24.0),
            LogicalPx(32.0),
            LogicalPx(40.0),
        ],
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadiusTokens {
    pub none: LogicalPx,
    pub xs: LogicalPx,
    pub sm: LogicalPx,
    pub md: LogicalPx,
    pub lg: LogicalPx,
    pub xl: LogicalPx,
}

impl RadiusTokens {
    pub const DEFAULT: Self = Self {
        none: LogicalPx(0.0),
        xs: LogicalPx(4.0),
        sm: LogicalPx(8.0),
        md: LogicalPx(12.0),
        lg: LogicalPx(16.0),
        xl: LogicalPx(24.0),
    };

    pub fn pill(self, rect: Rect) -> LogicalPx {
        LogicalPx(rect.w.min(rect.h).max(0.0) * 0.5)
    }

    pub fn concentric(self, outer: LogicalPx, inset: LogicalPx) -> LogicalPx {
        LogicalPx((outer.0 - inset.0.max(0.0)).max(0.0))
    }

    pub fn fit(self, rect: Rect, radii: CornerRadii) -> CornerRadii {
        let radii = radii.map(|radius| radius.max(0.0).min(rect.w.min(rect.h).max(0.0)));
        let side = |len: f32, sum: f32| {
            if sum > 0.0 {
                len.max(0.0) / sum
            } else {
                1.0
            }
        };
        let gain = [
            side(rect.w, radii.tl + radii.tr),
            side(rect.w, radii.bl + radii.br),
            side(rect.h, radii.tl + radii.bl),
            side(rect.h, radii.tr + radii.br),
        ]
        .into_iter()
        .fold(1.0, f32::min);
        radii.map(|radius| radius * gain)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Regular,
    Compact,
    Tight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometryProfile {
    pub density: Density,
    pub panel_inset: LogicalPx,
    pub section_gap: LogicalPx,
    pub item_gap: LogicalPx,
    pub row_height: LogicalPx,
    pub control_height: LogicalPx,
    pub control_pad_x: LogicalPx,
    pub panel_radius: LogicalPx,
    pub card_radius: LogicalPx,
    pub control_radius: LogicalPx,
    pub bar_thickness: LogicalPx,
    pub bar_edge_inset: LogicalPx,
    pub bar_end_inset: LogicalPx,
    pub bar_edge: Option<BarPosition>,
    pub bar_border: DevicePx,
    pub overlay_border: DevicePx,
    pub island_margin_top: LogicalPx,
    pub island_flare: LogicalPx,
    pub permits_blur: bool,
}

impl GeometryProfile {
    const ISLAND: Self = Self {
        density: Density::Regular,
        panel_inset: LogicalPx(16.0),
        section_gap: LogicalPx(16.0),
        item_gap: LogicalPx(8.0),
        row_height: LogicalPx(40.0),
        control_height: LogicalPx(36.0),
        control_pad_x: LogicalPx(12.0),
        panel_radius: LogicalPx(24.0),
        card_radius: LogicalPx(12.0),
        control_radius: LogicalPx(8.0),
        bar_thickness: LogicalPx(36.0),
        bar_edge_inset: LogicalPx(0.0),
        bar_end_inset: LogicalPx(0.0),
        bar_edge: Some(BarPosition::Top),
        bar_border: HAIRLINE,
        overlay_border: HAIRLINE,
        island_margin_top: LogicalPx(8.0),
        island_flare: LogicalPx(12.0),
        permits_blur: true,
    };

    const ZENTUI: Self = Self {
        density: Density::Compact,
        panel_inset: LogicalPx(12.0),
        section_gap: LogicalPx(12.0),
        item_gap: LogicalPx(6.0),
        row_height: LogicalPx(36.0),
        control_height: LogicalPx(32.0),
        control_pad_x: LogicalPx(10.0),
        panel_radius: LogicalPx(16.0),
        card_radius: LogicalPx(12.0),
        control_radius: LogicalPx(8.0),
        bar_thickness: LogicalPx(42.0),
        bar_edge: Some(BarPosition::Left),
        permits_blur: false,
        ..Self::ISLAND
    };

    pub const fn for_preset(preset: LayoutPreset) -> Self {
        match preset {
            LayoutPreset::Island => Self::ISLAND,
            LayoutPreset::Zentui => Self::ZENTUI,
            LayoutPreset::Swiss => Self {
                density: Density::Tight,
                item_gap: LogicalPx(4.0),
                row_height: LogicalPx(32.0),
                control_pad_x: LogicalPx(8.0),
                panel_radius: LogicalPx(0.0),
                card_radius: LogicalPx(0.0),
                control_radius: LogicalPx(0.0),
                bar_thickness: LogicalPx(30.0),
                bar_edge: Some(BarPosition::Top),
                ..Self::ZENTUI
            },
            LayoutPreset::Ghost => Self {
                panel_radius: LogicalPx(20.0),
                bar_thickness: LogicalPx(30.0),
                bar_edge: None,
                permits_blur: false,
                ..Self::ISLAND
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeRole {
    DisplayXl,
    DisplaySm,
    TitleLg,
    TitleMd,
    BodyMd,
    LabelMd,
    LabelSm,
    Caption,
    Micro,
    MonoTabular,
    Clock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeStyle {
    pub size_px: LogicalPx,
    pub line_height: LogicalPx,
    pub weight: u16,
    pub letter_spacing: LogicalPx,
    pub tabular_nums: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeTokens;

impl TypeTokens {
    pub const fn style(self, role: TypeRole) -> TypeStyle {
        let (size, line, weight, tracking, digits) = match role {
            TypeRole::DisplayXl => (64.0, 72.0, 500, -0.5, true),
            TypeRole::DisplaySm => (30.0, 38.0, 500, -0.25, true),
            TypeRole::TitleLg => (20.0, 28.0, 600, -0.20, false),
            TypeRole::TitleMd => (15.0, 22.0, 600, -0.10, false),
            TypeRole::BodyMd => (13.5, 20.0, 400, 0.0, false),
            TypeRole::LabelMd => (13.0, 18.0, 500, 0.0, false),
            TypeRole::LabelSm => (12.0, 16.0, 500, 0.05, false),
            TypeRole::Caption => (11.5, 16.0, 400, 0.10, false),
            TypeRole::Micro => (10.5, 14.0, 600, 0.35, false),
            TypeRole::MonoTabular => (12.5, 16.0, 500, 0.0, true),
            TypeRole::Clock => (13.5, 18.0, 700, 0.0, true),
        };
        TypeStyle {
            size_px: LogicalPx(size),
            line_height: LogicalPx(line),
            weight,
            letter_spacing: LogicalPx(tracking),
            tabular_nums: digits,
        }
    }
}

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElevationLevel {
    Level0,
    Level1,
    Level2,
    Level3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElevationStyle {
    pub background: BackgroundRole,
    pub border_width: DevicePx,
    pub specular: Alpha,
    pub blur_opacity: Alpha,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElevationTokens {
    styles: [ElevationStyle; 4],
    blur_enabled: bool,
}

impl ElevationTokens {
    pub(super) fn resolve(
        mode: ThemeMode,
        geometry: GeometryProfile,
        high_contrast: bool,
        overrides: &DesignOverrides,
    ) -> Self {
        let backgrounds = [
            BackgroundRole::Bar,
            BackgroundRole::Panel,
            BackgroundRole::Popover,
            BackgroundRole::Modal,
        ];
        let specular = match mode {
            ThemeMode::Dark => [Alpha::CLEAR, Alpha::A06, Alpha::A06, Alpha::A06],
            ThemeMode::Light => [Alpha::CLEAR; 4],
        };
        let blur_enabled = geometry.permits_blur && !high_contrast;
        let blur = if blur_enabled {
            overrides.blur_opacity()
        } else {
            Alpha::OPAQUE
        };
        Self {
            blur_enabled,
            styles: std::array::from_fn(|idx| ElevationStyle {
                background: backgrounds[idx],
                border_width: if idx == 0 {
                    geometry.bar_border
                } else {
                    geometry.overlay_border
                },
                specular: specular[idx],
                blur_opacity: if idx < ElevationLevel::Level3 as usize {
                    blur
                } else {
                    Alpha::OPAQUE
                },
            }),
        }
    }

    pub const fn opacity(self, level: ElevationLevel, configured: Option<f32>) -> f32 {
        if self.blur_enabled && !matches!(level, ElevationLevel::Level3) {
            match configured {
                Some(opacity) => opacity,
                None => self.style(level).blur_opacity.0,
            }
        } else {
            1.0
        }
    }

    pub(super) fn disable_blur(&mut self) {
        self.blur_enabled = false;
        for style in &mut self.styles {
            style.blur_opacity = Alpha::OPAQUE;
        }
    }

    pub const fn style(self, level: ElevationLevel) -> ElevationStyle {
        self.styles[level as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    pub stiffness: f32,
    pub damping: f32,
    pub position_epsilon: f32,
    pub velocity_epsilon: f32,
    pub normalized_position_epsilon: f32,
    pub normalized_velocity_epsilon: f32,
    pub fade_in_ms: u16,
    pub fade_out_ms: u16,
}

impl SpringSpec {
    const fn new(stiffness: f32, damping: f32, fade_in_ms: u16, fade_out_ms: u16) -> Self {
        Self {
            stiffness,
            damping,
            position_epsilon: crate::SPRING_POS_EPSILON,
            velocity_epsilon: crate::SPRING_VEL_EPSILON,
            normalized_position_epsilon: 0.004,
            normalized_velocity_epsilon: 0.015,
            fade_in_ms,
            fade_out_ms,
        }
    }

    pub const fn spring(self, initial: f32, normalized: bool) -> Spring {
        let (pos, vel) = if normalized {
            (
                self.normalized_position_epsilon,
                self.normalized_velocity_epsilon,
            )
        } else {
            (self.position_epsilon, self.velocity_epsilon)
        };
        Spring::with_eps(initial, self.stiffness, self.damping, pos, vel)
    }

    pub fn fade(self, elapsed_ms: f32, entering: bool, reduced_motion: bool) -> f32 {
        let duration = if entering {
            self.fade_in_ms
        } else {
            self.fade_out_ms
        };
        let t = if reduced_motion {
            1.0
        } else {
            (elapsed_ms / f32::from(duration)).clamp(0.0, 1.0)
        };
        let value = t * t * (3.0 - 2.0 * t);
        if entering {
            value
        } else {
            1.0 - value
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionTokens {
    pub micro: SpringSpec,
    pub snappy: SpringSpec,
    pub fluid: SpringSpec,
    pub gentle: SpringSpec,
}

impl MotionTokens {
    pub const DEFAULT: Self = Self {
        micro: SpringSpec::new(520.0, 46.0, 80, 60),
        snappy: SpringSpec::new(360.0, 34.0, 120, 90),
        fluid: SpringSpec::new(260.0, 28.0, 160, 120),
        gentle: SpringSpec::new(220.0, 30.0, 180, 140),
    };
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconSize {
    Px12 = 12,
    Px14 = 14,
    Px16 = 16,
    Px18 = 18,
    Px20 = 20,
    Px24 = 24,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconStyle {
    pub slot: LogicalPx,
    pub ink: LogicalPx,
    pub nominal_stroke: LogicalPx,
    pub max_nudge: LogicalPx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconTokens;

impl IconTokens {
    pub fn style(self, size: IconSize) -> IconStyle {
        let slot = f32::from(size as u8);
        IconStyle {
            slot: LogicalPx(slot),
            ink: LogicalPx(slot - if size == IconSize::Px24 { 4.0 } else { 2.0 }),
            nominal_stroke: LogicalPx(if slot <= 16.0 { 1.25 } else { 1.5 }),
            max_nudge: LogicalPx(0.5),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentId {
    PrimaryButton,
    SecondaryButton,
    GhostButton,
    IconButton,
    CompactIconButton,
    PillButton,
    DangerButton,
    Toggle,
    Slider,
    TextInput,
    SearchInput,
    LabelBadge,
    StatusDot,
    Progress,
    Tooltip,
    Scrollbar,
    ListRow,
    DetailRow,
    Card,
    QuickTile,
    ContextMenu,
    Popover,
    Tab,
    SidebarItem,
    Avatar,
    Thumbnail,
    Swatch,
    Sparkline,
    Graph,
    Meter,
    Gauge,
    Visualizer,
    SectionHeader,
    KeyHint,
    EditHandle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentMetrics {
    pub height: LogicalPx,
    pub min_width: LogicalPx,
    pub pad_x: LogicalPx,
    pub pad_y: LogicalPx,
    pub icon_size: LogicalPx,
    pub icon_gap: LogicalPx,
    pub radius: LogicalPx,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentTokens {
    geometry: GeometryProfile,
    pub primary_min_width: LogicalPx,
}

impl ComponentTokens {
    pub(super) fn resolve(geometry: GeometryProfile, overrides: &DesignOverrides) -> Self {
        Self {
            geometry,
            primary_min_width: LogicalPx(f32::from(overrides.primary_width())),
        }
    }

    pub fn metrics(self, component: ComponentId) -> ComponentMetrics {
        let GeometryProfile {
            row_height: LogicalPx(row),
            control_height: LogicalPx(control),
            control_pad_x: LogicalPx(pad),
            item_gap: LogicalPx(gap),
            panel_radius: LogicalPx(panel),
            card_radius: LogicalPx(card),
            control_radius: LogicalPx(button),
            ..
        } = self.geometry;
        let (height, width, x, y, icon, icon_gap, radius) = match component {
            ComponentId::PrimaryButton => (
                control,
                self.primary_min_width.0,
                pad,
                4.0,
                16.0,
                gap,
                button,
            ),
            ComponentId::SecondaryButton => (control, 64.0, pad, 4.0, 16.0, gap, button),
            ComponentId::GhostButton => (control, 40.0, pad, 4.0, 16.0, gap, button),
            ComponentId::IconButton => (32.0, 32.0, 4.0, 4.0, 16.0, 0.0, button),
            ComponentId::CompactIconButton => (24.0, 24.0, 4.0, 4.0, 14.0, 0.0, button.min(4.0)),
            ComponentId::PillButton => (32.0, 40.0, 10.0, 4.0, 16.0, 6.0, button.min(16.0)),
            ComponentId::DangerButton => (control, 80.0, pad, 4.0, 16.0, gap, button),
            ComponentId::Toggle => (24.0, 40.0, 2.0, 2.0, 0.0, gap, 10.0),
            ComponentId::Slider => (24.0, 96.0, 6.0, 2.0, 16.0, gap, TRACK.0 * 0.5),
            ComponentId::TextInput => (control, 120.0, pad.max(12.0), 4.0, 16.0, gap, button),
            ComponentId::SearchInput => (40.0, 160.0, pad.max(12.0), 4.0, 16.0, gap, button),
            ComponentId::LabelBadge => (20.0, 20.0, 6.0, 2.0, 12.0, 4.0, button.min(10.0)),
            ComponentId::StatusDot => (
                STATUS_DOT.0,
                STATUS_DOT.0,
                0.0,
                0.0,
                0.0,
                0.0,
                STATUS_DOT.0 * 0.5,
            ),
            ComponentId::Progress => (TRACK.0, 48.0, 0.0, 0.0, 0.0, 0.0, TRACK.0 * 0.5),
            ComponentId::Tooltip => (24.0, 24.0, 8.0, 4.0, 12.0, 4.0, panel.min(8.0)),
            ComponentId::Scrollbar => (24.0, 24.0, 0.0, 0.0, 0.0, 0.0, SCROLL_TRACK.0 * 0.5),
            ComponentId::ListRow => (row, 96.0, pad, 4.0, 18.0, gap, button),
            ComponentId::DetailRow => (row.max(44.0), 96.0, pad, 4.0, 18.0, gap, button),
            ComponentId::Card => (40.0, 80.0, gap, gap, 20.0, gap, card),
            ComponentId::QuickTile => (56.0, 88.0, gap, gap, 20.0, gap, card),
            ComponentId::ContextMenu | ComponentId::Popover => {
                (40.0, 144.0, 6.0, 6.0, 16.0, MENU_ROW_GAP.0, card.min(14.0))
            }
            ComponentId::Tab => (32.0, 40.0, pad, 4.0, 16.0, gap, button),
            ComponentId::SidebarItem => (row, 44.0, pad, 4.0, 16.0, gap, button),
            ComponentId::Avatar => (40.0, 40.0, 0.0, 0.0, 20.0, 0.0, 20.0),
            ComponentId::Thumbnail => (32.0, 48.0, 0.0, 0.0, 20.0, 0.0, card),
            ComponentId::Swatch => (24.0, 24.0, 2.0, 2.0, 12.0, 4.0, card.min(4.0)),
            ComponentId::Sparkline | ComponentId::Visualizer => {
                (24.0, 48.0, 4.0, 4.0, 0.0, 0.0, card.min(8.0))
            }
            ComponentId::Graph => (96.0, 120.0, 4.0, 4.0, 0.0, 0.0, card.min(8.0)),
            ComponentId::Meter => (20.0, 40.0, 4.0, 4.0, 0.0, 0.0, 10.0),
            ComponentId::Gauge => (48.0, 48.0, 4.0, 4.0, 0.0, 0.0, 24.0),
            ComponentId::SectionHeader => (24.0, 0.0, 0.0, 4.0, 16.0, gap, 0.0),
            ComponentId::KeyHint => (18.0, 20.0, 6.0, 2.0, 0.0, 0.0, button.min(4.0)),
            ComponentId::EditHandle => (8.0, 8.0, 0.0, 0.0, 0.0, 0.0, button.min(4.0)),
        };
        ComponentMetrics {
            height: LogicalPx(height),
            min_width: LogicalPx(width),
            pad_x: LogicalPx(x),
            pad_y: LogicalPx(y),
            icon_size: LogicalPx(icon),
            icon_gap: LogicalPx(icon_gap),
            radius: LogicalPx(radius),
        }
    }
}
