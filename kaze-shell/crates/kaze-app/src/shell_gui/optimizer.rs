use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc};

use kaze_shell_session::parity_session::{
    MirrorGroupView, MirrorLeaderView, MirrorRankedRowView, OptimizerView,
};

type WakeupCb = Option<Arc<dyn Fn() + Send + Sync>>;

const BW_STEPS: &[u32] = &[
    10, 25, 50, 100, 200, 300, 500, 1000, 2500, 5000, 10000, 25000, 40000, 100000,
];
const RTT_STEPS: &[u32] = &[10, 20, 30, 50, 80, 120, 180, 250];
const MAX_STDERR_BYTES: u64 = 32 * 1024;
const MAX_PENDING_JSON_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(super) struct MirrorStatusPayload {
    pub active_running: bool,
    pub parallel_downloads: u32,
    pub backup_count: usize,
    pub has_rollback: bool,
    pub rollback_tx_id: String,
    pub staged_writes: usize,
    pub staged_scan_id: Option<String>,
    pub active_timers: Vec<String>,
    pub groups: Vec<MirrorGroupView>,
    pub last_report: Option<MirrorReportPayload>,
}

#[derive(Clone, Debug)]
pub(super) struct MirrorProgressPayload {
    pub pct: u8,
    pub phase: String,
    pub elapsed_secs: f32,
    pub group_states: Vec<(String, String, String)>,
    pub leaders: Option<Vec<MirrorLeaderView>>,
}

#[derive(Clone, Debug)]
pub(super) struct MirrorReportPayload {
    pub scan_id: Option<String>,
    pub fast: bool,
    pub bench: bool,
    pub timestamp: Option<i64>,
    pub current_pd: Option<u32>,
    pub recommended_pd: Option<u32>,
    pub recommended_pd_heuristic: bool,
    pub bench_summary: String,
    pub staged_writes: usize,
    pub zero_healthy_groups: usize,
    pub stage_error: Option<String>,
    pub applied: bool,
    pub active_timers: Vec<String>,
    pub groups: Vec<MirrorGroupView>,
}

#[derive(Clone, Debug)]
pub(super) enum MirrorStreamLine {
    Progress(MirrorProgressPayload),
    Report(MirrorReportPayload),
}

#[derive(Clone, Debug)]
pub(super) struct TuneStatusPayload {
    pub applied: bool,
    pub applied_at: String,
    pub effective_status: String,
    pub has_managed_files: bool,
    pub override_warning: Option<String>,
    pub wifi_note: Option<String>,
    pub hardware_summary: String,
    pub network_summary: String,
    pub storage_summary: String,
    pub detected_bw_mbps: u32,
    pub effective_rtt_ms: u32,
    pub planned_files: Vec<String>,
    pub remove_files: Vec<String>,
}

#[derive(Clone, Debug)]
struct ActionOutcome {
    message: String,
    cancelled: bool,
}

enum OptimizerEvent {
    MirrorStatusLoaded {
        gen: u64,
        result: Result<MirrorStatusPayload, String>,
    },
    MirrorProgress(MirrorProgressPayload),
    MirrorScanFinished {
        result: Result<MirrorReportPayload, String>,
        cancelled: bool,
    },
    MirrorActionFinished {
        action: &'static str,
        result: Result<ActionOutcome, String>,
    },
    TuneStatusLoaded {
        gen: u64,
        result: Result<TuneStatusPayload, String>,
    },
    TuneActionFinished(Result<ActionOutcome, String>),
}

pub(super) struct OptimizerState {
    pub view: OptimizerView,
    tx: mpsc::Sender<OptimizerEvent>,
    rx: mpsc::Receiver<OptimizerEvent>,
    mirror_cancel: Arc<AtomicBool>,
    mirror_child_pgid: Arc<AtomicI32>,
    mirror_status_gen: u64,
    mirror_refresh_queued: bool,
    tune_gen: u64,
    tune_refresh_queued: bool,
}

impl Drop for OptimizerState {
    fn drop(&mut self) {
        self.mirror_cancel.store(true, Ordering::SeqCst);
        let pgid = self.mirror_child_pgid.swap(0, Ordering::SeqCst);
        if pgid > 0 {
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGTERM);
            }
            for _ in 0..4 {
                let alive = unsafe { libc::kill(-pgid, 0) } == 0;
                if !alive {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGKILL);
            }
        }
    }
}

