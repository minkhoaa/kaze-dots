use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use kaze_core::util::file_utils::expand_user_path;
use serde_json::Value;

use crate::color::Color;
use crate::fixed_palette::{apply_standard_terminal_colors, synthesize_terminal_palette_tokens};
use crate::fixed_palette_json::{expand_cli_fixed_mode, palette_json_version};
use crate::image_loader::load_and_resize;
use crate::json_output::{to_json, Variant};
use crate::palette::{GeneratedPalette, TokenMap};
use crate::palette_generator::generate;
use crate::palette_transform::apply_pure_black_dark;
use crate::scheme::{scheme_from_str, scheme_to_str, Scheme, SCHEME_NAMES};
use crate::template_engine::{create_context, RenderOptions};

const HELP: &str = "Usage: kaze-shell theme [image] [options]\n\nGenerate a color palette from an image or render templates from an existing palette.\n\n  --scheme <name>              Color generation scheme (default: m3-tonal-spot)\n  --dark | --light | --both    Palette variants to emit (default: dark)\n  --pure-black                 Re-anchor the dark surfaces to true black\n  --terminal-colors <style>    palette or standard (default: palette)\n  --theme-json <file>          Read an existing palette instead of generating it\n  -o <file>                    Write palette JSON to a file\n  -r, --render <in:out>        Render a template (repeatable)\n  -c, --config <file>          Process a TOML template config\n  --builtin-config             Process the built-in template catalog\n  --list-templates             List available templates\n  --default-mode <mode>        dark or light (default: dark)\n  -h, --help                   Show this help\n";

pub struct CliPaths {
    pub builtin_templates: PathBuf,
    pub community_cache: PathBuf,
    pub config: toml::Table,
}

struct Args<'a> {
    help: bool,
    image: Option<&'a str>,
    theme_json: Option<&'a str>,
    scheme: Scheme,
    variant: Variant,
    pure_black: bool,
    standard_terminal: bool,
    output: Option<&'a str>,
    config: Option<&'a str>,
    builtin_config: bool,
    list_templates: bool,
    default_mode: &'a str,
    render: Vec<&'a str>,
}

fn choice_error(value: &str, name: &str, choices: &[&str]) -> String {
    format!(
        "invalid value '{value}' for {name} (expected {})",
        choices.join(", ")
    )
}

fn parse<'a>(args: &'a [impl AsRef<str>]) -> Result<Args<'a>, String> {
    let mut parsed = Args {
        help: false,
        image: None,
        theme_json: None,
        scheme: Scheme::TonalSpot,
        variant: Variant::Dark,
        pure_black: false,
        standard_terminal: false,
        output: None,
        config: None,
        builtin_config: false,
        list_templates: false,
        default_mode: "dark",
        render: Vec::new(),
    };
    let mut tokens = args.iter().map(AsRef::as_ref);
    while let Some(token) = tokens.next() {
        if !token.starts_with('-') || token == "-" {
            if parsed.image.replace(token).is_some() {
                return Err(format!("unexpected argument: {token}"));
            }
            continue;
        }
        let (flag, inline) = if token.starts_with("--") {
            token
                .split_once('=')
                .map_or((token, None), |(name, value)| (name, Some(value)))
        } else {
            (token, None)
        };
        let mut value = || {
            inline
                .or_else(|| tokens.next())
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match flag {
            "-h" | "--help" if inline.is_none() => {
                parsed.help = true;
                break;
            }
            "--dark" if inline.is_none() => parsed.variant = Variant::Dark,
            "--light" if inline.is_none() => parsed.variant = Variant::Light,
            "--both" if inline.is_none() => parsed.variant = Variant::Both,
            "--pure-black" if inline.is_none() => parsed.pure_black = true,
            "--builtin-config" if inline.is_none() => parsed.builtin_config = true,
            "--list-templates" if inline.is_none() => parsed.list_templates = true,
            "--scheme" => {
                let selected = value()?;
                parsed.scheme = scheme_from_str(selected)
                    .ok_or_else(|| choice_error(selected, "<name>", &SCHEME_NAMES))?;
            }
            "--terminal-colors" => match value()? {
                "palette" => parsed.standard_terminal = false,
                "standard" => parsed.standard_terminal = true,
                other => return Err(choice_error(other, "<style>", &["palette", "standard"])),
            },
            "--default-mode" => match value()? {
                mode @ ("dark" | "light") => parsed.default_mode = mode,
                other => return Err(choice_error(other, "<mode>", &["dark", "light"])),
            },
            "--theme-json" => parsed.theme_json = Some(value()?),
            "-o" => parsed.output = Some(value()?),
            "-c" | "--config" => parsed.config = Some(value()?),
            "-r" | "--render" => parsed.render.push(value()?),
            _ => return Err(format!("unknown argument: {token}")),
        }
    }
    Ok(parsed)
}

