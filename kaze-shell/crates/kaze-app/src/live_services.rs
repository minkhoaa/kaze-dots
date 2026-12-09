#![deny(clippy::unwrap_used)]

use crate::live_runtime::{notify_wakeup_fd, BusLease, LiveRuntime, SharedBuses};
use kaze_dbus::{
    logind::logind_service::LogindService,
    power::power_profiles_service::PowerProfilesService,
    upower::{
        upower_service::BatteryState, upower_service::DeviceInfo, upower_service::UPowerService,
    },
};
use kaze_idle::{idle_manager::IdleManager, IdleNotifier};
use kaze_system::{
    brightness_service::{
        BrightnessCompletion, BrightnessConfig, BrightnessJob, BrightnessService,
    },
    day_night_schedule::LocationConfig,
    keyboard_backlight_service::KeyboardBacklightService,
};
use std::{
    future::poll_fn,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Instant, SystemTime},
};
use tokio::sync::mpsc::{self as tokio_mpsc, UnboundedSender};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LivePeripheralBattery {
    pub id: String,
    pub name: String,
    pub percent: u8,
    pub charging: bool,
    pub glyph: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LivePowerSnapshot {
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub battery_plugged: bool,
    pub battery_time_remaining: String,
    pub battery_details: String,
    pub battery_health_percent: Option<u8>,
    pub battery_cycles: Option<u32>,
    pub charge_threshold_supported: bool,
    pub charge_threshold_enabled: bool,
    pub charge_threshold_percent: Option<u8>,
    pub peripheral_batteries: Vec<LivePeripheralBattery>,
    pub performance_inhibited: String,
    pub on_battery: Option<bool>,
    pub active_profile: Option<String>,
    pub power_profiles: Vec<String>,
    pub brightness_percent: Option<u8>,
    pub power_profile: String,
    pub caffeine_active: bool,
    pub keyboard_backlight_level: i32,
    pub keyboard_backlight_max: i32,
    pub keyboard_backlight_available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivePowerEvent {
    PrepareForSleep {
        cycle_id: u64,
        sleeping: bool,
    },
    PowerProfileChanged(String),
    PowerProfilesList(Vec<String>),
    PowerProfilesInhibited(String),
    BatteryChanged {
        percent: Option<u8>,
        charging: bool,
        plugged: bool,
        on_battery: Option<bool>,
        time_remaining: String,
        details: String,
    },
    BatteryExtrasChanged {
        health_percent: Option<u8>,
        cycles: Option<u32>,
        charge_supported: bool,
        charge_enabled: bool,
        charge_percent: Option<u8>,
        battery_path: Option<String>,
        peripherals: Vec<LivePeripheralBattery>,
    },
    BrightnessChanged(Option<u8>),
    KeyboardBacklightChanged {
        level: i32,
        max: i32,
        available: bool,
    },
    CaffeineChanged(bool),
    SessionLockChanged(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivePowerCommand {
    AckSleepPrepared(u64),
    SetLockedHint(bool),
    SetLockBeforeSuspend(bool),
    SetMinBrightness(u8),
    SetChargeThreshold { path: String, enabled: bool },
    SetPowerProfile(String),
    AdjustBrightness(i32),
    SetBrightness(u8),
    CyclePowerProfile(i32),
    SetCaffeine(bool),
    KeyboardBacklightSet(i32),
    KeyboardBacklightAdjust(i32),
    KeyboardBacklightToggle,
}

pub struct LivePowerServices {
    events: Receiver<LivePowerEvent>,
    brightness_completions: Receiver<BrightnessCompletion>,
    wake_read: Option<OwnedFd>,
    commands: Option<UnboundedSender<LivePowerCommand>>,
    brightness_jobs: Option<UnboundedSender<BrightnessJob>>,
    headless_commands: Option<tokio_mpsc::UnboundedReceiver<LivePowerCommand>>,
    snapshot: LivePowerSnapshot,
    pub brightness: BrightnessService,
    pub idle: IdleManager,
}

impl LivePowerServices {
    pub fn new() -> Self {
        let (event_sender, events) = mpsc::channel();
        let (brightness_done_tx, brightness_completions) = mpsc::channel();
        let (wake_read, wake_write) = notification_pipe();
        let (command_sender, command_receiver) = tokio_mpsc::unbounded_channel();
        let (job_sender, job_receiver) = tokio_mpsc::unbounded_channel();
        let background_wake = wake_write.map(Arc::new);
        thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .max_blocking_threads(2)
                .thread_keep_alive(std::time::Duration::from_millis(200))
                .enable_all()
                .build()
            else {
                return;
            };
            let buses = SharedBuses::default();
            runtime.block_on(run_services(
                buses,
                event_sender,
                brightness_done_tx,
                background_wake,
                command_receiver,
                job_receiver,
            ));
            runtime.shutdown_timeout(std::time::Duration::from_millis(250));
        });
        Self {
            events,
            brightness_completions,
            wake_read,
            commands: Some(command_sender),
            brightness_jobs: Some(job_sender),
            headless_commands: None,
            snapshot: LivePowerSnapshot::default(),
            brightness: BrightnessService::new(
                BrightnessConfig::default(),
                LocationConfig::default(),
            ),
            idle: IdleManager::default(),
        }
    }

    pub fn new_with_runtime(runtime: &LiveRuntime) -> Self {
        Self::new_with_buses_and_runtime(runtime, runtime.buses())
    }

    pub(crate) fn new_with_buses_and_runtime(runtime: &LiveRuntime, buses: SharedBuses) -> Self {
        let (event_sender, events) = mpsc::channel();
        let (brightness_done_tx, brightness_completions) = mpsc::channel();
        let (wake_read, wake_write) = notification_pipe();
        let (command_sender, command_receiver) = tokio_mpsc::unbounded_channel();
        let (job_sender, job_receiver) = tokio_mpsc::unbounded_channel();
        let background_wake = wake_write.map(Arc::new);
        runtime.handle().spawn(run_services(
            buses,
            event_sender,
            brightness_done_tx,
            background_wake,
            command_receiver,
            job_receiver,
        ));
        Self {
            events,
            brightness_completions,
            wake_read,
            commands: Some(command_sender),
            brightness_jobs: Some(job_sender),
            headless_commands: None,
            snapshot: LivePowerSnapshot::default(),
            brightness: BrightnessService::new(
                BrightnessConfig::default(),
                LocationConfig::default(),
            ),
            idle: IdleManager::default(),
        }
    }

    pub fn new_headless() -> Self {
        let (_event_sender, events) = mpsc::channel();
        let (_done_tx, brightness_completions) = mpsc::channel();
        let (wake_read, _) = notification_pipe();
        let (command_sender, command_receiver) = tokio_mpsc::unbounded_channel();
        Self {
            events,
            brightness_completions,
            wake_read,
            commands: Some(command_sender),
            brightness_jobs: None,
            headless_commands: Some(command_receiver),
            snapshot: LivePowerSnapshot::default(),
            brightness: BrightnessService::new(
                BrightnessConfig::default(),
                LocationConfig::default(),
            ),
            idle: IdleManager::default(),
        }
    }

    pub fn wakeup_fd(&self) -> Option<RawFd> {
        self.wake_read.as_ref().map(AsRawFd::as_raw_fd)
    }

    pub fn drain_events(&mut self) -> Vec<LivePowerEvent> {
        if let Some(fd) = self.wakeup_fd() {
            let mut buffer = [0u8; 256];
            loop {
                let result = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
                if result == 0 {
                    self.wake_read = None;
                    break;
                }
                if result < 0 {
                    break;
                }
            }
        }
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match &event {
                LivePowerEvent::PowerProfileChanged(profile) => {
                    self.snapshot.active_profile = (!profile.is_empty()).then(|| profile.clone());
                    self.snapshot.power_profile = profile.clone();
                }
                LivePowerEvent::PowerProfilesList(list) => {
                    self.snapshot.power_profiles = list.clone();
                }
                LivePowerEvent::PowerProfilesInhibited(reason) => {
                    self.snapshot.performance_inhibited = reason.clone();
                }
                LivePowerEvent::BatteryChanged {
                    percent,
                    charging,
                    plugged,
                    on_battery,
                    time_remaining,
                    details,
                } => {
                    self.snapshot.battery_percent = *percent;
                    self.snapshot.battery_charging = *charging;
                    self.snapshot.battery_plugged = *plugged;
                    self.snapshot.on_battery = *on_battery;
                    self.snapshot.battery_time_remaining = time_remaining.clone();
                    self.snapshot.battery_details = details.clone();
                }
                LivePowerEvent::BatteryExtrasChanged {
                    health_percent,
                    cycles,
                    charge_supported,
                    charge_enabled,
                    charge_percent,
                    peripherals,
                    ..
                } => {
                    self.snapshot.battery_health_percent = *health_percent;
                    self.snapshot.battery_cycles = *cycles;
                    self.snapshot.charge_threshold_supported = *charge_supported;
                    self.snapshot.charge_threshold_enabled = *charge_enabled;
                    self.snapshot.charge_threshold_percent = *charge_percent;
                    self.snapshot.peripheral_batteries = peripherals.clone();
                }
                LivePowerEvent::BrightnessChanged(percent) => {
                    self.snapshot.brightness_percent = *percent;
                }
                LivePowerEvent::KeyboardBacklightChanged {
                    level,
                    max,
                    available,
                } => {
                    self.snapshot.keyboard_backlight_level = *level;
                    self.snapshot.keyboard_backlight_max = *max;
                    self.snapshot.keyboard_backlight_available = *available;
                }
                LivePowerEvent::CaffeineChanged(active) => {
                    self.snapshot.caffeine_active = *active;
                }
                LivePowerEvent::PrepareForSleep { .. } | LivePowerEvent::SessionLockChanged(_) => {}
            }
            events.push(event);
        }
        events
    }

    pub fn send_command(&self, command: LivePowerCommand) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }

    pub fn submit_brightness_job(&self, job: BrightnessJob) {
        if let Some(jobs) = &self.brightness_jobs {
            let _ = jobs.send(job);
        }
    }

    pub fn drain_brightness_completions(&mut self) -> Vec<BrightnessCompletion> {
        let mut out = Vec::new();
        while let Ok(done) = self.brightness_completions.try_recv() {
            out.push(done);
        }
        out
    }

    pub fn snapshot(&self) -> &LivePowerSnapshot {
        &self.snapshot
    }

    pub fn take_headless_command(&mut self) -> Option<LivePowerCommand> {
        self.headless_commands
            .as_mut()
            .and_then(|receiver| receiver.try_recv().ok())
    }

    pub fn set_manual_inhibited(&mut self, active: bool, notifier: &mut impl IdleNotifier) {
        self.idle
            .set_manual_inhibited(active, Instant::now(), notifier);
    }

    pub fn set_brightness(&mut self, id: &str, value: f32, now: Instant, wall: SystemTime) -> bool {
        self.brightness.set_brightness(id, value, now, wall)
    }
}