impl OptimizerState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut view = OptimizerView::default();
        view.mirror.parallel_downloads = 5;
        view.tune.wifi_powersave = "auto".to_owned();
        Self {
            view,
            tx,
            rx,
            mirror_cancel: Arc::new(AtomicBool::new(false)),
            mirror_child_pgid: Arc::new(AtomicI32::new(0)),
            mirror_status_gen: 0,
            mirror_refresh_queued: false,
            tune_gen: 0,
            tune_refresh_queued: false,
        }
    }

    pub fn disarm_confirmations(&mut self) {
        self.view.mirror.confirm_rollback = false;
        self.view.tune.confirm_rollback = false;
    }

    pub fn ensure_loaded(&mut self, wakeup: &WakeupCb) {
        if !self.view.mirror.loaded && !self.view.mirror.loading && !self.view.mirror.running {
            self.refresh_mirror_status(wakeup);
        }
        if !self.view.tune.loaded && !self.view.tune.loading && !self.view.tune.running {
            self.refresh_tune_status(wakeup);
        }
    }

    pub fn refresh_mirror_status(&mut self, wakeup: &WakeupCb) {
        if self.view.mirror.running {
            return;
        }
        self.view.mirror.confirm_rollback = false;
        self.view.mirror.error_message = None;
        self.launch_or_queue_mirror_status(wakeup);
    }

    fn launch_or_queue_mirror_status(&mut self, wakeup: &WakeupCb) {
        self.mirror_status_gen = self.mirror_status_gen.wrapping_add(1);
        if self.view.mirror.loading {
            self.mirror_refresh_queued = true;
            return;
        }
        self.mirror_refresh_queued = false;
        self.view.mirror.loading = true;
        let gen = self.mirror_status_gen;
        let tx = self.tx.clone();
        let wake = wakeup.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-opt-mstat".to_owned())
            .spawn(move || {
                let result = run_mirror_status();
                let _ = tx.send(OptimizerEvent::MirrorStatusLoaded { gen, result });
                notify_wakeup(&wake);
            })
        {
            self.view.mirror.loading = false;
            self.view.mirror.error_message = Some(format!("Failed to start status worker: {err}"));
        }
    }

    pub fn start_mirror_scan(&mut self, mode: &str, wakeup: &WakeupCb) {
        if self.view.mirror.running || self.view.mirror.active_running {
            return;
        }
        let (label, extra_args): (&'static str, Vec<&'static str>) = match mode {
            "fast" => (
                "Fast Scan",
                vec!["--dry-run", "--fast", "--json", "--progress-json"],
            ),
            "bench" => (
                "Bench + PD",
                vec![
                    "--dry-run",
                    "--fast",
                    "--bench",
                    "--json",
                    "--progress-json",
                ],
            ),
            _ => ("Deep Scan", vec!["--dry-run", "--json", "--progress-json"]),
        };
        self.mirror_status_gen = self.mirror_status_gen.wrapping_add(1);
        self.view.mirror.running = true;
        self.view.mirror.cancellable = true;
        self.view.mirror.running_label = label.to_owned();
        self.view.mirror.progress_pct = 1;
        self.view.mirror.phase = format!("Starting {label}...");
        self.view.mirror.elapsed_secs = 0.0;
        self.view.mirror.staged_writes = 0;
        self.view.mirror.staged_scan_id = None;
        self.view.mirror.leaders.clear();
        self.view.mirror.error_message = None;
        self.view.mirror.status_message = None;
        self.view.mirror.confirm_rollback = false;
        for grp in &mut self.view.mirror.groups {
            grp.live_state.clear();
            grp.live_detail.clear();
        }
        self.mirror_cancel.store(false, Ordering::SeqCst);
        self.mirror_child_pgid.store(0, Ordering::SeqCst);

        let tx = self.tx.clone();
        let wake = wakeup.clone();
        let cancel = self.mirror_cancel.clone();
        let pgid_slot = self.mirror_child_pgid.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-opt-mscan".to_owned())
            .spawn(move || {
                let result =
                    run_mirror_scan_streaming(&extra_args, &tx, &wake, &cancel, &pgid_slot);
                let cancelled = cancel.load(Ordering::SeqCst);
                pgid_slot.store(0, Ordering::SeqCst);
                let _ = tx.send(OptimizerEvent::MirrorScanFinished { result, cancelled });
                notify_wakeup(&wake);
            })
        {
            self.view.mirror.running = false;
            self.view.mirror.cancellable = false;
            self.view.mirror.phase.clear();
            self.view.mirror.error_message = Some(format!("Failed to start scan worker: {err}"));
        }
    }

    pub fn cancel_mirror_scan(&mut self) {
        if !self.view.mirror.running || !self.view.mirror.cancellable {
            return;
        }
        self.mirror_cancel.store(true, Ordering::SeqCst);
        let pgid = self.mirror_child_pgid.load(Ordering::SeqCst);
        if pgid > 0 {
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGTERM);
            }
            let slot = self.mirror_child_pgid.clone();
            let _ = std::thread::Builder::new()
                .name("kaze-opt-mkill".to_owned())
                .spawn(move || {
                    for _ in 0..8 {
                        if slot.load(Ordering::SeqCst) != pgid {
                            return;
                        }
                        let alive = unsafe { libc::kill(-pgid, 0) } == 0;
                        if !alive {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    if slot.load(Ordering::SeqCst) == pgid {
                        unsafe {
                            let _ = libc::kill(-pgid, libc::SIGKILL);
                        }
                    }
                });
        }
        self.view.mirror.phase = "Cancelling scan...".to_owned();
    }

    pub fn apply_mirror_staged(&mut self, wakeup: &WakeupCb) {
        if self.view.mirror.running
            || self.view.mirror.active_running
            || self.view.mirror.staged_writes == 0
        {
            return;
        }
        self.mirror_status_gen = self.mirror_status_gen.wrapping_add(1);
        self.view.mirror.running = true;
        self.view.mirror.cancellable = false;
        self.view.mirror.running_label = "Applying".to_owned();
        self.view.mirror.progress_pct = 50;
        self.view.mirror.phase = "Awaiting authorization and committing mirrorlists...".to_owned();
        self.view.mirror.error_message = None;
        self.view.mirror.status_message = None;
        self.view.mirror.confirm_rollback = false;
        let mut args = vec!["--apply-last".to_owned()];
        if let Some(sid) = self
            .view
            .mirror
            .staged_scan_id
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            args.push("--scan-id".to_owned());
            args.push(sid.to_owned());
        }
        args.push("--json".to_owned());
        let tx = self.tx.clone();
        let wake = wakeup.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-opt-mapply".to_owned())
            .spawn(move || {
                let res = run_mirror_action(&args, "apply-last", "Applied staged mirror updates.");
                let _ = tx.send(OptimizerEvent::MirrorActionFinished {
                    action: "apply",
                    result: res,
                });
                notify_wakeup(&wake);
            })
        {
            self.view.mirror.running = false;
            self.view.mirror.phase.clear();
            self.view.mirror.error_message = Some(format!("Failed to start apply worker: {err}"));
        }
    }

    pub fn press_mirror_rollback(&mut self, wakeup: &WakeupCb) {
        if self.view.mirror.running
            || self.view.mirror.active_running
            || !self.view.mirror.has_rollback
        {
            return;
        }
        if !self.view.mirror.confirm_rollback {
            self.view.mirror.confirm_rollback = true;
            return;
        }
        self.mirror_status_gen = self.mirror_status_gen.wrapping_add(1);
        self.view.mirror.confirm_rollback = false;
        self.view.mirror.running = true;
        self.view.mirror.cancellable = false;
        self.view.mirror.running_label = "Rolling back".to_owned();
        self.view.mirror.progress_pct = 50;
        self.view.mirror.phase = "Awaiting authorization and restoring backup...".to_owned();
        self.view.mirror.error_message = None;
        self.view.mirror.status_message = None;
        let tx = self.tx.clone();
        let wake = wakeup.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-opt-mrb".to_owned())
            .spawn(move || {
                let args = vec!["--rollback".to_owned(), "--json".to_owned()];
                let res = run_mirror_action(
                    &args,
                    "rollback",
                    "Rolled back previous mirror transaction.",
                );
                let _ = tx.send(OptimizerEvent::MirrorActionFinished {
                    action: "rollback",
                    result: res,
                });
                notify_wakeup(&wake);
            })
        {
            self.view.mirror.running = false;
            self.view.mirror.phase.clear();
            self.view.mirror.error_message =
                Some(format!("Failed to start rollback worker: {err}"));
        }
    }

    pub fn refresh_tune_status(&mut self, wakeup: &WakeupCb) {
        self.tune_gen = self.tune_gen.wrapping_add(1);
        self.view.tune.confirm_rollback = false;
        self.view.tune.error_message = None;
        self.launch_or_queue_tune_status(wakeup);
    }

    fn launch_or_queue_tune_status(&mut self, wakeup: &WakeupCb) {
        if self.view.tune.loading {
            self.tune_refresh_queued = true;
            return;
        }
        self.tune_refresh_queued = false;
        self.view.tune.loading = true;
        let gen = self.tune_gen;
        let args = self.tune_calibration_args("--status");
        let tx = self.tx.clone();
        let wake = wakeup.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-opt-tstat".to_owned())
            .spawn(move || {
                let result = run_tune_status(&args);
                let _ = tx.send(OptimizerEvent::TuneStatusLoaded { gen, result });
                notify_wakeup(&wake);
            })
        {
            self.view.tune.loading = false;
            self.view.tune.error_message =
                Some(format!("Failed to start tune status worker: {err}"));
        }
    }

    pub fn apply_tune(&mut self, wakeup: &WakeupCb) {
        if self.view.tune.running {
            return;
        }
        self.tune_gen = self.tune_gen.wrapping_add(1);
        self.tune_refresh_queued = false;
        self.view.tune.running = true;
        self.view.tune.running_label = "Applying".to_owned();
        self.view.tune.error_message = None;
        self.view.tune.status_message = None;
        self.view.tune.confirm_rollback = false;
        let args = self.tune_calibration_args("--apply");
        let tx = self.tx.clone();
        let wake = wakeup.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-opt-tapply".to_owned())
            .spawn(move || {
                let res = run_tune_action(&args, "apply", "Applied system & network tuning.");
                let _ = tx.send(OptimizerEvent::TuneActionFinished(res));
                notify_wakeup(&wake);
            })
        {
            self.view.tune.running = false;
            self.view.tune.error_message = Some(format!("Failed to start apply worker: {err}"));
        }
    }

    pub fn press_tune_rollback(&mut self, wakeup: &WakeupCb) {
        if self.view.tune.running || (!self.view.tune.applied && !self.view.tune.has_managed_files)
        {
            return;
        }
        if !self.view.tune.confirm_rollback {
            self.view.tune.confirm_rollback = true;
            return;
        }
        self.tune_gen = self.tune_gen.wrapping_add(1);
        self.tune_refresh_queued = false;
        self.view.tune.confirm_rollback = false;
        self.view.tune.running = true;
        self.view.tune.running_label = "Rolling back".to_owned();
        self.view.tune.error_message = None;
        self.view.tune.status_message = None;
        let tx = self.tx.clone();
        let wake = wakeup.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-opt-trb".to_owned())
            .spawn(move || {
                let args = vec!["--rollback".to_owned(), "--json".to_owned()];
                let res = run_tune_action(&args, "rollback", "Rolled back Kaze system tuning.");
                let _ = tx.send(OptimizerEvent::TuneActionFinished(res));
                notify_wakeup(&wake);
            })
        {
            self.view.tune.running = false;
            self.view.tune.error_message = Some(format!("Failed to start rollback worker: {err}"));
        }
    }

    pub fn step_tune_bandwidth(&mut self, delta: i32, wakeup: &WakeupCb) {
        if self.view.tune.running {
            return;
        }
        let base = self
            .view
            .tune
            .bw_override_mbps
            .unwrap_or(self.view.tune.detected_bw_mbps.max(1));
        self.view.tune.bw_override_mbps = Some(step_ladder(BW_STEPS, base, delta));
        self.view.tune.confirm_rollback = false;
        self.refresh_tune_status(wakeup);
    }

    pub fn reset_tune_bandwidth(&mut self, wakeup: &WakeupCb) {
        if self.view.tune.running {
            return;
        }
        self.view.tune.bw_override_mbps = None;
        self.view.tune.confirm_rollback = false;
        self.refresh_tune_status(wakeup);
    }

    pub fn step_tune_rtt(&mut self, delta: i32, wakeup: &WakeupCb) {
        if self.view.tune.running {
            return;
        }
        let base = self
            .view
            .tune
            .rtt_override_ms
            .unwrap_or(self.view.tune.effective_rtt_ms.max(10));
        self.view.tune.rtt_override_ms = Some(step_ladder(RTT_STEPS, base, delta));
        self.view.tune.confirm_rollback = false;
        self.refresh_tune_status(wakeup);
    }

    pub fn reset_tune_rtt(&mut self, wakeup: &WakeupCb) {
        if self.view.tune.running {
            return;
        }
        self.view.tune.rtt_override_ms = None;
        self.view.tune.confirm_rollback = false;
        self.refresh_tune_status(wakeup);
    }

    pub fn set_tune_wifi_powersave(&mut self, mode: &str, wakeup: &WakeupCb) {
        if self.view.tune.running {
            return;
        }
        let norm = match mode {
            "off" | "keep" => mode,
            _ => "auto",
        };
        self.view.tune.wifi_powersave = norm.to_owned();
        self.view.tune.confirm_rollback = false;
        self.refresh_tune_status(wakeup);
    }

    pub fn tune_calibration_args(&self, mode_flag: &str) -> Vec<String> {
        let mut args = vec![mode_flag.to_owned(), "--json".to_owned()];
        if let Some(bw) = self.view.tune.bw_override_mbps {
            args.push("--bandwidth-mbps".to_owned());
            args.push(bw.to_string());
        }
        if let Some(rtt) = self.view.tune.rtt_override_ms {
            args.push("--rtt-ms".to_owned());
            args.push(rtt.to_string());
        }
        let wifi = self.view.tune.wifi_powersave.as_str();
        if matches!(wifi, "auto" | "off" | "keep") {
            args.push("--wifi-powersave".to_owned());
            args.push(wifi.to_owned());
        }
        args
    }

    pub fn drain(&mut self, wakeup: &WakeupCb) -> bool {
        let mut changed = false;
        let mut reload_mirror = false;
        let mut reload_tune = false;
        while let Ok(evt) = self.rx.try_recv() {
            changed = true;
            match evt {
                OptimizerEvent::MirrorStatusLoaded { gen, result } => {
                    self.view.mirror.loading = false;
                    if gen == self.mirror_status_gen {
                        match result {
                            Ok(status) => self.apply_mirror_status(status),
                            Err(err) => {
                                self.view.mirror.loaded = false;
                                self.view.mirror.error_message = Some(err);
                            }
                        }
                    }
                    if self.mirror_refresh_queued
                        || (gen != self.mirror_status_gen && !self.view.mirror.running)
                    {
                        self.mirror_refresh_queued = false;
                        reload_mirror = true;
                    }
                }
                OptimizerEvent::MirrorProgress(prog) => {
                    if self.view.mirror.running && self.view.mirror.cancellable {
                        self.apply_mirror_progress(prog);
                    }
                }
                OptimizerEvent::MirrorScanFinished { result, cancelled } => {
                    self.view.mirror.running = false;
                    self.view.mirror.cancellable = false;
                    self.view.mirror.leaders.clear();
                    if cancelled {
                        self.view.mirror.phase.clear();
                        self.view.mirror.status_message = Some("Mirror scan cancelled.".to_owned());
                        reload_mirror = true;
                    } else {
                        match result {
                            Ok(report) => {
                                self.apply_mirror_report(report);
                                reload_mirror = true;
                            }
                            Err(err) => {
                                self.view.mirror.phase.clear();
                                self.view.mirror.error_message = Some(err);
                                reload_mirror = true;
                            }
                        }
                    }
                }
                OptimizerEvent::MirrorActionFinished { action, result } => {
                    self.view.mirror.running = false;
                    self.view.mirror.cancellable = false;
                    self.view.mirror.phase.clear();
                    match result {
                        Ok(outcome) => {
                            self.view.mirror.status_message = Some(outcome.message);
                            self.view.mirror.error_message = None;
                            if action == "apply" && !outcome.cancelled {
                                self.view.mirror.staged_writes = 0;
                                self.view.mirror.staged_scan_id = None;
                            }
                            reload_mirror = true;
                        }
                        Err(err) => {
                            self.view.mirror.error_message = Some(err);
                            reload_mirror = true;
                        }
                    }
                }
                OptimizerEvent::TuneStatusLoaded { gen, result } => {
                    self.view.tune.loading = false;
                    if gen == self.tune_gen {
                        match result {
                            Ok(status) => self.apply_tune_status(status),
                            Err(err) => {
                                self.view.tune.loaded = false;
                                self.view.tune.error_message = Some(err);
                            }
                        }
                    }
                    if self.tune_refresh_queued || (gen != self.tune_gen && !self.view.tune.running)
                    {
                        self.tune_refresh_queued = false;
                        reload_tune = true;
                    }
                }
                OptimizerEvent::TuneActionFinished(result) => {
                    self.view.tune.running = false;
                    match result {
                        Ok(outcome) => {
                            self.view.tune.status_message = Some(outcome.message);
                            self.view.tune.error_message = None;
                            if !outcome.cancelled {
                                reload_tune = true;
                            }
                        }
                        Err(err) => {
                            self.view.tune.error_message = Some(err);
                            self.view.tune.status_message = None;
                        }
                    }
                }
            }
        }
        if reload_mirror && !self.view.mirror.running {
            self.launch_or_queue_mirror_status(wakeup);
        }
        if reload_tune && !self.view.tune.running {
            self.tune_gen = self.tune_gen.wrapping_add(1);
            self.launch_or_queue_tune_status(wakeup);
        }
        changed
    }

    pub(super) fn apply_mirror_status(&mut self, status: MirrorStatusPayload) {
        self.view.mirror.loaded = true;
        self.view.mirror.active_running = status.active_running;
        self.view.mirror.parallel_downloads = status.parallel_downloads;
        self.view.mirror.backup_count = status.backup_count;
        self.view.mirror.has_rollback = status.has_rollback;
        self.view.mirror.rollback_tx_id = status.rollback_tx_id;
        self.view.mirror.staged_writes = status.staged_writes;
        self.view.mirror.staged_scan_id = status.staged_scan_id;
        self.view.mirror.active_timers = status.active_timers;
        if let Some(last) = status.last_report {
            let mut merged = status.groups;
            for grp in &mut merged {
                if let Some(lg) = last.groups.iter().find(|g| g.basename == grp.basename) {
                    grp.gain_pct = lg.gain_pct;
                    grp.changed = lg.changed && !last.applied && status.staged_writes > 0;
                    grp.urgent = lg.urgent && !last.applied && status.staged_writes > 0;
                    grp.multi_streams = lg.multi_streams;
                    grp.reason = lg.reason.clone();
                    let cur_primary = grp.primary_host.as_str();
                    grp.ranked = lg
                        .ranked
                        .iter()
                        .cloned()
                        .map(|mut row| {
                            row.is_current = !cur_primary.is_empty()
                                && cur_primary != "(none)"
                                && row.host == cur_primary;
                            row
                        })
                        .collect();
                }
            }
            self.view.mirror.groups = merged;
            self.view.mirror.recommended_pd = last.recommended_pd;
            self.view.mirror.recommended_pd_heuristic = last.recommended_pd_heuristic;
            self.view.mirror.bench_summary = last.bench_summary.clone();
            self.view.mirror.last_scan_summary = format_last_scan_summary(&last);
        } else {
            self.view.mirror.groups = status.groups;
            self.view.mirror.recommended_pd = None;
            self.view.mirror.recommended_pd_heuristic = false;
            self.view.mirror.bench_summary.clear();
            self.view.mirror.last_scan_summary.clear();
        }
    }

    pub(super) fn apply_mirror_progress(&mut self, prog: MirrorProgressPayload) {
        self.view.mirror.progress_pct = self.view.mirror.progress_pct.max(prog.pct.min(100));
        self.view.mirror.phase = prog.phase;
        self.view.mirror.elapsed_secs = prog.elapsed_secs;
        if let Some(leaders) = prog.leaders {
            self.view.mirror.leaders = leaders;
        }
        for (name, st, detail) in prog.group_states {
            if let Some(grp) = self
                .view
                .mirror
                .groups
                .iter_mut()
                .find(|g| g.basename == name)
            {
                grp.live_state = st;
                grp.live_detail = detail;
            }
        }
    }

    pub(super) fn apply_mirror_report(&mut self, report: MirrorReportPayload) {
        self.view.mirror.loaded = true;
        self.view.mirror.progress_pct = 100;
        self.view.mirror.phase.clear();
        if let Some(pd) = report.current_pd {
            self.view.mirror.parallel_downloads = pd;
        }
        self.view.mirror.recommended_pd = report.recommended_pd;
        self.view.mirror.recommended_pd_heuristic = report.recommended_pd_heuristic;
        self.view.mirror.bench_summary = report.bench_summary.clone();
        self.view.mirror.staged_writes = report.staged_writes;
        self.view.mirror.staged_scan_id = report.scan_id.clone();
        self.view.mirror.active_timers = report.active_timers.clone();
        self.view.mirror.last_scan_summary = format_last_scan_summary(&report);
        if !report.groups.is_empty() {
            self.view.mirror.groups = report.groups;
        }
        if report.zero_healthy_groups > 0 {
            self.view.mirror.status_message = None;
            self.view.mirror.error_message = Some(format!(
                "Scan failed for {} group(s): 0 healthy mirrors found (staging skipped).",
                report.zero_healthy_groups
            ));
        } else if let Some(se) = report.stage_error {
            self.view.mirror.status_message = None;
            self.view.mirror.error_message = Some(se);
        } else if report.staged_writes > 0 {
            self.view.mirror.error_message = None;
            self.view.mirror.status_message = Some(format!(
                "Scan finished: {} update(s) ready to apply.",
                report.staged_writes
            ));
        } else {
            self.view.mirror.error_message = None;
            self.view.mirror.status_message =
                Some("Scan finished: mirrors are already optimal.".to_owned());
        }
    }

    pub(super) fn apply_tune_status(&mut self, status: TuneStatusPayload) {
        self.view.tune.loaded = true;
        self.view.tune.applied = status.applied;
        self.view.tune.applied_at = status.applied_at;
        self.view.tune.effective_status = status.effective_status;
        self.view.tune.has_managed_files = status.has_managed_files;
        self.view.tune.override_warning = status.override_warning;
        self.view.tune.wifi_note = status.wifi_note;
        self.view.tune.hardware_summary = status.hardware_summary;
        self.view.tune.network_summary = status.network_summary;
        self.view.tune.storage_summary = status.storage_summary;
        self.view.tune.detected_bw_mbps = status.detected_bw_mbps;
        self.view.tune.effective_rtt_ms = status.effective_rtt_ms;
        self.view.tune.planned_files = status.planned_files;
        self.view.tune.remove_files = status.remove_files;
    }
}

