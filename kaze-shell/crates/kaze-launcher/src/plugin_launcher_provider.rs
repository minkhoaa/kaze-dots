use crate::launcher_provider::{Activation, LauncherProvider, LauncherResult};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginActivation {
    Rewrite(String),
    Close {
        id: String,
        copied_to_clipboard: bool,
    },
}

pub struct PluginLauncherProvider {
    id: String,
    pub prefix: String,
    pub global_search: bool,
    pub debounce: Duration,
    queued: Option<(Instant, String)>,
    activating: Option<(u64, String)>,
    generation: u64,
    query: Option<String>,
    loading: bool,
    results: Vec<LauncherResult>,
}

impl PluginLauncherProvider {
    pub fn new(id: String, prefix: String) -> Self {
        Self {
            id,
            prefix,
            global_search: false,
            debounce: Duration::ZERO,
            queued: None,
            activating: None,
            generation: 0,
            query: None,
            loading: false,
            results: Vec::new(),
        }
    }

    pub fn begin_query(&mut self, text: &str) -> Option<u64> {
        if self.query.as_deref() == Some(text) {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.queued = None;
        self.query = Some(text.into());
        self.loading = true;
        Some(self.generation)
    }

    pub fn finish_query(&mut self, generation: u64, mut results: Vec<LauncherResult>) -> bool {
        if generation != self.generation || !self.loading {
            return false;
        }
        results.truncate(500);
        results.retain(|r| !r.id.is_empty());
        for result in &mut results {
            result.provider_id.clone_from(&self.id);
            if result.title.is_empty() {
                result.title.clone_from(&result.id);
            }
        }
        self.results = results;
        self.loading = false;
        true
    }

    pub fn queue_query(&mut self, text: &str, now: Instant) -> Option<(u64, String)> {
        if self.query.as_deref() == Some(text) {
            self.queued = None;
            return None;
        }
        if self.query.is_some() && !self.debounce.is_zero() {
            if self.queued.as_ref().is_none_or(|(_, query)| query != text) {
                self.queued = Some((now.checked_add(self.debounce).unwrap_or(now), text.into()));
            }
            return None;
        }
        Some((self.begin_query(text)?, text.into()))
    }

    pub fn query_deadline(&self) -> Option<Instant> {
        self.queued.as_ref().map(|(deadline, _)| *deadline)
    }

    pub fn dispatch_query(&mut self, now: Instant) -> Option<(u64, String)> {
        if self.query_deadline()? > now {
            return None;
        }
        let (_, query) = self.queued.take()?;
        Some((self.begin_query(&query)?, query))
    }

    pub fn loading(&self) -> bool {
        self.loading || self.queued.is_some()
    }

    pub fn begin_activation(&mut self, result: &LauncherResult) -> Option<(u64, Activation)> {
        let action = self.activate(result)?;
        if matches!(action, Activation::Plugin { .. }) {
            self.activating = Some((self.generation, result.id.clone()));
        }
        Some((self.generation, action))
    }

    pub fn finish_activation(
        &mut self,
        generation: u64,
        query: Option<&str>,
        copied_to_clipboard: bool,
    ) -> Option<PluginActivation> {
        if self.activating.as_ref()?.0 != generation {
            return None;
        }
        let (_, id) = self.activating.take()?;
        Some(if let Some(query) = query {
            PluginActivation::Rewrite(self.prefixed(query))
        } else {
            PluginActivation::Close {
                id,
                copied_to_clipboard,
            }
        })
    }

    fn prefixed(&self, query: &str) -> String {
        match (self.prefix.is_empty(), query.is_empty()) {
            (true, _) => query.into(),
            (_, true) => self.prefix.clone(),
            _ => format!("{} {query}", self.prefix),
        }
    }

    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.results.clear();
        self.queued = None;
        self.activating = None;
        self.query = None;
        self.loading = false;
    }
}

impl LauncherProvider for PluginLauncherProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn default_prefix(&self) -> &str {
        &self.prefix
    }
    fn include_in_global_search(&self) -> bool {
        self.global_search || self.prefix.is_empty()
    }
    fn query(&self, _: &str) -> Vec<LauncherResult> {
        self.results.clone()
    }
    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        let current = self
            .results
            .iter()
            .find(|r| r.id == result.id && r.provider_id == result.provider_id)?;
        Some(match &current.query {
            Some(query) => Activation::SetQuery(self.prefixed(query)),
            None => Activation::Plugin {
                provider: self.id.clone(),
                result: current.id.clone(),
                query: self.query.clone(),
            },
        })
    }
}
