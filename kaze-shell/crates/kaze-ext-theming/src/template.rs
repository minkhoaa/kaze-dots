use std::path::{Path, PathBuf};

use kaze_core::{
    theme::{render_btop_theme, render_foot_theme, render_gtk_css, render_hyprland_lua},
    Color, ResolvedPalette, TerminalColors, ThemeMode, ThemePaths,
};
use serde::Deserialize;

use crate::files::read_text;
use crate::hook::{Hook, HookConfig};

pub const DEFAULT_TEMPLATES: &[&str] = &["hyprland", "foot", "gtk3", "gtk4", "btop"];
pub const BUILTIN_TEMPLATES: &[&str] = &[
    "hyprland",
    "foot",
    "gtk3",
    "gtk4",
    "btop",
    "yazi",
    "zathura",
    "imv",
    "fuzzel",
    "alacritty",
    "kitty",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UserTemplate {
    pub(crate) id: Option<String>,
    pub(crate) output_path: Option<String>,
    pub(crate) output_path_dynamic: Option<String>,
    #[serde(alias = "allow_external_path")]
    pub(crate) allow_outside_home: Option<bool>,
    #[serde(alias = "template", alias = "content")]
    pub(crate) body: Option<String>,
    pub(crate) input_path: Option<PathBuf>,
    pub(crate) pre_hook: Option<HookConfig>,
    pub(crate) post_hook: Option<HookConfig>,
    pub(crate) undo_hook: Option<HookConfig>,
    pub(crate) retry: Option<u8>,
    pub(crate) timeout_ms: Option<u64>,
    pub(crate) backoff_ms: Option<u64>,
}

impl UserTemplate {
    pub(crate) fn hooks(&mut self) -> (Option<Hook>, Option<Hook>, Option<Hook>) {
        let defaults = Hook {
            command: String::new(),
            attempts: self.retry.unwrap_or(1),
            timeout_ms: self.timeout_ms.unwrap_or(2_000),
            backoff_ms: self.backoff_ms.unwrap_or(50),
        };
        (
            self.pre_hook.take().map(|hook| hook.resolve(&defaults)),
            self.post_hook.take().map(|hook| hook.resolve(&defaults)),
            self.undo_hook.take().map(|hook| hook.resolve(&defaults)),
        )
    }

    pub(crate) fn body(&self, directory: &Path) -> Result<String, String> {
        match (&self.body, &self.input_path) {
            (Some(body), None) => Ok(body.clone()),
            (None, Some(input)) => {
                let source = directory.join(input);
                let source = source
                    .canonicalize()
                    .map_err(|err| format!("{}: {err}", source.display()))?;
                if !source.starts_with(directory) {
                    return Err("input_path escapes its template directory".to_string());
                }
                read_text(&source)
            }
            _ => Err("expected exactly one of body or input_path".to_string()),
        }
    }
}

pub fn render_template(
    source: &str,
    palette: &ResolvedPalette,
    mode: ThemeMode,
) -> Result<String, String> {
    let mut remaining = source;
    let mut output = String::with_capacity(remaining.len());
    while let Some((before, after)) = remaining.split_once("{{") {
        output.push_str(before);
        let (expression, rest) = after
            .split_once("}}")
            .ok_or("unterminated template expression")?;
        let expression = expression.trim();
        match expression {
            "mode" => output.push_str(mode.as_str()),
            "theme" | "theme.name" => output.push_str(&palette.name),
            _ => {
                let (role, format) = expression
                    .split_once('.')
                    .ok_or_else(|| format!("invalid template expression {expression:?}"))?;
                let hex = palette
                    .for_mode(mode)
                    .role(role)
                    .ok_or_else(|| format!("unknown color role {role:?}"))?;
                let color = Color::from_hex(hex)
                    .ok_or_else(|| format!("invalid color in role {role:?}"))?;
                let Color { r, g, b, .. } = color;
                let value = match format {
                    "hex" => color.to_hex_rgb(),
                    "hex_stripped" => color.to_hex_bare(),
                    "rgb" => format!("rgb({r}, {g}, {b})"),
                    _ => {
                        let alpha = format
                            .strip_prefix("rgba(")
                            .and_then(|value| value.strip_suffix(')'))
                            .and_then(|value| value.trim().parse::<f64>().ok())
                            .filter(|value| (0.0..=1.0).contains(value))
                            .ok_or_else(|| format!("invalid color format {format:?}"))?;
                        format!("rgba({r}, {g}, {b}, {alpha})")
                    }
                };
                output.push_str(&value);
            }
        }
        remaining = rest;
    }
    output.push_str(remaining);
    Ok(output)
}

pub(crate) fn builtin(
    id: &str,
    config_home: &Path,
    palette: &ResolvedPalette,
    mode: ThemeMode,
) -> Result<Option<(PathBuf, String)>, String> {
    let paths = ThemePaths::from_config_home(config_home);
    let colors = palette.for_mode(mode);
    let data = match id {
        "hyprland" => (paths.hyprland, render_hyprland_lua(colors).0),
        "foot" => (paths.foot, render_foot_theme(palette, mode)),
        "gtk3" => (paths.gtk3, render_gtk_css(colors)),
        "gtk4" => (paths.gtk4, render_gtk_css(colors)),
        "btop" => (paths.btop, render_btop_theme(colors)),
        "kitty" => (
            config_home.join("kitty/kaze-shell.conf"),
            kitty(&colors.terminal),
        ),
        "alacritty" => (
            config_home.join("alacritty/kaze-shell.toml"),
            alacritty(&colors.terminal),
        ),
        _ => {
            let (path, body) = match id {
                "yazi" => ("yazi/theme.toml", YAZI),
                "zathura" => ("zathura/kaze-shell.rc", ZATHURA),
                "imv" => ("imv/kaze-shell.conf", IMV),
                "fuzzel" => ("fuzzel/kaze-shell.ini", FUZZEL),
                _ => return Ok(None),
            };
            (
                config_home.join(path),
                render_template(body, palette, mode)?,
            )
        }
    };
    Ok(Some(data))
}

const YAZI: &str = r#"# Generated by kaze-shell
[mgr]
cwd = { fg = "{{primary.hex}}", bold = true }
hovered = { fg = "{{on_primary_container.hex}}", bg = "{{primary_container.hex}}" }
find_keyword = { fg = "{{tertiary.hex}}", underline = true }
border_style = { fg = "{{outline.hex}}" }

[tabs]
active = { fg = "{{on_primary.hex}}", bg = "{{primary.hex}}", bold = true }
inactive = { fg = "{{on_surface_variant.hex}}", bg = "{{surface_container.hex}}" }

[status]
overall = { fg = "{{on_surface.hex}}", bg = "{{surface_container.hex}}" }
"#;

const ZATHURA: &str = r#"# Generated by kaze-shell
set default-bg "{{surface.hex}}"
set default-fg "{{on_surface.hex}}"
set statusbar-bg "{{surface_container.hex}}"
set statusbar-fg "{{on_surface.hex}}"
set inputbar-bg "{{surface_container.hex}}"
set inputbar-fg "{{on_surface.hex}}"
set completion-highlight-bg "{{primary_container.hex}}"
set completion-highlight-fg "{{on_primary_container.hex}}"
set recolor-lightcolor "{{surface.hex}}"
set recolor-darkcolor "{{on_surface.hex}}"
"#;

const IMV: &str = "# Generated by kaze-shell\n[options]\nbackground = {{surface.hex_stripped}}\noverlay_text_color = {{on_surface.hex_stripped}}\noverlay_background_color = {{surface_container.hex_stripped}}\n";

const FUZZEL: &str = "# Generated by kaze-shell\n[colors]\nbackground={{surface.hex_stripped}}ff\ntext={{on_surface.hex_stripped}}ff\nmatch={{primary.hex_stripped}}ff\nselection={{primary_container.hex_stripped}}ff\nselection-text={{on_primary_container.hex_stripped}}ff\nselection-match={{tertiary.hex_stripped}}ff\nborder={{outline.hex_stripped}}ff\n";

fn ansi(terminal: &TerminalColors) -> [&str; 16] {
    [
        &terminal.black,
        &terminal.red,
        &terminal.green,
        &terminal.yellow,
        &terminal.blue,
        &terminal.magenta,
        &terminal.cyan,
        &terminal.white,
        &terminal.bright_black,
        &terminal.bright_red,
        &terminal.bright_green,
        &terminal.bright_yellow,
        &terminal.bright_blue,
        &terminal.bright_magenta,
        &terminal.bright_cyan,
        &terminal.bright_white,
    ]
}

fn kitty(terminal: &TerminalColors) -> String {
    use std::fmt::Write;
    let mut theme = format!(
        "# Generated by kaze-shell\nforeground {}\nbackground {}\nselection_foreground {}\nselection_background {}\ncursor {}\ncursor_text_color {}\n",
        terminal.foreground, terminal.background, terminal.selection_fg, terminal.selection_bg,
        terminal.cursor, terminal.cursor_text
    );
    for (index, color) in ansi(terminal).into_iter().enumerate() {
        let _ = writeln!(theme, "color{index} {color}");
    }
    theme
}

fn alacritty(terminal: &TerminalColors) -> String {
    use std::fmt::Write;
    let mut theme = format!(
        "# Generated by kaze-shell\n[colors.primary]\nforeground = {:?}\nbackground = {:?}\n[colors.selection]\ntext = {:?}\nbackground = {:?}\n[colors.cursor]\ntext = {:?}\ncursor = {:?}\n",
        terminal.foreground, terminal.background, terminal.selection_fg, terminal.selection_bg,
        terminal.cursor_text, terminal.cursor
    );
    let names = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    let colors = ansi(terminal);
    let (banks, _) = colors.as_chunks::<8>();
    for (section, colors) in ["normal", "bright"].into_iter().zip(banks) {
        let _ = writeln!(theme, "[colors.{section}]");
        for (name, color) in names.into_iter().zip(colors) {
            let _ = writeln!(theme, "{name} = {color:?}");
        }
    }
    theme
}