fn step_ladder(steps: &[u32], current: u32, delta: i32) -> u32 {
    if steps.is_empty() {
        return current;
    }
    if delta > 0 {
        steps
            .iter()
            .copied()
            .find(|&v| v > current)
            .unwrap_or(steps[steps.len() - 1])
    } else {
        steps
            .iter()
            .rev()
            .copied()
            .find(|&v| v < current)
            .unwrap_or(steps[0])
    }
}

fn format_last_scan_summary(report: &MirrorReportPayload) -> String {
    let mode = if report.bench {
        "Bench"
    } else if report.fast {
        "Fast"
    } else {
        "Deep"
    };
    let state = if report.zero_healthy_groups > 0 {
        "0 healthy"
    } else if report.applied {
        "applied"
    } else if report.staged_writes > 0 {
        "staged"
    } else {
        "optimal"
    };
    let best_mbps = report
        .groups
        .iter()
        .filter_map(|g| g.ranked.first().map(|r| r.b_eff_mbps))
        .fold(0.0f64, f64::max);
    let age = report.timestamp.and_then(|ts| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs() as i64;
        let diff = (now - ts).max(0);
        Some(if diff < 60 {
            "just now".to_owned()
        } else if diff < 3600 {
            format!("{}m ago", diff / 60)
        } else if diff < 86400 {
            format!("{}h ago", diff / 3600)
        } else {
            format!("{}d ago", diff / 86400)
        })
    });
    match (best_mbps > 0.1, age) {
        (true, Some(a)) => format!("Last {mode}: {best_mbps:.0} Mbps ({state}, {a})"),
        (true, None) => format!("Last {mode}: {best_mbps:.0} Mbps ({state})"),
        (false, Some(a)) => format!("Last {mode} ({state}, {a})"),
        (false, None) => format!("Last {mode} ({state})"),
    }
}

