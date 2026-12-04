use std::fmt::{self, Write as _};
use std::path::{Component, Path, PathBuf};

use toml::{Table, Value};

use crate::config_credentials::{credential_export_mode_from_string, CredentialExportMode};
use crate::schema::{Diagnostics, Severity};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CliOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CliOutput {
    fn success(stdout: String) -> Self {
        Self {
            stdout,
            ..Self::default()
        }
    }

    fn failure(message: &str) -> Self {
        Self {
            code: 1,
            stderr: format!("error: {message}\n"),
            ..Self::default()
        }
    }

    fn usage_error(command: &str, message: &str) -> Self {
        Self {
            code: 1,
            stderr: format!("error: {message}\nRun '{command} --help' for usage.\n"),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathKind {
    Missing,
    File,
    Directory,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValidationTarget<'a> {
    Active,
    File(&'a Path),
    Directory(&'a Path),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportMode {
    Merged,
    Full,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OutputColor {
    pub stdout: bool,
    pub stderr: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingControl {
    pub advanced: bool,
    pub passes_visibility: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsSection {
    pub id: String,
    pub controls: Vec<SettingControl>,
}

pub trait CliBackend {
    fn path_kind(&mut self, path: &Path) -> Result<PathKind, String>;
    fn validate(&mut self, target: ValidationTarget<'_>) -> Diagnostics;
    fn export(
        &mut self,
        mode: ExportMode,
        credentials: CredentialExportMode,
    ) -> Result<Table, String>;
    fn settings_sections(&mut self) -> Result<Vec<SettingsSection>, String>;
    fn current_dir(&mut self) -> Result<PathBuf, String>;
    fn read_text(&mut self, path: &Path) -> Result<String, String>;
    fn create_dir_all(&mut self, path: &Path) -> Result<(), String>;
    fn remove_tree_if_exists(&mut self, path: &Path) -> Result<(), String>;
    fn write_text(&mut self, path: &Path, content: &str) -> Result<(), String>;

    fn output_color(&self) -> OutputColor {
        OutputColor::default()
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Command {
    Validate,
    Export,
    SettingsCount,
    ReplayReport,
}

impl Command {
    fn help(self) -> &'static str {
        match self {
            Self::Validate => "\
Usage: kaze-shell config validate [path]

With no path, validates the merged configuration the way the shell loads it:
  - every *.toml in the active config dir, then
  - the state-dir settings.toml overrides.

With a directory path, validates only that directory's *.toml files.
With a file path, validates only that file.

Reports TOML syntax errors, unknown sections/settings, and bad values
(wrong type, out-of-range, invalid enum/color). Exits 1 if any error is found.

Arguments:
  [path]  Config file or directory; defaults to the active config

Options:
  -h, --help  Show this help message
",
            Self::Export => "\
Usage: kaze-shell config export [mode] [options]

Prints TOML to stdout from the same config stack used by the shell:
  - every *.toml in the active config dir, then
  - the state-dir settings.toml overrides.

Modes:
  merged  Export merged user config only (default)
  full    Export full effective config, including built-in defaults

--credentials controls values that can hold credentials: calendar account
server_url, git plugin source location, and plugin settings marked secret.
  keep   Print them as configured (default)
  omit   Leave the keys out
  blank  Keep the keys with empty values

Arguments:
  [mode]  Export mode (default: merged)

Options:
      --credentials <mode>  keep, omit, or blank credential values (default: keep)
  -h, --help                Show this help message
",
            Self::SettingsCount => "\
Usage: kaze-shell config settings-count

Counts one Settings UI row/control per SettingEntry: toggles, sliders, lists,
and pickers. Dropdown options and SettingsWindow-only action buttons are not
counted separately.

Options:
  -h, --help  Show this help message
",
            Self::ReplayReport => "\
Usage: kaze-shell config replay-report <report.toml> [options]

Reconstruct config-home/kaze-shell and state-home/kaze-shell from a support report.

With --flattened, reconstruct a single config-home/kaze-shell/config.toml from the report's merged config.

Arguments:
  <report.toml>  Support report to replay

Options:
      --target <dir>  Directory where replay files are written
      --flattened     Write only merged_config.content as config.toml
      --force         Remove an existing target directory before writing
  -h, --help          Show this help message
",
        }
    }
}

fn config_help() -> String {
    format!(
        "\
Usage: kaze-shell config <command>

Commands:
  {:<52}  Print the active config as TOML
  {:<52}  Reconstruct config and state from a support report
  {:<52}  Count Settings UI controls
  {:<52}  Check config validity

Options:
  -h, --help  Show this help message
",
        "export [mode] [options]",
        "replay-report <report.toml> --target <dir> [options]",
        "settings-count",
        "validate [path]",
    )
}

struct ReplayOptions<'a> {
    report: &'a Path,
    target: &'a Path,
    flattened: bool,
    force: bool,
}

enum Invocation<'a> {
    Validate(Option<&'a Path>),
    Export(ExportMode, CredentialExportMode),
    SettingsCount,
    ReplayReport(ReplayOptions<'a>),
}

fn is_help(token: &str) -> bool {
    matches!(token, "-h" | "--help")
}

fn option_value<'a>(
    args: &mut impl Iterator<Item = &'a str>,
    inline: Option<&'a str>,
    flag: &str,
) -> Result<&'a str, String> {
    inline
        .or_else(|| args.next())
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn parse<'a>(command: Command, args: &[&'a str]) -> Result<Option<Invocation<'a>>, String> {
    let mut args = args.iter().copied();
    let mut positional = None;
    let mut export_mode = ExportMode::Merged;
    let mut credentials = CredentialExportMode::Keep;
    let mut target = None;
    let mut flattened = false;
    let mut force = false;

    while let Some(token) = args.next() {
        if is_help(token) {
            return Ok(None);
        }
        if token.len() > 1 && token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(flag, value)| (flag, Some(value)));
            match (command, flag, inline) {
                (Command::Export, "--credentials", inline) => {
                    let value = option_value(&mut args, inline, flag)?;
                    credentials = credential_export_mode_from_string(value).ok_or_else(|| {
                        format!("invalid value '{value}' for <mode> (expected keep, omit, blank)")
                    })?;
                }
                (Command::ReplayReport, "--target", inline) => {
                    target = Some(option_value(&mut args, inline, flag)?);
                }
                (Command::ReplayReport, "--flattened", None) => flattened = true,
                (Command::ReplayReport, "--force", None) => force = true,
                _ => return Err(format!("unknown argument: {token}")),
            }
            continue;
        }
        if positional.is_some() || command == Command::SettingsCount {
            return Err(format!("unexpected argument: {token}"));
        }
        if command == Command::Export {
            export_mode = match token {
                "merged" => ExportMode::Merged,
                "full" => ExportMode::Full,
                _ => {
                    return Err(format!(
                        "invalid value '{token}' for <mode> (expected merged, full)"
                    ));
                }
            };
        }
        positional = Some(token);
    }

    Ok(Some(match command {
        Command::Validate => {
            Invocation::Validate(positional.filter(|path| !path.is_empty()).map(Path::new))
        }
        Command::Export => Invocation::Export(export_mode, credentials),
        Command::SettingsCount => Invocation::SettingsCount,
        Command::ReplayReport => {
            let report = positional.ok_or("missing required argument <report.toml>")?;
            let target = target.ok_or("missing required flag --target")?;
            if target.is_empty() {
                return Err("--target requires a non-empty directory".into());
            }
            Invocation::ReplayReport(ReplayOptions {
                report: Path::new(report),
                target: Path::new(target),
                flattened,
                force,
            })
        }
    }))
}

pub fn run_cli(argv0: &str, args_after_config: &[&str], backend: &mut dyn CliBackend) -> CliOutput {
    let Some((&name, args)) = args_after_config.split_first() else {
        return CliOutput {
            code: 1,
            stdout: config_help(),
            ..CliOutput::default()
        };
    };
    let command = match name {
        "validate" => Command::Validate,
        "export" => Command::Export,
        "settings-count" => Command::SettingsCount,
        "replay-report" => Command::ReplayReport,
        name if is_help(name) => return CliOutput::success(config_help()),
        _ => {
            return CliOutput::usage_error("kaze-shell config", &format!("unknown command: {name}"))
        }
    };
    let invocation = match parse(command, args) {
        Ok(Some(invocation)) => invocation,
        Ok(None) => return CliOutput::success(command.help().to_owned()),
        Err(error) => return CliOutput::usage_error(&format!("kaze-shell config {name}"), &error),
    };

    let result = match invocation {
        Invocation::Validate(path) => validate(backend, path),
        Invocation::Export(mode, credentials) => {
            export(backend, mode, credentials).map(CliOutput::success)
        }
        Invocation::SettingsCount => backend
            .settings_sections()
            .map(|sections| CliOutput::success(settings_count(&sections))),
        Invocation::ReplayReport(options) => {
            replay_report(backend, argv0, options).map(CliOutput::success)
        }
    };
    match result {
        Ok(output) => output,
        Err(error) => CliOutput::failure(&error),
    }
}

fn export(
    backend: &mut dyn CliBackend,
    mode: ExportMode,
    credentials: CredentialExportMode,
) -> Result<String, String> {
    let table = backend.export(mode, credentials)?;
    let mut content = toml::to_string_pretty(&table)
        .map_err(|error| format!("failed to encode configuration: {error}"))?;
    if !content.ends_with('\n') {
        content.push('\n');
    }
    Ok(content)
}

fn validate(backend: &mut dyn CliBackend, path: Option<&Path>) -> Result<CliOutput, String> {
    let target = if let Some(path) = path {
        match backend
            .path_kind(path)
            .map_err(|error| format!("failed to inspect {}: {error}", path.display()))?
        {
            PathKind::File => ValidationTarget::File(path),
            PathKind::Directory => ValidationTarget::Directory(path),
            PathKind::Missing => {
                return Err(format!(
                    "failed to inspect {}: No such file or directory",
                    path.display()
                ));
            }
            PathKind::Other => {
                return Err(format!(
                    "path is not a regular file or directory: {}",
                    path.display()
                ));
            }
        }
    } else {
        ValidationTarget::Active
    };
    let diagnostics = backend.validate(target);
    Ok(render_diagnostics(&diagnostics, backend.output_color()))
}

fn color_style(enabled: bool, color: &'static str) -> (&'static str, &'static str) {
    if enabled {
        (color, "\x1b[0m")
    } else {
        ("", "")
    }
}

fn render_diagnostics(diagnostics: &Diagnostics, colors: OutputColor) -> CliOutput {
    let mut output = CliOutput::default();
    let red = color_style(colors.stderr, "\x1b[31m");
    let yellow = color_style(colors.stdout, "\x1b[33m");
    let mut errors = 0;
    let mut warnings = 0;
    for entry in &diagnostics.entries {
        let (stream, tag, (color, reset)) = match entry.severity {
            Severity::Error => {
                errors += 1;
                (&mut output.stderr, "ERROR", red)
            }
            Severity::Warning => {
                warnings += 1;
                (&mut output.stdout, "WARN ", yellow)
            }
        };
        let _ = write!(stream, "{color}{tag}{reset} ");
        if entry.origin.valid() {
            let _ = write!(
                stream,
                "{}:{}:{}: ",
                entry.origin.file, entry.origin.line, entry.origin.column
            );
        }
        let _ = writeln!(stream, "{}: {}", entry.path, entry.message);
    }

    if errors > 0 {
        let (color, reset) = red;
        output.code = 1;
        let _ = writeln!(
            output.stderr,
            "\n{color}\u{2717} Config is invalid{reset} ({errors} error(s), {warnings} warning(s))"
        );
    } else {
        let (color, reset) = color_style(colors.stdout, "\x1b[32m");
        if warnings > 0 {
            let _ = writeln!(
                output.stdout,
                "\n{color}\u{2713} Config is valid{reset} ({warnings} warning(s))"
            );
        } else {
            let _ = writeln!(output.stdout, "{color}\u{2713} Config is valid{reset}");
        }
    }
    output
}

fn settings_count(sections: &[SettingsSection]) -> String {
    let mut total = 0;
    let mut visible_normal = 0;
    let mut visible_advanced = 0;
    let mut advanced_marked = 0;
    let mut section_counts = Vec::with_capacity(sections.len());
    for section in sections
        .iter()
        .filter(|section| !section.controls.is_empty())
    {
        let section_total = section.controls.len();
        let mut normal = 0;
        let mut advanced = 0;
        for control in &section.controls {
            advanced_marked += control.advanced as usize;
            if control.passes_visibility {
                advanced += 1;
                normal += (!control.advanced) as usize;
            }
        }
        total += section_total;
        visible_normal += normal;
        visible_advanced += advanced;
        section_counts.push((section.id.as_str(), section_total, normal, advanced));
    }

    let mut output = format!(
        "\
Settings controls
Unit: one SettingEntry row/control. Dropdown options are not counted.
Runtime action buttons inserted by SettingsWindow are not counted.

Other totals
  total registry controls:       {total}
  visible with Advanced off:     {visible_normal}
  visible with Advanced on:      {visible_advanced}
  advanced-marked controls:      {advanced_marked}
  conditionally hidden controls: {}
  visible only with Advanced on: {}

By section
  {:<14} {:>8} {:>8} {:>8}
",
        total - visible_advanced,
        visible_advanced - visible_normal,
        "section",
        "total",
        "normal",
        "advanced",
    );
    for (id, total, normal, advanced) in section_counts {
        let _ = writeln!(output, "  {id:<14} {total:>8} {normal:>8} {advanced:>8}");
    }
    output
}

fn absolute_target(backend: &mut dyn CliBackend, target: &Path) -> Result<PathBuf, String> {
    let base;
    let path = if target.is_absolute() {
        target
    } else {
        base = backend
            .current_dir()
            .map_err(|error| format!("failed to resolve target {}: {error}", target.display()))?
            .join(target);
        &base
    };
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    Ok(normalized)
}

fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    if raw.contains('\0') || matches!(raw.rsplit(std::path::is_separator).next(), Some("" | ".")) {
        return None;
    }
    let mut normalized = PathBuf::new();
    for component in Path::new(raw).components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!normalized.as_os_str().is_empty()).then_some(normalized)
}

fn string_field<'a>(table: &'a Table, name: &str) -> Option<&'a str> {
    table.get(name).and_then(Value::as_str)
}