fn parse_tokens(value: &Value) -> TokenMap {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| {
            let color = Color::from_hex(value.as_str()?).ok()?;
            Some((name.clone(), color.to_argb()))
        })
        .collect()
}

pub fn parse_theme_json(root: &Value) -> Result<GeneratedPalette, String> {
    let versioned = root.get("version").is_some();
    let fixed = |value: &Value| value.is_object() && (versioned || value.get("mPrimary").is_some());
    let load = |value: Option<&Value>, dark| match value {
        Some(value) if fixed(value) => {
            expand_cli_fixed_mode(value, palette_json_version(root)?, dark)
        }
        Some(value) => Ok(parse_tokens(value)),
        None => Ok(TokenMap::new()),
    };
    let mut palette = if root.get("dark").is_some() || root.get("light").is_some() {
        GeneratedPalette {
            dark: load(root.get("dark"), true)?,
            light: load(root.get("light"), false)?,
        }
    } else {
        GeneratedPalette {
            dark: load(Some(root), true)?,
            light: load(fixed(root).then_some(root), false)?,
        }
    };
    if palette.dark.is_empty() && palette.light.is_empty() {
        return Err("theme json contained no token maps".into());
    }
    synthesize_terminal_palette_tokens(&mut palette);
    Ok(palette)
}

pub fn load_theme_json(path: &Path) -> Result<GeneratedPalette, String> {
    let file = fs::File::open(path).map_err(|e| format!("cannot open theme json: {e}"))?;
    let value = serde_json::from_reader(io::BufReader::new(file)).map_err(|e| e.to_string())?;
    parse_theme_json(&value)
}

#[derive(Default)]
struct ListEntry {
    id: String,
    category: String,
    name: String,
}

impl ListEntry {
    fn new(id: &str, category: &str, name: &str) -> Self {
        Self {
            id: id.into(),
            category: category.into(),
            name: if name.is_empty() { id } else { name }.into(),
        }
    }
}

fn print_group(
    out: &mut impl Write,
    title: &str,
    mut entries: Vec<ListEntry>,
    printed: &mut bool,
) -> io::Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    entries.sort_by(|a, b| (&a.category, &a.id, &a.name).cmp(&(&b.category, &b.id, &b.name)));
    if *printed {
        writeln!(out)?;
    }
    *printed = true;
    writeln!(out, "{title}")?;
    let i = entries
        .iter()
        .map(|e| e.id.chars().count())
        .max()
        .unwrap_or_default()
        .max(2);
    let c = entries
        .iter()
        .map(|e| e.category.chars().count())
        .max()
        .unwrap_or_default()
        .max(8);
    writeln!(out, "  {:i$}  {:c$}  Name", "ID", "Category")?;
    for e in entries {
        let category = if e.category.is_empty() {
            "-"
        } else {
            &e.category
        };
        writeln!(out, "  {:i$}  {:c$}  {}", e.id, category, e.name)?;
    }
    Ok(())
}

fn read_config(path: &Path) -> Result<toml::Table, String> {
    fs::read_to_string(path)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e: toml::de::Error| e.to_string())
}

