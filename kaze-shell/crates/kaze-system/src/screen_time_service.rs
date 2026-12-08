use crate::app_identity::{find_desktop_entry, resolve_running_desktop_entry};
use crate::desktop_entry::DesktopEntry;
use crate::internal_app_metadata::app_definition_for_app_id;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const RETENTION_DAYS: usize = 14;
const MAX_LISTED_APPS: usize = 12;
const MAX_CHART_SERIES: usize = 5;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScreenTimeAppUsage {
    pub app_key: String,
    pub display_name: String,
    pub total: Duration,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScreenTimeChartSeries {
    pub app_key: String,
    pub display_name: String,
    pub buckets: Vec<Duration>,
    pub total: Duration,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScreenTimeSnapshot {
    pub range_days: usize,
    pub hourly_buckets: bool,
    pub total: Duration,
    pub buckets: Vec<Duration>,
    pub bucket_labels: Vec<String>,
    pub bucket_day_keys: Vec<String>,
    pub chart_series: Vec<ScreenTimeChartSeries>,
    pub apps: Vec<ScreenTimeAppUsage>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayRecord {
    #[serde(default)]
    pub apps: HashMap<String, i64>,
    #[serde(default)]
    pub hourly: [i64; 24],
    #[serde(default)]
    pub app_hourly: HashMap<String, [i64; 24]>,
}

fn local_tm(tp: SystemTime) -> libc::tm {
    let secs = match tp.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as libc::time_t,
        Err(e) => -(e.duration().as_secs() as libc::time_t),
    };
    let mut out = std::mem::MaybeUninit::<libc::tm>::zeroed();
    unsafe {
        libc::localtime_r(&secs, out.as_mut_ptr());
        out.assume_init()
    }
}

pub fn local_day_key(tp: SystemTime) -> String {
    let tm = local_tm(tp);
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

pub fn local_hour(tp: SystemTime) -> usize {
    local_tm(tp).tm_hour.clamp(0, 23) as usize
}

fn local_day_key_for_offset(now: SystemTime, days_ago: i32) -> String {
    let mut tm = local_tm(now);
    tm.tm_hour = 12;
    tm.tm_min = 0;
    tm.tm_sec = 0;
    tm.tm_isdst = -1;
    tm.tm_mday -= days_ago;
    if unsafe { libc::mktime(&mut tm) } == -1 {
        tm = local_tm(now);
    }
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

fn parse_day_key_tm(day_key: &str) -> Option<libc::tm> {
    let mut parts = day_key.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: i32 = parts.next()?.parse().ok()?;
    let day: i32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month - 1;
    tm.tm_mday = day;
    tm.tm_hour = 12;
    tm.tm_isdst = -1;
    if unsafe { libc::mktime(&mut tm) } == -1 {
        return None;
    }
    Some(tm)
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn short_day_label(day_key: &str) -> String {
    let Some(tm) = parse_day_key_tm(day_key) else {
        return day_key.to_string();
    };
    WEEKDAYS
        .get(tm.tm_wday as usize)
        .map(|s| (*s).to_string())
        .unwrap_or_else(|| day_key.to_string())
}

pub fn day_display_name(day_key: &str) -> String {
    let Some(tm) = parse_day_key_tm(day_key) else {
        return day_key.to_string();
    };
    let Some(wday) = WEEKDAYS.get(tm.tm_wday as usize) else {
        return day_key.to_string();
    };
    let Some(mon) = MONTHS.get(tm.tm_mon as usize) else {
        return day_key.to_string();
    };
    format!("{wday} \u{00b7} {mon} {:02}", tm.tm_mday)
}

pub fn canonical_app_key(app_key: &str) -> &str {
    app_key.split('\x1f').next().unwrap_or(app_key)
}

fn normalized_app_token(value: &str) -> String {
    value
        .chars()
        .filter(|&ch| ch != '.' && ch != '-' && ch != '_' && !ch.is_whitespace())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn normalized_contains(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let hay = normalized_app_token(haystack);
    let ned = normalized_app_token(needle);
    !hay.is_empty() && hay.contains(&ned)
}

pub fn is_screen_time_excluded_app_key(app_key: &str, entries: &[DesktopEntry]) -> bool {
    if app_key.is_empty() || app_key == "unknown" {
        return true;
    }
    if app_key.starts_with("title:") {
        return false;
    }
    let base_key = canonical_app_key(app_key);
    if base_key.is_empty() {
        return true;
    }
    if app_definition_for_app_id(base_key).is_some() {
        return true;
    }
    let lower = base_key.to_ascii_lowercase();
    if lower.starts_with("dev.kaze-shell.")
        || lower.starts_with("dev.kaze.")
        || lower.starts_with("org.kaze.")
    {
        return true;
    }

    const EXCLUDED_SUBSTRINGS: [&str; 8] = [
        "xdg-desktop-portal",
        "xdgdesktopportal",
        "org.freedesktop.portal",
        "org.freedesktop.policykit",
        "polkit",
        "gcr-prompter",
        "kwallet",
        "org.gnome.zenity",
    ];
    if EXCLUDED_SUBSTRINGS
        .iter()
        .any(|p| lower.contains(p) || normalized_contains(&lower, p))
    {
        return true;
    }

    const EXCLUDED_EXACT: [&str; 2] = ["xdg-dbus-proxy", "org.freedesktop.dbus"];
    if EXCLUDED_EXACT
        .iter()
        .any(|exact| lower == *exact || normalized_contains(&lower, exact))
    {
        return true;
    }

    let Some(entry) = find_desktop_entry(base_key, entries, &[]) else {
        return false;
    };
    if !entry.no_display {
        return false;
    }
    let id_lower = &entry.id_lower;
    entry.categories_lower.contains("utility")
        || id_lower.contains("portal")
        || id_lower.contains("polkit")
        || id_lower.contains("auth")
        || id_lower.contains("kwallet")
        || id_lower.contains("gcr")
}

fn prune_excluded_app_keys(day: &mut DayRecord, entries: &[DesktopEntry]) -> bool {
    let apps_before = day.apps.len();
    let hourly_before = day.app_hourly.len();
    day.apps
        .retain(|key, _| !is_screen_time_excluded_app_key(key, entries));
    day.app_hourly
        .retain(|key, _| !is_screen_time_excluded_app_key(key, entries));
    day.apps.len() != apps_before || day.app_hourly.len() != hourly_before
}

fn display_name_for_app_key(app_key: &str, entries: &[DesktopEntry]) -> String {
    if app_key.is_empty() || app_key == "unknown" {
        return String::new();
    }
    if let Some(title) = app_key.strip_prefix("title:") {
        return title.to_string();
    }
    if let Some((_, embedded_title)) = app_key.split_once('\x1f') {
        if !embedded_title.is_empty() {
            return embedded_title.to_string();
        }
    }
    let base_key = canonical_app_key(app_key);
    if let Some(entry) = find_desktop_entry(base_key, entries, &[]) {
        if !entry.name.is_empty() {
            return entry.name.clone();
        }
        if !entry.generic_name.is_empty() {
            return entry.generic_name.clone();
        }
    }
    let resolved = resolve_running_desktop_entry(base_key, entries, Path::new(""));
    if !resolved.name.is_empty() {
        return resolved.name;
    }
    if !resolved.generic_name.is_empty() {
        return resolved.generic_name;
    }
    base_key.to_string()
}

fn sum_apps(day: &DayRecord) -> i64 {
    day.apps.values().copied().sum()
}

fn sum_hourly(day: &DayRecord) -> i64 {
    day.hourly.iter().copied().sum()
}

fn app_seconds_for_key(day: &DayRecord, app_key: &str) -> i64 {
    day.apps
        .iter()
        .filter(|(stored, _)| canonical_app_key(stored) == app_key)
        .map(|(_, &secs)| secs)
        .sum()
}

fn distribute_seconds_across_hourly(
    amount: i64,
    profile: &DayRecord,
    buckets: &mut [Duration],
    now: SystemTime,
) {
    if amount <= 0 || buckets.is_empty() {
        return;
    }
    let profile_total = sum_hourly(profile);
    if profile_total <= 0 {
        let hour = local_hour(now).min(buckets.len() - 1);
        buckets[hour] += Duration::from_secs(amount as u64);
        return;
    }
    let mut assigned = 0i64;
    let mut largest_hour = 0usize;
    let mut largest_share = -1i64;
    for (hour, bucket) in buckets.iter_mut().enumerate().take(profile.hourly.len()) {
        let share = (amount * profile.hourly[hour]) / profile_total;
        *bucket += Duration::from_secs(share.max(0) as u64);
        assigned += share;
        if share > largest_share {
            largest_share = share;
            largest_hour = hour;
        }
    }
    let remainder = amount - assigned;
    if remainder > 0 {
        buckets[largest_hour] += Duration::from_secs(remainder as u64);
    }
}

fn materialize_day_for_charts(source: &DayRecord, now: SystemTime) -> DayRecord {
    let mut day = source.clone();
    let apps_total = sum_apps(&day);
    let mut hourly_total = sum_hourly(&day);
    if hourly_total < apps_total {
        day.hourly = [0; 24];
        for buckets in day.app_hourly.values() {
            for hour in 0..24 {
                day.hourly[hour] += buckets[hour];
            }
        }
        hourly_total = sum_hourly(&day);
    }
    if hourly_total < apps_total {
        day.hourly = [0; 24];
        day.hourly[local_hour(now)] = apps_total;
    }
    day
}

pub struct ScreenTimeService {
    storage_path: PathBuf,
    current_day_key: String,
    current_day: DayRecord,
    days: HashMap<String, DayRecord>,
    desktop_entries: Vec<DesktopEntry>,
    active_app_key: String,
    active_since: Option<Instant>,
    dirty: bool,
    enabled: bool,
    session_locked: bool,
    suspend_paused: bool,
    change_callback: Option<Box<dyn FnMut() + Send>>,
}

impl Default for ScreenTimeService {
    fn default() -> Self {
        Self::new(PathBuf::from("screen_time.json"))
    }
}

impl ScreenTimeService {
    pub fn new(storage_path: impl Into<PathBuf>) -> Self {
        let mut service = Self {
            storage_path: storage_path.into(),
            current_day_key: String::new(),
            current_day: DayRecord::default(),
            days: HashMap::new(),
            desktop_entries: Vec::new(),
            active_app_key: String::new(),
            active_since: None,
            dirty: false,
            enabled: false,
            session_locked: false,
            suspend_paused: false,
            change_callback: None,
        };
        service.load();
        service.ensure_current_day(SystemTime::now());
        service
    }

    pub fn set_desktop_entries(&mut self, entries: Vec<DesktopEntry>) {
        self.desktop_entries = entries;
    }

    pub fn set_change_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.change_callback = Some(Box::new(callback));
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !self.enabled {
            self.flush_active_session(Instant::now(), SystemTime::now());
            self.active_app_key.clear();
            self.active_since = None;
            if self.dirty {
                self.save();
            }
        }
        self.emit_changed();
    }

    pub fn set_session_locked(&mut self, locked: bool) {
        if self.session_locked == locked {
            return;
        }
        self.session_locked = locked;
        if locked {
            self.pause_tracking();
        }
    }

    pub fn set_suspend_paused(&mut self, paused: bool) {
        if self.suspend_paused == paused {
            return;
        }
        self.suspend_paused = paused;
        if paused {
            self.pause_tracking();
        }
    }

    pub fn shutdown(&mut self) {
        self.flush_active_session(Instant::now(), SystemTime::now());
        if self.dirty {
            self.save();
        }
    }

    pub fn on_focus_change(
        &mut self,
        app_id: Option<&str>,
        title: Option<&str>,
        now_mono: Instant,
        now_wall: SystemTime,
    ) {
        if !self.enabled || self.session_locked || self.suspend_paused {
            return;
        }
        let candidate = match (app_id, title) {
            (Some(id), _) if !id.is_empty() => id.to_string(),
            (_, Some(t)) if !t.is_empty() => format!("title:{t}"),
            (Some(_), _) | (_, Some(_)) => "unknown".to_string(),
            (None, None) => String::new(),
        };
        if !candidate.is_empty()
            && is_screen_time_excluded_app_key(&candidate, &self.desktop_entries)
        {
            return;
        }
        if candidate.is_empty() {
            self.flush_active_session(now_mono, now_wall);
            self.active_app_key.clear();
            self.active_since = None;
            return;
        }
        if candidate == self.active_app_key {
            return;
        }
        self.flush_active_session(now_mono, now_wall);
        self.active_app_key = candidate;
        self.active_since = Some(now_mono);
    }

    pub fn next_tick_delay(&self, now_wall: SystemTime) -> Option<Duration> {
        if !self.enabled
            || self.session_locked
            || self.suspend_paused
            || self.active_app_key.is_empty()
        {
            return None;
        }
        let since_epoch = now_wall.duration_since(UNIX_EPOCH).unwrap_or_default();
        let remainder_ms = (since_epoch.as_millis() % 60_000) as u64;
        Some(Duration::from_millis((60_000 - remainder_ms).max(1)))
    }

    pub fn tick(&mut self, now_mono: Instant, now_wall: SystemTime) {
        if !self.enabled || self.session_locked || self.suspend_paused {
            return;
        }
        self.flush_active_session(now_mono, now_wall);
        if self.dirty {
            self.save();
        }
    }

    pub fn clear_all(&mut self) {
        self.active_app_key.clear();
        self.active_since = None;
        self.days.clear();
        self.current_day = DayRecord::default();
        self.current_day_key.clear();
        self.ensure_current_day(SystemTime::now());
        self.dirty = true;
        self.save();
        self.emit_changed();
    }

    pub fn snapshot(&mut self, range_days: usize) -> ScreenTimeSnapshot {
        self.snapshot_at(range_days, Instant::now(), SystemTime::now())
    }

    pub fn snapshot_at(
        &mut self,
        range_days: usize,
        now_mono: Instant,
        now_wall: SystemTime,
    ) -> ScreenTimeSnapshot {
        if !self.enabled {
            return ScreenTimeSnapshot::default();
        }
        self.flush_active_session(now_mono, now_wall);
        let range_days = range_days.clamp(1, RETENTION_DAYS);
        if range_days == 1 {
            let today_key = local_day_key_for_offset(now_wall, 0);
            let day = self
                .day_record_for_key(&today_key)
                .or_else(|| {
                    (!self.current_day_key.is_empty())
                        .then(|| self.day_record_for_key(&self.current_day_key))
                        .flatten()
                })
                .cloned();
            return match day {
                Some(record) => self.build_hourly_snapshot(&record, now_wall),
                None => ScreenTimeSnapshot {
                    range_days: 1,
                    hourly_buckets: true,
                    buckets: vec![Duration::ZERO; 24],
                    ..ScreenTimeSnapshot::default()
                },
            };
        }

        let day_keys: Vec<String> = (0..range_days)
            .rev()
            .map(|offset| local_day_key_for_offset(now_wall, offset as i32))
            .collect();
        let mut snapshot = ScreenTimeSnapshot {
            range_days,
            hourly_buckets: false,
            total: Duration::ZERO,
            buckets: vec![Duration::ZERO; day_keys.len()],
            bucket_labels: Vec::with_capacity(day_keys.len()),
            bucket_day_keys: day_keys.clone(),
            chart_series: Vec::new(),
            apps: Vec::new(),
        };

        let mut merged_apps: HashMap<String, i64> = HashMap::new();
        for (day_index, day_key) in day_keys.iter().enumerate() {
            snapshot.bucket_labels.push(short_day_label(day_key));
            let Some(day) = self.day_record_for_key(day_key) else {
                continue;
            };
            let mut day_total = 0i64;
            for (app_key, &seconds) in &day.apps {
                if seconds <= 0 || is_screen_time_excluded_app_key(app_key, &self.desktop_entries) {
                    continue;
                }
                day_total += seconds;
                *merged_apps
                    .entry(canonical_app_key(app_key).to_string())
                    .or_default() += seconds;
            }
            snapshot.buckets[day_index] = Duration::from_secs(day_total as u64);
            snapshot.total += Duration::from_secs(day_total as u64);
        }

        let ranked_apps = self.rank_apps(merged_apps);
        snapshot.apps = ranked_apps.iter().take(MAX_LISTED_APPS).cloned().collect();
        for app in ranked_apps.iter().take(MAX_CHART_SERIES) {
            let mut series = ScreenTimeChartSeries {
                app_key: app.app_key.clone(),
                display_name: app.display_name.clone(),
                buckets: vec![Duration::ZERO; day_keys.len()],
                total: app.total,
            };
            for (day_index, day_key) in day_keys.iter().enumerate() {
                if let Some(day) = self.day_record_for_key(day_key) {
                    let secs = app_seconds_for_key(day, &app.app_key).max(0) as u64;
                    series.buckets[day_index] += Duration::from_secs(secs);
                }
            }
            snapshot.chart_series.push(series);
        }
        snapshot
    }

    pub fn snapshot_for_day(&mut self, day_key: &str) -> ScreenTimeSnapshot {
        self.snapshot_for_day_at(day_key, Instant::now(), SystemTime::now())
    }

    pub fn snapshot_for_day_at(
        &mut self,
        day_key: &str,
        now_mono: Instant,
        now_wall: SystemTime,
    ) -> ScreenTimeSnapshot {
        if !self.enabled || day_key.is_empty() {
            return ScreenTimeSnapshot::default();
        }
        self.flush_active_session(now_mono, now_wall);
        match self.day_record_for_key(day_key).cloned() {
            Some(day) => self.build_hourly_snapshot(&day, now_wall),
            None => ScreenTimeSnapshot {
                range_days: 1,
                hourly_buckets: true,
                buckets: vec![Duration::ZERO; 24],
                ..ScreenTimeSnapshot::default()
            },
        }
    }

    fn build_hourly_snapshot(&self, day: &DayRecord, now_wall: SystemTime) -> ScreenTimeSnapshot {
        let materialized = materialize_day_for_charts(day, now_wall);
        let mut buckets = vec![Duration::ZERO; 24];
        let mut total = Duration::ZERO;
        for hour in 0..24 {
            let secs = materialized.hourly[hour].max(0) as u64;
            buckets[hour] = Duration::from_secs(secs);
            total += Duration::from_secs(secs);
        }
        let mut merged_apps: HashMap<String, i64> = HashMap::new();
        for (app_key, &seconds) in &materialized.apps {
            if seconds > 0 && !is_screen_time_excluded_app_key(app_key, &self.desktop_entries) {
                *merged_apps
                    .entry(canonical_app_key(app_key).to_string())
                    .or_default() += seconds;
            }
        }
        let ranked_apps = self.rank_apps(merged_apps);
        let apps: Vec<ScreenTimeAppUsage> =
            ranked_apps.iter().take(MAX_LISTED_APPS).cloned().collect();
        let mut chart_series = Vec::new();
        for app in ranked_apps.iter().take(MAX_CHART_SERIES) {
            let mut series = ScreenTimeChartSeries {
                app_key: app.app_key.clone(),
                display_name: app.display_name.clone(),
                buckets: vec![Duration::ZERO; 24],
                total: app.total,
            };
            let mut matched_hourly = false;
            for (stored_key, hourly) in &materialized.app_hourly {
                if canonical_app_key(stored_key) != app.app_key {
                    continue;
                }
                matched_hourly = true;
                for hour in 0..24 {
                    series.buckets[hour] += Duration::from_secs(hourly[hour].max(0) as u64);
                }
            }
            if !matched_hourly {
                let app_total = app_seconds_for_key(&materialized, &app.app_key);
                if app_total > 0 {
                    distribute_seconds_across_hourly(
                        app_total,
                        &materialized,
                        &mut series.buckets,
                        now_wall,
                    );
                }
            }
            chart_series.push(series);
        }
        ScreenTimeSnapshot {
            range_days: 1,
            hourly_buckets: true,
            total,
            buckets,
            bucket_labels: Vec::new(),
            bucket_day_keys: Vec::new(),
            chart_series,
            apps,
        }
    }

    fn rank_apps(&self, merged: HashMap<String, i64>) -> Vec<ScreenTimeAppUsage> {
        let mut apps: Vec<ScreenTimeAppUsage> = merged
            .into_iter()
            .map(|(app_key, seconds)| {
                let mut display_name = display_name_for_app_key(&app_key, &self.desktop_entries);
                if display_name.is_empty() {
                    display_name = app_key.clone();
                }
                ScreenTimeAppUsage {
                    app_key,
                    display_name,
                    total: Duration::from_secs(seconds.max(0) as u64),
                }
            })
            .collect();
        apps.sort_by(|a, b| {
            b.total
                .cmp(&a.total)
                .then_with(|| a.display_name.cmp(&b.display_name))
        });
        apps
    }

    fn pause_tracking(&mut self) {
        if self.enabled {
            self.flush_active_session(Instant::now(), SystemTime::now());
            if self.dirty {
                self.save();
            }
        }
        self.active_app_key.clear();
        self.active_since = None;
    }

    fn day_record_for_key(&self, day_key: &str) -> Option<&DayRecord> {
        if day_key == self.current_day_key {
            Some(&self.current_day)
        } else {
            self.days.get(day_key)
        }
    }

    fn flush_active_session(&mut self, now_mono: Instant, now_wall: SystemTime) {
        if self.active_app_key.is_empty()
            || is_screen_time_excluded_app_key(&self.active_app_key, &self.desktop_entries)
        {
            return;
        }
        let Some(since) = self.active_since else {
            return;
        };
        let elapsed_secs = now_mono.saturating_duration_since(since).as_secs();
        if elapsed_secs == 0 {
            return;
        }
        let elapsed = Duration::from_secs(elapsed_secs);
        let new_since = since + elapsed;
        self.active_since = Some(new_since);
        self.ensure_current_day(now_wall);

        let remainder = now_mono.saturating_duration_since(new_since);
        let wall_end = now_wall.checked_sub(remainder).unwrap_or(now_wall);
        let wall_end_secs = wall_end
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let wall_end_floor = UNIX_EPOCH + Duration::from_secs(wall_end_secs);
        let mut cursor = wall_end_floor.checked_sub(elapsed).unwrap_or(UNIX_EPOCH);

        while cursor < wall_end_floor {
            let tm = local_tm(cursor);
            let until_next_hour = (3600 - tm.tm_min * 60 - tm.tm_sec).max(1) as u64;
            let remaining = wall_end_floor
                .duration_since(cursor)
                .unwrap_or_default()
                .as_secs();
            let chunk_secs = until_next_hour.min(remaining).max(1);
            let day_key = local_day_key(cursor);
            let hour = tm.tm_hour.clamp(0, 23) as usize;
            let day = if day_key == self.current_day_key {
                &mut self.current_day
            } else {
                self.days.entry(day_key).or_default()
            };
            *day.apps.entry(self.active_app_key.clone()).or_default() += chunk_secs as i64;
            day.hourly[hour] += chunk_secs as i64;
            day.app_hourly
                .entry(self.active_app_key.clone())
                .or_insert([0; 24])[hour] += chunk_secs as i64;
            cursor += Duration::from_secs(chunk_secs);
        }

        self.dirty = true;
        self.emit_changed();
    }

    fn ensure_current_day(&mut self, now_wall: SystemTime) {
        let day_key = local_day_key(now_wall);
        if !self.current_day_key.is_empty() && day_key == self.current_day_key {
            return;
        }
        if !self.current_day_key.is_empty() {
            let stored = self.days.entry(self.current_day_key.clone()).or_default();
            for (key, &secs) in &self.current_day.apps {
                *stored.apps.entry(key.clone()).or_default() += secs;
            }
            for (key, buckets) in &self.current_day.app_hourly {
                let stored_buckets = stored.app_hourly.entry(key.clone()).or_insert([0; 24]);
                for hour in 0..24 {
                    stored_buckets[hour] += buckets[hour];
                }
            }
            for hour in 0..24 {
                stored.hourly[hour] += self.current_day.hourly[hour];
            }
            self.current_day = DayRecord::default();
        }
        self.current_day_key = day_key.clone();
        self.current_day = self.days.remove(&day_key).unwrap_or_default();
        self.prune_old_days();
        self.dirty = true;
    }

    fn prune_old_days(&mut self) {
        if self.days.len() <= RETENTION_DAYS {
            return;
        }
        let mut keys: Vec<String> = self
            .days
            .keys()
            .filter(|k| *k != &self.current_day_key)
            .cloned()
            .collect();
        keys.sort();
        for key in keys {
            if self.days.len() <= RETENTION_DAYS {
                break;
            }
            self.days.remove(&key);
        }
    }

    pub fn load(&mut self) {
        let Ok(content) = fs::read_to_string(&self.storage_path) else {
            return;
        };
        let Ok(parsed) = serde_json::from_str::<HashMap<String, DayRecord>>(&content) else {
            return;
        };
        let mut pruned_stored = false;
        for (day_key, mut record) in parsed {
            if prune_excluded_app_keys(&mut record, &self.desktop_entries) {
                pruned_stored = true;
            }
            self.days.insert(day_key, record);
        }
        if prune_excluded_app_keys(&mut self.current_day, &self.desktop_entries) || pruned_stored {
            self.dirty = true;
        }
    }

    pub fn save(&mut self) {
        if let Some(parent) = self.storage_path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let mut all = self.days.clone();
        if !self.current_day_key.is_empty() {
            all.insert(self.current_day_key.clone(), self.current_day.clone());
        }
        if let Ok(mut serialized) = serde_json::to_string_pretty(&all) {
            serialized.push('\n');
            if fs::write(&self.storage_path, serialized).is_ok() {
                self.dirty = false;
            }
        }
    }

    fn emit_changed(&mut self) {
        if let Some(cb) = self.change_callback.as_mut() {
            cb();
        }
    }
}

pub fn load_storage_path(state_dir: &Path) -> PathBuf {
    if state_dir.as_os_str().is_empty() {
        PathBuf::from("screen_time.json")
    } else {
        state_dir.join("screen_time.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_portals_tracks_focus_and_persists_json() {
        assert!(is_screen_time_excluded_app_key(
            "xdg-desktop-portal-gtk",
            &[]
        ));
        assert!(is_screen_time_excluded_app_key("dev.kaze.settings", &[]));
        assert!(!is_screen_time_excluded_app_key("firefox", &[]));
        assert!(!is_screen_time_excluded_app_key("title:Terminal", &[]));

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("screen_time.json");
        let t0_mono = Instant::now();
        let t0_wall = SystemTime::now();

        {
            let mut service = ScreenTimeService::new(&path);
            service.set_enabled(true);
            service.on_focus_change(Some("firefox"), None, t0_mono, t0_wall);
            service.on_focus_change(
                Some("xdg-desktop-portal-gtk"),
                None,
                t0_mono + Duration::from_secs(10),
                t0_wall + Duration::from_secs(10),
            );
            let snap = service.snapshot_at(
                1,
                t0_mono + Duration::from_secs(125),
                t0_wall + Duration::from_secs(125),
            );
            assert_eq!(snap.total, Duration::from_secs(125));
            assert_eq!(snap.apps.len(), 1);
            assert_eq!(snap.apps[0].app_key, "firefox");
            service.save();
        }

        let mut reloaded = ScreenTimeService::new(&path);
        reloaded.set_enabled(true);
        let snap = reloaded.snapshot_at(
            1,
            t0_mono + Duration::from_secs(125),
            t0_wall + Duration::from_secs(125),
        );
        assert_eq!(snap.total, Duration::from_secs(125));
        assert!(day_display_name("2026-03-15").contains("\u{00b7}"));
    }
}