pub fn create_storage_key_provider(
    source: kaze_config::config_types::StorageKeySource,
    key_file: String,
    encrypted_data_exists: bool,
) -> (
    std::sync::Arc<kaze_security::SecretStore>,
    std::sync::Arc<kaze_security::StorageKeyProvider>,
) {
    let _ = kaze_security::initialize_security_primitives();
    let store = std::sync::Arc::new(kaze_security::SecretStore::with_backend(Box::new(
        kaze_security::SecretToolBackend::default(),
    )));
    let provider = std::sync::Arc::new(kaze_security::StorageKeyProvider::new(
        std::sync::Arc::clone(&store),
    ));
    let mapped = match source {
        kaze_config::config_types::StorageKeySource::SecretService => {
            kaze_security::StorageKeySource::SecretService
        }
        kaze_config::config_types::StorageKeySource::File => kaze_security::StorageKeySource::File,
    };
    provider.configure(mapped, key_file, encrypted_data_exists);
    (store, provider)
}

impl Default for LivePowerServices {
    fn default() -> Self {
        Self::new()
    }
}

struct PowerLoopState {
    lock_before_suspend: bool,
    caffeine_active: bool,
    min_brightness: u8,
    sleep_cycle: u64,
}

impl Default for PowerLoopState {
    fn default() -> Self {
        Self {
            lock_before_suspend: false,
            caffeine_active: false,
            min_brightness: 1,
            sleep_cycle: 0,
        }
    }
}

enum PowerSessionExit {
    BusLost,
    Shutdown,
}