fn notify_wakeup(wakeup: &WakeupCb) {
    if let Some(cb) = wakeup {
        cb();
    }
}

pub(super) fn resolve_kaze_helper(bin: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            let local = PathBuf::from(home).join(".local/bin").join(bin);
            if local.is_file() {
                return local;
            }
        }
    }
    PathBuf::from(bin)
}

fn json_as_slice(val: &serde_json::Value) -> Option<&[serde_json::Value]> {
    if let Some(arr) = val.as_array() {
        Some(arr.as_slice())
    } else if val.as_object().is_some_and(|m| m.is_empty()) {
        Some(&[])
    } else {
        None
    }
}

fn extract_best_error_line(stderr: &str, fallback: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if let Some(specific) = lines
        .iter()
        .find(|l| {
            !l.ends_with("privileged apply failed") && !l.ends_with("privileged rollback failed")
        })
        .copied()
    {
        specific.to_owned()
    } else if let Some(last) = lines.last().copied() {
        last.to_owned()
    } else {
        fallback.to_owned()
    }
}

fn run_mirror_status() -> Result<MirrorStatusPayload, String> {
    let bin = resolve_kaze_helper("kaze-mirror");
    let out = Command::new(&bin)
        .args(["--status", "--json"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run kaze-mirror: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(extract_best_error_line(
            &stderr,
            "kaze-mirror --status failed",
        ));
    }
    parse_mirror_status_json(&stdout)
}

fn run_mirror_scan_streaming(
    args: &[&str],
    tx: &mpsc::Sender<OptimizerEvent>,
    wake: &WakeupCb,
    cancel: &Arc<AtomicBool>,
    pgid_slot: &Arc<AtomicI32>,
) -> Result<MirrorReportPayload, String> {
    let bin = resolve_kaze_helper("kaze-mirror");
    let mut cmd = Command::new(&bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("cancelled".to_owned());
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start kaze-mirror: {e}"))?;
    pgid_slot.store(child.id() as i32, Ordering::SeqCst);
    if cancel.load(Ordering::SeqCst) {
        let pgid = pgid_slot.load(Ordering::SeqCst);
        if pgid > 0 {
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGTERM);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        return Err("cancelled".to_owned());
    }

    let stderr_handle = child.stderr.take().map(|err_pipe| {
        std::thread::spawn(move || {
            let mut s = String::new();
            let mut limited = BufReader::new(err_pipe).take(MAX_STDERR_BYTES);
            let _ = limited.read_to_string(&mut s);
            s
        })
    });

    let mut final_report: Option<MirrorReportPayload> = None;
    let mut pending_json = String::new();
    let mut read_err: Option<String> = None;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line_res in reader.lines() {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            let line = match line_res {
                Ok(l) => l,
                Err(e) => {
                    read_err = Some(format!("stdout read error: {e}"));
                    break;
                }
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parsed = if pending_json.is_empty() {
                match serde_json::from_str::<serde_json::Value>(trimmed) {
                    Ok(val) => parse_mirror_ndjson_value(&val),
                    Err(e) if e.is_eof() && trimmed.starts_with('{') => {
                        pending_json.push_str(trimmed);
                        pending_json.push('\n');
                        None
                    }
                    Err(_) => None,
                }
            } else {
                if pending_json.len() + trimmed.len() + 1 > MAX_PENDING_JSON_BYTES {
                    pending_json.clear();
                    None
                } else {
                    pending_json.push_str(trimmed);
                    pending_json.push('\n');
                    match serde_json::from_str::<serde_json::Value>(&pending_json) {
                        Ok(val) => {
                            pending_json.clear();
                            parse_mirror_ndjson_value(&val)
                        }
                        Err(e) if e.is_eof() => None,
                        Err(_) => {
                            pending_json.clear();
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
                                parse_mirror_ndjson_value(&val)
                            } else {
                                None
                            }
                        }
                    }
                }
            };
            if let Some(item) = parsed {
                match item {
                    MirrorStreamLine::Progress(p) => {
                        let _ = tx.send(OptimizerEvent::MirrorProgress(p));
                        notify_wakeup(wake);
                    }
                    MirrorStreamLine::Report(r) => {
                        final_report = Some(r);
                    }
                }
            }
        }
    }
    if final_report.is_none() && !pending_json.is_empty() {
        if let Some(MirrorStreamLine::Report(r)) = parse_mirror_ndjson_line(&pending_json) {
            final_report = Some(r);
        }
    }

    if cancel.load(Ordering::SeqCst) {
        let pgid = pgid_slot.load(Ordering::SeqCst);
        if pgid > 0 {
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGTERM);
            }
        }
        let mut exited = false;
        for _ in 0..8 {
            if let Ok(Some(_)) = child.try_wait() {
                exited = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !exited {
            if pgid > 0 {
                unsafe {
                    let _ = libc::kill(-pgid, libc::SIGKILL);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        if pgid > 0 {
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGKILL);
            }
        }
        let _ = stderr_handle.and_then(|h| h.join().ok());
        return Err("cancelled".to_owned());
    }

    let status = child
        .wait()
        .map_err(|e| format!("failed waiting for kaze-mirror: {e}"))?;
    let stderr_text = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if cancel.load(Ordering::SeqCst) {
        return Err("cancelled".to_owned());
    }
    if !status.success() {
        return Err(extract_best_error_line(
            &stderr_text,
            "kaze-mirror scan failed",
        ));
    }
    if let Some(rerr) = read_err {
        if final_report.is_none() {
            return Err(rerr);
        }
    }
    final_report.ok_or_else(|| "kaze-mirror did not emit a final report".to_owned())
}

fn run_mirror_action(
    args: &[String],
    expected_action: &str,
    ok_default: &str,
) -> Result<ActionOutcome, String> {
    let bin = resolve_kaze_helper("kaze-mirror");
    let out = Command::new(&bin)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run kaze-mirror: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let parsed = serde_json::from_str::<serde_json::Value>(stdout.trim()).ok();

    if out.status.success() {
        let Some(val) = parsed.as_ref().filter(|v| v.is_object()) else {
            return Err("kaze-mirror returned invalid action response".to_owned());
        };
        if val.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
            let err = val
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("kaze-mirror action did not report ok=true");
            return Err(err.to_owned());
        }
        if let Some(act) = val.get("action").and_then(serde_json::Value::as_str) {
            if act != expected_action {
                return Err(format!("unexpected kaze-mirror action response: {act}"));
            }
        }
        let message = if let Some(n) = val.get("written").and_then(serde_json::Value::as_u64) {
            format!("Applied {n} mirror file(s) atomically.")
        } else if let Some(n) = val.get("restored").and_then(serde_json::Value::as_u64) {
            format!("Restored {n} file(s) from backup.")
        } else {
            ok_default.to_owned()
        };
        return Ok(ActionOutcome {
            message,
            cancelled: false,
        });
    }

    if let Some(val) = parsed.as_ref().filter(|v| v.is_object()) {
        if val.get("cancelled").and_then(serde_json::Value::as_bool) == Some(true) {
            return Ok(ActionOutcome {
                message: "Authorization cancelled.".to_owned(),
                cancelled: true,
            });
        }
        if let Some(err) = val
            .get("error")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return Err(err.to_owned());
        }
    }
    Err(extract_best_error_line(
        &stderr,
        "kaze-mirror command failed",
    ))
}

