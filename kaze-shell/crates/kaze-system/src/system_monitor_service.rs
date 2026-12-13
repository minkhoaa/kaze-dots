use crate::gpu_monitor::{GpuMetrics, GpuMonitor};
use crate::{cpu_freq, cpu_stat, cpu_temp_sensor};
use std::collections::{HashMap, VecDeque};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const HISTORY_SIZE: usize = 120;
pub const CPU_CORE_INTERVAL: Duration = Duration::from_secs(1);
const BASELINE_WARMUP_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq)]
pub struct MonitorConfig {
    pub enabled: bool,
    pub cpu_temp_sensor_path: String,
    pub cpu_poll_seconds: f32,
    pub gpu_poll_seconds: f32,
    pub memory_poll_seconds: f32,
    pub network_poll_seconds: f32,
    pub disk_poll_seconds: f32,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cpu_temp_sensor_path: String::new(),
            cpu_poll_seconds: 2.0,
            gpu_poll_seconds: 5.0,
            memory_poll_seconds: 2.0,
            network_poll_seconds: 3.0,
            disk_poll_seconds: 10.0,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct SystemStats {
    pub sampled_at: Option<Instant>,
    pub sampled_at_wall: Option<SystemTime>,
    pub cpu_usage_percent: f64,
    pub cpu_core_usage_percent: Vec<f64>,
    pub ram_usage_percent: f64,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub swap_used_mb: u64,
    pub swap_total_mb: u64,
    pub cpu_temp_c: Option<f64>,
    pub cpu_temp_available: bool,
    pub cpu_freq_mhz: f64,
    pub cpu_max_freq_mhz: Option<f64>,
    pub cpu_freq_available: bool,
    pub gpu_temp_c: Option<f64>,
    pub gpu_usage_percent: Option<f64>,
    pub gpu_vram_used_bytes: Option<u64>,
    pub gpu_vram_total_bytes: Option<u64>,
    pub net_rx_bytes_per_sec: f64,
    pub net_tx_bytes_per_sec: f64,
    pub net_throughput_by_interface: HashMap<String, NetThroughput>,
    pub load_avg: [f64; 3],
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct NetThroughput {
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct DiskStats {
    pub usage_percent: f32,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Default)]
struct Disk {
    refs: usize,
    stats: Option<DiskStats>,
    history: VecDeque<f32>,
}

#[derive(Debug, Clone)]
pub struct MonitorPaths {
    pub procfs: PathBuf,
    pub sysfs: PathBuf,
}

impl Default for MonitorPaths {
    fn default() -> Self {
        Self {
            procfs: "/proc".into(),
            sysfs: "/sys".into(),
        }
    }
}

const CPU: usize = 0;
const CORES: usize = 1;
const GPU: usize = 2;
const MEMORY: usize = 3;
const NETWORK: usize = 4;
const DISK: usize = 5;
const HISTORY: usize = 6;

type NetBytes = HashMap<String, (u64, u64)>;

pub struct SystemMonitorService {
    config: MonitorConfig,
    paths: MonitorPaths,
    refs: [usize; 5],
    running: bool,
    due: [Option<Instant>; 7],
    latest: SystemStats,
    history: VecDeque<SystemStats>,
    disks: HashMap<PathBuf, Disk>,
    cpu_freq: cpu_freq::Reader,
    cpu: Option<cpu_stat::Totals>,
    cpu_delta_ready: bool,
    cores: Option<Vec<cpu_stat::Totals>>,
    gpu: GpuMonitor,
    network: Option<(Instant, NetBytes)>,
}

fn interval(seconds: f32) -> Option<Duration> {
    (seconds.is_finite() && seconds > 0.0)
        .then(|| Duration::from_secs_f32(seconds.clamp(1.0, 120.0)))
}

macro_rules! metric {
    ($retain:ident, $release:ident, $index:expr, $timer:expr, $($clear:ident = $value:expr),+) => {
        pub fn $retain(&mut self) {
            if self.refs[$index] == 0 { self.due[$timer] = None; }
            self.refs[$index] = self.refs[$index].saturating_add(1);
        }
        pub fn $release(&mut self) {
            self.refs[$index] = self.refs[$index].saturating_sub(1);
            if self.refs[$index] == 0 { $(self.latest.$clear = $value;)+ }
            self.release_unused();
        }
    };
}

impl SystemMonitorService {
    pub fn new(config: MonitorConfig) -> Self {
        Self::with_paths(config, MonitorPaths::default())
    }

    pub fn with_paths(config: MonitorConfig, paths: MonitorPaths) -> Self {
        Self {
            config,
            cpu_freq: cpu_freq::Reader::new(paths.sysfs.join("devices/system/cpu")),
            paths,
            refs: [0; 5],
            running: false,
            due: [None; 7],
            latest: SystemStats::default(),
            history: VecDeque::new(),
            disks: HashMap::new(),
            cpu: None,
            cpu_delta_ready: false,
            cores: None,
            gpu: GpuMonitor::default(),
            network: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running && self.config.enabled
    }

    pub fn has_cpu_usage(&self) -> bool {
        self.cpu_delta_ready
    }

    pub fn set_active(&mut self, active: bool) {
        if self.running == active {
            return;
        }
        self.running = active;
        self.reset_samples();
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.config.enabled != enabled {
            self.config.enabled = enabled;
            self.reset_samples();
        }
    }

    pub fn apply_config(&mut self, config: MonitorConfig) {
        if self.config == config {
            return;
        }
        let before = self.intervals();
        let sensor_changed = self.config.cpu_temp_sensor_path != config.cpu_temp_sensor_path;
        self.config = config;
        if !self.is_running() {
            self.reset_samples();
            return;
        }
        let after = self.intervals();
        for (index, (a, b)) in before.into_iter().zip(after).enumerate() {
            if a != b {
                self.due[index] = None;
            }
        }
        if after[CPU].is_none() {
            self.cpu = None;
            self.cpu_delta_ready = false;
        }
        if after[NETWORK].is_none() {
            self.network = None;
        }
        if sensor_changed {
            self.due[CPU] = None;
            self.latest.cpu_temp_c = None;
            self.latest.cpu_temp_available = false;
        }
        self.release_unused();
    }

    fn reset_samples(&mut self) {
        self.due.fill(None);
        self.cpu = None;
        self.cpu_delta_ready = false;
        self.cores = None;
        self.network = None;
        self.gpu = GpuMonitor::default();
        self.latest.cpu_core_usage_percent.clear();
        self.latest.net_throughput_by_interface.clear();
        self.latest.net_rx_bytes_per_sec = 0.0;
        self.latest.net_tx_bytes_per_sec = 0.0;
        self.release_unused();
    }

    fn release_unused(&mut self) {
        if self.refs[1] == 0 {
            self.cores = None;
        }
        if self.refs[3] == 0 {
            self.gpu.release_usage();
        }
        if self.intervals()[GPU].is_none() {
            self.gpu = GpuMonitor::default();
            self.latest.gpu_temp_c = None;
            self.latest.gpu_usage_percent = None;
            self.latest.gpu_vram_used_bytes = None;
            self.latest.gpu_vram_total_bytes = None;
        }
    }

    metric!(
        retain_cpu_temp,
        release_cpu_temp,
        0,
        CPU,
        cpu_temp_c = None,
        cpu_temp_available = false
    );
    metric!(
        retain_cpu_cores,
        release_cpu_cores,
        1,
        CORES,
        cpu_core_usage_percent = Vec::new()
    );
    metric!(retain_gpu_temp, release_gpu_temp, 2, GPU, gpu_temp_c = None);
    metric!(
        retain_gpu_usage,
        release_gpu_usage,
        3,
        GPU,
        gpu_usage_percent = None
    );
    metric!(
        retain_gpu_vram,
        release_gpu_vram,
        4,
        GPU,
        gpu_vram_used_bytes = None,
        gpu_vram_total_bytes = None
    );

    pub fn retain_disk_path(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        if path.as_os_str().is_empty() {
            return;
        }
        let disk = self.disks.entry(path).or_default();
        if disk.refs == 0 {
            self.due[DISK] = None;
        }
        disk.refs = disk.refs.saturating_add(1);
    }

    pub fn release_disk_path(&mut self, path: &Path) {
        if let Some(disk) = self.disks.get_mut(path) {
            disk.refs = disk.refs.saturating_sub(1);
            if disk.refs == 0 {
                self.disks.remove(path);
            }
        }
    }

    fn intervals(&self) -> [Option<Duration>; 7] {
        if !self.is_running() {
            return [None; 7];
        }
        let cfg = &self.config;
        let cpu = interval(cfg.cpu_poll_seconds);
        let cores = (self.refs[1] != 0).then_some(CPU_CORE_INTERVAL);
        let gpu = self.refs[2..]
            .iter()
            .any(|r| *r != 0)
            .then(|| interval(cfg.gpu_poll_seconds))
            .flatten();
        let memory = interval(cfg.memory_poll_seconds);
        let network = interval(cfg.network_poll_seconds);
        let disk = interval(cfg.disk_poll_seconds);
        let history = [cpu, gpu, memory, network, disk]
            .into_iter()
            .flatten()
            .min();
        [cpu, cores, gpu, memory, network, disk, history]
    }

    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        self.intervals()
            .into_iter()
            .zip(self.due)
            .filter_map(|(interval, due)| interval.map(|_| due.unwrap_or(now)))
            .min()
    }

    pub fn history_sample_interval(&self) -> Option<Duration> {
        self.intervals()[HISTORY]
    }
    pub fn latest(&self) -> &SystemStats {
        &self.latest
    }
    pub fn history(&self, count: usize) -> impl Iterator<Item = &SystemStats> {
        self.history
            .iter()
            .skip(self.history.len().saturating_sub(count))
    }
    pub fn disk_stats(&self, path: &Path) -> Option<DiskStats> {
        self.disks.get(path)?.stats
    }
    pub fn disk_usage_percent(&self, path: &Path) -> f32 {
        self.disk_stats(path).map_or(0.0, |disk| disk.usage_percent)
    }
    pub fn disk_total_bytes(&self, path: &Path) -> u64 {
        self.disk_stats(path).map_or(0, |disk| disk.total_bytes)
    }
    pub fn disk_free_bytes(&self, path: &Path) -> u64 {
        self.disk_stats(path).map_or(0, |disk| disk.free_bytes)
    }
    pub fn disk_avail_bytes(&self, path: &Path) -> u64 {
        self.disk_stats(path).map_or(0, |disk| disk.available_bytes)
    }
    pub fn disk_history(&self, path: &Path, count: usize) -> impl Iterator<Item = f32> + '_ {
        self.disks.get(path).into_iter().flat_map(move |disk| {
            disk.history
                .iter()
                .copied()
                .skip(disk.history.len().saturating_sub(count))
        })
    }
    pub fn net_rx_bytes_per_sec(&self, interface: &str) -> f64 {
        if interface.is_empty() {
            self.latest.net_rx_bytes_per_sec
        } else {
            self.latest
                .net_throughput_by_interface
                .get(interface)
                .map_or(0.0, |rate| rate.rx_bytes_per_sec)
        }
    }
    pub fn net_tx_bytes_per_sec(&self, interface: &str) -> f64 {
        if interface.is_empty() {
            self.latest.net_tx_bytes_per_sec
        } else {
            self.latest
                .net_throughput_by_interface
                .get(interface)
                .map_or(0.0, |rate| rate.tx_bytes_per_sec)
        }
    }

    pub fn sample(&mut self, now: Instant, wall: SystemTime) -> bool {
        let intervals = self.intervals();
        let due: [bool; 7] = std::array::from_fn(|i| {
            if let Some(interval) = intervals[i].filter(|_| self.due[i].is_none_or(|at| at <= now))
            {
                self.due[i] = now.checked_add(interval);
                true
            } else {
                false
            }
        });
        let had_cpu = self.cpu.is_some();
        let had_cores = self.cores.is_some();
        let had_network = self.network.is_some();
        if due[CPU] {
            self.sample_cpu();
            if !had_cpu && self.cpu.is_some() {
                if let Some(interval) = intervals[CPU] {
                    self.due[CPU] = now.checked_add(BASELINE_WARMUP_INTERVAL.min(interval));
                }
            }
        }
        if due[CORES] {
            self.sample_cores();
            if !had_cores && self.cores.is_some() {
                if let Some(interval) = intervals[CORES] {
                    self.due[CORES] = now.checked_add(BASELINE_WARMUP_INTERVAL.min(interval));
                }
            }
        }
        if let Some(mem) = (due[MEMORY] || due[DISK]).then(|| self.memory()).flatten() {
            if due[MEMORY] {
                self.latest.ram_total_mb = mem.total / 1024;
                self.latest.ram_used_mb = mem.used / 1024;
                self.latest.ram_usage_percent = 100.0 * mem.used as f64 / mem.total as f64;
            }
            if due[DISK] {
                self.latest.swap_total_mb = mem.swap_total / 1024;
                self.latest.swap_used_mb = mem.swap_used / 1024;
            }
        }
        if due[NETWORK] {
            self.sample_network(now);
            if !had_network && self.network.is_some() {
                if let Some(interval) = intervals[NETWORK] {
                    self.due[NETWORK] = now.checked_add(BASELINE_WARMUP_INTERVAL.min(interval));
                }
            }
        }
        if due[GPU] {
            let gpu = self.gpu.sample(
                &self.paths.sysfs,
                &self.paths.procfs,
                GpuMetrics {
                    temp: self.refs[2] != 0,
                    usage: self.refs[3] != 0,
                    vram: self.refs[4] != 0,
                },
                now,
            );
            self.latest.gpu_temp_c = gpu.temperature;
            self.latest.gpu_usage_percent = gpu.usage;
            self.latest.gpu_vram_used_bytes = gpu.vram.map(|(used, _)| used);
            self.latest.gpu_vram_total_bytes = gpu.vram.map(|(_, total)| total);
        }
        if due[DISK] {
            for (path, disk) in &mut self.disks {
                disk.stats = disk_stats(path);
            }
        }
        if due[HISTORY] {
            self.latest.sampled_at = Some(now);
            self.latest.sampled_at_wall = Some(wall);
            let mut snapshot = self.latest.clone();
            snapshot.cpu_core_usage_percent.clear();
            push_history(&mut self.history, snapshot);
            for disk in self.disks.values_mut() {
                push_history(
                    &mut disk.history,
                    disk.stats.map_or(0.0, |stats| stats.usage_percent),
                );
            }
        }
        due.into_iter().any(|due| due)
    }

    fn sample_cpu(&mut self) {
        if let Some(cpu) = cpu_stat::read_totals(&self.paths.procfs.join("stat")) {
            if let Some(usage) = self.cpu.and_then(|prev| cpu_stat::usage_between(prev, cpu)) {
                self.latest.cpu_usage_percent = usage;
                self.cpu_delta_ready = true;
            }
            self.cpu = Some(cpu);
        }
        if let Ok(text) = fs::read_to_string(self.paths.procfs.join("loadavg")) {
            let mut load = text.split_whitespace().map(str::parse);
            if let [Some(Ok(a)), Some(Ok(b)), Some(Ok(c))] = std::array::from_fn(|_| load.next()) {
                self.latest.load_avg = [a, b, c];
            }
        }
        let freq = self.cpu_freq.read();
        self.latest.cpu_freq_available = freq.cur_mhz.is_some();
        self.latest.cpu_freq_mhz = freq.cur_mhz.unwrap_or_default();
        self.latest.cpu_max_freq_mhz = freq.cur_mhz.and(freq.max_mhz);
        if self.refs[0] != 0 {
            let sensor = cpu_temp_sensor::read(
                &self.paths.sysfs.join("class/hwmon"),
                &self.paths.sysfs.join("class/thermal"),
                &self.config.cpu_temp_sensor_path,
            );
            self.latest.cpu_temp_available = sensor.reading.is_some();
            self.latest.cpu_temp_c = Some(sensor.reading.map_or(40.0, |reading| reading.temp_c));
        }
    }

    fn sample_cores(&mut self) {
        let Some(cores) = cpu_stat::read_core_totals(&self.paths.procfs.join("stat")) else {
            return;
        };
        if let Some(previous) = &self.cores {
            if previous.len() != cores.len() {
                self.latest.cpu_core_usage_percent.clear();
            } else if let Some(usage) = previous
                .iter()
                .zip(&cores)
                .map(|(&a, &b)| cpu_stat::usage_between(a, b))
                .collect::<Option<Vec<_>>>()
            {
                self.latest.cpu_core_usage_percent = usage;
            }
        }
        self.cores = Some(cores);
    }

    fn memory(&self) -> Option<Memory> {
        let memory = fs::read_to_string(self.paths.procfs.join("meminfo")).ok()?;
        let arc = fs::read_to_string(self.paths.procfs.join("spl/kstat/zfs/arcstats"))
            .unwrap_or_default();
        parse_memory(&memory, &arc)
    }

    fn sample_network(&mut self, now: Instant) {
        let Ok(text) = fs::read_to_string(self.paths.procfs.join("net/dev")) else {
            return;
        };
        let current = parse_network(&text);
        let previous = self.network.replace((now, current));
        let Some((_, counters)) = &self.network else {
            return;
        };
        let mut rates = HashMap::new();
        let mut physical = None::<NetThroughput>;
        let mut virtual_rate = NetThroughput::default();
        for (name, &(rx, tx)) in counters {
            let rate = previous
                .as_ref()
                .and_then(|(at, counters)| {
                    let (before_rx, before_tx) = counters.get(name)?;
                    let seconds = now.saturating_duration_since(*at).as_secs_f64();
                    (seconds > 0.0).then(|| NetThroughput {
                        rx_bytes_per_sec: rx.saturating_sub(*before_rx) as f64 / seconds,
                        tx_bytes_per_sec: tx.saturating_sub(*before_tx) as f64 / seconds,
                    })
                })
                .unwrap_or_default();
            let total = if self
                .paths
                .sysfs
                .join("class/net")
                .join(name)
                .join("device")
                .exists()
            {
                physical.get_or_insert_with(NetThroughput::default)
            } else if name != "lo" {
                &mut virtual_rate
            } else {
                rates.insert(name.clone(), rate);
                continue;
            };
            total.rx_bytes_per_sec += rate.rx_bytes_per_sec;
            total.tx_bytes_per_sec += rate.tx_bytes_per_sec;
            rates.insert(name.clone(), rate);
        }
        let total = physical.unwrap_or(virtual_rate);
        self.latest.net_rx_bytes_per_sec = total.rx_bytes_per_sec;
        self.latest.net_tx_bytes_per_sec = total.tx_bytes_per_sec;
        self.latest.net_throughput_by_interface = rates;
    }
}

fn push_history<T>(history: &mut VecDeque<T>, item: T) {
    if history.len() == HISTORY_SIZE {
        history.pop_front();
    }
    history.push_back(item);
}

struct Memory {
    total: u64,
    used: u64,
    swap_total: u64,
    swap_used: u64,
}
fn parse_memory(text: &str, arc: &str) -> Option<Memory> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            line.strip_prefix(key)?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
    };
    let total = value("MemTotal:")?;
    let available = value("MemAvailable:")?;
    if total == 0 || available > total {
        return None;
    }
    let arc_value = |key: &str| {
        arc.lines().find_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next()? == key)
                .then(|| fields.nth(1)?.parse::<u64>().ok())
                .flatten()
        })
    };
    let evictable = arc_value("size")
        .unwrap_or_default()
        .saturating_sub(arc_value("c_min").unwrap_or_default())
        / 1024;
    let swap_total = value("SwapTotal:").unwrap_or_default();
    Some(Memory {
        total,
        used: total.saturating_sub(available.saturating_add(evictable)),
        swap_total,
        swap_used: swap_total.saturating_sub(value("SwapFree:").unwrap_or_default()),
    })
}