async fn run_services(
    buses: SharedBuses,
    events: Sender<LivePowerEvent>,
    brightness_done: Sender<BrightnessCompletion>,
    wake: Option<Arc<OwnedFd>>,
    mut commands: tokio_mpsc::UnboundedReceiver<LivePowerCommand>,
    mut brightness_jobs: tokio_mpsc::UnboundedReceiver<BrightnessJob>,
) {
    let mut bus_rx = buses.subscribe_system();
    let _ = buses.system().await;
    let mut persistent = PowerLoopState::default();
    loop {
        let current_lease = bus_rx.borrow_and_update().clone();
        match current_lease {
            None => {
                tokio::select! {
                    changed = bus_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                    command = commands.recv() => {
                        let Some(command) = command else { break };
                        handle_offline_power_command(command, &mut persistent, &events, &wake);
                    }
                    Some(job) = brightness_jobs.recv() => {
                        let tx = brightness_done.clone();
                        let job_wake = wake.clone();
                        tokio::spawn(async move {
                            let completion = job.run(None).await;
                            if tx.send(completion).is_ok() {
                                notify_wakeup_fd(job_wake.as_ref());
                            }
                        });
                    }
                }
            }
            Some(lease) => {
                let exit = run_services_connected(
                    lease,
                    &buses,
                    &mut bus_rx,
                    &events,
                    &brightness_done,
                    &wake,
                    &mut commands,
                    &mut brightness_jobs,
                    &mut persistent,
                )
                .await;
                if matches!(exit, PowerSessionExit::Shutdown) {
                    break;
                }
            }
        }
    }
}

