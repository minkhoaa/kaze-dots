use crate::{
    luau_host::MAX_SOURCE_BYTES,
    plugin_i18n::PluginTranslationCatalog,
    plugin_manifest::{parse_manifest, ManifestField},
    plugin_panel_shell::is_panel_shell_setting_key,
    plugin_source_paths::{confined_file, read_bounded_text},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingKind {
    ReadUndeclared,
    ObsoleteConfigAccessor,
    DeclaredUnread,
    MissingEntryFile,
    ManifestProblem,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginLintFinding {
    pub kind: FindingKind,
    pub scope: String,
    pub file: PathBuf,
    pub key: String,
    pub line: usize,
    pub suggestion: Option<String>,
}

impl PluginLintFinding {
    pub fn is_error(&self) -> bool {
        self.kind != FindingKind::DeclaredUnread
    }
}

#[derive(Clone, Debug, Default)]
pub struct PluginLintReport {
    pub manifest_path: PathBuf,
    pub plugin_id: String,
    pub error: Option<String>,
    pub findings: Vec<PluginLintFinding>,
}

impl PluginLintReport {
    pub fn ok(&self) -> bool {
        self.error.is_none() && !self.findings.iter().any(PluginLintFinding::is_error)
    }
    fn finding(
        &mut self,
        kind: FindingKind,
        scope: &str,
        file: &Path,
        key: &str,
        line: usize,
        suggestion: Option<String>,
    ) {
        self.findings.push(PluginLintFinding {
            kind,
            scope: scope.to_owned(),
            file: file.to_owned(),
            key: key.to_owned(),
            line,
            suggestion,
        });
    }
    fn problem(&mut self, message: &str) {
        self.finding(
            FindingKind::ManifestProblem,
            "",
            Path::new(""),
            message,
            0,
            None,
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token<'a> {
    Ident(&'a str),
    Punct(u8),
    Text(String),
    Opaque,
}

fn long_delimiter(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.first() != Some(&b'[') {
        return None;
    }
    let equals = bytes[1..].iter().take_while(|&&b| b == b'=').count();
    (bytes.get(equals + 1) == Some(&b'[')).then_some((equals, equals + 2))
}

fn long_text(bytes: &[u8]) -> Option<(usize, usize, usize)> {
    let (equals, start) = long_delimiter(bytes)?;
    let end = bytes[start..].windows(equals + 2).position(|w| {
        w[0] == b']' && w[equals + 1] == b']' && w[1..equals + 1].iter().all(|&b| b == b'=')
    });
    Some(end.map_or((start, bytes.len(), bytes.len()), |end| {
        (start, start + end, start + end + equals + 2)
    }))
}

fn tokenize(source: &str) -> Vec<(usize, Token<'_>)> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    let mut line = 1;
    while index < bytes.len() {
        let start = index;
        let byte = bytes[index];
        index += 1;
        let token = match byte {
            c if c.is_ascii_whitespace() => None,
            b'-' if bytes.get(index) == Some(&b'-') => {
                index += 1;
                index += long_text(&bytes[index..]).map_or_else(
                    || {
                        bytes[index..]
                            .iter()
                            .position(|&b| b == b'\n')
                            .unwrap_or(bytes.len() - index)
                    },
                    |(_, _, end)| end,
                );
                None
            }
            b'\'' | b'"' | b'`' => {
                let mut text = Vec::new();
                let mut valid = byte != b'`';
                while let Some(&b) = bytes.get(index) {
                    index += 1;
                    if b == byte {
                        break;
                    }
                    if b == b'\\' {
                        let Some(&escape) = bytes.get(index) else {
                            valid = false;
                            break;
                        };
                        index += 1;
                        match escape {
                            b'n' => text.push(b'\n'),
                            b'r' => text.push(b'\r'),
                            b't' => text.push(b'\t'),
                            b'\'' | b'"' | b'\\' => text.push(escape),
                            b'z' => {
                                while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
                                    index += 1;
                                }
                            }
                            b'x' => {
                                if let Some(n) = bytes
                                    .get(index..index + 2)
                                    .and_then(|s| std::str::from_utf8(s).ok())
                                    .and_then(|s| u8::from_str_radix(s, 16).ok())
                                {
                                    text.push(n);
                                    index += 2;
                                } else {
                                    valid = false;
                                }
                            }
                            _ => valid = false,
                        }
                    } else {
                        text.push(b);
                    }
                }
                Some(if valid {
                    String::from_utf8(text).map_or(Token::Opaque, Token::Text)
                } else {
                    Token::Opaque
                })
            }
            b'[' if long_delimiter(&bytes[start..]).is_some() => {
                let (from, to, end) = long_text(&bytes[start..]).unwrap_or_default();
                index = start + end;
                let text = &source[start + from..start + to];
                Some(Token::Text(
                    text.strip_prefix('\n').unwrap_or(text).to_owned(),
                ))
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                while bytes
                    .get(index)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                {
                    index += 1;
                }
                Some(Token::Ident(&source[start..index]))
            }
            b => Some(Token::Punct(b)),
        };
        if let Some(token) = token {
            tokens.push((line, token));
        }
        line += bytes[start..index].iter().filter(|&&b| b == b'\n').count();
    }
    tokens
}

#[derive(Default)]
struct SourceScan {
    reads: Vec<(usize, String)>,
    obsolete: Vec<(usize, String)>,
    modules: Vec<String>,
    dynamic: bool,
}

fn scan(source: &str) -> SourceScan {
    let tokens = tokenize(source);
    let mut result = SourceScan::default();
    for (index, (line, token)) in tokens.iter().enumerate() {
        let next = |offset| tokens.get(index + offset).map(|(_, token)| token);
        let previous = |offset| {
            index
                .checked_sub(offset)
                .and_then(|i| tokens.get(i))
                .map(|(_, token)| token)
        };
        let arg = match next(1) {
            Some(Token::Punct(b'(')) => match (next(2), next(3)) {
                (Some(Token::Text(text)), Some(Token::Punct(b')' | b','))) => Some(text),
                _ => None,
            },
            Some(Token::Text(text)) => Some(text),
            _ => None,
        };
        match token {
            Token::Ident("getConfig") if previous(1) == Some(&Token::Punct(b'.')) => {
                match previous(2) {
                    Some(Token::Ident("kaze")) => {
                        if let Some(key) = arg {
                            result.reads.push((*line, key.clone()));
                        } else {
                            result.dynamic = true;
                        }
                    }
                    Some(Token::Ident(
                        name @ ("widget" | "panel" | "shortcut" | "desktopWidget" | "launcher"
                        | "service" | "layer"),
                    )) => result.obsolete.push((*line, format!("{name}.getConfig"))),
                    _ => {}
                }
            }
            Token::Ident("require") if !matches!(previous(1), Some(Token::Punct(b'.' | b':'))) => {
                if let Some(module) = arg.filter(|s| {
                    (s.starts_with("./") || s.starts_with("../")) && s.ends_with(".luau")
                }) {
                    result.modules.push(module.clone());
                }
            }
            _ => {}
        }
    }
    result
}

fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.bytes().enumerate() {
            let prev = row[j + 1];
            row[j + 1] = (diagonal + usize::from(x != y))
                .min(prev + 1)
                .min(row[j] + 1);
            diagonal = prev;
        }
    }
    row[b.len()]
}

pub fn lint_plugin_dir(dir: &Path) -> PluginLintReport {
    let mut report = PluginLintReport {
        manifest_path: dir.join("plugin.toml"),
        ..PluginLintReport::default()
    };
    let parsed = read_bounded_text(&report.manifest_path, 1024 * 1024)
        .map_err(|e| e.to_string())
        .and_then(|body| parse_manifest(&body));
    let (manifest, problems) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            report.error = Some(error);
            return report;
        }
    };
    report.plugin_id.clone_from(&manifest.id);
    for problem in problems {
        report.problem(&problem);
    }
    let (translations, errors) = PluginTranslationCatalog::load(dir, "en");
    for error in errors {
        report.problem(&error);
    }
    let mut validate = |fields: &[ManifestField]| {
        for field in fields {
            for key in [&field.label_key, &field.description_key]
                .into_iter()
                .chain(field.options.iter().map(|opt| &opt.label_key))
            {
                if !key.is_empty() && !translations.has(key) {
                    report.problem(&format!(
                        "setting '{}': missing English translation '{key}'",
                        field.key
                    ));
                }
            }
        }
    };
    validate(&manifest.settings);
    for entry in &manifest.entries {
        validate(&entry.settings);
    }
    let plugin_keys: BTreeSet<_> = manifest
        .settings
        .iter()
        .map(|field| field.key.as_str())
        .collect();
    let mut plugin_used = BTreeSet::new();
    let mut any_dynamic = false;
    for entry in &manifest.entries {
        let Ok(source) = confined_file(dir, &entry.entry) else {
            report.finding(
                FindingKind::MissingEntryFile,
                &entry.id,
                &entry.entry,
                &entry.entry.to_string_lossy(),
                0,
                None,
            );
            continue;
        };
        let declared: BTreeSet<_> = plugin_keys
            .iter()
            .copied()
            .chain(entry.settings.iter().map(|field| field.key.as_str()))
            .collect();
        let mut used = BTreeSet::new();
        let mut pending = vec![(source, entry.entry.clone())];
        let mut visited = BTreeSet::new();
        let mut dynamic = false;
        while let Some((path, file)) = pending.pop() {
            if !visited.insert(path.clone()) {
                continue;
            }
            if visited.len() > 128 {
                report.problem("too many modules to lint");
                break;
            }
            let body = match read_bounded_text(&path, MAX_SOURCE_BYTES) {
                Ok(body) => body,
                Err(error) => {
                    report.problem(&format!("{}: {error}", path.display()));
                    continue;
                }
            };
            let scanned = scan(&body);
            dynamic |= scanned.dynamic;
            for (line, key) in scanned.obsolete {
                report.finding(
                    FindingKind::ObsoleteConfigAccessor,
                    &entry.id,
                    &file,
                    &key,
                    line,
                    None,
                );
            }
            for (line, key) in scanned.reads {
                if plugin_keys.contains(key.as_str())
                    && !entry.settings.iter().any(|f| f.key == key)
                {
                    plugin_used.insert(key.clone());
                }
                if !declared.contains(key.as_str()) {
                    let suggestion = declared
                        .iter()
                        .filter(|candidate| candidate.len() <= 256 && key.len() <= 256)
                        .map(|candidate| (distance(&key, candidate), *candidate))
                        .min()
                        .filter(|(dist, _)| *dist <= 2)
                        .map(|(_, key)| key.into());
                    report.finding(
                        FindingKind::ReadUndeclared,
                        &entry.id,
                        &file,
                        &key,
                        line,
                        suggestion,
                    );
                }
                used.insert(key);
            }
            if let Some(parent) = path.parent() {
                for module in scanned.modules {
                    match confined_file(dir, &parent.join(&module)) {
                        Ok(path) => pending.push((path, PathBuf::from(module))),
                        Err(error) => report
                            .problem(&format!("{}: require '{module}': {error}", file.display())),
                    }
                }
            }
        }
        if !dynamic {
            for field in &entry.settings {
                if !used.contains(&field.key) && !is_panel_shell_setting_key(&entry.id, &field.key)
                {
                    report.finding(
                        FindingKind::DeclaredUnread,
                        &entry.id,
                        &entry.entry,
                        &field.key,
                        0,
                        None,
                    );
                }
            }
        }
        any_dynamic |= dynamic;
    }
    if !any_dynamic {
        for key in plugin_keys {
            if !plugin_used.contains(key) {
                report.finding(FindingKind::DeclaredUnread, "", Path::new(""), key, 0, None);
            }
        }
    }
    report
}

