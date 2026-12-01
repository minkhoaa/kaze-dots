use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ControlState, DesignOverrides,
    DesignTokens, ElevationLevel, ForegroundRole, ThemeSeed, TypeRole, TEXT_CONTRAST,
};
use kaze_core::surface::SETTINGS_SURFACE;
use kaze_core::{
    Anchor, Color, DirtyFlags, EdgeInsets, IconKind, KeyboardMode, Layer, LayoutPreset, PaintCmd,
    Rect, SurfaceSpec, SystemEvent, TextAlign, ThemeMode,
};
use kaze_ui::primitives::{
    draw_avatar, draw_badge, draw_button, draw_card, draw_chart, draw_gauge, draw_hairline,
    draw_icon, draw_input, draw_list_row, draw_panel, draw_popover, draw_progress, draw_search,
    draw_slider, draw_status_dot, draw_swatch, draw_text, draw_thumbnail, draw_toggle,
    draw_tooltip, Button, Content, Control, Input,
};
use kaze_ui::UiState;
use std::env;
use std::process::ExitCode;

const GALLERY: &str = "kaze-kds-gallery";
const WIDTH: u32 = 900;
const HEIGHT: u32 = 500;
const ESCAPE: u32 = 0xff1b;
const USAGE: &str = "kds_gallery [--mode dark|light] [--preset omarchy|island|swiss|ghost] [--state all|rest|hover|pressed|selected|focused|disabled] [--high-contrast] [--specimens] [--reduced-motion] [--role layer|xdg] [--output NAME]";

#[derive(Clone, Copy)]
struct GalleryState {
    name: &'static str,
    label: &'static str,
    flags: ControlState,
}

const REST: ControlState = ControlState {
    hovered: false,
    pressed: false,
    selected: false,
    keyboard_focus: false,
    disabled: false,
};

const STATES: [GalleryState; 6] = [
    GalleryState {
        name: "rest",
        label: "Rest",
        flags: REST,
    },
    GalleryState {
        name: "hover",
        label: "Hover",
        flags: ControlState {
            hovered: true,
            ..REST
        },
    },
    GalleryState {
        name: "pressed",
        label: "Pressed",
        flags: ControlState {
            pressed: true,
            ..REST
        },
    },
    GalleryState {
        name: "selected",
        label: "Selected",
        flags: ControlState {
            selected: true,
            ..REST
        },
    },
    GalleryState {
        name: "focused",
        label: "Keyboard focus",
        flags: ControlState {
            keyboard_focus: true,
            ..REST
        },
    },
    GalleryState {
        name: "disabled",
        label: "Disabled",
        flags: ControlState {
            disabled: true,
            ..REST
        },
    },
];

struct Options {
    mode: ThemeMode,
    preset: LayoutPreset,
    states: &'static [GalleryState],
    high_contrast: bool,
    specimens: bool,
    reduced_motion: bool,
    xdg: bool,
    output: Option<String>,
}

impl Options {
    fn parse() -> Result<Option<Self>, String> {
        let mut options = Self {
            mode: ThemeMode::Dark,
            preset: LayoutPreset::Island,
            states: &STATES,
            high_contrast: false,
            specimens: false,
            reduced_motion: false,
            xdg: false,
            output: None,
        };
        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            if matches!(arg.as_str(), "--help" | "-h") {
                println!("{USAGE}");
                return Ok(None);
            }
            match arg.as_str() {
                "--high-contrast" => {
                    options.high_contrast = true;
                    continue;
                }
                "--specimens" => {
                    options.specimens = true;
                    continue;
                }
                "--reduced-motion" => {
                    options.specimens = true;
                    options.reduced_motion = true;
                    continue;
                }
                _ => {}
            }
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {arg}"))?;
            match arg.as_str() {
                "--mode" => {
                    options.mode = match value.as_str() {
                        "dark" => ThemeMode::Dark,
                        "light" => ThemeMode::Light,
                        _ => return Err(format!("unknown mode {value}")),
                    };
                }
                "--preset" => {
                    options.preset = LayoutPreset::from_name(&value)
                        .ok_or_else(|| format!("unknown preset {value}"))?;
                }
                "--state" if value != "all" => {
                    options.states = STATES
                        .iter()
                        .find(|state| state.name == value)
                        .map(std::slice::from_ref)
                        .ok_or_else(|| format!("unknown state {value}"))?;
                }
                "--state" => options.states = &STATES,
                "--role" => {
                    options.xdg = match value.as_str() {
                        "xdg" => true,
                        "layer" => false,
                        _ => return Err(format!("unknown role {value}")),
                    };
                }
                "--output" => options.output = Some(value),
                _ => return Err(format!("unknown option {arg}")),
            }
        }
        if options.xdg && options.output.is_some() {
            return Err("--output requires --role layer".into());
        }
        Ok(Some(options))
    }

    fn surface_id(&self) -> &'static str {
        if self.xdg {
            SETTINGS_SURFACE
        } else {
            GALLERY
        }
    }
}