fn handle_offline_power_command(
    command: LivePowerCommand,
    persistent: &mut PowerLoopState,
    events: &Sender<LivePowerEvent>,
    wake: &Option<Arc<OwnedFd>>,
) {
    match command {
        LivePowerCommand::AdjustBrightness(delta) => {
            let current = read_backlight_percent();
            let min_b = i32::from(persistent.min_brightness.clamp(1, 100));
            if let Some(value) = current.map(|v| (i32::from(v) + delta).clamp(min_b, 100) as u8) {
                let _ = write_backlight_percent(value);
                send_event(
                    events,
                    wake,
                    LivePowerEvent::BrightnessChanged(read_backlight_percent()),
                );
            }
        }
        LivePowerCommand::SetBrightness(value) => {
            let min_b = persistent.min_brightness.clamp(1, 100);
            let clamped = value.clamp(min_b, 100);
            let _ = write_backlight_percent(clamped);
            send_event(
                events,
                wake,
                LivePowerEvent::BrightnessChanged(read_backlight_percent()),
            );
        }
        LivePowerCommand::SetMinBrightness(min_b) => {
            persistent.min_brightness = min_b.clamp(1, 100);
        }
        LivePowerCommand::SetLockBeforeSuspend(enabled) => {
            persistent.lock_before_suspend = enabled;
        }
        LivePowerCommand::SetCaffeine(active) => {
            persistent.caffeine_active = active;
            send_event(events, wake, LivePowerEvent::CaffeineChanged(active));
        }
        LivePowerCommand::SetChargeThreshold { .. }
        | LivePowerCommand::KeyboardBacklightSet(_)
        | LivePowerCommand::KeyboardBacklightAdjust(_)
        | LivePowerCommand::KeyboardBacklightToggle
        | LivePowerCommand::CyclePowerProfile(_)
        | LivePowerCommand::AckSleepPrepared(_)
        | LivePowerCommand::SetLockedHint(_)
        | LivePowerCommand::SetPowerProfile(_) => {}
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_services_connected(
    lease: BusLease<kaze_dbus::SystemBus>,
    buses: &SharedBuses,
    bus_rx: &mut tokio::sync::watch::Receiver<Option<BusLease<kaze_dbus::SystemBus>>>,
    events: &Sender<LivePowerEvent>,
    brightness_done: &Sender<BrightnessCompletion>,
    wake: &Option<Arc<OwnedFd>>,
    commands: &mut tokio_mpsc::UnboundedReceiver<LivePowerCommand>,
    brightness_jobs: &mut tokio_mpsc::UnboundedReceiver<BrightnessJob>,
    persistent: &mut PowerLoopState,
) -> PowerSessionExit {
    let bus_gen = lease.generation;
    let bus = lease.bus;
    let logind_bus = bus.clone();
    let logind = LogindService::new(bus.clone());
    let profiles = PowerProfilesService::new(bus.clone());
    let upower = UPowerService::new(bus);
    let mut pump_tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    let (owner_tx, mut owner_rx) = tokio_mpsc::unbounded_channel::<(String, bool)>();
    if let Ok(daemon) = kaze_dbus::zbus::fdo::DBusProxy::new(logind_bus.connection()).await {
        for service in WATCHED_POWER_SERVICES {
            if let Ok(stream) = daemon
                .receive_name_owner_changed_with_args(&[(0, service)])
                .await
            {
                let tx = owner_tx.clone();
                let name = service.to_owned();
                pump_tasks.push(tokio::spawn(async move {
                    use kaze_dbus::zbus::export::futures_core::Stream;
                    let mut stream = std::pin::pin!(stream);
                    while let Some(signal) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                        if let Ok(args) = signal.args() {
                            let has_owner = args
                                .new_owner
                                .as_ref()
                                .is_some_and(|owner| !owner.as_str().is_empty());
                            let _ = tx.send((name.clone(), has_owner));
                        }
                    }
                }));
            }
        }
    }
    drop(owner_tx);
    let has_owner_watchers = !pump_tasks.is_empty();
    let upower_notify = Arc::new(tokio::sync::Notify::new());
    let mut upower_change_task = spawn_upower_watcher(&upower, &upower_notify).await;
    let profile_notify = Arc::new(tokio::sync::Notify::new());
    let mut profile_change_task = spawn_profile_watcher(&profiles, &profile_notify).await;
    if let Ok(power) = upower.snapshot().await {
        emit_battery_snapshot(events, wake, &power);
    }
    let profile_snapshot = profiles.snapshot().await.ok();
    if let Some(snapshot) = profile_snapshot {
        send_event(
            events,
            wake,
            LivePowerEvent::PowerProfilesList(snapshot.available),
        );
        send_event(
            events,
            wake,
            LivePowerEvent::PowerProfilesInhibited(snapshot.performance_inhibited),
        );
        send_event(
            events,
            wake,
            LivePowerEvent::PowerProfileChanged(snapshot.active),
        );
    }
    let mut kbd = KeyboardBacklightService::new();
    if kbd
        .rescan_devices_dbus(logind_bus.connection())
        .await
        .is_ok()
    {
        send_event(
            events,
            wake,
            LivePowerEvent::KeyboardBacklightChanged {
                level: kbd.brightness(),
                max: kbd.max_brightness(),
                available: kbd.available(),
            },
        );
    }
    let mut sleep_stream = logind.prepare_for_sleep().await.ok().map(|stream| {
        Box::pin(stream)
            as Pin<Box<dyn kaze_dbus::zbus::export::futures_core::Stream<Item = bool> + Send>>
    });
    let mut lock_stream = match logind.session_path().await {
        Ok(path) => logind
            .session_lock_events(path.as_str())
            .await
            .ok()
            .map(|stream| {
                Box::pin(stream)
                    as Pin<
                        Box<dyn kaze_dbus::zbus::export::futures_core::Stream<Item = bool> + Send>,
                    >
            }),
        Err(_) => None,
    };
    let mut sleep_fd = if persistent.lock_before_suspend {
        logind.inhibit_sleep_delay().await.ok()
    } else {
        None
    };
    let mut idle_inhibit_fd = if persistent.caffeine_active {
        logind.inhibit_idle().await.ok()
    } else {
        None
    };
    let mut exit = PowerSessionExit::BusLost;
    loop {
        if bus_rx
            .borrow()
            .as_ref()
            .is_none_or(|current| current.generation != bus_gen)
        {
            break;
        }
        tokio::select! {
            changed = bus_rx.changed() => {
                match changed {
                    Ok(()) => {
                        let still_same = bus_rx
                            .borrow()
                            .as_ref()
                            .is_some_and(|current| current.generation == bus_gen);
                        if !still_same {
                            break;
                        }
                    }
                    Err(_) => {
                        exit = PowerSessionExit::Shutdown;
                        break;
                    }
                }
            }
            command = commands.recv() => {
                let Some(command) = command else {
                    exit = PowerSessionExit::Shutdown;
                    break;
                };
                match command {
                    LivePowerCommand::AdjustBrightness(delta) => {
                        let current = read_backlight_percent();
                        let min_b = i32::from(persistent.min_brightness.clamp(1, 100));
                        let next = current.map(|value| (i32::from(value) + delta).clamp(min_b, 100) as u8);
                        if let Some(value) = next {
                            let _ = set_backlight_with_logind(&logind, value).await;
                            send_event(events, wake, LivePowerEvent::BrightnessChanged(read_backlight_percent()));
                        }
                    }
                    LivePowerCommand::SetBrightness(value) => {
                        let min_b = persistent.min_brightness.clamp(1, 100);
                        let clamped = value.clamp(min_b, 100);
                        let _ = set_backlight_with_logind(&logind, clamped).await;
                        send_event(events, wake, LivePowerEvent::BrightnessChanged(read_backlight_percent()));
                    }
                    LivePowerCommand::SetMinBrightness(min_b) => {
                        persistent.min_brightness = min_b.clamp(1, 100);
                    }
                    LivePowerCommand::SetLockBeforeSuspend(enabled) => {
                        persistent.lock_before_suspend = enabled;
                        if enabled {
                            if sleep_fd.is_none() {
                                sleep_fd = logind.inhibit_sleep_delay().await.ok();
                            }
                        } else {
                            sleep_fd = None;
                        }
                    }
                    LivePowerCommand::SetChargeThreshold { path, enabled } => {
                        if upower.enable_charge_threshold(&path, enabled).await.is_ok() {
                            if let Ok(power) = upower.snapshot().await {
                                emit_battery_snapshot(events, wake, &power);
                            }
                        }
                    }
                    LivePowerCommand::KeyboardBacklightSet(percent) => {
                        let targets = kbd.targets_for_percent(percent);
                        if kbd.set_targets_dbus(logind_bus.connection(), &targets).await {
                            send_event(events, wake, LivePowerEvent::KeyboardBacklightChanged {
                                level: kbd.brightness(),
                                max: kbd.max_brightness(),
                                available: kbd.available(),
                            });
                        }
                    }
                    LivePowerCommand::KeyboardBacklightAdjust(delta) => {
                        let targets = kbd.targets_for_adjust(delta);
                        if kbd.set_targets_dbus(logind_bus.connection(), &targets).await {
                            send_event(events, wake, LivePowerEvent::KeyboardBacklightChanged {
                                level: kbd.brightness(),
                                max: kbd.max_brightness(),
                                available: kbd.available(),
                            });
                        }
                    }
                    LivePowerCommand::KeyboardBacklightToggle => {
                        let targets = kbd.targets_for_toggle();
                        if kbd.set_targets_dbus(logind_bus.connection(), &targets).await {
                            send_event(events, wake, LivePowerEvent::KeyboardBacklightChanged {
                                level: kbd.brightness(),
                                max: kbd.max_brightness(),
                                available: kbd.available(),
                            });
                        }
                    }
                    LivePowerCommand::CyclePowerProfile(direction) => {
                        if let Ok(Some(profile)) = profiles.cycle(direction).await {
                            send_event(events, wake, LivePowerEvent::PowerProfileChanged(profile));
                        }
                    }
                    LivePowerCommand::SetCaffeine(active) => {
                        persistent.caffeine_active = active;
                        if active {
                            if idle_inhibit_fd.is_none() {
                                idle_inhibit_fd = logind.inhibit_idle().await.ok();
                            }
                        } else {
                            idle_inhibit_fd = None;
                        }
                        send_event(events, wake, LivePowerEvent::CaffeineChanged(active));
                    }
                    LivePowerCommand::AckSleepPrepared(cycle_id) => {
                        if cycle_id == persistent.sleep_cycle {
                            sleep_fd = None;
                        }
                    }
                    LivePowerCommand::SetLockedHint(locked) => {
                        let service = LogindService::new(logind_bus.clone());
                        tokio::spawn(async move {
                            if let Ok(path) = service.session_path().await {
                                let _ = service.set_locked_hint(path.as_str(), locked).await;
                            }
                        });
                    }
                    LivePowerCommand::SetPowerProfile(profile) => {
                        if profiles.set_active(&profile).await.is_ok() {
                            if let Ok(snapshot) = profiles.snapshot().await {
                                send_event(events, wake, LivePowerEvent::PowerProfileChanged(snapshot.active));
                            }
                        }
                    }
                }
            }
            Some(job) = brightness_jobs.recv() => {
                let bus = logind_bus.clone();
                let tx = brightness_done.clone();
                let job_wake = wake.clone();
                tokio::spawn(async move {
                    let completion = job.run(Some(bus.connection())).await;
                    if tx.send(completion).is_ok() {
                        notify_wakeup_fd(job_wake.as_ref());
                    }
                });
            }
            value = next_stream(&mut sleep_stream), if sleep_stream.is_some() => {
                match value {
                    Some(true) => {
                        persistent.sleep_cycle = persistent.sleep_cycle.wrapping_add(1);
                        send_event(events, wake, LivePowerEvent::PrepareForSleep { cycle_id: persistent.sleep_cycle, sleeping: true });
                    }
                    Some(false) => {
                        persistent.sleep_cycle = persistent.sleep_cycle.wrapping_add(1);
                        if persistent.lock_before_suspend {
                            sleep_fd = logind.inhibit_sleep_delay().await.ok();
                        }
                        send_event(events, wake, LivePowerEvent::PrepareForSleep { cycle_id: persistent.sleep_cycle, sleeping: false });
                    }
                    None => sleep_stream = None,
                }
            }
            value = next_stream(&mut lock_stream), if lock_stream.is_some() => {
                match value {
                    Some(locked) => send_event(events, wake, LivePowerEvent::SessionLockChanged(locked)),
                    None => lock_stream = None,
                }
            }
            _ = upower_notify.notified(), if upower_change_task.is_some() => {
                if let Ok(power) = upower.snapshot().await {
                    emit_battery_snapshot(events, wake, &power);
                }
            }
            _ = profile_notify.notified(), if profile_change_task.is_some() => {
                if let Ok(snapshot) = profiles.snapshot().await {
                    send_event(events, wake, LivePowerEvent::PowerProfilesList(snapshot.available));
                    send_event(events, wake, LivePowerEvent::PowerProfilesInhibited(snapshot.performance_inhibited));
                    send_event(events, wake, LivePowerEvent::PowerProfileChanged(snapshot.active));
                }
            }
            owner_ev = owner_rx.recv(), if has_owner_watchers => {
                match owner_ev {
                    Some((service, has_owner)) => {
                        match service.as_str() {
                            "org.freedesktop.UPower" => {
                                if let Some(task) = upower_change_task.take() {
                                    task.abort();
                                }
                                if has_owner {
                                    upower_change_task = spawn_upower_watcher(&upower, &upower_notify).await;
                                    if let Ok(power) = upower.snapshot().await {
                                        emit_battery_snapshot(events, wake, &power);
                                    }
                                    if kbd.rescan_devices_dbus(logind_bus.connection()).await.is_ok() {
                                        send_event(
                                            events,
                                            wake,
                                            LivePowerEvent::KeyboardBacklightChanged {
                                                level: kbd.brightness(),
                                                max: kbd.max_brightness(),
                                                available: kbd.available(),
                                            },
                                        );
                                    }
                                } else {
                                    emit_cleared_battery(events, wake);
                                    if kbd.available() {
                                        kbd.set_devices(Vec::new());
                                        send_event(
                                            events,
                                            wake,
                                            LivePowerEvent::KeyboardBacklightChanged {
                                                level: 0,
                                                max: 0,
                                                available: false,
                                            },
                                        );
                                    }
                                }
                            }
                            "org.freedesktop.UPower.PowerProfiles" => {
                                if let Some(task) = profile_change_task.take() {
                                    task.abort();
                                }
                                if has_owner {
                                    profile_change_task = spawn_profile_watcher(&profiles, &profile_notify).await;
                                    if let Ok(snapshot) = profiles.snapshot().await {
                                        send_event(events, wake, LivePowerEvent::PowerProfilesList(snapshot.available));
                                        send_event(events, wake, LivePowerEvent::PowerProfilesInhibited(snapshot.performance_inhibited));
                                        send_event(events, wake, LivePowerEvent::PowerProfileChanged(snapshot.active));
                                    }
                                } else {
                                    emit_cleared_power_profiles(events, wake);
                                }
                            }
                            _ => {}
                        }
                    }
                    None => {
                        buses.invalidate_system(bus_gen).await;
                        break;
                    }
                }
            }
        }
    }
    if let Some(task) = upower_change_task {
        task.abort();
    }
    if let Some(task) = profile_change_task {
        task.abort();
    }
    for task in pump_tasks {
        task.abort();
    }
    drop(idle_inhibit_fd);
    drop(sleep_fd);
    if matches!(exit, PowerSessionExit::BusLost) {
        emit_cleared_battery(events, wake);
        emit_cleared_power_profiles(events, wake);
        if kbd.available() {
            kbd.set_devices(Vec::new());
            send_event(
                events,
                wake,
                LivePowerEvent::KeyboardBacklightChanged {
                    level: 0,
                    max: 0,
                    available: false,
                },
            );
        }
    }
    exit
}

const WATCHED_POWER_SERVICES: [&str; 2] = [
    "org.freedesktop.UPower",
    "org.freedesktop.UPower.PowerProfiles",
];

async fn spawn_upower_watcher(
    upower: &UPowerService,
    upower_notify: &Arc<tokio::sync::Notify>,
) -> Option<tokio::task::JoinHandle<()>> {
    let stream = upower.changes().await.ok()?;
    let notify = Arc::clone(upower_notify);
    Some(tokio::spawn(async move {
        use kaze_dbus::zbus::export::futures_core::Stream;
        let mut stream = std::pin::pin!(stream);
        while poll_fn(|cx| stream.as_mut().poll_next(cx)).await.is_some() {
            notify.notify_one();
        }
    }))
}

async fn spawn_profile_watcher(
    profiles: &PowerProfilesService,
    profile_notify: &Arc<tokio::sync::Notify>,
) -> Option<tokio::task::JoinHandle<()>> {
    let stream = profiles.changes().await.ok()?;
    let notify = Arc::clone(profile_notify);
    Some(tokio::spawn(async move {
        use kaze_dbus::zbus::export::futures_core::Stream;
        let mut stream = std::pin::pin!(stream);
        while let Some((changed, invalidated)) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
            if changed.contains_key("ActiveProfile")
                || changed.contains_key("PerformanceInhibited")
                || invalidated
                    .iter()
                    .any(|name| name == "ActiveProfile" || name == "PerformanceInhibited")
            {
                notify.notify_one();
            }
        }
    }))
}

