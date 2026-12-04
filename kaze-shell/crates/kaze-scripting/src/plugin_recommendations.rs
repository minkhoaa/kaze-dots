use crate::plugin_id::is_valid_plugin_id;
use kaze_config::{
    atomic_file::{write_text_file_atomic, AtomicWriteFallback},
    config_types::{default_plugin_sources, PluginSourceConfig, PluginSourceKind},
};
use kaze_core::util::base64;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const API: &str = "https:\x2f\x2fapi.kaze-shell.dev";

fn valid_key(key: &str) -> bool {
    key.split_once(':').is_some_and(|(source, id)| {
        matches!(source, "official" | "community") && is_valid_plugin_id(id)
    })
}
fn token(bytes: &[u8]) -> String {
    base64::encode(bytes)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

pub fn plugin_key(source: &PluginSourceConfig, id: &str) -> Option<String> {
    (is_valid_plugin_id(id)
        && source.enabled
        && source.kind == PluginSourceKind::Git
        && default_plugin_sources()
            .iter()
            .any(|s| s.name == source.name && s.location == source.location))
    .then(|| format!("{}:{id}", source.name))
}

pub fn voter_token(secret: &str, key: &str) -> Option<String> {
    if secret.len() != 43 || !valid_key(key) {
        return None;
    }
    let bytes = base64::decode(format!("{}=", secret.replace('-', "+").replace('_', "/")));
    if bytes.len() != 32 || token(&bytes) != secret {
        return None;
    }
    let mut inner = [0x36; 64];
    let mut outer = [0x5c; 64];
    for ((i, o), byte) in inner.iter_mut().zip(&mut outer).zip(bytes) {
        *i ^= byte;
        *o ^= byte;
    }
    let mut hash = Sha256::new();
    hash.update(inner);
    hash.update(b"kaze-recommend-v1\0");
    hash.update(key.as_bytes());
    let digest = hash.finalize_reset();
    hash.update(outer);
    hash.update(digest);
    Some(token(&hash.finalize()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PluginMetric {
    pub recommendations: u64,
    pub trending_score: f64,
}

pub fn parse_metrics(body: &str) -> Option<BTreeMap<String, PluginMetric>> {
    if body.len() > 4 * 1024 * 1024 {
        return None;
    }
    let doc: Value = serde_json::from_str(body).ok()?;
    if doc.get("schema")?.as_u64()? != 1 {
        return None;
    }
    doc.get("generated_at")?.as_str()?;
    let mut metrics = BTreeMap::new();
    for item in doc.get("plugins")?.as_array()? {
        let key = item.get("key")?.as_str()?;
        let recommendations = item.get("recommendations")?.as_u64()?;
        let trending_score = item.get("trending_score")?.as_f64()?;
        if !valid_key(key)
            || !trending_score.is_finite()
            || trending_score < 0.0
            || metrics
                .insert(
                    key.to_owned(),
                    PluginMetric {
                        recommendations,
                        trending_score,
                    },
                )
                .is_some()
        {
            return None;
        }
    }
    Some(metrics)
}

#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub enum RecommendationError {
    #[error("recommendation transport failed")]
    Network,
    #[error("plugin cannot be recommended")]
    NotRecommendable,
    #[error("recommendations are rate limited")]
    RateLimited,
    #[error("recommendations are unavailable")]
    Unavailable,
    #[error("invalid recommendation response")]
    Protocol,
    #[error("recommendation state cannot be saved")]
    State,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecommendationState {
    pub recommended: bool,
    pub pending: Option<bool>,
    pub failed_desired: Option<bool>,
    pub may_be_committed: bool,
    pub retry_at: Option<Instant>,
    pub error: Option<RecommendationError>,
}

#[derive(Clone, Debug)]
pub struct RecommendationRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct RecommendationResponse {
    pub status: Option<u16>,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    recommendation_secret: String,
    #[serde(default)]
    recommended_plugin_keys: BTreeSet<String>,
}

pub struct PluginRecommendations {
    path: PathBuf,
    saved: Saved,
    states: BTreeMap<String, RecommendationState>,
    metrics: BTreeMap<String, PluginMetric>,
    counts: BTreeMap<String, Option<u64>>,
    etag: String,
    available: bool,
    offline: bool,
    has_document: bool,
    fresh_until: Option<Instant>,
    read_retry: Option<Instant>,
    write_retry: Option<Instant>,
    read_generation: Option<u64>,
    write_generation: u64,
}

impl PluginRecommendations {
    pub fn load(path: PathBuf) -> io::Result<Self> {
        let saved: Saved = match crate::plugin_source_paths::read_bounded_text(&path, 1024 * 1024) {
            Ok(body) => toml::from_str(&body).map_err(io::Error::other)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Saved::default(),
            Err(error) => return Err(error),
        };
        if saved
            .recommended_plugin_keys
            .iter()
            .any(|key| !valid_key(key))
            || (!saved.recommended_plugin_keys.is_empty()
                || !saved.recommendation_secret.is_empty())
                && voter_token(&saved.recommendation_secret, "official:kaze-shell/test").is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid recommendation state",
            ));
        }
        Ok(Self {
            path,
            saved,
            states: BTreeMap::new(),
            metrics: BTreeMap::new(),
            counts: BTreeMap::new(),
            etag: String::new(),
            available: false,
            offline: false,
            has_document: false,
            fresh_until: None,
            read_retry: None,
            write_retry: None,
            read_generation: None,
            write_generation: 0,
        })
    }
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }
    pub fn recommended_keys(&self) -> impl Iterator<Item = &str> {
        self.saved
            .recommended_plugin_keys
            .iter()
            .map(String::as_str)
    }
    pub fn state(&self, key: &str) -> RecommendationState {
        RecommendationState {
            recommended: self.saved.recommended_plugin_keys.contains(key),
            ..self.states.get(key).cloned().unwrap_or_default()
        }
    }
    pub fn metric(&self, key: &str) -> Option<PluginMetric> {
        (self.available && !self.offline)
            .then(|| self.metrics.get(key).copied())
            .flatten()
    }
    pub fn count(&self, key: &str) -> Option<u64> {
        if self.offline {
            return None;
        }
        self.counts
            .get(key)
            .copied()
            .unwrap_or_else(|| self.metric(key).map(|m| m.recommendations))
    }
    pub fn begin_metrics(&mut self, now: Instant) -> Option<RecommendationRequest> {
        if self.offline
            || self.read_generation.is_some()
            || self.read_retry.is_some_and(|t| t > now)
            || self.fresh_until.is_some_and(|t| t > now)
        {
            return None;
        }
        self.read_generation = Some(self.write_generation);
        let headers = if self.etag.is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([("If-None-Match".into(), self.etag.clone())])
        };
        Some(RecommendationRequest {
            method: "GET",
            url: format!("{API}/v1/plugin-metrics"),
            headers,
            body: None,
        })
    }
    pub fn finish_metrics(&mut self, response: RecommendationResponse, now: Instant) -> bool {
        if self.read_generation.take() != Some(self.write_generation) {
            return false;
        }
        let updated = (response.status == Some(200))
            .then(|| parse_metrics(&response.body))
            .flatten();
        self.available = updated.is_some() || (self.has_document && response.status == Some(304));
        if let Some(metrics) = updated {
            self.metrics = metrics;
            self.has_document = true;
        }
        self.counts.clear();
        if self.available {
            if let Some(etag) = response
                .headers
                .get("etag")
                .filter(|v| !v.contains(['\n', '\r']))
            {
                self.etag.clone_from(etag);
            } else if response.status == Some(200) {
                self.etag.clear();
            }
            let ttl = response
                .headers
                .get("cache-control")
                .and_then(|v| {
                    v.split(',')
                        .find_map(|s| s.trim().strip_prefix("max-age=")?.parse::<u64>().ok())
                })
                .unwrap_or(0)
                .min(60);
            self.fresh_until = Some(now + Duration::from_secs(ttl));
        } else {
            self.fresh_until = None;
            self.read_retry = Some(
                now + if response.status == Some(429) {
                    retry_delay(&response)
                } else {
                    Duration::from_secs(60)
                },
            );
        }
        self.available
    }
    pub fn begin_vote(
        &mut self,
        source: &PluginSourceConfig,
        id: &str,
        desired: bool,
        installed_here: bool,
        now: Instant,
    ) -> Result<(String, RecommendationRequest), RecommendationError> {
        let key = plugin_key(source, id).ok_or(RecommendationError::NotRecommendable)?;
        if self.offline {
            return Err(RecommendationError::Unavailable);
        }
        let previous = self.state(&key);
        if previous.pending.is_some()
            || [previous.retry_at, self.write_retry]
                .into_iter()
                .flatten()
                .any(|t| t > now)
        {
            return Err(RecommendationError::RateLimited);
        }
        if desired
            && !(installed_here
                || previous.recommended
                || previous.may_be_committed && previous.failed_desired == Some(true))
        {
            return Err(RecommendationError::NotRecommendable);
        }
        if self.saved.recommendation_secret.is_empty() {
            let mut bytes = [0; 32];
            File::open("/dev/urandom")
                .and_then(|mut file| file.read_exact(&mut bytes))
                .map_err(|_| RecommendationError::State)?;
            self.saved.recommendation_secret = token(&bytes);
            if save(&self.path, &self.saved).is_err() {
                self.saved.recommendation_secret.clear();
                return Err(RecommendationError::State);
            }
        }
        let token = voter_token(&self.saved.recommendation_secret, &key)
            .ok_or(RecommendationError::State)?;
        self.states.insert(
            key.clone(),
            RecommendationState {
                pending: Some(desired),
                ..RecommendationState::default()
            },
        );
        Ok((
            key,
            RecommendationRequest {
                method: "PUT",
                url: format!("{API}/v1/plugins/{}/{id}/recommendation", source.name),
                headers: BTreeMap::from([("Content-Type".into(), "application/json".into())]),
                body: Some(json!({"voter_token": token, "recommended": desired}).to_string()),
            },
        ))
    }
    pub fn finish_vote(
        &mut self,
        key: &str,
        response: RecommendationResponse,
        now: Instant,
    ) -> Result<(), RecommendationError> {
        let state = self
            .states
            .get_mut(key)
            .ok_or(RecommendationError::Protocol)?;
        let desired = state.pending.take().ok_or(RecommendationError::Protocol)?;
        state.failed_desired = Some(desired);
        state.may_be_committed =
            matches!(response.status, None | Some(200 | 500..=502 | 504..=599));
        let error = match response.status {
            Some(200) => match vote_response(&response.body, desired) {
                Some(count) => {
                    let previous = self.saved.recommended_plugin_keys.clone();
                    if desired {
                        self.saved.recommended_plugin_keys.insert(key.to_owned());
                    } else {
                        self.saved.recommended_plugin_keys.remove(key);
                    }
                    if save(&self.path, &self.saved).is_ok() {
                        state.failed_desired = None;
                        state.may_be_committed = false;
                        state.error = None;
                        self.counts.insert(key.to_owned(), count);
                        self.write_generation += 1;
                        self.fresh_until = None;
                        self.read_retry = None;
                        return Ok(());
                    }
                    self.saved.recommended_plugin_keys = previous;
                    RecommendationError::State
                }
                None => RecommendationError::Protocol,
            },
            Some(404 | 409) => RecommendationError::NotRecommendable,
            Some(429) => {
                state.retry_at = Some(now + retry_delay(&response));
                self.write_retry = state.retry_at;
                RecommendationError::RateLimited
            }
            Some(503) => RecommendationError::Unavailable,
            None | Some(408 | 500..=599) => RecommendationError::Network,
            _ => RecommendationError::Protocol,
        };
        if matches!(
            error,
            RecommendationError::Network | RecommendationError::Unavailable
        ) {
            state.retry_at = Some(now + Duration::from_secs(5));
        }
        state.error = Some(error);
        Err(error)
    }
}

fn retry_delay(response: &RecommendationResponse) -> Duration {
    Duration::from_secs(
        response
            .headers
            .get("retry-after")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(60)
            .min(86400),
    )
}

fn vote_response(body: &str, desired: bool) -> Option<Option<u64>> {
    let doc: Value = serde_json::from_str(body).ok()?;
    if doc.get("recommended")?.as_bool()? != desired {
        return None;
    }
    let count = doc.get("recommendations")?;
    if count.is_null() {
        Some(None)
    } else {
        count.as_u64().map(Some)
    }
}

fn save(path: &Path, saved: &Saved) -> io::Result<()> {
    let body = toml::to_string(saved).map_err(io::Error::other)?;
    write_text_file_atomic(path, &body, Some(0o600), AtomicWriteFallback::None)
}