fn list_templates(
    paths: &CliPaths,
    config: Option<&str>,
    out: &mut impl Write,
) -> Result<(), String> {
    let builtins: Vec<_> =
        crate::builtin_templates::load_builtin_template_info(&paths.builtin_templates)
            .unwrap_or_default()
            .into_iter()
            .map(|e| ListEntry::new(&e.id, &e.category, &e.name))
            .collect();
    let community = crate::community_templates::available_templates_from(&paths.community_cache)
        .into_iter()
        .map(|e| ListEntry::new(&e.id, &e.category, &e.display_name))
        .collect();
    let (title, user) = if let Some(path) = config {
        let path = expand_user_path(path);
        let root = read_config(&path)
            .map_err(|e| format!("failed to load template config {}: {e}", path.display()))?;
        let catalog = root.get("catalog").and_then(toml::Value::as_table);
        let user = root
            .get("templates")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
            .filter(|(_, v)| v.is_table())
            .map(|(id, _)| {
                let field = |key| {
                    catalog
                        .and_then(|c| c.get(id))
                        .and_then(|e| e.get(key))
                        .and_then(toml::Value::as_str)
                        .unwrap_or_default()
                };
                ListEntry::new(id, field("category"), field("name"))
            })
            .collect();
        (
            format!(
                "Template config ({})",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            user,
        )
    } else {
        let user = paths
            .config
            .get("theme")
            .and_then(|v| v.get("templates"))
            .and_then(|v| v.get("user"))
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.get("id")?.as_str())
            .map(|id| ListEntry::new(id, "user", id))
            .collect();
        ("User templates".to_owned(), user)
    };
    let mut printed = false;
    if builtins.is_empty() {
        writeln!(out, "Built-in templates").map_err(|e| e.to_string())?;
        printed = true;
    } else {
        print_group(out, "Built-in templates", builtins, &mut printed)
            .map_err(|e| e.to_string())?;
    }
    print_group(out, "Community templates (cached)", community, &mut printed)
        .and_then(|()| print_group(out, &title, user, &mut printed))
        .and_then(|()| {
            if printed {
                Ok(())
            } else {
                writeln!(out, "No templates found.")
            }
        })
        .map_err(|e| e.to_string())
}

fn execute(args: Args<'_>, paths: &CliPaths, out: &mut impl Write) -> Result<(), String> {
    if args.help {
        return out.write_all(HELP.as_bytes()).map_err(|e| e.to_string());
    }
    if args.list_templates {
        return list_templates(paths, args.config, out);
    }
    let config = match (args.builtin_config, args.config) {
        (true, Some(_)) => return Err("--builtin-config cannot be combined with --config".into()),
        (true, None) => Some(paths.builtin_templates.clone()),
        (false, path) => path.map(expand_user_path),
    };
    let mut palette = match (args.theme_json, args.image) {
        (Some(path), _) => load_theme_json(&expand_user_path(path))
            .map_err(|e| format!("failed to load theme json: {e}"))?,
        (None, Some(path)) => {
            let image = load_and_resize(path, args.scheme)
                .map_err(|e| format!("failed to load image: {e}"))?;
            generate(&image.rgb, args.scheme)
                .map_err(|e| format!("palette generation failed: {e}"))?
        }
        (None, None) => {
            return Err(
                "theme requires an image path or --theme-json (try: kaze-shell theme --help)"
                    .into(),
            )
        }
    };
    if args.standard_terminal && args.theme_json.is_none() {
        apply_standard_terminal_colors(&mut palette);
    }
    if args.pure_black {
        apply_pure_black_dark(&mut palette);
    }
    let render = !args.render.is_empty() || config.is_some();
    if args.output.is_some() || !render {
        let json = to_json(&palette, args.scheme, args.variant).map_err(|e| e.to_string())?;
        if let Some(path) = args.output {
            let mut file = fs::File::create(path)
                .map_err(|e| format!("cannot open output file: {path}: {e}"))?;
            writeln!(file, "{json}").map_err(|e| e.to_string())?;
        } else {
            writeln!(out, "{json}").map_err(|e| e.to_string())?;
        }
    }
    if !render {
        return Ok(());
    }
    let scheme = scheme_to_str(args.scheme);
    let mut engine = create_context(
        &palette,
        RenderOptions {
            image_path: args.image.unwrap_or_default().into(),
            default_mode: args.default_mode.into(),
            scheme_type: scheme.strip_prefix("m3-").unwrap_or(scheme).into(),
            config_table: Some(paths.config.clone()),
            ..RenderOptions::default()
        },
    );
    let config = config
        .map(|path| {
            let root = read_config(&path)
                .map_err(|e| format!("failed to parse template config {}: {e}", path.display()))?;
            engine
                .apply_custom_colors(&root)
                .map_err(|e| e.to_string())?;
            Ok::<_, String>((root, path))
        })
        .transpose()?;
    for spec in args.render {
        let (input, output) = spec
            .split_once(':')
            .ok_or_else(|| format!("invalid render spec (expected input:output): {spec}"))?;
        engine
            .render_file(&expand_user_path(input), &expand_user_path(output))
            .map_err(|e| format!("failed to render template {input}: {e}"))?;
    }
    if let Some((root, path)) = config {
        if !engine.process_config_templates(&root, &path) {
            return Err(format!("failed to process templates in {}", path.display()));
        }
    }
    Ok(())
}