fn parse_network(text: &str) -> NetBytes {
    text.lines()
        .filter_map(|line| {
            let (name, counters) = line.split_once(':')?;
            let name = name.trim();
            if name.is_empty() || name.contains('/') || matches!(name, "." | "..") {
                return None;
            }
            let mut fields = counters.split_whitespace();
            let rx = fields.next()?.parse().ok()?;
            let tx = fields.nth(7)?.parse().ok()?;
            (rx != 0 || tx != 0).then(|| (name.to_owned(), (rx, tx)))
        })
        .collect()
}

fn disk_stats(path: &Path) -> Option<DiskStats> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    let stat = unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return None;
        }
        stat.assume_init()
    };
    (stat.f_blocks > 0).then(|| DiskStats {
        usage_percent: 100.0 * stat.f_blocks.saturating_sub(stat.f_bfree) as f32
            / stat.f_blocks as f32,
        total_bytes: stat.f_blocks.saturating_mul(stat.f_frsize),
        free_bytes: stat.f_bfree.saturating_mul(stat.f_frsize),
        available_bytes: stat.f_bavail.saturating_mul(stat.f_frsize),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_snapshot_is_valid_and_missing_paths_are_unavailable() {
        let stats = disk_stats(Path::new("/tmp")).expect("temporary filesystem");
        assert!(stats.total_bytes > 0);
        assert!(stats.free_bytes <= stats.total_bytes);
        assert!(stats.available_bytes <= stats.free_bytes);
        assert!((0.0..=100.0).contains(&stats.usage_percent));
        assert!(disk_stats(Path::new("/definitely-not-a-kaze-filesystem")).is_none());
    }

    #[test]
    fn memory_accounts_for_reclaimable_arc_and_swap() {
        let mem = parse_memory(
            "MemTotal: 8192 kB\nMemAvailable: 4096 kB\nSwapTotal: 2000 kB\nSwapFree: 1000 kB",
            "size 4 2097152\nc_min 4 1048576",
        )
        .expect("memory");
        assert_eq!(mem.used, 3072);
        assert_eq!(mem.swap_used, 1000);
    }

    #[test]
    fn inactive_monitor_has_no_deadline_and_active_network_uses_elapsed_time() {
        let dir = tempfile::tempdir().expect("directory");
        let root = dir.path();
        fs::create_dir_all(root.join("net")).expect("net");
        let write = |rx, tx| {
            fs::write(
                root.join("net/dev"),
                format!("virt: {rx} 0 0 0 0 0 0 0 {tx}"),
            )
            .expect("network counters")
        };
        write(10, 10);
        let config = MonitorConfig {
            cpu_poll_seconds: 0.0,
            memory_poll_seconds: 0.0,
            disk_poll_seconds: 0.0,
            ..Default::default()
        };
        let mut monitor = SystemMonitorService::with_paths(
            config,
            MonitorPaths {
                procfs: root.into(),
                sysfs: root.into(),
            },
        );
        let now = Instant::now();
        assert_eq!(monitor.deadline(now), None);
        monitor.set_active(true);
        assert!(monitor.sample(now, SystemTime::UNIX_EPOCH));
        assert_eq!(
            monitor.history_sample_interval(),
            Some(Duration::from_secs(3))
        );
        write(40, 5);
        assert!(monitor.sample(now + Duration::from_secs(5), SystemTime::UNIX_EPOCH));
        assert_eq!(monitor.net_rx_bytes_per_sec(""), 6.0);
        assert_eq!(monitor.net_tx_bytes_per_sec("virt"), 0.0);
        assert_eq!(monitor.history(120).count(), 2);
        monitor.set_active(false);
        assert_eq!(monitor.deadline(now), None);
    }
}