fn config_files(report: &Table, flattened: bool) -> Result<Vec<(PathBuf, &str)>, String> {
    if flattened {
        let content = report
            .get("merged_config")
            .and_then(Value::as_table)
            .and_then(|table| string_field(table, "content"))
            .ok_or("report has no [merged_config].content")?;
        return Ok(vec![(PathBuf::from("config.toml"), content)]);
    }

    let mut files = Vec::new();
    if let Some(sources) = report.get("config_sources").and_then(Value::as_array) {
        for source in sources.iter().filter_map(Value::as_table) {
            let Some(content) = string_field(source, "content") else {
                continue;
            };
            let relative = match string_field(source, "relative_path") {
                Some(raw) => {
                    safe_relative_path(raw).ok_or("report contains an unsafe config source path")?
                }
                None => PathBuf::from(format!("config_{}.toml", files.len())),
            };
            files.push((relative, content));
        }
    }
    Ok(files)
}

fn state_content<'a>(report: &'a Table, section: &str) -> Option<&'a str> {
    let state = report.get(section)?.as_table()?;
    if state.get("exists").and_then(Value::as_bool) == Some(false) {
        None
    } else {
        string_field(state, "content").or(Some(""))
    }
}

fn create_directory(backend: &mut dyn CliBackend, path: &Path) -> Result<(), String> {
    backend
        .create_dir_all(path)
        .map_err(|error| format!("failed to create {}: {error}", path.display()))
}