fn emit_cleared_battery(events: &Sender<LivePowerEvent>, wake: &Option<Arc<OwnedFd>>) {
    send_event(
        events,
        wake,
        LivePowerEvent::BatteryChanged {
            percent: None,
            charging: false,
            plugged: false,
            on_battery: None,
            time_remaining: String::new(),
            details: String::new(),
        },
    );
    send_event(
        events,
        wake,
        LivePowerEvent::BatteryExtrasChanged {
            health_percent: None,
            cycles: None,
            charge_supported: false,
            charge_enabled: false,
            charge_percent: None,
            battery_path: None,
            peripherals: Vec::new(),
        },
    );
}

fn emit_cleared_power_profiles(events: &Sender<LivePowerEvent>, wake: &Option<Arc<OwnedFd>>) {
    send_event(events, wake, LivePowerEvent::PowerProfilesList(Vec::new()));
    send_event(
        events,
        wake,
        LivePowerEvent::PowerProfilesInhibited(String::new()),
    );
    send_event(
        events,
        wake,
        LivePowerEvent::PowerProfileChanged(String::new()),
    );
}

fn format_secs_short(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    let mins = (secs / 60).max(1);
    let hours = mins / 60;
    let rem = mins % 60;
    if hours > 0 {
        format!("{hours}h {rem:02}m")
    } else {
        format!("{mins}m")
    }
}