fn run_tune_status(args: &[String]) -> Result<TuneStatusPayload, String> {
    let bin = resolve_kaze_helper("kaze-tune");
    let out = Command::new(&bin)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run kaze-tune: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(extract_best_error_line(
            &stderr,
            "kaze-tune --status failed",
        ));
    }
    parse_tune_status_json(&stdout)
}

fn run_tune_action(
    args: &[String],
    expected_action: &str,
    ok_default: &str,
) -> Result<ActionOutcome, String> {
    let bin = resolve_kaze_helper("kaze-tune");
    let out = Command::new(&bin)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run kaze-tune: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let parsed = serde_json::from_str::<serde_json::Value>(stdout.trim()).ok();

    if out.status.success() {
        let Some(val) = parsed.as_ref().filter(|v| v.is_object()) else {
            return Err("kaze-tune returned invalid action response".to_owned());
        };
        if val.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
            let err = val
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("kaze-tune action did not report ok=true");
            return Err(err.to_owned());
        }
        if let Some(act) = val.get("action").and_then(serde_json::Value::as_str) {
            if act != expected_action {
                return Err(format!("unexpected kaze-tune action response: {act}"));
            }
        }
        let warnings: Vec<&str> = val
            .get("warnings")
            .and_then(json_as_slice)
            .map(|arr| arr.iter().filter_map(serde_json::Value::as_str).collect())
            .unwrap_or_default();
        let message = if warnings.is_empty() {
            ok_default.to_owned()
        } else {
            format!("{ok_default} (warning: {})", warnings.join("; "))
        };
        return Ok(ActionOutcome {
            message,
            cancelled: false,
        });
    }

    if let Some(val) = parsed.as_ref().filter(|v| v.is_object()) {
        if val.get("cancelled").and_then(serde_json::Value::as_bool) == Some(true) {
            return Ok(ActionOutcome {
                message: "Authorization cancelled.".to_owned(),
                cancelled: true,
            });
        }
        if let Some(err) = val
            .get("error")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return Err(err.to_owned());
        }
    }
    Err(extract_best_error_line(&stderr, "kaze-tune command failed"))
}

