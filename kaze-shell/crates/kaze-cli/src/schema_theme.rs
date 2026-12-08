use crate::schema::{Command, Flag, Positional};

pub fn theme_command() -> Command {
    Command { name: "theme", summary: "Generate a color palette from an image", details: "Generate a color palette from an image. Material You and custom\nschemes produce very different results.", flags: vec![
        Flag { long_name: "--scheme", value_name: "<name>", description: "Color generation scheme", default_value: "m3-tonal-spot", ..Default::default() },
        Flag { long_name: "--dark", description: "Emit only the dark variant", ..Default::default() },
        Flag { long_name: "--light", description: "Emit only the light variant", ..Default::default() },
        Flag { long_name: "--both", description: "Emit both variants under dark/light keys", ..Default::default() },
        Flag { long_name: "--pure-black", description: "Re-anchor the dark surface ramp to true black (OLED)", ..Default::default() },
        Flag { long_name: "--terminal-colors", value_name: "<style>", description: "ANSI colors from the palette, or standard hues", choices: &["palette", "standard"], default_value: "palette", ..Default::default() },
        Flag { long_name: "--theme-json", value_name: "<file>", description: "Load precomputed dark/light token maps from JSON", ..Default::default() },
        Flag { short_name: "-o", value_name: "<file>", description: "Write JSON to file instead of stdout", ..Default::default() },
        Flag { long_name: "--render", short_name: "-r", value_name: "<in:out>", description: "Render a template file to an output path", repeatable: true, ..Default::default() },
        Flag { long_name: "--config", short_name: "-c", value_name: "<file>", description: "Process a TOML template config file", ..Default::default() },
        Flag { long_name: "--builtin-config", description: "Process the shipped built-in template catalog", ..Default::default() },
        Flag { long_name: "--list-templates", description: "List built-in, cached community, and configured user templates", ..Default::default() },
        Flag { long_name: "--default-mode", value_name: "<mode>", description: "Template default mode", choices: &["dark", "light"], default_value: "dark", ..Default::default() },
    ], positionals: vec![Positional { name: "image", description: "Image used to generate the palette", ..Default::default() }], ..Default::default() }
}