pub fn lint_paths(paths: &[PathBuf]) -> Vec<PluginLintReport> {
    paths
        .iter()
        .flat_map(|path| {
            if path.file_name().is_some_and(|name| name == "plugin.toml") {
                return vec![lint_plugin_dir(path.parent().unwrap_or(Path::new(".")))];
            }
            if path.join("plugin.toml").is_file() {
                return vec![lint_plugin_dir(path)];
            }
            let mut dirs: Vec<_> = std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.join("plugin.toml").is_file())
                .collect();
            dirs.sort();
            if dirs.is_empty() {
                vec![PluginLintReport {
                    manifest_path: path.to_owned(),
                    error: Some("no plugin.toml found".into()),
                    ..PluginLintReport::default()
                }]
            } else {
                dirs.iter().map(|p| lint_plugin_dir(p)).collect()
            }
        })
        .collect()
}

#[cfg(test)]
mod example_plugin_tests {
    use super::*;

    #[test]
    fn repo_example_plugins_pass_lint_cleanly() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/plugins");
        if !root.is_dir() {
            return;
        }
        let reports = lint_paths(&[root]);
        assert!(
            reports.len() >= 2,
            "expected at least 2 example plugins, got {}",
            reports.len()
        );
        for report in reports {
            assert!(
                report.error.is_none(),
                "{}: lint error: {:?}",
                report.manifest_path.display(),
                report.error
            );
            assert!(
                report.findings.is_empty(),
                "{}: lint findings: {:?}",
                report.manifest_path.display(),
                report.findings
            );
        }
    }
}