fn label(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    value: &str,
    background: BackgroundRole,
    role: TypeRole,
) {
    let foreground = tokens.foreground_for(
        ColorRole::Foreground(ForegroundRole::Primary),
        tokens.color(ColorRole::Background(background)),
        TEXT_CONTRAST,
    );
    draw_text(
        commands,
        tokens,
        rect,
        value,
        foreground,
        role,
        TextAlign::Left,
        1,
    );
}

fn paint_states(
    commands: &mut Vec<PaintCmd>,
    options: &Options,
    tokens: &DesignTokens,
    left: f32,
    width: f32,
) {
    let gap = tokens.geometry.item_gap.0;
    let columns = options.states.len() as f32;
    let column = ((width - (columns - 1.0) * gap) / columns).min(204.0);
    let variants = [
        (Button::Primary, "Primary", Some(IconKind::Play)),
        (Button::Secondary, "Secondary", Some(IconKind::Settings)),
        (Button::Ghost, "Ghost", None),
        (Button::Pill, "Pill", Some(IconKind::Bell)),
        (Button::Danger, "Danger", Some(IconKind::Trash)),
        (Button::DangerArmed, "Confirm", None),
    ];
    let parent = BackgroundRole::Panel;
    let row_height = tokens.geometry.control_height.0;
    for (index, state) in options.states.iter().enumerate() {
        let x = left + index as f32 * (column + gap);
        label(
            commands,
            tokens,
            Rect::new(x, 39.0, column, 20.0),
            state.label,
            parent,
            TypeRole::LabelSm,
        );
        for (line, (variant, text, icon)) in variants.iter().copied().enumerate() {
            let y = 65.0 + line as f32 * 39.0;
            let rect = Rect::new(x, y, column, row_height);
            draw_button(
                commands,
                tokens,
                Control::new(rect, parent).with_state(state.flags),
                variant,
                Content { text, icon },
            );
        }
        let y = 298.0;
        let icon_control =
            Control::new(Rect::new(x, y, 32.0, 32.0), parent).with_state(state.flags);
        draw_button(
            commands,
            tokens,
            icon_control,
            Button::Icon,
            Content {
                text: "",
                icon: Some(IconKind::Pin),
            },
        );
        let compact =
            Control::new(Rect::new(x + 34.0, y + 4.0, 24.0, 24.0), parent).with_state(state.flags);
        draw_button(
            commands,
            tokens,
            compact,
            Button::CompactIcon,
            Content {
                text: "",
                icon: Some(IconKind::Close),
            },
        );
        let toggle = Control::new(Rect::new(x + column - 40.0, y + 4.0, 40.0, 24.0), parent)
            .with_state(state.flags);
        draw_toggle(commands, tokens, toggle, state.flags.selected);
        draw_slider(
            commands,
            tokens,
            Control::new(Rect::new(x, 330.0, column, 24.0), parent).with_state(state.flags),
            if state.name == "rest" { 0.0 } else { 0.55 },
        );
        draw_list_row(
            commands,
            tokens,
            Control::new(Rect::new(x, 355.0, column, 30.0), parent).with_state(state.flags),
            Content {
                text: "List row",
                icon: Some(IconKind::FileText),
            },
        );
    }
}