fn write_replay_file(
    backend: &mut dyn CliBackend,
    path: &Path,
    content: &str,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        create_directory(backend, parent)?;
    }
    backend
        .write_text(path, content)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))
}

fn replay_report(
    backend: &mut dyn CliBackend,
    argv0: &str,
    options: ReplayOptions<'_>,
) -> Result<String, String> {
    let text = backend
        .read_text(options.report)
        .map_err(|error| format!("failed to parse report: {error}"))?;
    let report: Table = text
        .parse()
        .map_err(|error| format!("failed to parse report: {error}"))?;
    let target = absolute_target(backend, options.target)?;
    if !options.force
        && backend
            .path_kind(&target)
            .map_err(|error| format!("failed to inspect {}: {error}", target.display()))?
            != PathKind::Missing
    {
        return Err(format!(
            "target already exists; pass --force to replace it: {}",
            target.display()
        ));
    }
    let files = config_files(&report, options.flattened)?;
    backend
        .create_dir_all(&target)
        .map_err(|error| format!("failed to create target {}: {error}", target.display()))?;

    let config_home = target.join("config-home");
    let state_home = target.join("state-home");
    if options.force {
        for home in [&config_home, &state_home] {
            backend
                .remove_tree_if_exists(home)
                .map_err(|error| format!("failed to remove {}: {error}", home.display()))?;
        }
    }

    let config_dir = config_home.join("kaze-shell");
    let state_dir = state_home.join("kaze-shell");
    for (relative, content) in files {
        write_replay_file(backend, &config_dir.join(relative), content)?;
    }
    if options.flattened {
        create_directory(backend, &state_dir)?;
    } else {
        if let Some(content) = state_content(&report, "state_settings") {
            write_replay_file(backend, &state_dir.join("settings.toml"), content)?;
        } else {
            create_directory(backend, &state_dir)?;
        }
        if let Some(content) = state_content(&report, "app_state") {
            write_replay_file(backend, &state_dir.join("state.toml"), content)?;
        }
    }

    let config_home = config_home.to_string_lossy();
    let state_home = state_home.to_string_lossy();
    Ok(format!(
        "\
Replayed support report into {}

Config home: {config_home}
State home:  {state_home}

Run with:
  KAZE_SHELL_CONFIG_HOME={} KAZE_SHELL_STATE_HOME={} {}
",
        target.display(),
        ShellQuoted(&config_home),
        ShellQuoted(&state_home),
        ShellQuoted(argv0),
    ))
}

