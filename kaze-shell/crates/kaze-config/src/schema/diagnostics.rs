use std::collections::HashSet;
use std::fmt;
use std::path::Path;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SourceOrigin {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

impl SourceOrigin {
    pub fn valid(&self) -> bool {
        !self.file.is_empty()
    }

    pub fn format(&self) -> String {
        self.format_file(&self.file)
    }

    pub fn prefixed(&self, text: &str) -> String {
        if self.valid() {
            format!("{}: {text}", self.format())
        } else {
            text.to_owned()
        }
    }

    pub fn short_format(&self, base_dir: &str) -> String {
        let file = Path::new(&self.file);
        if !base_dir.is_empty() {
            if let Ok(relative) = file.strip_prefix(base_dir) {
                if let Some(relative) = relative.to_str() {
                    if !relative.is_empty() {
                        return self.format_file(relative);
                    }
                }
            }
        }
        self.format_file(
            file.file_name()
                .and_then(|name| name.to_str())
                .map_or(&self.file, |name| name),
        )
    }

    pub fn prefixed_short(&self, base_dir: &str, text: &str) -> String {
        if self.valid() {
            format!("{}: {text}", self.short_format(base_dir))
        } else {
            text.to_owned()
        }
    }

    fn format_file(&self, file: &str) -> String {
        if file.is_empty() {
            String::new()
        } else {
            format!("{}:{}:{}", file, self.line, self.column)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RecoveryScope {
    Advisory,
    Value,
    Component,
    Document,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub recovery_scope: RecoveryScope,
    pub code: String,
    pub path: String,
    pub message: String,
    pub owner_path: String,
    pub origin: SourceOrigin,
}

impl Diagnostic {
    pub fn describe(&self) -> String {
        self.origin.prefixed(&self.description())
    }

    pub fn describe_short(&self, base_dir: &str) -> String {
        self.origin.prefixed_short(base_dir, &self.description())
    }

    fn description(&self) -> String {
        format!("{}: {}", self.path, self.message)
    }

    fn identity(&self) -> (Severity, RecoveryScope, &str, &str, &str, &str) {
        (
            self.severity,
            self.recovery_scope,
            &self.code,
            &self.path,
            &self.message,
            &self.owner_path,
        )
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Diagnostics {
    pub entries: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn warn(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.warn_with_code(path, message, "config.warning");
    }

    pub fn warn_with_code(
        &mut self,
        path: impl Into<String>,
        message: impl Into<String>,
        code: impl Into<String>,
    ) {
        self.entries.push(Diagnostic {
            severity: Severity::Warning,
            recovery_scope: RecoveryScope::Advisory,
            code: code.into(),
            path: path.into(),
            message: message.into(),
            owner_path: String::new(),
            origin: SourceOrigin::default(),
        });
    }

    pub fn error(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.error_with_code(path, message, "config.invalid-value");
    }

    pub fn error_with_code(
        &mut self,
        path: impl Into<String>,
        message: impl Into<String>,
        code: impl Into<String>,
    ) {
        self.entries.push(Diagnostic {
            severity: Severity::Error,
            recovery_scope: RecoveryScope::Value,
            code: code.into(),
            path: path.into(),
            message: message.into(),
            owner_path: String::new(),
            origin: SourceOrigin::default(),
        });
    }

    pub fn component_error(
        &mut self,
        path: impl Into<String>,
        owner_path: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.component_error_with_code(path, owner_path, message, "config.invalid-component");
    }

    pub fn component_error_with_code(
        &mut self,
        path: impl Into<String>,
        owner_path: impl Into<String>,
        message: impl Into<String>,
        code: impl Into<String>,
    ) {
        self.entries.push(Diagnostic {
            severity: Severity::Error,
            recovery_scope: RecoveryScope::Component,
            code: code.into(),
            path: path.into(),
            message: message.into(),
            owner_path: owner_path.into(),
            origin: SourceOrigin::default(),
        });
    }

    pub fn fatal(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.fatal_with_code(path, message, "config.invalid-document");
    }

    pub fn fatal_with_code(
        &mut self,
        path: impl Into<String>,
        message: impl Into<String>,
        code: impl Into<String>,
    ) {
        self.fatal_at(SourceOrigin::default(), path, message, code);
    }

    pub fn fatal_at(
        &mut self,
        origin: SourceOrigin,
        path: impl Into<String>,
        message: impl Into<String>,
        code: impl Into<String>,
    ) {
        self.entries.push(Diagnostic {
            severity: Severity::Error,
            recovery_scope: RecoveryScope::Document,
            code: code.into(),
            path: path.into(),
            message: message.into(),
            owner_path: String::new(),
            origin,
        });
    }

    pub fn has_errors(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.severity == Severity::Error)
    }

    pub fn has_fatal_errors(&self) -> bool {
        self.entries.iter().any(|entry| {
            entry.severity == Severity::Error && entry.recovery_scope == RecoveryScope::Document
        })
    }

    pub fn introduced_errors_compared_to(&self, baseline: &Self) -> Self {
        self.introduced_diagnostics_compared_to(baseline, Severity::Error)
    }

    pub fn introduced_diagnostics_compared_to(
        &self,
        baseline: &Self,
        min_severity: Severity,
    ) -> Self {
        if self.entries.is_empty() {
            return Self::default();
        }
        let previous: HashSet<_> = baseline
            .entries
            .iter()
            .filter(|entry| entry.severity >= min_severity)
            .map(Diagnostic::identity)
            .collect();
        let entries = self
            .entries
            .iter()
            .filter(|entry| entry.severity >= min_severity && !previous.contains(&entry.identity()))
            .cloned()
            .collect();
        Self { entries }
    }
}

impl fmt::Display for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, entry) in self.entries.iter().enumerate() {
            if index != 0 {
                f.write_str("\n")?;
            }
            write!(f, "{}", entry.describe())?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostics {}

pub fn join_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_owned()
    } else {
        format!("{parent}.{key}")
    }
}