fn emit_battery_snapshot(
    events: &Sender<LivePowerEvent>,
    wake: &Option<Arc<OwnedFd>>,
    power: &kaze_dbus::upower::upower_service::PowerSnapshot,
) {
    let battery = power.primary_battery().or_else(|| power.system_battery());
    let percent = battery.and_then(|device| {
        device
            .percentage
            .is_finite()
            .then(|| device.percentage.round().clamp(0.0, 100.0) as u8)
    });
    let charging = battery.is_some_and(|device| {
        matches!(
            device.state,
            BatteryState::Charging | BatteryState::PendingCharge
        )
    });
    let plugged = power
        .external_power_connected()
        .unwrap_or(!power.on_battery);
    let time_remaining = battery
        .map(|device| {
            if charging && device.time_to_full > 0 {
                format_secs_short(device.time_to_full)
            } else if !charging && device.time_to_empty > 0 {
                format_secs_short(device.time_to_empty)
            } else {
                String::new()
            }
        })
        .unwrap_or_default();
    let mut parts = Vec::new();
    if !time_remaining.is_empty() {
        parts.push(if charging {
            format!("{time_remaining} until full")
        } else {
            format!("{time_remaining} remaining")
        });
    }
    if let Some(device) = battery {
        if device.energy_rate > 0.1 {
            parts.push(format!("{:.1} W", device.energy_rate));
        }
        if let Some(health) = device.health_percent() {
            parts.push(format!("Health {:.0}%", health));
        }
    }
    let details = parts.join("  ");
    send_event(
        events,
        wake,
        LivePowerEvent::BatteryChanged {
            percent,
            charging,
            plugged,
            on_battery: Some(power.on_battery),
            time_remaining,
            details,
        },
    );
    let sys_bat = power.system_battery().or(battery);
    let health_percent = sys_bat.and_then(|d| {
        d.health_percent()
            .filter(|v| v.is_finite())
            .map(|v| v.round().clamp(0.0, 100.0) as u8)
    });
    let cycles = sys_bat.and_then(read_battery_cycles);
    let charge_supported = sys_bat.is_some_and(|d| d.charge_supported);
    let charge_enabled = sys_bat.is_some_and(|d| d.charge_enabled.unwrap_or(false));
    let charge_percent = sys_bat.and_then(|d| {
        d.effective_thresholds(Path::new("/sys/class/power_supply"))
            .end
            .or(d.configured.end)
            .map(|v| v.min(100) as u8)
    });
    let battery_path = sys_bat.map(|d| d.path.as_str().to_owned());
    let peripherals = power
        .devices
        .iter()
        .filter(|d| d.is_peripheral_battery())
        .map(|d| LivePeripheralBattery {
            id: d.path.as_str().to_owned(),
            name: if !d.model.trim().is_empty() {
                d.model.trim().to_owned()
            } else if !d.vendor.trim().is_empty() {
                d.vendor.trim().to_owned()
            } else {
                "Peripheral".to_owned()
            },
            percent: if d.percentage.is_finite() {
                d.percentage.round().clamp(0.0, 100.0) as u8
            } else {
                0
            },
            charging: matches!(
                d.state,
                BatteryState::Charging | BatteryState::PendingCharge
            ),
            glyph: peripheral_glyph(d.device_type).to_owned(),
        })
        .collect();
    send_event(
        events,
        wake,
        LivePowerEvent::BatteryExtrasChanged {
            health_percent,
            cycles,
            charge_supported,
            charge_enabled,
            charge_percent,
            battery_path,
            peripherals,
        },
    );
}

fn peripheral_glyph(device_type: u32) -> &'static str {
    match device_type {
        5 => "mouse",
        6 => "keyboard",
        7 | 12 => "device-gamepad",
        10 => "phone",
        17 => "headphones",
        _ => "battery",
    }
}

fn read_battery_cycles(device: &DeviceInfo) -> Option<u32> {
    let mut dirs = Vec::new();
    if !device.native_path.is_empty() {
        dirs.push(Path::new("/sys/class/power_supply").join(&device.native_path));
    }
    if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
        let mut extra: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        extra.sort();
        for p in extra {
            if p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("BAT"))
            {
                dirs.push(p);
            }
        }
    }
    for dir in dirs {
        if let Ok(raw) = std::fs::read_to_string(dir.join("cycle_count")) {
            if let Ok(val) = raw.trim().parse::<u32>() {
                if val > 0 {
                    return Some(val);
                }
            }
        }
    }
    None
}

fn sorted_backlight_devices() -> Option<Vec<PathBuf>> {
    let mut devices: Vec<PathBuf> = std::fs::read_dir("/sys/class/backlight")
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    devices.sort();
    Some(devices)
}

async fn set_backlight_with_logind(logind: &LogindService, percent: u8) -> std::io::Result<()> {
    if write_backlight_percent(percent).is_ok() {
        return Ok(());
    }
    let device = sorted_backlight_devices()
        .and_then(|list| list.into_iter().next())
        .ok_or_else(|| std::io::Error::other("No backlight device"))?;
    let name = device
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let maximum = std::fs::read_to_string(device.join("max_brightness"))?
        .trim()
        .parse::<u64>()
        .map_err(std::io::Error::other)?;
    if maximum == 0 {
        return Err(std::io::Error::other("Invalid maximum brightness"));
    }
    let value = ((u128::from(maximum) * u128::from(percent.clamp(1, 100)) + 50) / 100)
        .clamp(1, u128::from(u32::MAX)) as u32;
    let session_path = logind
        .session_path()
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let session = logind
        .session(session_path.as_str())
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let _: () = session
        .call("SetBrightness", &("backlight", name.as_str(), value))
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(())
}