struct ShellQuoted<'a>(&'a str);

impl fmt::Display for ShellQuoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_char('\'')?;
        for segment in self.0.split_inclusive('\'') {
            if let Some(prefix) = segment.strip_suffix('\'') {
                f.write_str(prefix)?;
                f.write_str("'\\''")?;
            } else {
                f.write_str(segment)?;
            }
        }
        f.write_char('\'')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Diagnostic, RecoveryScope, SourceOrigin};
    use std::collections::{BTreeMap, BTreeSet};

    #[derive(Default)]
    struct MemoryBackend {
        files: BTreeMap<PathBuf, String>,
        directories: BTreeSet<PathBuf>,
        other_paths: BTreeSet<PathBuf>,
        active_diagnostics: Vec<Diagnostic>,
        path_diagnostics: BTreeMap<PathBuf, Vec<Diagnostic>>,
        exports: Vec<(ExportMode, CredentialExportMode, Table)>,
        sections: Vec<SettingsSection>,
        colors: OutputColor,
    }

    impl MemoryBackend {
        fn insert_file(&mut self, path: &str, content: &str) -> Result<(), String> {
            let path = Path::new(path);
            if let Some(parent) = path.parent() {
                self.create_dir_all(parent)?;
            }
            self.write_text(path, content)
        }

        fn file(&self, path: &str) -> Option<&str> {
            self.files.get(Path::new(path)).map(String::as_str)
        }
    }

    impl CliBackend for MemoryBackend {
        fn path_kind(&mut self, path: &Path) -> Result<PathKind, String> {
            Ok(if self.files.contains_key(path) {
                PathKind::File
            } else if self.directories.contains(path) {
                PathKind::Directory
            } else if self.other_paths.contains(path) {
                PathKind::Other
            } else {
                PathKind::Missing
            })
        }

        fn validate(&mut self, target: ValidationTarget<'_>) -> Diagnostics {
            let configured = match target {
                ValidationTarget::Active => {
                    return Diagnostics {
                        entries: std::mem::take(&mut self.active_diagnostics),
                    };
                }
                ValidationTarget::File(path) if self.files.contains_key(path) => {
                    self.path_diagnostics.remove(path)
                }
                ValidationTarget::Directory(path) if self.directories.contains(path) => {
                    self.path_diagnostics.remove(path)
                }
                _ => None,
            };
            Diagnostics {
                entries: match configured {
                    Some(entries) => entries,
                    None => vec![diagnostic(Severity::Error, "input", "wrong input kind")],
                },
            }
        }

        fn export(
            &mut self,
            mode: ExportMode,
            credentials: CredentialExportMode,
        ) -> Result<Table, String> {
            let at = self
                .exports
                .iter()
                .position(|(m, c, _)| *m == mode && *c == credentials)
                .ok_or("export snapshot unavailable")?;
            Ok(self.exports.swap_remove(at).2)
        }

        fn settings_sections(&mut self) -> Result<Vec<SettingsSection>, String> {
            Ok(std::mem::take(&mut self.sections))
        }

        fn current_dir(&mut self) -> Result<PathBuf, String> {
            Ok(PathBuf::from("/work"))
        }

        fn read_text(&mut self, path: &Path) -> Result<String, String> {
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| format!("{}: No such file or directory", path.display()))
        }

        fn create_dir_all(&mut self, path: &Path) -> Result<(), String> {
            if path
                .ancestors()
                .any(|parent| self.files.contains_key(parent))
            {
                return Err("not a directory".into());
            }
            self.directories
                .extend(path.ancestors().map(Path::to_owned));
            Ok(())
        }

        fn remove_tree_if_exists(&mut self, path: &Path) -> Result<(), String> {
            self.files.retain(|file, _| !file.starts_with(path));
            self.directories.retain(|dir| !dir.starts_with(path));
            Ok(())
        }

        fn write_text(&mut self, path: &Path, content: &str) -> Result<(), String> {
            if self.directories.contains(path)
                || !path
                    .parent()
                    .is_some_and(|parent| self.directories.contains(parent))
            {
                return Err("invalid file destination".into());
            }
            self.files.insert(path.to_owned(), content.to_owned());
            Ok(())
        }

        fn output_color(&self) -> OutputColor {
            self.colors
        }
    }

    fn diagnostic(severity: Severity, path: &str, message: &str) -> Diagnostic {
        let recovery_scope = match severity {
            Severity::Warning => RecoveryScope::Advisory,
            Severity::Error => RecoveryScope::Value,
        };
        Diagnostic {
            severity,
            recovery_scope,
            code: "test".into(),
            path: path.into(),
            message: message.into(),
            owner_path: String::new(),
            origin: SourceOrigin::default(),
        }
    }

    #[test]
    fn help_and_usage_errors_have_distinct_exit_codes_and_streams() {
        let mut backend = MemoryBackend::default();
        let missing = run_cli("kaze-shell", &[], &mut backend);
        let help = run_cli("kaze-shell", &["--help"], &mut backend);
        assert_eq!(missing.code, 1);
        assert_eq!(help.code, 0);
        assert_eq!(missing.stdout, help.stdout);
        assert!(help
            .stdout
            .contains("replay-report <report.toml> --target <dir> [options]"));
        assert!(missing.stderr.is_empty());

        let help = run_cli("kaze-shell", &["replay-report", "-h"], &mut backend);
        assert_eq!(help.code, 0);
        assert!(help
            .stdout
            .starts_with("Usage: kaze-shell config replay-report"));
        assert!(help.stderr.is_empty());

        for (args, command, error) in [
            (&["missing"][..], "config", "unknown command: missing"),
            (
                &["replay-report"],
                "config replay-report",
                "missing required argument <report.toml>",
            ),
            (
                &["replay-report", "r.toml"],
                "config replay-report",
                "missing required flag --target",
            ),
            (
                &["replay-report", "r.toml", "--target"],
                "config replay-report",
                "--target requires a value",
            ),
            (
                &["replay-report", "--force", "r.toml", "--target="],
                "config replay-report",
                "--target requires a non-empty directory",
            ),
            (
                &["replay-report", "--force=true"],
                "config replay-report",
                "unknown argument: --force=true",
            ),
            (
                &["settings-count", "bar"],
                "config settings-count",
                "unexpected argument: bar",
            ),
            (
                &["export", "raw", "--help"],
                "config export",
                "invalid value 'raw' for <mode> (expected merged, full)",
            ),
            (
                &["export", "--credentials=hide"],
                "config export",
                "invalid value 'hide' for <mode> (expected keep, omit, blank)",
            ),
        ] {
            let output = run_cli("kaze-shell", args, &mut backend);
            assert_eq!(output.code, 1);
            assert!(output.stdout.is_empty());
            assert_eq!(
                output.stderr,
                format!("error: {error}\nRun 'kaze-shell {command} --help' for usage.\n")
            );
        }
    }

    #[test]
    fn validate_renders_errors_and_warnings_to_their_own_streams() {
        let mut warning = diagnostic(Severity::Warning, "shell.delay", "clamped");
        warning.origin = SourceOrigin {
            file: "override.toml".into(),
            line: 4,
            column: 2,
        };
        let mut backend = MemoryBackend {
            active_diagnostics: vec![
                warning,
                diagnostic(Severity::Error, "bar", "expected a table"),
            ],
            colors: OutputColor {
                stdout: false,
                stderr: true,
            },
            ..MemoryBackend::default()
        };
        let output = run_cli("kaze-shell", &["validate"], &mut backend);
        assert_eq!(output.code, 1);
        assert_eq!(
            output.stdout,
            "WARN  override.toml:4:2: shell.delay: clamped\n"
        );
        assert_eq!(
            output.stderr,
            "\x1b[31mERROR\x1b[0m bar: expected a table\n\n\x1b[31m\u{2717} Config is invalid\x1b[0m (1 error(s), 1 warning(s))\n"
        );
    }

    #[test]
    fn validate_handles_standalone_files_directories_and_unsupported_paths() -> Result<(), String> {
        let mut backend = MemoryBackend::default();
        backend.insert_file("/sample/config.toml", "")?;
        backend
            .path_diagnostics
            .insert(PathBuf::from("/sample/config.toml"), Vec::new());
        backend.other_paths.insert(PathBuf::from("/pipe"));
        backend.path_diagnostics.insert(
            PathBuf::from("/sample"),
            vec![diagnostic(Severity::Warning, "theme", "unknown key")],
        );
        let output = run_cli(
            "kaze-shell",
            &["validate", "/sample/config.toml"],
            &mut backend,
        );
        assert_eq!(output.code, 0);
        assert_eq!(output.stdout, "\u{2713} Config is valid\n");
        assert!(output.stderr.is_empty());

        let output = run_cli("kaze-shell", &["validate", "/sample"], &mut backend);
        assert_eq!(output.code, 0);
        assert_eq!(
            output.stdout,
            "WARN  theme: unknown key\n\n\u{2713} Config is valid (1 warning(s))\n"
        );
        assert!(output.stderr.is_empty());

        let output = run_cli("kaze-shell", &["validate", "/pipe"], &mut backend);
        assert_eq!(output.code, 1);
        assert_eq!(
            output.stderr,
            "error: path is not a regular file or directory: /pipe\n"
        );

        let output = run_cli("kaze-shell", &["validate", "/missing"], &mut backend);
        assert_eq!(output.code, 1);
        assert_eq!(
            output.stderr,
            "error: failed to inspect /missing: No such file or directory\n"
        );
        Ok(())
    }

    #[test]
    fn export_prints_the_selected_snapshot_as_toml() -> Result<(), toml::de::Error> {
        let mut backend = MemoryBackend {
            exports: vec![
                (
                    ExportMode::Merged,
                    CredentialExportMode::Keep,
                    "user_value = 7".parse()?,
                ),
                (
                    ExportMode::Full,
                    CredentialExportMode::Blank,
                    "default_value = true\nsecret = ''".parse()?,
                ),
                (ExportMode::Merged, CredentialExportMode::Omit, Table::new()),
            ],
            ..MemoryBackend::default()
        };
        let output = run_cli("kaze-shell", &["export"], &mut backend);
        assert_eq!(output.code, 0);
        assert_eq!(output.stdout, "user_value = 7\n");
        assert!(output.stderr.is_empty());

        let output = run_cli(
            "kaze-shell",
            &[
                "export",
                "--credentials=omit",
                "full",
                "--credentials",
                "blank",
            ],
            &mut backend,
        );
        let printed: Table = output.stdout.parse()?;
        assert_eq!(output.code, 0);
        assert_eq!(
            printed.get("default_value").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(printed.get("secret").and_then(Value::as_str), Some(""));

        let output = run_cli(
            "kaze-shell",
            &["export", "merged", "--credentials=omit"],
            &mut backend,
        );
        assert_eq!(output.code, 0);
        assert_eq!(output.stdout, "\n");
        Ok(())
    }

    #[test]
    fn settings_count_excludes_hidden_rows_and_preserves_section_order() {
        let mut backend = MemoryBackend {
            sections: vec![
                SettingsSection {
                    id: "shell".into(),
                    controls: vec![
                        SettingControl {
                            advanced: false,
                            passes_visibility: true,
                        },
                        SettingControl {
                            advanced: true,
                            passes_visibility: false,
                        },
                    ],
                },
                SettingsSection {
                    id: "empty".into(),
                    controls: vec![],
                },
                SettingsSection {
                    id: "bar".into(),
                    controls: vec![
                        SettingControl {
                            advanced: false,
                            passes_visibility: false,
                        },
                        SettingControl {
                            advanced: true,
                            passes_visibility: true,
                        },
                    ],
                },
            ],
            ..MemoryBackend::default()
        };
        let output = run_cli("kaze-shell", &["settings-count"], &mut backend);
        assert_eq!(output.code, 0);
        assert!(output.stderr.is_empty());
        assert!(output.stdout.contains(
            "Other totals
  total registry controls:       4
  visible with Advanced off:     1
  visible with Advanced on:      2
  advanced-marked controls:      2
  conditionally hidden controls: 2
  visible only with Advanced on: 1\n"
        ));
        assert!(output.stdout.ends_with(&format!(
            "  {:<14} {:>8} {:>8} {:>8}\n  {:<14} {:>8} {:>8} {:>8}\n",
            "shell", 2, 1, 1, "bar", 2, 0, 1,
        )));
        assert!(!output.stdout.contains("empty"));
    }

    #[test]
    fn replay_restores_ordered_sources_and_state_without_removing_unrelated_files(
    ) -> Result<(), String> {
        let mut backend = MemoryBackend::default();
        backend.insert_file(
            "/work/replay dir/config-home/kaze-shell/old.toml",
            "old config",
        )?;
        backend.insert_file(
            "/work/replay dir/state-home/kaze-shell/other.toml",
            "old state",
        )?;
        backend.insert_file("/work/replay dir/readme", "keep")?;
        backend.insert_file(
            "/report.toml",
            r#"
config_sources = [
    { relative_path = './nested/./panel.toml', content = 'system = true' },
    7,
    { relative_path = '../ignored.toml' },
    { content = 'fallback = true' },
    { relative_path = 'nested/panel.toml', content = 'user = true' },
]
[state_settings]
content = 'volume = 20'
[app_state]
exists = true
"#,
        )?;

        let output = run_cli(
            "my kaze-shell's binary",
            &[
                "replay-report",
                "/report.toml",
                "--target",
                "stage/../replay dir",
                "--force",
            ],
            &mut backend,
        );
        assert_eq!(output.code, 0, "{}", output.stderr);
        assert_eq!(
            backend.file("/work/replay dir/config-home/kaze-shell/nested/panel.toml"),
            Some("user = true")
        );
        assert_eq!(
            backend.file("/work/replay dir/config-home/kaze-shell/config_1.toml"),
            Some("fallback = true")
        );
        assert_eq!(
            backend.file("/work/replay dir/state-home/kaze-shell/settings.toml"),
            Some("volume = 20")
        );
        assert_eq!(
            backend.file("/work/replay dir/state-home/kaze-shell/state.toml"),
            Some("")
        );
        assert_eq!(
            backend.file("/work/replay dir/config-home/kaze-shell/old.toml"),
            None
        );
        assert_eq!(
            backend.file("/work/replay dir/state-home/kaze-shell/other.toml"),
            None
        );
        assert_eq!(backend.file("/work/replay dir/readme"), Some("keep"));
        assert!(output.stdout.ends_with(
            "  KAZE_SHELL_CONFIG_HOME='/work/replay dir/config-home' KAZE_SHELL_STATE_HOME='/work/replay dir/state-home' 'my kaze-shell'\\''s binary'\n"
        ));
        Ok(())
    }

    #[test]
    fn flattened_replay_writes_only_the_merged_config_and_refuses_an_existing_target(
    ) -> Result<(), String> {
        let mut backend = MemoryBackend::default();
        backend.insert_file(
            "/report.toml",
            r#"
config_sources = [{ relative_path = '../ignored.toml', content = 'bad' }]
[merged_config]
content = 'merged = true'
[state_settings]
content = 'not replayed'
[app_state]
content = 'also not replayed'
"#,
        )?;
        let args = [
            "replay-report",
            "--target=/replay",
            "--flattened",
            "/report.toml",
        ];
        let output = run_cli("kaze-shell", &args, &mut backend);
        assert_eq!(output.code, 0, "{}", output.stderr);
        assert_eq!(
            backend.file("/replay/config-home/kaze-shell/config.toml"),
            Some("merged = true")
        );
        assert_eq!(
            backend.file("/replay/state-home/kaze-shell/settings.toml"),
            None
        );
        assert_eq!(
            backend.file("/replay/state-home/kaze-shell/state.toml"),
            None
        );
        assert_eq!(
            backend.file("/replay/config-home/kaze-shell/config_0.toml"),
            None
        );
        assert!(backend
            .directories
            .contains(Path::new("/replay/state-home/kaze-shell")));

        backend.insert_file(
            "/report.toml",
            "[merged_config]\ncontent = 'merged = false'",
        )?;
        let output = run_cli("kaze-shell", &args, &mut backend);
        assert_eq!(output.code, 1);
        assert!(output
            .stderr
            .contains("target already exists; pass --force to replace it: /replay"));
        assert_eq!(
            backend.file("/replay/config-home/kaze-shell/config.toml"),
            Some("merged = true")
        );
        Ok(())
    }

    #[test]
    fn layered_replay_does_not_restore_state_marked_absent() -> Result<(), String> {
        let mut backend = MemoryBackend::default();
        backend.insert_file(
            "/report.toml",
            "[state_settings]\nexists = false\ncontent = 'stale'\n[app_state]\ncontent = 'volume = 20'",
        )?;
        let output = run_cli(
            "kaze-shell",
            &["replay-report", "/report.toml", "--target=/replay"],
            &mut backend,
        );
        assert_eq!(output.code, 0, "{}", output.stderr);
        assert_eq!(
            backend.file("/replay/state-home/kaze-shell/settings.toml"),
            None
        );
        assert_eq!(
            backend.file("/replay/state-home/kaze-shell/state.toml"),
            Some("volume = 20")
        );
        Ok(())
    }

    #[test]
    fn invalid_report_cannot_change_the_force_target() -> Result<(), String> {
        let mut backend = MemoryBackend::default();
        backend.insert_file("/target/config-home/kaze-shell/original.toml", "preserve")?;
        backend.insert_file("/target/state-home/kaze-shell/state.toml", "preserve too")?;
        for (text, flags, expected) in [
            ("[merged_config", &[][..], "failed to parse report"),
            (
                "[merged_config]",
                &["--flattened"][..],
                "report has no [merged_config].content",
            ),
            (
                "config_sources = [{ content = 'safe' }, { relative_path = 'nested/../escape.toml', content = 'bad' }]",
                &[][..],
                "unsafe config source path",
            ),
            (
                "config_sources = [{ relative_path = '/absolute.toml', content = 'bad' }]",
                &[][..],
                "unsafe config source path",
            ),
            (
                "config_sources = [{ relative_path = 'nested/', content = 'bad' }]",
                &[][..],
                "unsafe config source path",
            ),
            (
                "config_sources = [{ relative_path = '.', content = 'bad' }]",
                &[][..],
                "unsafe config source path",
            ),
        ] {
            backend.insert_file("/report.toml", text)?;
            let mut args = vec!["replay-report", "/report.toml", "--force", "--target", "/target"];
            args.extend_from_slice(flags);
            let output = run_cli("kaze-shell", &args, &mut backend);
            assert_eq!(output.code, 1);
            assert!(output.stdout.is_empty());
            assert!(output.stderr.contains(expected), "{}", output.stderr);
            assert_eq!(backend.file("/target/config-home/kaze-shell/original.toml"), Some("preserve"));
            assert_eq!(backend.file("/target/state-home/kaze-shell/state.toml"), Some("preserve too"));
            assert_eq!(backend.files.len(), 3);
        }
        Ok(())
    }
}
