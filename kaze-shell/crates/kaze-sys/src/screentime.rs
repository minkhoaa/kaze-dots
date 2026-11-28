use kaze_core::crypto::{EncryptedRecordStore, MasterKey};
use kaze_core::layout::xdg_state_home;
use kaze_core::{ScreenTimeAppUsage, ScreenTimeConfig, ScreenTimeState};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct PersistedDay {
    total_secs: u64,
    hourly_secs: [u64; 24],
    apps: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct PersistedScreenTime {
    days: BTreeMap<u64, PersistedDay>, // epoch_day -> usage
}

/// Pure event-delta screen time tracker (zero polling timers):
/// updates ONLY on focus switches, idle/lock pause edges, or explicit reset/flush.
pub struct ScreenTimeTracker {
    enabled: bool,
    retention_days: u32,
    ignore_apps: BTreeSet<String>,
    paused: bool,
    active_app: Option<String>,
    active_since_secs: Option<u64>,
    epoch_origin_secs: u64,
    monotonic_origin: Instant,
    data: PersistedScreenTime,
    store_path: Option<PathBuf>,
    key: Option<MasterKey>,
}

impl ScreenTimeTracker {
    pub fn new(
        cfg: &ScreenTimeConfig,
        store_path: Option<PathBuf>,
        key: Option<MasterKey>,
        epoch_origin_secs: u64,
        monotonic_origin: Instant,
    ) -> Self {
        let mut tracker = Self {
            enabled: cfg.enabled,
            retention_days: cfg.retention_days.clamp(1, 90),
            ignore_apps: ignored(&cfg.ignore_apps),
            paused: false,
            active_app: None,
            active_since_secs: None,
            epoch_origin_secs,
            monotonic_origin,
            data: PersistedScreenTime::default(),
            store_path,
            key,
        };
        tracker.load();
        tracker
    }

    pub fn default_store_path() -> Result<PathBuf, String> {
        Ok(xdg_state_home()?.join("kaze").join("screentime.enc"))
    }

    pub fn configure(&mut self, cfg: &ScreenTimeConfig, now: Instant) {
        let ignore_apps = ignored(&cfg.ignore_apps);
        let retention_days = cfg.retention_days.clamp(1, 90);
        if self.enabled == cfg.enabled
            && self.ignore_apps == ignore_apps
            && self.retention_days == retention_days
        {
            return;
        }
        let now = self.epoch_secs(now);
        self.flush_elapsed(now);
        self.enabled = cfg.enabled;
        self.ignore_apps = ignore_apps;
        self.retention_days = retention_days;
        let first_day = self.retention_bounds(now) / 86400;
        self.data.days.retain(|day, _| *day >= first_day);
        self.start_tracking(now);
        self.save();
    }

    pub fn on_focus_change(&mut self, app_id: Option<&str>, now: Instant) -> ScreenTimeState {
        let app = app_id.map(normalize_app).filter(|id| !id.is_empty());
        if self.active_app != app {
            let epoch = self.epoch_secs(now);
            self.flush_elapsed(epoch);
            self.active_app = app;
            self.start_tracking(epoch);
        }
        self.snapshot(now)
    }

    pub fn set_paused(&mut self, paused: bool, now: Instant) -> ScreenTimeState {
        if self.paused != paused {
            let epoch = self.epoch_secs(now);
            self.flush_elapsed(epoch);
            self.paused = paused;
            self.start_tracking(epoch);
        }
        self.snapshot(now)
    }

    pub fn reset(&mut self, now: Instant) -> ScreenTimeState {
        self.data.days.clear();
        self.start_tracking(self.epoch_secs(now));
        self.save();
        self.snapshot(now)
    }

    fn epoch_secs(&self, now: Instant) -> u64 {
        self.epoch_origin_secs.saturating_add(
            now.saturating_duration_since(self.monotonic_origin)
                .as_secs(),
        )
    }

    fn start_tracking(&mut self, now: u64) {
        self.active_since_secs = (self.enabled
            && !self.paused
            && self
                .active_app
                .as_ref()
                .is_some_and(|app| !self.ignore_apps.contains(app)))
        .then_some(now);
    }

    fn flush_elapsed(&mut self, now: u64) {
        if let (Some(app), Some(since)) =
            (self.active_app.as_deref(), self.active_since_secs.take())
        {
            let bounds = self.retention_bounds(now);
            let since = since.max(bounds);
            if since < now {
                record_elapsed(&mut self.data, app, since, now);
                self.data.days.retain(|day, _| *day >= bounds / 86400);
                self.save();
            }
        }
    }

    fn retention_bounds(&self, now: u64) -> u64 {
        (now / 86400).saturating_sub(u64::from(self.retention_days - 1)) * 86400
    }

    pub fn snapshot(&self, now: Instant) -> ScreenTimeState {
        let now = self.epoch_secs(now);
        let today = now / 86400;
        let mut data = Cow::Borrowed(&self.data);
        if let (Some(app), Some(since)) = (self.active_app.as_deref(), self.active_since_secs) {
            record_elapsed(
                data.to_mut(),
                app,
                since.max(self.retention_bounds(now)),
                now,
            );
        }
        let today_entry = data.days.get(&today);
        ScreenTimeState {
            enabled: self.enabled,
            paused: self.paused,
            ignore_apps: self.ignore_apps.iter().cloned().collect(),
            today_total_secs: today_entry.map_or(0, |entry| entry.total_secs),
            today_hourly_secs: today_entry.map_or([0; 24], |entry| entry.hourly_secs),
            three_day_secs: day_series(&data.days, today, 3),
            fourteen_day_secs: day_series(&data.days, today, 14),
            top_apps_today: top_apps_for_range(&data.days, &self.ignore_apps, today, 1),
            top_apps_3d: top_apps_for_range(&data.days, &self.ignore_apps, today, 3),
            top_apps_14d: top_apps_for_range(&data.days, &self.ignore_apps, today, 14),
        }
    }

    fn load(&mut self) {
        let (Some(ref path), Some(ref key)) = (&self.store_path, &self.key) else {
            return;
        };
        let (records, _) = EncryptedRecordStore::load_records(path, key);
        if let Some(first) = records.first() {
            if let Ok(parsed) = serde_json::from_slice::<PersistedScreenTime>(first) {
                self.data = parsed;
            }
        }
    }

    fn save(&self) {
        let (Some(ref path), Some(ref key)) = (&self.store_path, &self.key) else {
            return;
        };
        save_encrypted_json(path, key, &self.data);
    }
}

fn save_encrypted_json(path: &Path, key: &MasterKey, val: &PersistedScreenTime) {
    if let Ok(bytes) = serde_json::to_vec(val) {
        let _ = EncryptedRecordStore::save_records(path, key, &[bytes.as_slice()]);
    }
}

fn normalize_app(id: &str) -> String {
    id.trim().to_ascii_lowercase()
}

fn ignored(apps: &[String]) -> BTreeSet<String> {
    apps.iter()
        .map(|app| normalize_app(app))
        .filter(|app| !app.is_empty())
        .collect()
}

fn record_elapsed(data: &mut PersistedScreenTime, app: &str, mut since: u64, now: u64) {
    while since < now {
        let hour = since / 3600;
        let end = (hour + 1).saturating_mul(3600).min(now);
        let elapsed = end - since;
        let entry = data.days.entry(hour / 24).or_default();
        entry.total_secs = entry.total_secs.saturating_add(elapsed);
        let bin = &mut entry.hourly_secs[(hour % 24) as usize];
        *bin = bin.saturating_add(elapsed);
        let total = entry.apps.entry(app.to_owned()).or_default();
        *total = total.saturating_add(elapsed);
        since = end;
    }
}

fn top_apps_for_range(
    days: &BTreeMap<u64, PersistedDay>,
    ignore: &BTreeSet<String>,
    today: u64,
    span: u64,
) -> Vec<ScreenTimeAppUsage> {
    let min_day = today.saturating_sub(span.saturating_sub(1));
    let mut totals: BTreeMap<String, u64> = BTreeMap::new();
    for (&day, entry) in days {
        if day >= min_day && day <= today {
            for (app, &secs) in &entry.apps {
                if !ignore.contains(app) {
                    let total = totals.entry(app.clone()).or_default();
                    *total = total.saturating_add(secs);
                }
            }
        }
    }
    let mut out: Vec<ScreenTimeAppUsage> = totals
        .into_iter()
        .map(|(app_id, seconds)| ScreenTimeAppUsage { app_id, seconds })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.seconds));
    out.truncate(8);
    out
}

