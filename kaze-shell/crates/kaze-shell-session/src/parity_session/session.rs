use kaze_config::config_types::{default_session_panel_actions, SessionActionButtonVariant};
use kaze_config::Config;
use kaze_render::core::styles::{Radii, ShadowStyle};
use kaze_render::scene::graph::TextAlign;
use kaze_ui::kit_controls::{ButtonVariant, ControlCanvas, ControlState, Ring};
use kaze_ui::kit_layout::{PopupChrome, RuntimeStyle, Style};
use kaze_ui::{ColorRole, Palette, Rect, Size};

use super::{centered, frame, label, rect, shadow, surface, Surface};

#[derive(Clone, Debug, PartialEq)]
pub struct SessionEntry {
    pub action: String,
    pub command: Option<String>,
    pub label: String,
    pub glyph: String,
    pub shortcut: Option<String>,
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
                    shortcut: row.shortcut.as_ref().map(ToString::to_string),
                    variant,
                    countdown_seconds: row.countdown_seconds,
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
        }
    }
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
    let colors = entry
        .variant
        .colors(canvas.palette, canvas.theme, state, None);
    canvas.frame(
        card,
        Radii::uniform(9.0),
        colors.fill,
        Some((colors.border, colors.border_width)),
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
        let stack = centered(card, text_width, glyph_size + Style::SPACE_SM + text_height);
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
                stack.y + glyph_size + Style::SPACE_SM,
                stack.width,
                text_height,
            ),
        );
        let pending = panel.confirming.filter(|countdown| countdown.entry == i);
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
            canvas.rect(card, 9.0, pressed.fill.multiply_alpha(0.58));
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
        } else if let Some(shortcut) = entry
            .shortcut
            .as_deref()
            .filter(|s| panel.show_shortcuts && !s.is_empty())
        {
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
            canvas.rect(badge, Style::RADIUS_SM, colors.content.multiply_alpha(0.85));
            let mut text_bounds = centered(badge, measured.width.min(width - 2.0 * margin), height);
            text_bounds.x = text_bounds.x.floor();
            badge_text.draw(canvas, text_bounds);
        }
    });
}

pub fn render_session_parity(panel: &SessionParity, palette: &Palette) -> Surface {
    let count = panel.entries.len().max(1);
    let columns = panel.grid_columns.clamp(1, count);
    let rows = count.div_ceil(columns);
    let size = Size {
        width: 16.0 + columns as f32 * 164.0,
        height: 16.0 + rows as f32 * 124.0,
    };
    let chrome = PopupChrome::new(
        size,
        panel.shadow.unwrap_or_default(),
        panel.shadow.is_some(),
        &RuntimeStyle::default(),
    );
    let content = chrome.content_rect();
    let ops = panel
        .shadow
        .map_or_else(Vec::new, |s| shadow(palette, content, 12.0, s, 1.0));
    surface(chrome.surface_size(), palette, ops, |canvas| {
        frame(canvas, content, 12.0, ColorRole::Surface);
        for (i, entry) in panel.entries.iter().enumerate() {
            let x = content.x + 14.0 + (i % columns) as f32 * 164.0;
            let y = content.y + 14.0 + (i / columns) as f32 * 124.0;
            draw_entry(canvas, panel, entry, i, rect(x, y, 152.0, 112.0));
        }
    })
}
