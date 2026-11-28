#![deny(clippy::unwrap_used)]

mod files;
mod hook;
mod template;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use kaze_core::theme::{signal_btop_reload, write_atomic_bytes};
use kaze_core::{ResolvedPalette, ThemeMode};
use serde::Serialize;

use files::{
    digest, read_text, remove, resolve_existing_prefix, validate_path, AppliedTemplate, Snapshot,
};
use hook::{Hook, HookContext};
use template::UserTemplate;

pub use template::{render_template, BUILTIN_TEMPLATES, DEFAULT_TEMPLATES};

pub mod firefox;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TemplateStatus {
    pub id: String,
    pub ok: bool,
    pub message: String,
    pub path: Option<PathBuf>,
    pub btop_signaled: usize,
}

impl TemplateStatus {
    fn new(id: &str, result: Result<String, String>, path: Option<PathBuf>) -> Self {
        let (ok, message) = match result {
            Ok(message) => (true, message),
            Err(message) => (false, message),
        };
        Self {
            id: id.into(),
            ok,
            message,
            path,
            btop_signaled: 0,
        }
    }
}

#[derive(Debug)]
pub struct TemplateEngine {
    home: PathBuf,
    config_home: PathBuf,
    data_home: PathBuf,
    state_home: PathBuf,
    cache_home: PathBuf,
    runtime_dir: Option<PathBuf>,
}

struct PreparedTemplate {
    path: PathBuf,
    body: String,
    directory: PathBuf,
    allow_outside: bool,
    pre: Option<Hook>,
    post: Option<Hook>,
    undo: Option<Hook>,
}

impl TemplateEngine {
    pub fn new(
        home: PathBuf,
        config_home: PathBuf,
        data_home: PathBuf,
        state_home: PathBuf,
        cache_home: PathBuf,
    ) -> Self {
        Self {
            home,
            config_home,
            data_home,
            state_home,
            cache_home,
            runtime_dir: None,
        }
    }

