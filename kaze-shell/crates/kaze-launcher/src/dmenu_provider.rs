use crate::{
    fuzzy_match::score,
    launcher_provider::{rank, Activation, LauncherProvider, LauncherResult},
};
use kaze_core::util::string_utils::shell_quote;
use kaze_system::process::{self, Cancellation, RunOptions};
use std::{io, time::Duration};

pub(crate) struct DmenuLine {
    pub(crate) raw: String,
    title: String,
    subtitle: String,
    pub(crate) searchable: String,
}

impl DmenuLine {
    pub(crate) fn result(&self, provider: &str, score: f64) -> LauncherResult {
        LauncherResult {
            id: self.raw.clone(),
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            provider_id: provider.into(),
            glyph_name: "terminal".into(),
            score,
            ..Default::default()
        }
    }
}

pub(crate) fn lines(text: &str) -> Vec<DmenuLine> {
    text.lines()
        .map(|raw| raw.strip_suffix('\r').unwrap_or(raw))
        .filter(|raw| !raw.is_empty())
        .map(|raw| {
            let (title, subtitle) = raw.split_once('\t').unwrap_or((raw, ""));
            DmenuLine {
                raw: raw.into(),
                title: title.into(),
                subtitle: subtitle.into(),
                searchable: format!("{title} {subtitle}").to_ascii_lowercase(),
            }
        })
        .collect()
}

pub struct DmenuProvider {
    id: String,
    pub prefix: String,
    pub command: String,
    pub execute: Option<String>,
    pub freeform: bool,
    pub global_search: bool,
    lines: Vec<DmenuLine>,
}

impl DmenuProvider {
    pub fn new(id: &str, prefix: String, command: String) -> Self {
        Self {
            id: format!("dmenu.{id}"),
            prefix,
            command,
            execute: None,
            freeform: false,
            global_search: false,
            lines: Vec::new(),
        }
    }

    pub fn load_candidates(&self, cancel: Option<&Cancellation>) -> io::Result<Vec<u8>> {
        let output = process::run_shell(
            &self.command,
            &RunOptions {
                timeout: Some(Duration::from_secs(2)),
                max_output_bytes: 256 * 1024,
                cancel,
                ..Default::default()
            },
        )?;
        if !output.success() {
            return Err(io::Error::other("dmenu command failed"));
        }
        Ok(output.out)
    }

    pub fn replace_candidates(&mut self, output: &[u8]) {
        self.lines = lines(&String::from_utf8_lossy(
            &output[..output.len().min(256 * 1024)],
        ));
    }
}

impl LauncherProvider for DmenuProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn default_prefix(&self) -> &str {
        &self.prefix
    }
    fn track_usage(&self) -> bool {
        true
    }
    fn supports_auto_paste(&self) -> bool {
        self.execute.is_none()
    }
    fn include_in_global_search(&self) -> bool {
        self.global_search || self.prefix.is_empty()
    }
    fn query(&self, text: &str) -> Vec<LauncherResult> {
        let query = text.trim();
        let mut results: Vec<_> = self
            .lines
            .iter()
            .filter_map(|line| {
                let score = score(query, &line.searchable);
                score.is_finite().then(|| {
                    let mut result = line.result(&self.id, score);
                    result.query = Some(text.into());
                    result
                })
            })
            .collect();
        if self.freeform && !query.is_empty() && !results.iter().any(|r| r.id == text) {
            results.push(LauncherResult {
                id: text.into(),
                title: text.into(),
                provider_id: self.id.clone(),
                query: Some(text.into()),
                score: 2048.0,
                ..Default::default()
            });
        }
        rank(&mut results, 200);
        results
    }

    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        let query = result.query.as_deref().unwrap_or_default();
        if result.provider_id != self.id
            || !(self.lines.iter().any(|l| l.raw == result.id)
                || self.freeform && result.id == query && !query.is_empty())
        {
            return None;
        }
        Some(match self.execute.as_deref() {
            None => Activation::Copy(result.id.clone()),
            Some(mut rest) => {
                let mut command = String::new();
                let selection = shell_quote(&result.id);
                let query = shell_quote(query);
                while let Some(index) = rest.find('{') {
                    command.push_str(&rest[..index]);
                    rest = &rest[index..];
                    if let Some(tail) = rest.strip_prefix("{selection}") {
                        command.push_str(&selection);
                        rest = tail;
                    } else if let Some(tail) = rest.strip_prefix("{query}") {
                        command.push_str(&query);
                        rest = tail;
                    } else {
                        command.push('{');
                        rest = &rest[1..];
                    }
                }
                command.push_str(rest);
                Activation::RunCommand(command)
            }
        })
    }
}