pub fn default_builtin_templates_path() -> PathBuf {
    kaze_core::core::resource_paths::asset_path("templates/builtin.toml")
}

pub fn run_cli(
    args: &[impl AsRef<str>],
    paths: &CliPaths,
    mut stdout: impl Write,
    mut stderr: impl Write,
) -> i32 {
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(error) => {
            let _ = writeln!(
                stderr,
                "error: {error}\nRun 'kaze-shell theme --help' for usage."
            );
            return 1;
        }
    };
    let builtin_templates = if !parsed.help && (parsed.builtin_config || parsed.list_templates) {
        if paths.builtin_templates.as_os_str().is_empty() {
            default_builtin_templates_path()
        } else {
            paths.builtin_templates.clone()
        }
    } else {
        paths.builtin_templates.clone()
    };
    let effective_paths = CliPaths {
        builtin_templates,
        community_cache: paths.community_cache.clone(),
        config: paths.config.clone(),
    };
    match execute(parsed, &effective_paths, &mut stdout) {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(stderr, "error: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_direct_and_config_outputs_from_theme_json() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let theme = dir.path().join("theme.json");
        let config = dir.path().join("templates.toml");
        let input = dir.path().join("input");
        let direct = dir.path().join("direct");
        fs::write(&theme, r##"{"dark":{"primary":"#123abc"}}"##)?;
        fs::write(&input, "{{colors.primary.default.hex}}\n")?;
        fs::write(
            &config,
            r##"
[templates.test]
input_path = 'input'
output_path = 'static'
output_path_dynamic = 'printf "# ignored\ndynamic\n"'
"##,
        )?;
        let paths = CliPaths {
            builtin_templates: config,
            community_cache: dir.path().join("cache"),
            config: toml::Table::new(),
        };
        let spec = format!("{}:{}", input.display(), direct.display());
        let mut stderr = Vec::new();
        let result = run_cli(
            &[
                "--theme-json",
                &theme.to_string_lossy(),
                "--render",
                &spec,
                "--builtin-config",
            ],
            &paths,
            Vec::new(),
            &mut stderr,
        );
        assert_eq!(result, 0, "{}", String::from_utf8_lossy(&stderr));
        for output in [
            direct,
            dir.path().join("static"),
            dir.path().join("dynamic"),
        ] {
            assert_eq!(fs::read_to_string(output)?, "#123abc\n");
        }
        Ok(())
    }
}