fn day_series(days: &BTreeMap<u64, PersistedDay>, today: u64, span: u64) -> Vec<(String, u64)> {
    let start = today.saturating_sub(span.saturating_sub(1));
    (start..=today)
        .map(|d| {
            let secs = days.get(&d).map_or(0, |e| e.total_secs);
            (format!("D{}", d % 100), secs)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    #[test]
    fn accumulates_focus_deltas_pauses_on_idle_and_persists_encrypted() {
        let dir = std::env::temp_dir().join(format!("kaze-st-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("st.enc");
        let key = MasterKey::generate();
        let base_ts = 1_700_006_400u64; // divisible-ish epoch day

        let cfg = ScreenTimeConfig::default();
        let clock = Instant::now();
        let at = |secs| clock + Duration::from_secs(secs);
        let mut tracker =
            ScreenTimeTracker::new(&cfg, Some(path.clone()), Some(key.clone()), base_ts, clock);
        tracker.on_focus_change(Some("firefox"), at(0));
        let st1 = tracker.on_focus_change(Some("foot"), at(120));
        assert_eq!(st1.today_total_secs, 120);
        assert_eq!(st1.top_apps_today[0].app_id, "firefox");

        // Pause skips elapsed time while idle/locked.
        tracker.set_paused(true, at(180));
        let st2 = tracker.on_focus_change(Some("foot"), at(500));
        assert_eq!(st2.today_total_secs, 180);

        let tracker2 = ScreenTimeTracker::new(&cfg, Some(path), Some(key), base_ts, clock);
        let reloaded = tracker2.snapshot(at(500));
        assert_eq!(reloaded.today_total_secs, 180);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_snapshots_include_focus_deltas_and_exclude_ignored_apps() {
        let cfg = ScreenTimeConfig {
            ignore_apps: vec![" Example.Hidden ".into()],
            ..Default::default()
        };
        let clock = Instant::now();
        let at = |secs| clock + Duration::from_secs(secs);
        let mut tracker = ScreenTimeTracker::new(&cfg, None, None, 100 * 86400 - 2, clock);
        tracker.on_focus_change(Some("first"), at(0));
        let snapshot = tracker.snapshot(at(3));
        assert_eq!(snapshot.today_total_secs, 1);
        assert_eq!(snapshot.three_day_secs[1].1, 2);
        tracker.on_focus_change(Some("second"), at(5));
        tracker.on_focus_change(Some("EXAMPLE.HIDDEN"), at(8));
        let snapshot = tracker.snapshot(at(20));
        assert_eq!(snapshot.today_total_secs, 6);
        assert_eq!(
            snapshot
                .top_apps_today
                .iter()
                .map(|app| app.app_id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(snapshot.ignore_apps, ["example.hidden"]);
    }
}