async fn next_stream<S: kaze_dbus::zbus::export::futures_core::Stream + ?Sized>(
    stream: &mut Option<Pin<Box<S>>>,
) -> Option<S::Item> {
    poll_fn(|context| match stream {
        Some(stream) => stream.as_mut().poll_next(context),
        None => std::task::Poll::Pending,
    })
    .await
}

pub fn backlight_percent(current: u64, maximum: u64) -> Option<u8> {
    (maximum > 0).then(|| ((current.saturating_mul(100) + maximum / 2) / maximum).min(100) as u8)
}

fn read_backlight_percent() -> Option<u8> {
    let path = sorted_backlight_devices()?.into_iter().next()?;
    let current = std::fs::read_to_string(path.join("brightness"))
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    let maximum = std::fs::read_to_string(path.join("max_brightness"))
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    backlight_percent(current, maximum)
}

fn write_backlight_percent(percent: u8) -> std::io::Result<()> {
    let path = sorted_backlight_devices()
        .and_then(|list| list.into_iter().next())
        .ok_or_else(|| std::io::Error::other("No backlight device"))?;
    let maximum = std::fs::read_to_string(path.join("max_brightness"))?
        .trim()
        .parse::<u64>()
        .map_err(std::io::Error::other)?;
    if maximum == 0 {
        return Err(std::io::Error::other("Invalid maximum brightness"));
    }
    let value = ((u128::from(maximum) * u128::from(percent.min(100)) + 50) / 100)
        .min(u128::from(u64::MAX)) as u64;
    std::fs::write(path.join("brightness"), value.to_string())
}

fn send_event(events: &Sender<LivePowerEvent>, wake: &Option<Arc<OwnedFd>>, event: LivePowerEvent) {
    if events.send(event).is_ok() {
        notify_wakeup_fd(wake.as_ref());
    }
}