fn canonical_host_from_url(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let host = rest.split('/').next().unwrap_or(rest);
    host.trim_end_matches(":443").to_ascii_lowercase()
}

fn parse_group_ranked(
    val: &serde_json::Value,
    current_primary: Option<&str>,
) -> Vec<MirrorRankedRowView> {
    let Some(arr) = json_as_slice(val) else {
        return Vec::new();
    };
    arr.iter()
        .take(5)
        .enumerate()
        .map(|(idx, item)| {
            let url = item
                .get("url")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let host = canonical_host_from_url(url);
            let b_eff = item
                .get("b_eff")
                .or_else(|| item.get("b1_mbps"))
                .or_else(|| item.get("mbps"))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            let b4 = item.get("b4_mbps").and_then(serde_json::Value::as_f64);
            let ttfb = item
                .get("ttfb_ms")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            let score = item
                .get("score")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(b_eff);
            let burst = item
                .get("burst_throttled")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let is_current =
                current_primary.is_some_and(|cp| cp == url || canonical_host_from_url(cp) == host);
            MirrorRankedRowView {
                rank: idx + 1,
                host,
                score,
                b_eff_mbps: b_eff,
                b4_mbps: b4,
                ttfb_ms: ttfb,
                is_current,
                burst_throttled: burst,
            }
        })
        .collect()
}