fn paint_samples(commands: &mut Vec<PaintCmd>, tokens: &DesignTokens, left: f32, width: f32) {
    let spacing = tokens.geometry.item_gap.0;
    let column = (width - spacing * 2.0) / 3.0;
    let inside = 10.0;
    let inner_width = column - inside * 2.0;
    for i in 0..3 {
        draw_card(
            commands,
            tokens,
            Rect::new(left + i as f32 * (column + spacing), 391.0, column, 94.0),
            tokens.geometry.card_radius.0,
        );
    }
    let left = left + inside;
    let parent = BackgroundRole::Card;
    draw_search(
        commands,
        tokens,
        Control::new(Rect::new(left, 400.0, inner_width, 34.0), parent),
        Input {
            text: "",
            preedit: "",
            cursor_byte: 0,
            selection: None,
            placeholder: "Search",
            password: false,
            error: false,
        },
    );
    let mixed = "Vi\u{1ec7}t \u{4e2d}\u{6587} \u{0639}\u{0631}\u{0628}\u{064a}";
    label(
        commands,
        tokens,
        Rect::new(left, 443.0, inner_width, 24.0),
        mixed,
        parent,
        TypeRole::BodyMd,
    );

    let middle = left + column + spacing;
    let input = Control::new(Rect::new(middle, 400.0, inner_width, 34.0), parent)
        .with_state(STATES[4].flags);
    draw_input(
        commands,
        tokens,
        input,
        Input {
            text: "Vi\u{1ec7}t 123",
            preedit: "\u{304b}\u{306a}",
            cursor_byte: 5,
            selection: Some((0, 5)),
            placeholder: "",
            password: false,
            error: false,
        },
    );
    draw_input(
        commands,
        tokens,
        Control::new(Rect::new(middle, 441.0, inner_width, 34.0), parent),
        Input {
            text: "Invalid value",
            preedit: "",
            cursor_byte: 0,
            selection: None,
            placeholder: "",
            password: false,
            error: true,
        },
    );

    let right = middle + column + spacing;
    let plaque = Rect::new(right, 400.0, inner_width, 74.0);
    draw_popover(commands, tokens, plaque);
    let badge_width = (inner_width - 20.0) / 2.0;
    draw_badge(
        commands,
        tokens,
        Rect::new(right + 8.0, 411.0, badge_width, 19.0),
        "Warning",
        AccentRole::Warning,
    );
    draw_badge(
        commands,
        tokens,
        Rect::new(right + 12.0 + badge_width, 411.0, badge_width, 19.0),
        "Danger",
        AccentRole::Danger,
    );
    let rule = tokens.color(ColorRole::Border(BorderRole::Divider));
    draw_hairline(
        commands,
        Rect::new(right + 8.0, 435.0, inner_width - 16.0, 1.0),
        false,
        rule,
    );
    let ink = tokens.color(ColorRole::Accent(AccentRole::Success, AccentPart::Ink));
    draw_icon(
        commands,
        Rect::new(right + 8.0, 447.0, 16.0, 16.0),
        IconKind::BatteryCharging,
        ink,
        false,
        None,
    );
    draw_progress(
        commands,
        tokens,
        Rect::new(right + 32.0, 453.0, inner_width - 40.0, 4.0),
        0.65,
        AccentRole::Success,
    );
}