fn notification_pipe() -> (Option<OwnedFd>, Option<OwnedFd>) {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } != 0 {
        return (None, None);
    }
    unsafe {
        (
            Some(OwnedFd::from_raw_fd(fds[0])),
            Some(OwnedFd::from_raw_fd(fds[1])),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn wakeup_pipe_signals_events() -> io::Result<()> {
        let (sender, receiver) = mpsc::channel();
        let (read, write) = notification_pipe();
        let wake = write.map(Arc::new);
        send_event(
            &sender,
            &wake,
            LivePowerEvent::PrepareForSleep {
                cycle_id: 1,
                sleeping: true,
            },
        );
        let fd = read
            .as_ref()
            .map(AsRawFd::as_raw_fd)
            .ok_or_else(|| io::Error::other("pipe unavailable"))?;
        let mut byte = [0u8; 1];
        let count = unsafe { libc::read(fd, byte.as_mut_ptr().cast(), byte.len()) };
        assert_eq!(count, 1);
        assert_eq!(
            receiver.try_recv(),
            Ok(LivePowerEvent::PrepareForSleep {
                cycle_id: 1,
                sleeping: true,
            })
        );
        Ok(())
    }

    #[test]
    fn headless_command_dispatch_does_not_connect_to_bus() {
        let mut services = LivePowerServices::new_headless();
        services.send_command(LivePowerCommand::SetLockedHint(true));
        let command = services.take_headless_command();
        assert_eq!(command, Some(LivePowerCommand::SetLockedHint(true)));
        assert_eq!(services.snapshot(), &LivePowerSnapshot::default());
    }

    #[test]
    fn profile_events_update_snapshot() {
        let (sender, events) = mpsc::channel();
        let (_done_tx, brightness_completions) = mpsc::channel();
        let (wake_read, _) = notification_pipe();
        let (commands, _) = tokio_mpsc::unbounded_channel();
        let mut services = LivePowerServices {
            events,
            brightness_completions,
            wake_read,
            commands: Some(commands),
            brightness_jobs: None,
            headless_commands: None,
            snapshot: LivePowerSnapshot::default(),
            brightness: BrightnessService::new(
                BrightnessConfig::default(),
                LocationConfig::default(),
            ),
            idle: IdleManager::default(),
        };
        assert!(sender
            .send(LivePowerEvent::PowerProfileChanged("balanced".to_owned()))
            .is_ok());
        assert!(sender
            .send(LivePowerEvent::BatteryChanged {
                percent: Some(74),
                charging: true,
                plugged: true,
                on_battery: Some(false),
                time_remaining: "45m".to_owned(),
                details: "45m until full".to_owned(),
            })
            .is_ok());
        let events = services.drain_events();
        assert_eq!(
            services.snapshot().active_profile.as_deref(),
            Some("balanced")
        );
        assert_eq!(services.snapshot().battery_percent, Some(74));
        assert!(services.snapshot().battery_charging);
        assert_eq!(services.snapshot().on_battery, Some(false));
        assert_eq!(events.len(), 2);

        emit_cleared_battery(&sender, &None);
        emit_cleared_power_profiles(&sender, &None);
        let cleared = services.drain_events();
        assert_eq!(cleared.len(), 5);
        assert_eq!(services.snapshot().battery_percent, None);
        assert!(!services.snapshot().battery_charging);
        assert!(!services.snapshot().battery_plugged);
        assert_eq!(services.snapshot().on_battery, None);
        assert!(services.snapshot().battery_details.is_empty());
        assert!(services.snapshot().peripheral_batteries.is_empty());
        assert_eq!(services.snapshot().active_profile, None);
        assert!(services.snapshot().power_profile.is_empty());
        assert!(services.snapshot().power_profiles.is_empty());
        assert!(services.snapshot().performance_inhibited.is_empty());
    }

    #[tokio::test]
    async fn power_services_recover_from_initial_failure_and_system_bus_drop(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::live_runtime::test_support::RestartablePrivateBus;
        use crate::live_runtime::BusRetryPolicy;
        use kaze_dbus::zbus;
        use std::time::Duration;

        async fn spawn_mock_ppd(
            bus_daemon: &RestartablePrivateBus,
            initial_profile: &str,
        ) -> Result<(zbus::Connection, tokio::task::JoinHandle<()>), Box<dyn std::error::Error>>
        {
            let conn = bus_daemon
                .builder()?
                .name("org.freedesktop.UPower.PowerProfiles")?
                .build()
                .await?;
            let task_conn = conn.clone();
            let mut active = initial_profile.to_owned();
            let handle = tokio::spawn(async move {
                use kaze_dbus::zbus::export::futures_core::Stream;
                let stream = zbus::MessageStream::from(&task_conn);
                let mut stream = std::pin::pin!(stream);
                while let Some(Ok(msg)) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                    if msg.header().message_type() != zbus::message::Type::MethodCall {
                        continue;
                    }
                    let member = msg
                        .header()
                        .member()
                        .map(|m| m.as_str().to_owned())
                        .unwrap_or_default();
                    let profiles_val = || -> Vec<kaze_dbus::Properties> {
                        ["power-saver", "balanced", "performance"]
                            .into_iter()
                            .filter_map(|name| {
                                let val = zbus::zvariant::OwnedValue::try_from(
                                    zbus::zvariant::Value::from(name),
                                )
                                .ok()?;
                                Some(kaze_dbus::Properties::from([("Profile".to_owned(), val)]))
                            })
                            .collect()
                    };
                    match member.as_str() {
                        "GetAll" => {
                            let mut props = kaze_dbus::Properties::new();
                            if let Ok(v) = zbus::zvariant::OwnedValue::try_from(
                                zbus::zvariant::Value::from(active.as_str()),
                            ) {
                                props.insert("ActiveProfile".to_owned(), v);
                            }
                            if let Ok(v) = zbus::zvariant::OwnedValue::try_from(
                                zbus::zvariant::Value::from(""),
                            ) {
                                props.insert("PerformanceInhibited".to_owned(), v);
                            }
                            if let Ok(v) = zbus::zvariant::OwnedValue::try_from(
                                zbus::zvariant::Value::from(profiles_val()),
                            ) {
                                props.insert("Profiles".to_owned(), v);
                            }
                            let _ = task_conn.reply(&msg.header(), &props).await;
                        }
                        "Get" => {
                            let prop = msg
                                .body()
                                .deserialize::<(String, String)>()
                                .map(|(_, p)| p)
                                .unwrap_or_default();
                            let val = match prop.as_str() {
                                "ActiveProfile" => zbus::zvariant::OwnedValue::try_from(
                                    zbus::zvariant::Value::from(active.as_str()),
                                )
                                .ok(),
                                "PerformanceInhibited" => zbus::zvariant::OwnedValue::try_from(
                                    zbus::zvariant::Value::from(""),
                                )
                                .ok(),
                                "Profiles" => zbus::zvariant::OwnedValue::try_from(
                                    zbus::zvariant::Value::from(profiles_val()),
                                )
                                .ok(),
                                _ => None,
                            };
                            if let Some(v) = val {
                                let _ = task_conn.reply(&msg.header(), &v).await;
                            }
                        }
                        "Set" => {
                            if let Ok((_, prop, val)) =
                                msg.body()
                                    .deserialize::<(String, String, zbus::zvariant::OwnedValue)>()
                            {
                                if prop == "ActiveProfile" {
                                    if let Ok(next) = String::try_from(val) {
                                        active = next;
                                        let mut changed = kaze_dbus::Properties::new();
                                        if let Ok(v) = zbus::zvariant::OwnedValue::try_from(
                                            zbus::zvariant::Value::from(active.as_str()),
                                        ) {
                                            changed.insert("ActiveProfile".to_owned(), v);
                                        }
                                        let _ = task_conn.reply(&msg.header(), &()).await;
                                        let _ = task_conn
                                            .emit_signal(
                                                None::<zbus::names::BusName<'_>>,
                                                "/org/freedesktop/UPower/PowerProfiles",
                                                "org.freedesktop.DBus.Properties",
                                                "PropertiesChanged",
                                                &(
                                                    "org.freedesktop.UPower.PowerProfiles",
                                                    changed,
                                                    Vec::<String>::new(),
                                                ),
                                            )
                                            .await;
                                        continue;
                                    }
                                }
                            }
                            let _ = task_conn.reply(&msg.header(), &()).await;
                        }
                        _ => {}
                    }
                }
            });
            Ok((conn, handle))
        }

        let mut bus_daemon = RestartablePrivateBus::new_stopped()?;
        let policy = BusRetryPolicy {
            initial: Duration::from_millis(25),
            max: Duration::from_millis(75),
        };
        let buses = SharedBuses::with_addresses(None, Some(bus_daemon.address()), policy);
        let rt = LiveRuntime::new().map_err(std::io::Error::other)?;
        let mut services = LivePowerServices::new_with_buses_and_runtime(&rt, buses.clone());

        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(buses.system_reconnect_attempts() >= 1);

        bus_daemon.start()?;
        let (mock1, mock1_task) = spawn_mock_ppd(&bus_daemon, "performance").await?;

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let _ = services.drain_events();
            if services.snapshot().active_profile.as_deref() == Some("performance") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            services.snapshot().active_profile.as_deref(),
            Some("performance")
        );

        mock1_task.abort();
        drop(mock1);
        bus_daemon.stop();

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let _ = services.drain_events();
            if services.snapshot().active_profile.is_none()
                && services.snapshot().power_profiles.is_empty()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(services.snapshot().active_profile, None);
        assert!(services.snapshot().power_profiles.is_empty());

        bus_daemon.start()?;
        let (_mock2, mock2_task) = spawn_mock_ppd(&bus_daemon, "power-saver").await?;

        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let _ = services.drain_events();
            if services.snapshot().active_profile.as_deref() == Some("power-saver") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            services.snapshot().active_profile.as_deref(),
            Some("power-saver")
        );

        services.send_command(LivePowerCommand::SetPowerProfile("balanced".to_owned()));
        let mut balanced_events = 0usize;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            for ev in services.drain_events() {
                if ev == LivePowerEvent::PowerProfileChanged("balanced".to_owned()) {
                    balanced_events += 1;
                }
            }
            if balanced_events > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        for ev in services.drain_events() {
            if ev == LivePowerEvent::PowerProfileChanged("balanced".to_owned()) {
                balanced_events += 1;
            }
        }
        assert_eq!(
            services.snapshot().active_profile.as_deref(),
            Some("balanced")
        );
        assert!(
            (1..=2).contains(&balanced_events),
            "expected no runaway duplicate profile listeners, got {balanced_events}"
        );
        mock2_task.abort();
        Ok(())
    }
}