pub(super) fn parse_mirror_report_value(
    val: &serde_json::Value,
) -> Result<MirrorReportPayload, String> {
    if !val.is_object() {
        return Err("invalid mirror report JSON: expected object".to_owned());
    }
    let Some(groups_val) = val.get("groups") else {
        return Err("invalid mirror report JSON: missing groups".to_owned());
    };
    let Some(groups_arr) = json_as_slice(groups_val) else {
        return Err("invalid mirror report JSON: groups must be a list".to_owned());
    };
    let scan_id = val
        .get("scan_id")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let fast = val
        .get("fast")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let bench = val
        .get("bench")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let timestamp = val.get("timestamp").and_then(serde_json::Value::as_i64);
    let current_pd = val
        .get("current_pd")
        .and_then(serde_json::Value::as_u64)
        .map(|n| n as u32);
    let (recommended_pd, recommended_pd_heuristic, bench_summary) =
        if let Some(pd_obj) = val.get("parallel_downloads").filter(|v| v.is_object()) {
            let ok = pd_obj
                .get("ok")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            if ok {
                let mut parts: Vec<String> = pd_obj
                    .get("results")
                    .and_then(json_as_slice)
                    .map(|arr| {
                        arr.iter()
                            .take(4)
                            .filter_map(|r| {
                                let pd = r.get("pd")?.as_u64()?;
                                let mbps = r.get("mbps")?.as_f64()?;
                                Some(format!("PD={pd} ({mbps:.0} Mbps)"))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(pre_mbps) = val
                    .get("bench_pre")
                    .and_then(|bp| bp.get("net_mbps"))
                    .and_then(serde_json::Value::as_f64)
                {
                    parts.insert(0, format!("Pre {pre_mbps:.0} Mbps"));
                }
                if let Some(note) = pd_obj
                    .get("note")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    parts.push(note.to_owned());
                }
                let bsum = if parts.is_empty() {
                    String::new()
                } else {
                    format!("Stage 3 A/B: {}", parts.join(" | "))
                };
                (
                    pd_obj
                        .get("recommended_pd")
                        .and_then(serde_json::Value::as_u64)
                        .map(|n| n as u32),
                    false,
                    bsum,
                )
            } else {
                let bsum = pd_obj
                    .get("reason")
                    .and_then(serde_json::Value::as_str)
                    .map(|r| format!("Stage 3 skipped: {r}"))
                    .unwrap_or_default();
                (
                    val.get("recommended_pd_est")
                        .and_then(|v| v.get("recommended_pd"))
                        .and_then(serde_json::Value::as_u64)
                        .map(|n| n as u32),
                    true,
                    bsum,
                )
            }
        } else {
            (
                val.get("recommended_pd_est")
                    .and_then(|v| v.get("recommended_pd"))
                    .and_then(serde_json::Value::as_u64)
                    .map(|n| n as u32),
                true,
                String::new(),
            )
        };
    let applied = val
        .get("applied")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let staged_writes = val
        .get("staged_writes")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as usize;
    let stage_error = val
        .get("stage_error")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let active_timers = val
        .get("active_timers")
        .and_then(json_as_slice)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut inferred_zero_healthy = 0usize;
    let groups: Vec<MirrorGroupView> = groups_arr
        .iter()
        .map(|g| {
            let basename = g
                .get("basename")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("mirrorlist")
                .to_owned();
            let repos: Vec<&str> = g
                .get("repos")
                .and_then(json_as_slice)
                .map(|ra| ra.iter().filter_map(serde_json::Value::as_str).collect())
                .unwrap_or_default();
            let cur_primary = g.get("current_primary").and_then(serde_json::Value::as_str);
            let ranked = g
                .get("ranked")
                .map(|rv| parse_group_ranked(rv, cur_primary))
                .unwrap_or_default();
            if ranked.is_empty() {
                inferred_zero_healthy += 1;
            }
            let primary_host = cur_primary
                .map(canonical_host_from_url)
                .or_else(|| ranked.first().map(|r| r.host.clone()))
                .unwrap_or_else(|| "(none)".to_owned());
            let multi_streams = g
                .get("multi_streams")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(4) as u32;
            let reason = g
                .get("reason")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            MirrorGroupView {
                basename,
                repos_summary: repos.join(", "),
                primary_host,
                server_count: ranked.len(),
                gain_pct: g.get("gain_pct").and_then(serde_json::Value::as_f64),
                changed: g
                    .get("changed")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
                urgent: g
                    .get("urgent")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
                multi_streams,
                reason,
                live_state: String::new(),
                live_detail: String::new(),
                ranked,
            }
        })
        .collect();
    let zero_healthy_groups = val
        .get("zero_healthy_groups")
        .and_then(serde_json::Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(inferred_zero_healthy);

    Ok(MirrorReportPayload {
        scan_id,
        fast,
        bench,
        timestamp,
        current_pd,
        recommended_pd,
        recommended_pd_heuristic,
        bench_summary,
        staged_writes: if applied { 0 } else { staged_writes },
        zero_healthy_groups,
        stage_error,
        applied,
        active_timers,
        groups,
    })
}

pub(super) fn parse_mirror_status_json(raw: &str) -> Result<MirrorStatusPayload, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw.trim()).map_err(|e| format!("invalid mirror status JSON: {e}"))?;
    if !val.is_object() {
        return Err("invalid mirror status JSON: expected object".to_owned());
    }
    let Some(groups_val) = val.get("groups") else {
        return Err("invalid mirror status JSON: missing groups".to_owned());
    };
    let Some(groups_arr) = json_as_slice(groups_val) else {
        return Err("invalid mirror status JSON: groups must be a list".to_owned());
    };
    let active_running = val
        .get("active_running")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let parallel_downloads = val
        .get("parallel_downloads")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(5) as u32;
    let backup_count = val
        .get("backup_count")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as usize;
    let has_rollback = val
        .get("has_rollback")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let rollback_tx_id = val
        .get("rollback_tx")
        .and_then(|t| t.get("tx_id"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let staged_writes = val
        .get("staged_writes")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as usize;
    let staged_scan_id = val
        .get("staged_scan_id")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let active_timers = val
        .get("timers")
        .and_then(json_as_slice)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let groups = groups_arr
        .iter()
        .map(|g| {
            let basename = g
                .get("basename")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("mirrorlist")
                .to_owned();
            let repos: Vec<&str> = g
                .get("repos")
                .and_then(json_as_slice)
                .map(|ra| ra.iter().filter_map(serde_json::Value::as_str).collect())
                .unwrap_or_default();
            let primary_host = g
                .get("primary_host")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("(none)")
                .to_owned();
            let server_count = g
                .get("server_count")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0) as usize;
            MirrorGroupView {
                basename,
                repos_summary: repos.join(", "),
                primary_host,
                server_count,
                multi_streams: 4,
                ..MirrorGroupView::default()
            }
        })
        .collect();
    let last_report = val
        .get("last_report")
        .filter(|v| v.is_object())
        .and_then(|v| parse_mirror_report_value(v).ok());

    Ok(MirrorStatusPayload {
        active_running,
        parallel_downloads,
        backup_count,
        has_rollback,
        rollback_tx_id,
        staged_writes,
        staged_scan_id,
        active_timers,
        groups,
        last_report,
    })
}

fn parse_mirror_ndjson_value(val: &serde_json::Value) -> Option<MirrorStreamLine> {
    let kind = val.get("type").and_then(serde_json::Value::as_str)?;
    match kind {
        "progress" => {
            let pct = val
                .get("pct")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0)
                .min(100) as u8;
            let phase = val
                .get("phase")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let elapsed_secs = val
                .get("elapsed")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0) as f32;
            let group_states = val
                .get("groups")
                .and_then(json_as_slice)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|g| {
                            let name = g.get("name")?.as_str()?.to_owned();
                            let st = g
                                .get("state")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            let detail = g
                                .get("detail")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            Some((name, st, detail))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let leaders = val.get("leaders").and_then(json_as_slice).map(|arr| {
                arr.iter()
                    .take(3)
                    .filter_map(|l| {
                        let host = l.get("host")?.as_str()?.to_owned();
                        let mbps = l
                            .get("mbps")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0);
                        let ttfb_ms = l
                            .get("ttfb_ms")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0);
                        Some(MirrorLeaderView {
                            host,
                            mbps,
                            ttfb_ms,
                        })
                    })
                    .collect()
            });
            Some(MirrorStreamLine::Progress(MirrorProgressPayload {
                pct,
                phase,
                elapsed_secs,
                group_states,
                leaders,
            }))
        }
        "report" => {
            let rep = val.get("report")?;
            parse_mirror_report_value(rep)
                .ok()
                .map(MirrorStreamLine::Report)
        }
        _ => None,
    }
}

pub(super) fn parse_mirror_ndjson_line(line: &str) -> Option<MirrorStreamLine> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    parse_mirror_ndjson_value(&val)
}