    pub fn from_env() -> Result<Self, String> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or("set HOME to an absolute path")?;
        let xdg = |name, default: &str| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(default))
        };
        let mut engine = Self::new(
            home.clone(),
            xdg("XDG_CONFIG_HOME", ".config"),
            xdg("XDG_DATA_HOME", ".local/share"),
            xdg("XDG_STATE_HOME", ".local/state"),
            xdg("XDG_CACHE_HOME", ".cache"),
        );
        engine.runtime_dir = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        Ok(engine)
    }

    /// Apply on a worker. Template state records the original bytes and the
    /// generated digest so disabling an entry can preserve manual edits.
    pub fn apply(
        &mut self,
        palette: &ResolvedPalette,
        mode: ThemeMode,
        enabled: &[String],
    ) -> Vec<TemplateStatus> {
        let enabled_set: BTreeSet<&str> = enabled.iter().map(String::as_str).collect();
        let mut results = Vec::new();
        let applied = match list_ids(&self.journal_dir(), "json") {
            Ok(applied) => applied,
            Err(err) => {
                results.push(TemplateStatus::new("theme-templates", Err(err), None));
                return results;
            }
        };
        for id in applied {
            if !enabled_set.contains(id.as_str()) {
                results.push(self.undo(&id));
            }
        }
        let mut seen = BTreeSet::new();
        for id in enabled {
            if seen.insert(id) {
                results.push(self.apply_one(id, palette, mode));
            }
        }
        results
    }

    pub fn available_templates(&self) -> Vec<String> {
        let mut ids: BTreeSet<String> = BUILTIN_TEMPLATES.iter().map(ToString::to_string).collect();
        for directory in self.template_dirs() {
            ids.extend(list_ids(&directory, "toml").unwrap_or_default());
        }
        ids.into_iter().collect()
    }

    pub fn undo(&mut self, id: &str) -> TemplateStatus {
        let result = self.journal_path(id).and_then(|journal| {
            let Some(mut applied) = AppliedTemplate::read(&journal)? else {
                return Ok((None, Ok("already inactive".to_string())));
            };
            let path = applied.path.clone();
            let message = self.restore(&applied)?;
            let result = if let Some(hook) = applied.undo_hook.take() {
                applied.write(&journal)?;
                hook.run(
                    &HookContext {
                        id,
                        output: &path,
                        theme: &applied.theme,
                        mode: &applied.mode,
                        directory: &applied.directory,
                    },
                    "undo_hook",
                )
            } else {
                Ok(())
            };
            remove(&journal)?;
            Ok((Some(path), result.map(|()| message)))
        });
        match result {
            Ok((path, message)) => TemplateStatus::new(id, message, path),
            Err(err) => TemplateStatus::new(id, Err(err), None),
        }
    }

    fn apply_one(&self, id: &str, palette: &ResolvedPalette, mode: ThemeMode) -> TemplateStatus {
        let prepared = match self.prepare(id, palette, mode) {
            Ok(prepared) => prepared,
            Err(err) => return TemplateStatus::new(id, Err(err), None),
        };
        let result = self.apply_prepared(id, &prepared, palette, mode);
        let mut status = TemplateStatus::new(id, result, Some(prepared.path));
        if status.ok && id == "btop" && !cfg!(test) {
            status.btop_signaled = signal_btop_reload();
        }
        status
    }

    fn apply_prepared(
        &self,
        id: &str,
        prepared: &PreparedTemplate,
        palette: &ResolvedPalette,
        mode: ThemeMode,
    ) -> Result<String, String> {
        let path = &prepared.path;
        let journal = self.journal_path(id)?;
        for other in list_ids(&self.journal_dir(), "json")? {
            if other != id
                && AppliedTemplate::read(&self.journal_path(&other)?)?
                    .is_some_and(|record| record.path == *path)
            {
                return Err(format!(
                    "{} is managed by template {other:?}",
                    path.display()
                ));
            }
        }
        let mut previous = AppliedTemplate::read(&journal)?;
        let context = HookContext {
            id,
            output: path,
            theme: &palette.name,
            mode: mode.as_str(),
            directory: &prepared.directory,
        };
        if let Some(pre) = &prepared.pre {
            pre.run(&context, "pre_hook")?;
        }
        if self.check_output(path, prepared.allow_outside)? != *path {
            return Err("output path changed after pre_hook".to_string());
        }
        if let Some(old) = previous.as_ref().filter(|old| old.path != *path) {
            self.restore(old)?;
            remove(&journal)?;
            previous = None;
        }
        let current = Snapshot::read_output(path)?;
        let fingerprint = current.as_ref().map(Snapshot::digest);
        if previous.as_ref().is_some_and(|old| {
            !old.current_is_generated(fingerprint) && !old.current_is_original(fingerprint)
        }) {
            return Err(format!("preserved manual changes to {}", path.display()));
        }
        let mode_bits = current.as_ref().map(|snapshot| snapshot.mode);
        let mut applied = AppliedTemplate {
            path: path.to_path_buf(),
            allow_outside: prepared.allow_outside,
            generated: fingerprint.filter(|fingerprint| {
                previous
                    .as_ref()
                    .is_some_and(|old| old.current_is_generated(Some(*fingerprint)))
            }),
            pending: Some(digest(prepared.body.as_bytes())),
            original: match previous {
                Some(old) => old.original,
                None => current,
            },
            mode: mode.as_str().into(),
            theme: palette.name.clone(),
            directory: prepared.directory.clone(),
            undo_hook: prepared.undo.clone(),
        };
        applied.write(&journal)?;
        write_atomic_bytes(path, prepared.body.as_bytes(), mode_bits)?;
        applied.generated = applied.pending.take();
        applied.write(&journal)?;
        if let Some(post) = &prepared.post {
            post.run(&context, "post_hook")?;
        }
        Ok("applied".to_string())
    }

    fn restore(&self, applied: &AppliedTemplate) -> Result<String, String> {
        let path = &applied.path;
        if self.check_output(path, applied.allow_outside)? != *path {
            return Err(format!("{} changed location", path.display()));
        }
        let current = Snapshot::read_output(path)?.as_ref().map(Snapshot::digest);
        if applied.current_is_generated(current) {
            if let Some(original) = &applied.original {
                original.write(path)?;
            } else {
                remove(path)?;
            }
        } else if !applied.current_is_original(current) {
            return Ok(format!(
                "inactive, preserved manual changes to {}",
                path.display()
            ));
        }
        Ok("inactive".to_string())
    }

    fn prepare(
        &self,
        id: &str,
        palette: &ResolvedPalette,
        mode: ThemeMode,
    ) -> Result<PreparedTemplate, String> {
        check_id(id)?;
        if let Some((path, body)) = template::builtin(id, &self.config_home, palette, mode)? {
            return Ok(PreparedTemplate {
                path: self.check_output(&path, false)?,
                body,
                directory: self.home.clone(),
                allow_outside: false,
                pre: None,
                post: None,
                undo: None,
            });
        }
        let path = self
            .template_dirs()
            .into_iter()
            .map(|dir| dir.join(format!("{id}.toml")))
            .find(|path| path.symlink_metadata().is_ok())
            .ok_or_else(|| format!("unknown theme template {id:?}"))?;
        let directory = path
            .parent()
            .ok_or("template has no parent directory")?
            .canonicalize()
            .map_err(|err| format!("{}: {err}", path.display()))?;
        let mut spec: UserTemplate = toml::from_str(&read_text(&path)?)
            .map_err(|err| format!("{}: {err}", path.display()))?;
        if spec.id.as_deref().is_some_and(|declared| declared != id) {
            return Err(format!("template id must match {id:?}"));
        }
        let output = match (&spec.output_path, &spec.output_path_dynamic) {
            (Some(path), None) => path.clone(),
            (_, Some(path)) => render_template(path, palette, mode)?,
            _ => return Err("expected output_path or output_path_dynamic".into()),
        };
        let allow_outside = spec.allow_outside_home.unwrap_or_default();
        let output = self.expand_output(&output)?;
        let path = self.check_output(&output, allow_outside)?;
        let body = render_template(&spec.body(&directory)?, palette, mode)?;
        if body.len() as u64 > files::MAX_TEMPLATE_BYTES {
            return Err("rendered template exceeds size limit".into());
        }
        let (pre, post, undo) = spec.hooks();
        Ok(PreparedTemplate {
            path,
            body,
            directory,
            allow_outside,
            pre,
            post,
            undo,
        })
    }

    fn check_output(&self, path: &Path, allow_outside: bool) -> Result<PathBuf, String> {
        validate_path(path)?;
        if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(format!("refusing symlink output {}", path.display()));
        }
        let resolved =
            resolve_existing_prefix(path).map_err(|err| format!("{}: {err}", path.display()))?;
        let roots = [
            &self.home,
            &self.config_home,
            &self.data_home,
            &self.state_home,
            &self.cache_home,
        ];
        if !allow_outside
            && !roots
                .into_iter()
                .chain(self.runtime_dir.iter())
                .any(|root| {
                    resolve_existing_prefix(root).is_ok_and(|allowed| resolved.starts_with(allowed))
                })
        {
            return Err(format!(
                "output escapes HOME and XDG directories: {}",
                resolved.display()
            ));
        }
        let protected_files = [
            self.config_home.join("kaze-shell/config.toml"),
            self.state_home.join("kaze/settings.toml"),
        ];
        if protected_files
            .iter()
            .any(|path| resolve_existing_prefix(path).is_ok_and(|p| resolved == p))
            || resolve_existing_prefix(&self.journal_dir()).is_ok_and(|p| resolved.starts_with(p))
        {
            return Err(format!(
                "output is reserved by kaze-shell: {}",
                resolved.display()
            ));
        }
        Ok(resolved)
    }

    fn expand_output(&self, raw: &str) -> Result<PathBuf, String> {
        let mut text = String::new();
        let mut remaining = raw;
        while let Some((prefix, rest)) = remaining.split_once('$') {
            text.push_str(prefix);
            let (name, next) = if let Some(literal) = rest.strip_prefix('$') {
                text.push('$');
                remaining = literal;
                continue;
            } else if let Some(braced) = rest.strip_prefix('{') {
                braced
                    .split_once('}')
                    .ok_or("missing } in output path variable")?
            } else {
                let len = rest
                    .bytes()
                    .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                    .count();
                if len == 0 {
                    text.push('$');
                    remaining = rest;
                    continue;
                }
                rest.split_at(len)
            };
            let env_value = match name {
                "HOME" => Some(self.home.as_os_str()),
                "XDG_CONFIG_HOME" => Some(self.config_home.as_os_str()),
                "XDG_DATA_HOME" => Some(self.data_home.as_os_str()),
                "XDG_STATE_HOME" => Some(self.state_home.as_os_str()),
                "XDG_CACHE_HOME" => Some(self.cache_home.as_os_str()),
                "XDG_RUNTIME_DIR" => self.runtime_dir.as_deref().map(Path::as_os_str),
                _ => None,
            }
            .and_then(|value| value.to_str())
            .map(ToString::to_string)
            .or_else(|| env::var(name).ok())
            .ok_or_else(|| format!("unknown path variable {name:?}"))?;
            text.push_str(&env_value);
            remaining = next;
        }
        text.push_str(remaining);
        let result = if let Some(path) = text.strip_prefix("~/") {
            self.home.join(path)
        } else {
            self.config_home.join(text)
        };
        Ok(result)
    }

    fn template_dirs(&self) -> [PathBuf; 2] {
        [
            self.config_home.join("kaze-shell/templates"),
            self.data_home.join("kaze-shell/templates"),
        ]
    }

    fn journal_dir(&self) -> PathBuf {
        self.state_home.join("kaze/theme-templates")
    }

    fn journal_path(&self, id: &str) -> Result<PathBuf, String> {
        check_id(id)?;
        Ok(self.journal_dir().join(format!("{id}.json")))
    }
}

fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 64
        || id.starts_with('.')
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(format!("invalid template id {id:?}"));
    }
    Ok(())
}

fn list_ids(directory: &Path, extension: &str) -> Result<Vec<String>, String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("{}: {err}", directory.display())),
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != extension || !entry.file_type().ok()?.is_file() {
                return None;
            }
            let id = path.file_stem()?.to_str()?;
            check_id(id).ok()?;
            Some(id.to_owned())
        })
        .collect();
    ids.sort_unstable();
    Ok(ids)
}
