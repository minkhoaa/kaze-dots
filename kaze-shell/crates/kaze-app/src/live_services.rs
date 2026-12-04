#![deny(clippy::unwrap_used)]

use kaze_dbus::{
    logind::logind_service::LogindService,
    power::power_profiles_service::PowerProfilesService,
    system_bus::SystemBus,
    upower::{upower_service::BatteryState, upower_service::UPowerService},
};
use kaze_idle::{idle_manager::IdleManager, IdleNotifier};
use kaze_system::{
    brightness_service::{BrightnessConfig, BrightnessService},
    day_night_schedule::LocationConfig,
};
use std::{
    future::poll_fn,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    pin::Pin,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Instant, SystemTime},
};
use tokio::sync::mpsc::{self as tokio_mpsc, UnboundedSender};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LivePowerSnapshot {
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub battery_plugged: bool,
    pub on_battery: Option<bool>,
    pub active_profile: Option<String>,
    pub brightness_percent: Option<u8>,
    pub power_profile: String,
    pub caffeine_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivePowerEvent {
    PrepareForSleep {
        cycle_id: u64,
        sleeping: bool,
    },
    PowerProfileChanged(String),
    BatteryChanged {
        percent: Option<u8>,
        charging: bool,
        plugged: bool,
        on_battery: Option<bool>,
    },
    BrightnessChanged(Option<u8>),
    CaffeineChanged(bool),
    SessionLockChanged(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivePowerCommand {
    AckSleepPrepared(u64),
    SetLockedHint(bool),
    SetPowerProfile(String),
    AdjustBrightness(i32),
    SetBrightness(u8),
    CyclePowerProfile(i32),
    SetCaffeine(bool),
}

pub struct LivePowerServices {
    events: Receiver<LivePowerEvent>,
    wake_read: Option<OwnedFd>,
    commands: Option<UnboundedSender<LivePowerCommand>>,
    headless_commands: Option<tokio_mpsc::UnboundedReceiver<LivePowerCommand>>,
    snapshot: LivePowerSnapshot,
    pub brightness: BrightnessService,
    pub idle: IdleManager,
}

impl LivePowerServices {
    pub fn new() -> Self {
        let (event_sender, events) = mpsc::channel();
        let (wake_read, wake_write) = notification_pipe();
        let (command_sender, command_receiver) = tokio_mpsc::unbounded_channel();
        let background_wake = wake_write.as_ref().and_then(duplicate_fd);
        thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(run_services(
                event_sender,
                background_wake,
                command_receiver,
            ));
        });
        Self {
            events,
            wake_read,
            commands: Some(command_sender),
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
        let (wake_read, _) = notification_pipe();
        let (command_sender, command_receiver) = tokio_mpsc::unbounded_channel();
        Self {
            events,
            wake_read,
            commands: Some(command_sender),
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
                    self.snapshot.active_profile = Some(profile.clone());
                    self.snapshot.power_profile = profile.clone();
                }
                LivePowerEvent::BatteryChanged {
                    percent,
                    charging,
                    plugged,
                    on_battery,
                } => {
                    self.snapshot.battery_percent = *percent;
                    self.snapshot.battery_charging = *charging;
                    self.snapshot.battery_plugged = *plugged;
                    self.snapshot.on_battery = *on_battery;
                }
                LivePowerEvent::BrightnessChanged(percent) => {
                    self.snapshot.brightness_percent = *percent;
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

impl Default for LivePowerServices {
    fn default() -> Self {
        Self::new()
    }
}

async fn run_services(
    events: Sender<LivePowerEvent>,
    wake: Option<OwnedFd>,
    mut commands: tokio_mpsc::UnboundedReceiver<LivePowerCommand>,
) {
    let Ok(bus) = SystemBus::connect().await else {
        return;
    };
    let logind_bus = bus.clone();
    let logind = LogindService::new(bus.clone());
    let profiles = PowerProfilesService::new(bus.clone());
    let upower = UPowerService::new(bus);
    let battery = upower.display_device().await.ok();
    let on_battery = upower.on_battery().await.ok();
    if battery.is_some() || on_battery.is_some() {
        let percent = battery
            .as_ref()
            .map(|device| device.percentage.round().clamp(0.0, 100.0) as u8);
        let charging = battery.as_ref().is_some_and(|device| {
            matches!(
                device.state,
                BatteryState::Charging | BatteryState::PendingCharge
            )
        });
        send_event(
            &events,
            &wake,
            LivePowerEvent::BatteryChanged {
                percent,
                charging,
                plugged: !on_battery.unwrap_or(false),
                on_battery,
            },
        );
    }
    let profile_snapshot = profiles.snapshot().await.ok();
    if let Some(snapshot) = profile_snapshot {
        send_event(
            &events,
            &wake,
            LivePowerEvent::PowerProfileChanged(snapshot.active),
        );
    }
    let mut profile_changes = profiles.changes().await.ok().map(|stream| {
        Box::pin(stream)
            as Pin<
                Box<
                    dyn kaze_dbus::zbus::export::futures_core::Stream<
                            Item = (kaze_dbus::Properties, Vec<String>),
                        > + Send,
                >,
            >
    });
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
    let mut sleep_fd = logind.inhibit_sleep_delay().await.ok();
    let mut sleep_cycle: u64 = 0;
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                match command {
                    LivePowerCommand::AdjustBrightness(delta) => {
                        let current = read_backlight_percent();
                        let next = current.map(|value| (i32::from(value) + delta).clamp(0, 100) as u8);
                        if let Some(value) = next {
                            let _ = write_backlight_percent(value);
                            send_event(&events, &wake, LivePowerEvent::BrightnessChanged(read_backlight_percent()));
                        }
                    }
                    LivePowerCommand::SetBrightness(value) => {
                        let _ = write_backlight_percent(value);
                        send_event(&events, &wake, LivePowerEvent::BrightnessChanged(read_backlight_percent()));
                    }
                    LivePowerCommand::CyclePowerProfile(direction) => {
                        if let Ok(Some(profile)) = profiles.cycle(direction).await {
                            send_event(&events, &wake, LivePowerEvent::PowerProfileChanged(profile));
                        }
                    }
                    LivePowerCommand::SetCaffeine(active) => {
                        send_event(&events, &wake, LivePowerEvent::CaffeineChanged(active));
                    }
                    LivePowerCommand::AckSleepPrepared(cycle_id) => {
                        if cycle_id == sleep_cycle {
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
                                send_event(&events, &wake, LivePowerEvent::PowerProfileChanged(snapshot.active));
                            }
                        }
                    }
                }
            }
            value = next_stream(&mut sleep_stream), if sleep_stream.is_some() => {
                match value {
                    Some(true) => {
                        sleep_cycle = sleep_cycle.wrapping_add(1);
                        send_event(&events, &wake, LivePowerEvent::PrepareForSleep { cycle_id: sleep_cycle, sleeping: true });
                    }
                    Some(false) => {
                        sleep_cycle = sleep_cycle.wrapping_add(1);
                        sleep_fd = logind.inhibit_sleep_delay().await.ok();
                        send_event(&events, &wake, LivePowerEvent::PrepareForSleep { cycle_id: sleep_cycle, sleeping: false });
                    }
                    None => sleep_stream = None,
                }
            }
            value = next_stream(&mut lock_stream), if lock_stream.is_some() => {
                match value {
                    Some(locked) => send_event(&events, &wake, LivePowerEvent::SessionLockChanged(locked)),
                    None => lock_stream = None,
                }
            }
            change = next_stream(&mut profile_changes), if profile_changes.is_some() => {
                match change {
                    Some((changed, invalidated)) => {
                        if changed.contains_key("ActiveProfile") || invalidated.iter().any(|name| name == "ActiveProfile") {
                            if let Ok(snapshot) = profiles.snapshot().await {
                                send_event(&events, &wake, LivePowerEvent::PowerProfileChanged(snapshot.active));
                            }
                        }
                    }
                    None => profile_changes = None,
                }
            }
        }
    }
    drop(sleep_fd);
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
    let device = std::fs::read_dir("/sys/class/backlight")
        .ok()?
        .filter_map(Result::ok)
        .next()?;
    let path = device.path();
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
    let device = std::fs::read_dir("/sys/class/backlight")?
        .filter_map(Result::ok)
        .next()
        .ok_or_else(|| std::io::Error::other("No backlight device"))?;
    let path = device.path();
    let maximum = std::fs::read_to_string(path.join("max_brightness"))?
        .trim()
        .parse::<u64>()
        .map_err(std::io::Error::other)?;
    if maximum == 0 {
        return Err(std::io::Error::other("Invalid maximum brightness"));
    }
    let value = (maximum * u64::from(percent.min(100)) + 50) / 100;
    std::fs::write(path.join("brightness"), value.to_string())
}

fn send_event(events: &Sender<LivePowerEvent>, wake: &Option<OwnedFd>, event: LivePowerEvent) {
    if events.send(event).is_ok() {
        if let Some(fd) = wake {
            let byte = [1u8];
            let _ = unsafe { libc::write(fd.as_raw_fd(), byte.as_ptr().cast(), byte.len()) };
        }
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

fn duplicate_fd(fd: &OwnedFd) -> Option<OwnedFd> {
    let raw = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn wakeup_pipe_signals_events() -> io::Result<()> {
        let (sender, receiver) = mpsc::channel();
        let (read, write) = notification_pipe();
        let wake = write.as_ref().and_then(duplicate_fd);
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
        let (wake_read, _) = notification_pipe();
        let (commands, _) = tokio_mpsc::unbounded_channel();
        let mut services = LivePowerServices {
            events,
            wake_read,
            commands: Some(commands),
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
    }
}