pub(super) fn parse_tune_status_json(raw: &str) -> Result<TuneStatusPayload, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw.trim()).map_err(|e| format!("invalid kaze-tune JSON: {e}"))?;
    if !val.is_object() {
        return Err("invalid kaze-tune JSON: expected object".to_owned());
    }
    let Some(plan) = val.get("plan").filter(|v| v.is_object()) else {
        return Err("invalid kaze-tune JSON: missing plan".to_owned());
    };
    let Some(summary) = plan.get("summary").filter(|v| v.is_object()) else {
        return Err("invalid kaze-tune JSON: missing plan.summary".to_owned());
    };
    let snap = val.get("snapshot").filter(|v| v.is_object());

    let applied = val
        .get("applied")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let applied_at = val
        .get("applied_at")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let has_managed_files = val
        .get("has_managed_files")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(applied);
    let effective_status = val
        .get("effective_status")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if applied {
                "applied".to_owned()
            } else {
                "not_applied".to_owned()
            }
        });

    let override_warning = val
        .get("override_conflicts")
        .and_then(json_as_slice)
        .filter(|arr| !arr.is_empty())
        .map(|arr| {
            let mut files: Vec<String> = Vec::new();
            let mut keys: Vec<String> = Vec::new();
            for item in arr {
                if let Some(k) = item.get("key").and_then(serde_json::Value::as_str) {
                    if keys.len() < 3 {
                        keys.push(k.rsplit('.').next().unwrap_or(k).to_owned());
                    }
                }
                if let Some(fs_arr) = item.get("files").and_then(json_as_slice) {
                    for f in fs_arr {
                        if let Some(s) = f.as_str() {
                            let base = s.rsplit('/').next().unwrap_or(s).to_owned();
                            if !files.contains(&base) {
                                files.push(base);
                            }
                        }
                    }
                }
            }
            if files.is_empty() {
                format!(
                    "Live kernel differs from 90-kaze-tune.conf ({} key(s): {})",
                    arr.len(),
                    keys.join(", ")
                )
            } else {
                format!(
                    "Overridden by {} ({} key(s): {})",
                    files.join(", "),
                    arr.len(),
                    keys.join(", ")
                )
            }
        });

    let wifi_note = val
        .get("wifi_status")
        .or_else(|| summary.get("wifi_status"))
        .filter(|v| v.is_object())
        .and_then(|ws| {
            let action = ws.get("action").and_then(serde_json::Value::as_str)?;
            let req = ws
                .get("requested")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("auto");
            let ext_file = ws
                .get("existing_override_file")
                .and_then(serde_json::Value::as_str)
                .map(|s| s.rsplit('/').next().unwrap_or(s));
            let ext_val = ws
                .get("existing_override_value")
                .and_then(serde_json::Value::as_u64);
            match action {
                "unsupported_no_nm" => Some(
                    "Wi-Fi note: NetworkManager is not active; Wi-Fi drop-in will be skipped."
                        .to_owned(),
                ),
                "keep_existing" => Some(match (ext_file, ext_val) {
                    (Some(f), Some(2)) => {
                        format!("Wi-Fi note: already disabled by {f} (wifi.powersave = 2).")
                    }
                    (Some(f), _) => format!("Wi-Fi note: keeping existing config in {f}."),
                    _ => "Wi-Fi note: keeping existing NetworkManager Wi-Fi config.".to_owned(),
                }),
                "noop_no_wifi" if req == "auto" => Some(
                    "Wi-Fi note: no wireless adapter detected (auto skips Wi-Fi drop-in)."
                        .to_owned(),
                ),
                _ => None,
            }
        });

    let cpus = summary
        .get("cpu_threads")
        .or_else(|| snap.and_then(|s| s.get("cpu_threads")))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let mem_gib = summary
        .get("mem_gib")
        .and_then(serde_json::Value::as_f64)
        .or_else(|| {
            snap.and_then(|s| s.get("mem_total_bytes"))
                .and_then(serde_json::Value::as_f64)
                .map(|b| b / (1024.0 * 1024.0 * 1024.0))
        })
        .unwrap_or(0.0);
    let has_zram = summary
        .get("has_zram")
        .or_else(|| snap.and_then(|s| s.get("has_zram")))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let swappiness = summary
        .get("swappiness")
        .and_then(serde_json::Value::as_u64);
    let hardware_summary = match swappiness {
        Some(sw) => format!(
            "{cpus} threads | {mem_gib:.1} GiB RAM | {} | swappiness {sw}",
            if has_zram { "zram" } else { "no zram" }
        ),
        None => format!(
            "{cpus} threads | {mem_gib:.1} GiB RAM | {}",
            if has_zram { "zram" } else { "no zram" }
        ),
    };

    let default_nic = snap
        .and_then(|s| s.get("nics"))
        .and_then(json_as_slice)
        .and_then(|arr| {
            arr.iter()
                .find(|n| {
                    n.get("is_default_route")
                        .and_then(serde_json::Value::as_bool)
                        == Some(true)
                })
                .or_else(|| arr.first())
        });
    let nic_name = summary
        .get("primary_iface")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            default_nic
                .and_then(|n| n.get("name"))
                .and_then(serde_json::Value::as_str)
        })
        .or_else(|| {
            summary
                .get("link_source")
                .and_then(serde_json::Value::as_str)
        })
        .unwrap_or("default");
    let detected_bw_mbps = summary
        .get("detected_mbps")
        .and_then(serde_json::Value::as_f64)
        .or_else(|| {
            default_nic
                .and_then(|n| n.get("speed_mbps").or_else(|| n.get("tx_bitrate_mbps")))
                .and_then(serde_json::Value::as_f64)
        })
        .or_else(|| {
            summary
                .get("effective_mbps")
                .and_then(serde_json::Value::as_f64)
        })
        .map(|v| v.round().max(1.0) as u32)
        .unwrap_or(1000);
    let effective_bw = summary
        .get("effective_mbps")
        .and_then(serde_json::Value::as_f64)
        .map(|v| v.round().max(1.0) as u32)
        .unwrap_or(detected_bw_mbps);
    let effective_rtt_ms = summary
        .get("rtt_ms")
        .and_then(serde_json::Value::as_f64)
        .map(|v| v.round().max(1.0) as u32)
        .unwrap_or(40);
    let cc = summary
        .get("congestion_control")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("kernel-default");
    let qdisc = summary
        .get("default_qdisc")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let buf_mib = summary
        .get("rmem_max")
        .and_then(serde_json::Value::as_f64)
        .map(|b| b / (1024.0 * 1024.0))
        .unwrap_or(0.0);
    let cc_part = if qdisc.is_empty() {
        cc.to_owned()
    } else {
        format!("{cc}+{qdisc}")
    };
    let network_summary = if buf_mib > 0.0 {
        format!(
            "{nic_name} | {effective_bw} Mbps @ {effective_rtt_ms} ms | {cc_part} | TCP {buf_mib:.1} MiB"
        )
    } else {
        format!("{nic_name} | {effective_bw} Mbps @ {effective_rtt_ms} ms | {cc_part}")
    };

    let storage_summary = snap
        .and_then(|s| s.get("disks"))
        .and_then(json_as_slice)
        .map(|arr| {
            let parts: Vec<String> = arr
                .iter()
                .take(4)
                .filter_map(|d| {
                    let name = d.get("name")?.as_str()?;
                    let rot = d
                        .get("rotational")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    let transport = d
                        .get("transport")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("block");
                    let kind = if rot { "HDD" } else { transport };
                    Some(format!("{name} ({kind})"))
                })
                .collect();
            if parts.is_empty() {
                "No physical block disks detected".to_owned()
            } else {
                parts.join(", ")
            }
        })
        .unwrap_or_else(|| "Unavailable".to_owned());

    let planned_files = plan
        .get("files")
        .and_then(json_as_slice)
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let rel = f.get("rel_path")?.as_str()?;
                    Some(rel.rsplit('/').next().unwrap_or(rel).to_owned())
                })
                .collect()
        })
        .unwrap_or_default();

    let remove_files = plan
        .get("remove_files")
        .and_then(json_as_slice)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    let rel = v.as_str()?;
                    Some(rel.rsplit('/').next().unwrap_or(rel).to_owned())
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(TuneStatusPayload {
        applied,
        applied_at,
        effective_status,
        has_managed_files,
        override_warning,
        wifi_note,
        hardware_summary,
        network_summary,
        storage_summary,
        detected_bw_mbps,
        effective_rtt_ms,
        planned_files,
        remove_files,
    })
}