fn paint_specimens(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    left: f32,
    width: f32,
    reduced_motion: bool,
) {
    let parent = BackgroundRole::Card;
    let gap = tokens.geometry.item_gap.0;
    let column = (width - 2.0 * gap) / 3.0;
    let pad = 12.0;
    let inner = column - 2.0 * pad;
    let fg = tokens.color(ColorRole::Foreground(ForegroundRole::Primary));
    let middle = left + column + gap;
    let right = middle + column + gap;
    let headings = [
        (left, 47.0, column, "Media and status"),
        (middle, 47.0, column, "Metrics"),
        (right, 47.0, column, "Motion"),
        (left, 263.0, 2.0 * column + gap, "Bidirectional input"),
        (right, 263.0, column, "Icon sizes"),
    ];
    for (x, y, w, title) in headings {
        draw_card(
            commands,
            tokens,
            Rect::new(x, y, w, 201.0),
            tokens.geometry.card_radius.0,
        );
        label(
            commands,
            tokens,
            Rect::new(x + pad, y + pad, w - 2.0 * pad, 24.0),
            title,
            parent,
            TypeRole::TitleMd,
        );
    }

    let x = left + pad;
    let thumbnail = Rect::new(x, 100.0, 108.0, 75.0);
    draw_thumbnail(
        commands,
        tokens,
        thumbnail,
        PaintCmd::Image {
            rect: thumbnail,
            width: 2,
            height: 2,
            rgba_premul: [
                85, 116, 163, 255, 174, 204, 228, 255, 221, 167, 109, 255, 70, 101, 74, 255,
            ]
            .into(),
        },
    );
    draw_avatar(
        commands,
        tokens,
        Rect::new(x + 128.0, 100.0, 44.0, 44.0),
        None,
        "KZ",
    );
    draw_swatch(
        commands,
        tokens,
        Rect::new(x + 138.0, 150.0, 24.0, 24.0),
        Color::rgba(230, 25, 25, 255),
    );
    draw_status_dot(
        commands,
        tokens,
        Rect::new(x, 208.0, 8.0, 8.0),
        parent,
        AccentRole::Success,
    );
    label(
        commands,
        tokens,
        Rect::new(x + 16.0, 199.0, 58.0, 26.0),
        "Online",
        parent,
        TypeRole::LabelSm,
    );
    draw_tooltip(
        commands,
        tokens,
        Rect::new(x + 87.0, 198.0, 111.0, 28.0),
        "Preview image",
    );

    let x = middle + pad;
    let gauge = Rect::new(x, 109.0, 92.0, 92.0);
    let success = tokens.color(ColorRole::Accent(AccentRole::Success, AccentPart::Mark));
    draw_gauge(commands, tokens, gauge, 0.65, success);
    draw_text(
        commands,
        tokens,
        gauge,
        "65%",
        fg,
        TypeRole::MonoTabular,
        TextAlign::Center,
        1,
    );
    let chart = Rect::new(x + 112.0, 120.0, (inner - 112.0).max(1.0), 59.0);
    draw_chart(
        commands,
        tokens,
        chart,
        &[0.15, 0.64, 0.48, 0.81, 0.57, 0.71],
        parent,
        AccentRole::Info,
    );
    label(
        commands,
        tokens,
        Rect::new(chart.x, 184.0, chart.w, 20.0),
        "CPU history",
        parent,
        TypeRole::Caption,
    );

    let x = right + pad;
    let time = "24 ms after open";
    let motion = if reduced_motion {
        "Reduced motion"
    } else {
        "Standard motion"
    };
    label(
        commands,
        tokens,
        Rect::new(x, 95.0, inner, 22.0),
        motion,
        parent,
        TypeRole::BodyMd,
    );
    label(
        commands,
        tokens,
        Rect::new(x, 121.0, inner, 20.0),
        time,
        parent,
        TypeRole::Caption,
    );
    let preview = Rect::new(x, 153.0, inner, 70.0);
    let local = Rect::new(0.0, 0.0, preview.w, preview.h);
    let mut popup = Vec::new();
    draw_popover(&mut popup, tokens, local);
    label(
        &mut popup,
        tokens,
        Rect::new(pad, 0.0, local.w - 2.0 * pad, local.h),
        "Popover",
        BackgroundRole::Popover,
        TypeRole::LabelMd,
    );
    commands.push(PaintCmd::TransformedGroup {
        rect: preview,
        scale: 1.0,
        opacity: tokens.motion.snappy.fade(24.0, true, reduced_motion),
        rotation_deg: 0.0,
        flip_x: false,
        flip_y: false,
        commands: popup,
    });

    let x = left + pad;
    let w = 2.0 * column + gap - 2.0 * pad;
    label(
        commands,
        tokens,
        Rect::new(x, 310.0, w, 22.0),
        "Right-to-left text with selection and preedit",
        parent,
        TypeRole::LabelMd,
    );
    draw_input(
        commands,
        tokens,
        Control::new(Rect::new(x, 338.0, w, 40.0), parent).with_state(STATES[4].flags),
        Input {
            text: "\u{0645}\u{0631}\u{062d}\u{0628}\u{0627} 42",
            preedit: "\u{0639}\u{0631}",
            cursor_byte: 10,
            selection: Some((0, 10)),
            placeholder: "",
            password: false,
            error: false,
        },
    );
    label(
        commands,
        tokens,
        Rect::new(x, 388.0, w, 31.0),
        "Vi\u{1ec7}t  \u{4e2d}\u{6587}  \u{05e9}\u{05dc}\u{05d5}\u{05dd}  42",
        parent,
        TypeRole::BodyMd,
    );

    let step = inner / 6.0;
    for (index, (size, text)) in [
        (12.0, "12"),
        (14.0, "14"),
        (16.0, "16"),
        (18.0, "18"),
        (20.0, "20"),
        (24.0, "24"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = right + pad + index as f32 * step;
        draw_icon(
            commands,
            Rect::new(
                x + (step - size) * 0.5,
                334.0 + (24.0 - size) * 0.5,
                size,
                size,
            ),
            IconKind::Check,
            fg,
            false,
            None,
        );
        draw_text(
            commands,
            tokens,
            Rect::new(x, 369.0, step, 22.0),
            text,
            fg,
            TypeRole::MonoTabular,
            TextAlign::Center,
            1,
        );
    }
}

fn surface(options: &Options, tokens: &DesignTokens, width: u32, height: u32) -> SurfaceSpec {
    let mut commands = Vec::new();
    let inset = tokens.geometry.panel_inset.0;
    let inside = (width as f32 - inset * 2.0).max(1.0);
    draw_panel(
        &mut commands,
        tokens,
        Rect::new(0.0, 0.0, width as f32, height as f32),
        tokens.geometry.panel_radius.0,
        ElevationLevel::Level1,
    );
    let title = format!(
        "Kaze Design System  /  {}  /  {}",
        options.mode.as_str(),
        options.preset.as_str()
    );
    label(
        &mut commands,
        tokens,
        Rect::new(inset, 8.0, inside, 26.0),
        &title,
        BackgroundRole::Panel,
        TypeRole::TitleMd,
    );
    if options.specimens {
        paint_specimens(&mut commands, tokens, inset, inside, options.reduced_motion);
    } else {
        paint_states(&mut commands, options, tokens, inset, inside);
        paint_samples(&mut commands, tokens, inset, inside);
    }
    SurfaceSpec {
        id: options.surface_id().into(),
        namespace: GALLERY.into(),
        output: options.output.clone(),
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::OnDemand,
        anchor: Anchor::empty(),
        exclusive_zone: -1,
        width,
        height,
        margin: EdgeInsets::default(),
        corner_radius: 0.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets: Vec::new(),
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: false,
    }
}

fn run(options: Options) -> Result<(), String> {
    let tokens = DesignTokens::resolve(
        options.mode,
        options.preset,
        ThemeSeed::Default,
        options.high_contrast,
        &DesignOverrides::default(),
    );
    let connect = if options.xdg {
        UiState::connect_greeter
    } else {
        UiState::connect
    };
    let (connection, mut queue, mut ui) = connect("Rubik", "Rubik", "Rubik")?;
    if options.xdg && !ui.has_xdg_shell() {
        return Err("xdg-shell is not available".into());
    }
    ui.set_accessibility(1.0, options.high_contrast);
    queue.roundtrip(&mut ui).map_err(|err| err.to_string())?;
    ui.sync_surfaces(
        vec![surface(&options, &tokens, WIDTH, HEIGHT)],
        DirtyFlags::ALL,
        false,
    );
    loop {
        queue
            .blocking_dispatch(&mut ui)
            .map_err(|err| err.to_string())?;
        for event in ui.drain_events() {
            match event {
                SystemEvent::SurfaceClosed { surface_id } if surface_id == options.surface_id() => {
                    return Ok(())
                }
                SystemEvent::KeyInput { surface_id, key }
                    if surface_id == options.surface_id()
                        && key.pressed
                        && key.keysym == ESCAPE =>
                {
                    ui.sync_surfaces(Vec::new(), DirtyFlags::ALL, false);
                    connection.flush().map_err(|err| err.to_string())?;
                    return Ok(());
                }
                SystemEvent::SurfaceResized {
                    surface_id,
                    width,
                    height,
                } if surface_id == options.surface_id() => {
                    ui.sync_surfaces(
                        vec![surface(&options, &tokens, width, height)],
                        DirtyFlags::ALL,
                        false,
                    );
                }
                _ => {}
            }
        }
    }
}

fn main() -> ExitCode {
    match Options::parse().and_then(|options| options.map_or(Ok(()), run)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}
