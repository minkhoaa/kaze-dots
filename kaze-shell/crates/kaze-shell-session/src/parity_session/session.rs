use kaze_config::config_types::{
    default_session_panel_actions, key_chord_matches, KeyChord, KeyMod, SessionActionButtonVariant,
};
use kaze_config::Config;
use kaze_render::core::styles::{ColorF, Radii, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_ui::kit_controls::{ButtonVariant, ControlCanvas, ControlState, ControlTheme, Ring};
use kaze_ui::kit_layout::{PopupChrome, Style};
use kaze_ui::{ColorRole, Palette, Rect, Size};

use super::{
    centered, control_theme_from_config, is_m3_expressive, label, m3_shadow_opacity, popup_frame,
    rect, runtime_style_from_theme, safe_radius_scale, scaled_radius, shadow, surface_with_theme,
    Surface,
};

#[derive(Clone, Debug, PartialEq)]
pub struct SessionEntry {
    pub action: String,
    pub command: Option<String>,
    pub label: String,
    pub glyph: String,
    pub shortcut: Option<KeyChord>,
    pub variant: ButtonVariant,
    pub countdown_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Countdown {
    pub entry: usize,
    pub remaining_seconds: f64,
    pub duration_seconds: f64,
}

#[derive(Clone, Debug)]
pub struct SessionParity {
    pub entries: Vec<SessionEntry>,
    pub grid_columns: usize,
    pub show_shortcuts: bool,
    pub hovered: Option<usize>,
    pub selected: Option<usize>,
    pub confirming: Option<Countdown>,
    pub shadow: Option<ShadowStyle>,
    pub theme: ControlTheme,
}

impl Default for SessionParity {
    fn default() -> Self {
        let mut config = Config::default();
        config.shell.session.grid = true;
        config.shell.session.grid_columns = 5;
        config.shell.session.actions = default_session_panel_actions();
        Self::from_config(&config)
    }
}

impl SessionParity {
    pub fn shortcut_index(
        &self,
        key: &str,
        modifiers: &kaze_ui::input::Modifiers,
    ) -> Option<usize> {
        let mask = (u32::from(modifiers.shift) * KeyMod::SHIFT)
            | (u32::from(modifiers.control) * KeyMod::CTRL)
            | (u32::from(modifiers.alt) * KeyMod::ALT)
            | (u32::from(modifiers.super_key) * KeyMod::SUPER);
        let key = key
            .strip_prefix("KP_")
            .filter(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
            .unwrap_or(key);
        self.entries.iter().position(|entry| {
            entry.shortcut.as_ref().is_some_and(|chord| {
                key_chord_matches(chord, key, mask)
                    || (mask == chord.modifiers && chord.key.eq_ignore_ascii_case(key))
            })
        })
    }

    pub fn from_config(config: &Config) -> Self {
        let session = &config.shell.session;
        let entries: Vec<_> = session
            .actions
            .iter()
            .filter_map(|row| {
                if !row.enabled {
                    return None;
                }
                let (label, glyph) = match row.action.as_str() {
                    "lock" if config.lockscreen.enabled => ("Lock", "lock"),
                    "logout" => ("Log Out", "logout"),
                    "suspend" => ("Suspend", "player-pause"),
                    "hibernate" => ("Hibernate", "zzz"),
                    "lock_and_suspend" if config.lockscreen.enabled => {
                        ("Lock & Suspend", "player-pause")
                    }
                    "reboot" => ("Reboot", "refresh"),
                    "reboot_uefi" => ("Reboot to Firmware", "cpu"),
                    "shutdown" => ("Shut Down", "power"),
                    "command" if row.command.as_deref().is_some_and(|s| !s.trim().is_empty()) => {
                        ("Custom Command", "terminal")
                    }
                    _ => return None,
                };
                let variant = match row.variant {
                    SessionActionButtonVariant::Default => ButtonVariant::Tonal,
                    SessionActionButtonVariant::Primary => ButtonVariant::Primary,
                    SessionActionButtonVariant::Secondary => ButtonVariant::Secondary,
                    SessionActionButtonVariant::Destructive => ButtonVariant::Danger,
                    SessionActionButtonVariant::Outline => ButtonVariant::Outline,
                    SessionActionButtonVariant::Ghost => ButtonVariant::Ghost,
                };
                Some(SessionEntry {
                    action: row.action.clone(),
                    command: row.command.clone(),
                    label: row
                        .label
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(label)
                        .to_owned(),
                    glyph: row
                        .glyph
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|glyph| {
                            if glyph == "suspend" {
                                "player-pause"
                            } else {
                                glyph
                            }
                        })
                        .unwrap_or(glyph)
                        .to_owned(),
                    shortcut: row.shortcut.clone(),
                    variant,
                    countdown_seconds: if row.countdown_seconds.is_finite() {
                        row.countdown_seconds
                    } else {
                        0.0
                    },
                })
            })
            .collect();
        let count = entries.len().max(1);
        Self {
            entries,
            grid_columns: if session.grid {
                session.grid_columns.max(1) as usize
            } else if count <= 5 {
                count
            } else {
                count.div_ceil(2).min(5)
            },
            show_shortcuts: session.show_shortcuts,
            hovered: None,
            selected: None,
            confirming: None,
            shadow: Some(ShadowStyle::default()),
            theme: control_theme_from_config(config),
        }
    }
}

fn keep_session_stack_clear_of_badge(
    mut stack: Rect,
    card: Rect,
    icon_width: f32,
    circular_icon: bool,
    badge: Option<Rect>,
) -> Rect {
    let icon_x = stack.x + (stack.width - icon_width) * 0.5;
    if let Some(badge) = badge.filter(|badge| {
        if circular_icon {
            let icon_radius = icon_width * 0.5;
            let badge_radius = badge.height * 0.5;
            let left = badge.x + badge_radius;
            let right = badge.x + badge.width - badge_radius;
            let nearest_x = (icon_x + icon_radius).clamp(left, right.max(left));
            let dx = icon_x + icon_radius - nearest_x;
            let dy = stack.y + icon_radius - badge.y - badge_radius;
            let combined_radius = icon_radius + badge_radius;
            dx * dx + dy * dy < combined_radius * combined_radius
        } else {
            badge.x < icon_x + icon_width
                && badge.x + badge.width > icon_x
                && badge.y + badge.height > stack.y
        }
    }) {
        let bottom_pad = if circular_icon {
            Style::SPACE_SM
        } else {
            Style::SPACE_XS
        };
        let below_badge = (badge.y + badge.height + 1.0).ceil();
        let available = card.y + card.height - bottom_pad - below_badge;
        let gap_reduction = (stack.height - available).clamp(0.0, Style::SPACE_SM);
        stack.height -= gap_reduction;
        let last_top = card.y + card.height - stack.height - bottom_pad;
        stack.y = stack.y.max(below_badge.min(last_top));
    }
    stack
}

fn draw_entry(
    canvas: &mut ControlCanvas<'_>,
    panel: &SessionParity,
    entry: &SessionEntry,
    i: usize,
    card: Rect,
) {
    let state = ControlState {
        hovered: panel.hovered == Some(i),
        selected: panel.selected == Some(i),
        ..ControlState::default()
    };
    let card_radius = scaled_radius(canvas.theme, 9.0);
    let colors = entry
        .variant
        .colors(canvas.palette, canvas.theme, state, None);
    canvas.frame(
        card,
        Radii::uniform(card_radius),
        colors.fill,
        (colors.border_width > 0.0).then_some((colors.border, colors.border_width)),
    );
    canvas.hit(&format!("action:{i}"), card, state);
    canvas.clipped(card, 0.0, |canvas| {
        let glyph_size = 28.0;
        let text_size =
            (Style::FONT_SIZE_BODY + 1.0) / canvas.text_engine.system_text_scale().clamp(0.5, 2.0);
        let mut text = label(
            &entry.label,
            text_size,
            colors.content,
            400,
            TextAlign::Center,
        );
        text.ellipsis = true;
        let text_height = 24.0;
        let max_width = card.width - 2.0 * Style::SPACE_SM;
        let text_width = text
            .measure(canvas, None)
            .width
            .ceil()
            .max(card.width - 2.0 * Style::SPACE_MD)
            .min(max_width);
        let pending = panel.confirming.filter(|countdown| countdown.entry == i);
        let shortcut = entry
            .shortcut
            .as_ref()
            .filter(|s| pending.is_none() && panel.show_shortcuts && !s.key.is_empty())
            .map(ToString::to_string);
        let badge = shortcut.as_deref().map(|shortcut| {
            let margin = Style::SPACE_XS;
            let ink = canvas
                .color(ColorRole::Surface)
                .lerp_srgb(colors.fill, colors.fill.a)
                .with_alpha(1.0);
            let mut badge_text = label(
                shortcut,
                Style::FONT_SIZE_CAPTION * 0.85,
                ink,
                400,
                TextAlign::Start,
            );
            badge_text.ellipsis = true;
            let measured = badge_text.measure(canvas, None);
            let height = (measured.height.ceil() + 2.0 * Style::SPACE_XS).max(22.0);
            let width = (measured.width.ceil() + 2.0 * (margin + 2.0))
                .clamp(height.max(22.0), card.width - 2.0 * margin);
            let badge = rect(
                card.x + card.width - width - margin,
                card.y + margin,
                width,
                height,
            );
            let mut text_bounds = centered(badge, measured.width.min(width - 2.0 * margin), height);
            text_bounds.x = text_bounds.x.floor();
            (badge, badge_text, text_bounds)
        });
        let stack = keep_session_stack_clear_of_badge(
            centered(card, text_width, glyph_size + Style::SPACE_SM + text_height),
            card,
            glyph_size,
            false,
            badge.as_ref().map(|(bounds, _, _)| *bounds),
        );
        let glyph = centered(
            rect(stack.x, stack.y, stack.width, glyph_size),
            glyph_size,
            glyph_size,
        );
        canvas.glyph(glyph, &entry.glyph, glyph_size, colors.content);
        text.draw(
            canvas,
            rect(
                stack.x,
                stack.y + stack.height - text_height,
                stack.width,
                text_height,
            ),
        );
        if let Some(countdown) = pending {
            let pressed = entry.variant.colors(
                canvas.palette,
                canvas.theme,
                ControlState {
                    pressed: true,
                    ..state
                },
                None,
            );
            canvas.rect(card, card_radius, pressed.fill.multiply_alpha(0.58));
            let ring = centered(card, 64.0, 64.0);
            let seconds = if countdown.remaining_seconds.is_finite() {
                countdown.remaining_seconds.max(0.0)
            } else {
                0.0
            };
            let progress = if countdown.duration_seconds > 0.0 {
                (seconds / countdown.duration_seconds) as f32
            } else {
                0.0
            };
            Ring {
                progress,
                thickness: 5.5,
                track: Some(pressed.content.multiply_alpha(0.22)),
                fill: Some(pressed.content),
            }
            .draw(canvas, ring);
            label(
                &format!("{:.0}", seconds.ceil()),
                22.0,
                pressed.content,
                700,
                TextAlign::Center,
            )
            .draw(canvas, ring);
            let cancel = rect(card.x + card.width - 24.0, card.y + 4.0, 20.0, 20.0);
            canvas.glyph(cancel, "x", 12.0, pressed.content);
            canvas.hit("confirm-cancel", cancel, state);
        } else if let Some((badge, badge_text, text_bounds)) = badge {
            canvas.rect(
                badge,
                scaled_radius(canvas.theme, Style::RADIUS_SM),
                colors.content.multiply_alpha(0.85),
            );
            badge_text.draw(canvas, text_bounds);
        }
    });
}

fn m3_entry_palette(
    canvas: &ControlCanvas<'_>,
    variant: ButtonVariant,
    hovered: bool,
    selected: bool,
    confirming: bool,
) -> (ColorF, ColorF, ColorF, ColorF, ColorF) {
    use ColorRole::*;
    let active = selected || hovered || confirming;
    match variant {
        ButtonVariant::Danger => {
            if active {
                let on = canvas.color(OnError);
                (canvas.color(Error), on, on.multiply_alpha(0.18), on, on)
            } else {
                let on_c = canvas.color(OnErrorContainer);
                (
                    canvas.color(ErrorContainer),
                    on_c,
                    canvas.color(Error),
                    canvas.color(OnError),
                    on_c,
                )
            }
        }
        ButtonVariant::Primary => {
            if active {
                let on = canvas.color(OnPrimary);
                (canvas.color(Primary), on, on.multiply_alpha(0.18), on, on)
            } else {
                (
                    canvas.color(PrimaryContainer),
                    canvas.color(OnPrimaryContainer),
                    canvas.color(Primary),
                    canvas.color(OnPrimary),
                    canvas.color(Primary),
                )
            }
        }
        ButtonVariant::Secondary => {
            if active {
                let on = canvas.color(OnSecondary);
                (canvas.color(Secondary), on, on.multiply_alpha(0.18), on, on)
            } else {
                (
                    canvas.color(SecondaryContainer),
                    canvas.color(OnSecondaryContainer),
                    canvas.color(Secondary),
                    canvas.color(OnSecondary),
                    canvas.color(Secondary),
                )
            }
        }
        _ => {
            if confirming || selected {
                (
                    canvas.color(PrimaryContainer),
                    canvas.color(OnPrimaryContainer),
                    canvas.color(Primary),
                    canvas.color(OnPrimary),
                    canvas.color(Primary),
                )
            } else if hovered {
                (
                    canvas.color(SecondaryContainer),
                    canvas.color(OnSecondaryContainer),
                    canvas.color(PrimaryContainer),
                    canvas.color(OnPrimaryContainer),
                    canvas.color(Primary),
                )
            } else {
                (
                    canvas.color(SurfaceContainer),
                    canvas.color(OnSurface),
                    canvas.color(SurfaceContainerHigh),
                    canvas.color(OnSurface),
                    canvas.color(Primary),
                )
            }
        }
    }
}

fn draw_entry_m3(
    canvas: &mut ControlCanvas<'_>,
    panel: &SessionParity,
    entry: &SessionEntry,
    i: usize,
    card: Rect,
) {
    let hovered = panel.hovered == Some(i);
    let selected = panel.selected == Some(i);
    let pending = panel.confirming.filter(|countdown| countdown.entry == i);
    let state = ControlState {
        hovered,
        selected,
        pressed: pending.is_some(),
        ..ControlState::default()
    };
    let scale = safe_radius_scale(canvas.theme);
    let card_radius = if pending.is_some() {
        (14.0 * scale).min(20.0)
    } else if selected || hovered {
        (26.0 * scale).min(36.0)
    } else {
        (19.0 * scale).min(26.0)
    };
    let (tile_fill, text_color, medallion_fill, glyph_color, ring_accent) =
        m3_entry_palette(canvas, entry.variant, hovered, selected, pending.is_some());
    canvas.rect(card, card_radius, tile_fill);
    canvas.hit(&format!("action:{i}"), card, state);
    canvas.clipped(card, card_radius, |canvas| {
        if let Some(countdown) = pending {
            let ring_area = rect(card.x, card.y + 18.0, card.width, 64.0);
            let ring = centered(ring_area, 64.0, 64.0);
            let seconds = if countdown.remaining_seconds.is_finite() {
                countdown.remaining_seconds.max(0.0)
            } else {
                0.0
            };
            let progress = if countdown.duration_seconds > 0.0 {
                (seconds / countdown.duration_seconds) as f32
            } else {
                0.0
            };
            Ring {
                progress,
                thickness: 5.5,
                track: Some(text_color.multiply_alpha(0.22)),
                fill: Some(ring_accent),
            }
            .draw(canvas, ring);
            label(
                &format!("{:.0}", seconds.ceil()),
                22.0,
                text_color,
                700,
                TextAlign::Center,
            )
            .draw(canvas, ring);
            let caption_size = (Style::FONT_SIZE_CAPTION - 0.5)
                / canvas.text_engine.system_text_scale().clamp(0.5, 2.0);
            let mut caption = label(
                &entry.label,
                caption_size,
                text_color.multiply_alpha(0.9),
                600,
                TextAlign::Center,
            );
            caption.ellipsis = true;
            caption.draw(
                canvas,
                rect(
                    card.x + 12.0,
                    card.y + 92.0,
                    (card.width - 24.0).max(20.0),
                    22.0,
                ),
            );
            let cancel = rect(card.x + card.width - 32.0, card.y + 8.0, 24.0, 24.0);
            canvas.rect(cancel, 12.0, text_color.multiply_alpha(0.16));
            canvas.glyph(cancel, "x", 12.0, text_color);
            canvas.hit("confirm-cancel", cancel, state);
            return;
        }
        let medallion_size = 54.0;
        let glyph_size = 26.0;
        let text_size =
            Style::FONT_SIZE_CAPTION / canvas.text_engine.system_text_scale().clamp(0.5, 2.0);
        let mut text = label(&entry.label, text_size, text_color, 600, TextAlign::Center);
        text.ellipsis = true;
        let text_height = 22.0;
        let max_width = (card.width - 20.0).max(20.0);
        let shortcut = entry
            .shortcut
            .as_ref()
            .filter(|s| panel.show_shortcuts && !s.key.is_empty())
            .map(ToString::to_string);
        let badge = shortcut.as_deref().map(|shortcut| {
            let margin = 8.0;
            let tinted_tile = hovered
                || selected
                || matches!(
                    entry.variant,
                    ButtonVariant::Danger | ButtonVariant::Primary | ButtonVariant::Secondary
                );
            let badge_fill = if tinted_tile {
                text_color.multiply_alpha(0.16)
            } else {
                canvas.color(ColorRole::SurfaceContainerHighest)
            };
            let badge_ink = if tinted_tile {
                text_color
            } else {
                canvas.color(ColorRole::OnSurfaceVariant)
            };
            let mut badge_text = label(
                shortcut,
                Style::FONT_SIZE_CAPTION * 0.85,
                badge_ink,
                600,
                TextAlign::Center,
            );
            badge_text.ellipsis = true;
            let measured = badge_text.measure(canvas, None);
            let height = (measured.height.ceil() + 6.0).max(20.0);
            let width = (measured.width.ceil() + 12.0).clamp(height, card.width - 2.0 * margin);
            let badge = rect(
                card.x + card.width - width - margin,
                card.y + margin,
                width,
                height,
            );
            (badge, badge_text, badge_fill)
        });
        let stack = keep_session_stack_clear_of_badge(
            centered(
                card,
                max_width,
                medallion_size + Style::SPACE_SM + text_height,
            ),
            card,
            medallion_size,
            true,
            badge.as_ref().map(|(bounds, _, _)| *bounds),
        );
        let medallion = centered(
            rect(stack.x, stack.y, stack.width, medallion_size),
            medallion_size,
            medallion_size,
        );
        canvas.rect(medallion, medallion_size * 0.5, medallion_fill);
        canvas.glyph(medallion, &entry.glyph, glyph_size, glyph_color);
        text.draw(
            canvas,
            rect(
                stack.x,
                stack.y + stack.height - text_height,
                stack.width,
                text_height,
            ),
        );
        if let Some((badge, badge_text, fill)) = badge {
            canvas.rect(badge, badge.height * 0.5, fill);
            badge_text.draw(canvas, badge);
        }
    });
}

pub fn render_session_parity(panel: &SessionParity, palette: &Palette) -> Surface {
    let count = panel.entries.len().max(1);
    let columns = panel.grid_columns.clamp(1, count);
    let rows = count.div_ceil(columns);
    let m3 = is_m3_expressive(panel.theme);
    let runtime = runtime_style_from_theme(panel.theme);
    let (size, outer_radius, shadow_opacity) = if m3 {
        let pad = 18.0;
        let gap = 12.0;
        let card_w = 148.0;
        let card_h = 134.0;
        let w = 2.0 * pad + columns as f32 * card_w + columns.saturating_sub(1) as f32 * gap;
        let h = 2.0 * pad + rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap;
        let r = (24.0 * safe_radius_scale(panel.theme)).min(36.0);
        (
            Size {
                width: w,
                height: h,
            },
            r,
            m3_shadow_opacity(palette),
        )
    } else {
        (
            Size {
                width: 16.0 + columns as f32 * 164.0,
                height: 16.0 + rows as f32 * 124.0,
            },
            scaled_radius(panel.theme, 12.0),
            1.0,
        )
    };
    let chrome = PopupChrome::new(
        size,
        panel.shadow.unwrap_or_default(),
        panel.shadow.is_some(),
        &runtime,
    );
    let content = chrome.content_rect();
    let ops = panel.shadow.map_or_else(Vec::new, |s| {
        shadow(palette, content, outer_radius, s, shadow_opacity)
    });
    surface_with_theme(chrome.surface_size(), palette, panel.theme, ops, |canvas| {
        popup_frame(canvas, content, outer_radius, ColorRole::Surface);
        if m3 {
            let pad = 18.0;
            let gap = 12.0;
            let card_w = 148.0;
            let card_h = 134.0;
            for (i, entry) in panel.entries.iter().enumerate() {
                let x = content.x + pad + (i % columns) as f32 * (card_w + gap);
                let y = content.y + pad + (i / columns) as f32 * (card_h + gap);
                draw_entry_m3(canvas, panel, entry, i, rect(x, y, card_w, card_h));
            }
        } else {
            for (i, entry) in panel.entries.iter().enumerate() {
                let x = content.x + 14.0 + (i % columns) as f32 * 164.0;
                let y = content.y + 14.0 + (i / columns) as f32 * 124.0;
                draw_entry(canvas, panel, entry, i, rect(x, y, 152.0, 112.0));
            }
        }
    })
}
