use crate::day_night_schedule::{self, GeoCoordinates, LocationConfig};
use crate::process::{self, Cancellation, RunOptions};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use zbus::zvariant::OwnedObjectPath;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BrightnessOutput {
    pub connector: String,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub physical_size: (i32, i32),
    pub logical_size: (i32, i32),
    pub scale: i32,
}

impl BrightnessOutput {
    pub fn matches(&self, selector: &str) -> bool {
        if selector.is_empty() {
            return false;
        }
        self.connector == selector
            || [&self.description, &self.make, &self.model, &self.serial]
                .into_iter()
                .any(|text| {
                    let text = text.to_ascii_lowercase();
                    let selector = selector.to_ascii_lowercase();
                    text.match_indices(&selector).any(|(at, found)| {
                        let bytes = text.as_bytes();
                        let separator = |byte: &u8| !byte.is_ascii_alphanumeric();
                        (at == 0 || separator(&bytes[at - 1]))
                            && bytes.get(at + found.len()).is_none_or(separator)
                    })
                })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrightnessDisplay {
    pub id: String,
    pub label: String,
    pub brightness: f32,
    pub controllable: bool,
    pub physical_size: (i32, i32),
    pub logical_size: (i32, i32),
    pub scale: i32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BackendPreference {
    #[default]
    Auto,
    Backlight,
    Ddcutil,
    None,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct MonitorOverride {
    pub selector: String,
    pub backend: BackendPreference,
    pub backlight_device: Option<PathBuf>,
    pub ddc_bus: Option<u32>,
    pub scheduled_day_brightness: Option<f32>,
    pub scheduled_night_brightness: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrightnessConfig {
    pub enable_ddcutil: bool,
    pub sync_all_monitors: bool,
    pub ddcutil_ignore_mmids: Vec<String>,
    pub monitor_overrides: Vec<MonitorOverride>,
    pub minimum_brightness: f32,
    pub enable_scheduled_brightness: bool,
    pub scheduled_night_brightness: f32,
    pub scheduled_day_brightness: f32,
}

impl Default for BrightnessConfig {
    fn default() -> Self {
        Self {
            enable_ddcutil: false,
            sync_all_monitors: false,
            ddcutil_ignore_mmids: Vec::new(),
            monitor_overrides: Vec::new(),
            minimum_brightness: 0.0,
            enable_scheduled_brightness: false,
            scheduled_night_brightness: 0.5,
            scheduled_day_brightness: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BrightnessPaths {
    pub backlight: PathBuf,
    pub drm: PathBuf,
}
impl Default for BrightnessPaths {
    fn default() -> Self {
        Self {
            backlight: "/sys/class/backlight".into(),
            drm: "/sys/class/drm".into(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BrightnessScheduleTiming {
    pub min_tick: Duration,
    pub max_tick: Duration,
    pub half_fade: Duration,
}
impl Default for BrightnessScheduleTiming {
    fn default() -> Self {
        Self {
            min_tick: Duration::from_secs(2),
            max_tick: Duration::from_secs(60),
            half_fade: Duration::from_secs(1800),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchChangePhase {
    Begin,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Backend {
    Backlight(PathBuf),
    Ddc(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Level {
    current: u32,
    max: u32,
}
impl Level {
    fn new(current: u32, max: u32) -> Option<Self> {
        (max > 0).then_some(Self {
            current: current.min(max),
            max,
        })
    }
    fn normalized(self) -> f32 {
        self.current as f32 / self.max as f32
    }
    fn raw(self, value: f32) -> u32 {
        (value * self.max as f32).round() as u32
    }
}

struct Control {
    backend: Backend,
    level: Level,
    epoch: u64,
    failures: u32,
    cooldown_until: Option<Instant>,
}

impl Control {
    fn fail_ddc(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        if self.failures >= 3 {
            self.cooldown_until = now.checked_add(Duration::from_secs(30));
        }
    }

    fn reset_failures(&mut self) {
        self.failures = 0;
        self.cooldown_until = None;
    }
}

#[derive(Clone)]
struct Write {
    raw: u32,
    scheduled: bool,
    epoch: u64,
}

struct Detect {
    eligible: BTreeSet<String>,
    pinned: BTreeMap<u32, String>,
    known: BTreeSet<(String, u32)>,
    ignored: Vec<String>,
}

struct Detected {
    connector: String,
    bus: u32,
    level: Option<Level>,
}

enum Job {
    Detect(Detect),
    Refresh {
        id: String,
        bus: u32,
        epoch: u64,
    },
    Write {
        id: String,
        backend: Backend,
        write: Write,
    },
}

struct JobCancellation {
    stale: AtomicBool,
    process: Option<Cancellation>,
}

impl JobCancellation {
    fn cancel(&self) {
        self.stale.store(true, Ordering::Release);
        if let Some(process) = &self.process {
            process.cancel();
        }
    }

    fn stale(&self) -> bool {
        self.stale.load(Ordering::Acquire)
    }
}

struct Inflight {
    serial: u64,
    write: Option<(String, u32)>,
    cancel: Arc<JobCancellation>,
}

pub const DDC_I2C_ADDR: u16 = 0x37;
pub const DDC_HOST_SOURCE: u8 = 0x51;
pub const DDC_WRITE_CHECKSUM_SEED: u8 = 0x6E;
pub const DDC_READ_CHECKSUM_SEED: u8 = 0x50;
pub const DDC_VCP_BRIGHTNESS: u8 = 0x10;

const I2C_SLAVE: libc::c_ulong = 0x0703;
const I2C_RDWR: libc::c_ulong = 0x0707;
const I2C_M_RD: u16 = 0x0001;

#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

#[repr(C)]
struct I2cRdwrIoctlData {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DdcVcpReply {
    pub result_code: u8,
    pub vcp_code: u8,
    pub vcp_type: u8,
    pub max: u16,
    pub current: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DdcDetectedDisplay {
    pub connector: String,
    pub bus: u32,
    pub mmid: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DdcLevel {
    pub current: u32,
    pub max: u32,
}

pub trait DdcTransport: Send + Sync {
    fn detect(
        &self,
        ignored_mmids: &[String],
        cancel: Option<&Cancellation>,
    ) -> io::Result<Vec<DdcDetectedDisplay>>;
    fn get_vcp(&self, bus: u32, vcp: u8, cancel: Option<&Cancellation>) -> io::Result<DdcLevel>;
    fn set_vcp(
        &self,
        bus: u32,
        vcp: u8,
        value: u16,
        cancel: Option<&Cancellation>,
    ) -> io::Result<()>;
}

pub fn encode_ddc_packet(payload: &[u8]) -> io::Result<Vec<u8>> {
    if payload.len() > 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "DDC/CI payload exceeds 32 bytes",
        ));
    }
    let len_byte = 0x80u8 | (payload.len() as u8);
    let mut packet = Vec::with_capacity(payload.len() + 3);
    packet.push(DDC_HOST_SOURCE);
    packet.push(len_byte);
    packet.extend_from_slice(payload);
    let checksum = packet
        .iter()
        .fold(DDC_WRITE_CHECKSUM_SEED, |acc, &byte| acc ^ byte);
    packet.push(checksum);
    Ok(packet)
}

pub fn encode_vcp_get(vcp: u8) -> Vec<u8> {
    encode_ddc_packet(&[0x01, vcp]).unwrap_or_default()
}

pub fn encode_vcp_set(vcp: u8, value: u16) -> Vec<u8> {
    let [hi, lo] = value.to_be_bytes();
    encode_ddc_packet(&[0x03, vcp, hi, lo]).unwrap_or_default()
}

pub fn decode_vcp_reply(packet: &[u8], expected_vcp: u8) -> io::Result<DdcVcpReply> {
    if packet.len() < 11 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "short DDC/CI reply",
        ));
    }
    if packet[0] != DDC_WRITE_CHECKSUM_SEED {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected DDC/CI reply source",
        ));
    }
    let len_byte = packet[1];
    if len_byte & 0x80 == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid DDC/CI reply length flag",
        ));
    }
    let payload_len = usize::from(len_byte & 0x7f);
    if payload_len < 8 || packet.len() < 3 + payload_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "truncated DDC/CI reply payload",
        ));
    }
    let expected_checksum = packet[..2 + payload_len]
        .iter()
        .fold(DDC_READ_CHECKSUM_SEED, |acc, &byte| acc ^ byte);
    if packet[2 + payload_len] != expected_checksum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid DDC/CI checksum",
        ));
    }
    if packet[2] != 0x02 || packet[3] != 0x00 || packet[4] != expected_vcp {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected DDC/CI VCP reply",
        ));
    }
    let max = u16::from_be_bytes([packet[6], packet[7]]);
    let current = u16::from_be_bytes([packet[8], packet[9]]);
    if max == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid DDC/CI max brightness",
        ));
    }
    Ok(DdcVcpReply {
        result_code: packet[3],
        vcp_code: packet[4],
        vcp_type: packet[5],
        max,
        current,
    })
}

fn i2c_write(fd: RawFd, packet: &mut [u8]) -> io::Result<()> {
    let mut msg = I2cMsg {
        addr: DDC_I2C_ADDR,
        flags: 0,
        len: u16::try_from(packet.len()).map_err(|_| io::ErrorKind::InvalidInput)?,
        buf: packet.as_mut_ptr(),
    };
    let mut rdwr = I2cRdwrIoctlData {
        msgs: &mut msg,
        nmsgs: 1,
    };
    let rc = unsafe { libc::ioctl(fd, I2C_RDWR, &mut rdwr) };
    if rc >= 0 {
        return Ok(());
    }
    let slave_rc = unsafe { libc::ioctl(fd, I2C_SLAVE, libc::c_ulong::from(DDC_I2C_ADDR)) };
    if slave_rc < 0 {
        return Err(io::Error::last_os_error());
    }
    let written = unsafe { libc::write(fd, packet.as_ptr().cast(), packet.len()) };
    if written == packet.len() as isize {
        Ok(())
    } else if written < 0 {
        Err(io::Error::last_os_error())
    } else {
        Err(io::Error::new(io::ErrorKind::WriteZero, "short I2C write"))
    }
}

fn i2c_read(fd: RawFd, buf: &mut [u8]) -> io::Result<usize> {
    let mut msg = I2cMsg {
        addr: DDC_I2C_ADDR,
        flags: I2C_M_RD,
        len: u16::try_from(buf.len()).map_err(|_| io::ErrorKind::InvalidInput)?,
        buf: buf.as_mut_ptr(),
    };
    let mut rdwr = I2cRdwrIoctlData {
        msgs: &mut msg,
        nmsgs: 1,
    };
    let rc = unsafe { libc::ioctl(fd, I2C_RDWR, &mut rdwr) };
    if rc >= 0 {
        return Ok(buf.len());
    }
    let slave_rc = unsafe { libc::ioctl(fd, I2C_SLAVE, libc::c_ulong::from(DDC_I2C_ADDR)) };
    if slave_rc < 0 {
        return Err(io::Error::last_os_error());
    }
    let read = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
    if read >= 0 {
        Ok(read as usize)
    } else {
        Err(io::Error::last_os_error())
    }
}

fn open_i2c(bus: u32) -> io::Result<OwnedFd> {
    let path = CString::new(format!("/dev/i2c-{bus}")).map_err(|_| io::ErrorKind::InvalidInput)?;
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

fn i2c_sleep(cancel: Option<&Cancellation>, duration: Duration) -> io::Result<()> {
    if let Some(cancel) = cancel {
        if cancel.wait_timeout(duration) {
            return Err(io::ErrorKind::Interrupted.into());
        }
    } else {
        std::thread::sleep(duration);
    }
    Ok(())
}

fn i2c_get_vcp(bus: u32, vcp: u8, cancel: Option<&Cancellation>) -> io::Result<DdcLevel> {
    let fd = open_i2c(bus)?;
    let mut request = encode_vcp_get(vcp);
    i2c_write(fd.as_raw_fd(), &mut request)?;
    i2c_sleep(cancel, Duration::from_millis(45))?;
    let mut reply = [0u8; 16];
    let n = i2c_read(fd.as_raw_fd(), &mut reply)?;
    let decoded = decode_vcp_reply(&reply[..n], vcp)?;
    Ok(DdcLevel {
        current: u32::from(decoded.current),
        max: u32::from(decoded.max),
    })
}

fn i2c_set_vcp(bus: u32, vcp: u8, value: u16, cancel: Option<&Cancellation>) -> io::Result<()> {
    let fd = open_i2c(bus)?;
    let mut request = encode_vcp_set(vcp, value);
    i2c_write(fd.as_raw_fd(), &mut request)?;
    i2c_sleep(cancel, Duration::from_millis(45))
}

fn discover_drm_i2c_buses(drm_root: &Path) -> Vec<(String, u32)> {
    let mut found = Vec::new();
    for path in entries(drm_root) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((_, connector)) = name.split_once('-') else {
            continue;
        };
        let ddc_link = path.join("ddc");
        let target = fs::read_link(&ddc_link)
            .ok()
            .or_else(|| fs::canonicalize(&ddc_link).ok());
        let Some(bus) = target
            .as_deref()
            .and_then(|p| p.file_name()?.to_str())
            .and_then(|s| s.strip_prefix("i2c-"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        found.push((connector.to_owned(), bus));
    }
    found.sort();
    found
}

#[derive(Default)]
pub struct SystemDdcTransport {
    drm_root: PathBuf,
}

impl SystemDdcTransport {
    pub fn new(drm_root: impl Into<PathBuf>) -> Self {
        Self {
            drm_root: drm_root.into(),
        }
    }
}

impl DdcTransport for SystemDdcTransport {
    fn detect(
        &self,
        ignored_mmids: &[String],
        cancel: Option<&Cancellation>,
    ) -> io::Result<Vec<DdcDetectedDisplay>> {
        if process::command_exists("ddcutil") {
            let mut args = vec!["ddcutil".to_owned(), "--noconfig".to_owned()];
            for mmid in ignored_mmids {
                args.push("--ignore-mmid".into());
                args.push(mmid.clone());
            }
            args.push("detect".into());
            let text = command(&args, 15, cancel)?;
            return Ok(parse_detect_raw(&text));
        }
        let drm = if self.drm_root.as_os_str().is_empty() {
            Path::new("/sys/class/drm")
        } else {
            &self.drm_root
        };
        let buses = discover_drm_i2c_buses(drm);
        if buses.is_empty() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let mut detected = Vec::new();
        for (connector, bus) in buses {
            if i2c_get_vcp(bus, DDC_VCP_BRIGHTNESS, cancel).is_ok() {
                detected.push(DdcDetectedDisplay {
                    connector,
                    bus,
                    mmid: None,
                });
            }
        }
        Ok(detected)
    }

    fn get_vcp(&self, bus: u32, vcp: u8, cancel: Option<&Cancellation>) -> io::Result<DdcLevel> {
        if let Ok(level) = i2c_get_vcp(bus, vcp, cancel) {
            return Ok(level);
        }
        if !process::command_exists("ddcutil") {
            return Err(io::ErrorKind::NotFound.into());
        }
        let code = format!("{vcp:02x}");
        let level = parse_getvcp(&ddc_command(bus, &["getvcp", &code], 10, cancel)?)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid DDC brightness"))?;
        Ok(DdcLevel {
            current: level.current,
            max: level.max,
        })
    }

    fn set_vcp(
        &self,
        bus: u32,
        vcp: u8,
        value: u16,
        cancel: Option<&Cancellation>,
    ) -> io::Result<()> {
        if i2c_set_vcp(bus, vcp, value, cancel).is_ok() {
            return Ok(());
        }
        if !process::command_exists("ddcutil") {
            return Err(io::ErrorKind::NotFound.into());
        }
        let code = format!("{vcp:02x}");
        ddc_command(
            bus,
            &["--noverify", "setvcp", &code, &value.to_string()],
            8,
            cancel,
        )
        .map(|_| ())
    }
}

use std::os::fd::RawFd;

pub struct BrightnessJob {
    serial: u64,
    job: Job,
    cancel: Arc<JobCancellation>,
    transport: Arc<dyn DdcTransport>,
}
pub struct BrightnessCompletion {
    serial: u64,
    result: JobResult,
}

enum JobResult {
    Detect(io::Result<Vec<Detected>>),
    Refresh {
        id: String,
        bus: u32,
        epoch: u64,
        level: io::Result<Level>,
    },
    Write {
        id: String,
        backend: Backend,
        write: Write,
        result: io::Result<()>,
    },
    Aborted,
}

impl BrightnessJob {
    pub async fn run(self, logind: Option<&zbus::Connection>) -> BrightnessCompletion {
        let Self {
            serial,
            job,
            cancel,
            transport,
        } = self;
        if cancel.stale() {
            return BrightnessCompletion {
                serial,
                result: JobResult::Aborted,
            };
        }
        let result = match job {
            Job::Write {
                id,
                backend: Backend::Backlight(path),
                write,
            } => {
                let result = set_backlight(&path, write.raw, logind, &cancel).await;
                JobResult::Write {
                    id,
                    backend: Backend::Backlight(path),
                    write,
                    result,
                }
            }
            other => tokio::task::spawn_blocking(move || {
                if cancel.stale() {
                    JobResult::Aborted
                } else {
                    run_ddc_job(other, &*transport, cancel.process.as_ref())
                }
            })
            .await
            .unwrap_or(JobResult::Aborted),
        };
        BrightnessCompletion { serial, result }
    }
}

async fn set_backlight(
    path: &Path,
    raw: u32,
    bus: Option<&zbus::Connection>,
    cancel: &JobCancellation,
) -> io::Result<()> {
    if let (Some(bus), Some(name)) = (bus, path.file_name().and_then(|name| name.to_str())) {
        if tokio::time::timeout(
            Duration::from_secs(2),
            logind_set_brightness(bus, name, raw),
        )
        .await
        .is_ok_and(|r| r.is_ok())
        {
            return Ok(());
        }
    }
    if cancel.stale() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    fs::write(path.join("brightness"), raw.to_string())
}

async fn logind_set_brightness(bus: &zbus::Connection, name: &str, raw: u32) -> zbus::Result<()> {
    let manager = zbus::Proxy::new(
        bus,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?;
    let mut path: Option<OwnedObjectPath> = None;
    if let Some(session) = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|session| !session.is_empty())
    {
        path = manager.call("GetSession", &(session,)).await.ok();
    }
    let path = if let Some(path) = path {
        path
    } else {
        manager
            .call("GetSessionByPID", &(std::process::id(),))
            .await
            .unwrap_or(OwnedObjectPath::try_from(
                "/org/freedesktop/login1/session/auto",
            )?)
    };
    let session = zbus::Proxy::new(
        bus,
        "org.freedesktop.login1",
        path,
        "org.freedesktop.login1.Session",
    )
    .await?;
    session
        .call("SetBrightness", &("backlight", name, raw))
        .await
}

fn command(args: &[String], seconds: u64, cancel: Option<&Cancellation>) -> io::Result<String> {
    let options = RunOptions {
        timeout: Some(Duration::from_secs(seconds)),
        max_output_bytes: 262_144,
        cancel,
        ..Default::default()
    };
    let result = process::run(args, &options)?;
    if result.timed_out {
        return Err(io::ErrorKind::TimedOut.into());
    }
    if !result.success() || result.out_truncated {
        return Err(io::Error::other("ddcutil command failed"));
    }
    Ok(String::from_utf8_lossy(&result.out).into_owned())
}

fn ddc_command(
    bus: u32,
    args: &[&str],
    seconds: u64,
    cancel: Option<&Cancellation>,
) -> io::Result<String> {
    let bus = bus.to_string();
    let full: Vec<_> = [
        "ddcutil",
        "--noconfig",
        "--enable-dynamic-sleep",
        "--sleep-multiplier",
        "0.1",
        "--bus",
        &bus,
    ]
    .into_iter()
    .chain(args.iter().copied())
    .map(str::to_owned)
    .collect();
    command(&full, seconds, cancel)
}

fn trailing_number(text: &str) -> Option<u32> {
    let digits = text
        .trim_end_matches(|ch: char| !ch.is_ascii_digit())
        .rsplit(|ch: char| !ch.is_ascii_digit())
        .next()?;
    digits.parse().ok()
}

fn parse_getvcp(text: &str) -> Option<Level> {
    text.lines().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        let (_, rest) = lower.split_once("current value")?;
        let (current, max) = rest.split_once("max value")?;
        Level::new(trailing_number(current)?, trailing_number(max)?)
    })
}

fn query_transport(
    transport: &dyn DdcTransport,
    bus: u32,
    cancel: Option<&Cancellation>,
) -> io::Result<Level> {
    let level = transport.get_vcp(bus, DDC_VCP_BRIGHTNESS, cancel)?;
    Level::new(level.current, level.max)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid DDC brightness"))
}

fn parse_detect_raw(text: &str) -> Vec<DdcDetectedDisplay> {
    let mut result = Vec::new();
    let mut active = false;
    let mut bus = None;
    let mut connector = None;
    let mut mmid = None;
    let mut flush = |bus: Option<u32>, connector: Option<String>, mmid: Option<String>| {
        if let (Some(bus), Some(connector)) = (bus, connector) {
            result.push(DdcDetectedDisplay {
                connector,
                bus,
                mmid,
            });
        }
    };
    for line in text.lines().map(str::trim) {
        if line.starts_with("Display ")
            || line.starts_with("Invalid display")
            || line.starts_with("DDC_disabled")
        {
            flush(bus.take(), connector.take(), mmid.take());
            active = line.starts_with("Display ") && !line.starts_with("Display not found");
        } else if let Some(value) = line.strip_prefix("I2C bus:").filter(|_| active) {
            bus = trailing_number(value);
        } else if let Some(value) = line
            .strip_prefix("DRM connector:")
            .or_else(|| line.strip_prefix("DRM_connector:"))
            .filter(|_| active)
        {
            let name = value.trim();
            connector = Some(
                if name.starts_with("card") {
                    name.split_once('-').map_or(name, |(_, name)| name)
                } else {
                    name
                }
                .to_owned(),
            );
        } else if let Some(value) = line.strip_prefix("Monitor:").filter(|_| active) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                mmid = Some(trimmed.to_owned());
            }
        }
    }
    flush(bus, connector, mmid);
    result
}

fn resolve_detected(displays: &[DdcDetectedDisplay], detect: &Detect) -> BTreeMap<String, u32> {
    let mut result = BTreeMap::new();
    for entry in displays {
        if let Some(mmid) = entry.mmid.as_deref() {
            if detect
                .ignored
                .iter()
                .any(|ignored| ignored.eq_ignore_ascii_case(mmid))
            {
                continue;
            }
        }
        let id = if let Some(id) = detect.pinned.get(&entry.bus) {
            id.as_str()
        } else if detect.pinned.values().any(|id| id == &entry.connector) {
            continue;
        } else {
            entry.connector.as_str()
        };
        if detect.eligible.contains(id) {
            result.entry(id.to_owned()).or_insert(entry.bus);
        }
    }
    result
}

#[cfg(test)]
fn parse_detect(text: &str, detect: &Detect) -> BTreeMap<String, u32> {
    resolve_detected(&parse_detect_raw(text), detect)
}

fn run_ddc_job(job: Job, transport: &dyn DdcTransport, cancel: Option<&Cancellation>) -> JobResult {
    match job {
        Job::Detect(detect) => {
            JobResult::Detect(transport.detect(&detect.ignored, cancel).map(|displays| {
                resolve_detected(&displays, &detect)
                    .into_iter()
                    .map(|(connector, bus)| {
                        let level = if detect.known.contains(&(connector.clone(), bus)) {
                            None
                        } else {
                            query_transport(transport, bus, cancel).ok()
                        };
                        Detected {
                            connector,
                            bus,
                            level,
                        }
                    })
                    .collect()
            }))
        }
        Job::Refresh { id, bus, epoch } => JobResult::Refresh {
            id,
            bus,
            epoch,
            level: query_transport(transport, bus, cancel),
        },
        Job::Write {
            id,
            backend: Backend::Ddc(bus),
            write,
        } => {
            let result = match u16::try_from(write.raw) {
                Ok(raw) => transport.set_vcp(bus, DDC_VCP_BRIGHTNESS, raw, cancel),
                Err(_) => Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "DDC brightness exceeds u16",
                )),
            };
            JobResult::Write {
                id,
                backend: Backend::Ddc(bus),
                write,
                result,
            }
        }
        Job::Write { .. } => JobResult::Aborted,
    }
}

fn read_number(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}
fn read_level(path: &Path) -> Option<Level> {
    Level::new(
        read_number(&path.join("brightness"))?,
        read_number(&path.join("max_brightness"))?,
    )
}
fn entries(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
}

struct Watch {
    fd: OwnedFd,
    directory: Option<i32>,
}
impl Watch {
    fn new(paths: &BrightnessPaths, controls: &BTreeMap<String, Control>) -> io::Result<Self> {
        let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let add = |path: &Path, mask| {
            let path = CString::new(path.as_os_str().as_bytes()).ok()?;
            let wd = unsafe { libc::inotify_add_watch(raw, path.as_ptr(), mask) };
            (wd >= 0).then_some(wd)
        };
        let directory = add(
            &paths.backlight,
            libc::IN_CREATE
                | libc::IN_DELETE
                | libc::IN_MOVED_FROM
                | libc::IN_MOVED_TO
                | libc::IN_DELETE_SELF,
        );
        for control in controls.values() {
            if let Backend::Backlight(path) = &control.backend {
                add(
                    &path.join("brightness"),
                    libc::IN_MODIFY | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF,
                );
                add(&path.join("max_brightness"), libc::IN_MODIFY);
            }
        }
        Ok(Self { fd, directory })
    }

    fn drain(&self) -> io::Result<(bool, bool)> {
        let mut buf = [0u8; 8192];
        let mut changed = false;
        let mut rescan = false;
        for _ in 0..8 {
            let count =
                unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if count < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::WouldBlock {
                    break;
                }
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if count == 0 {
                break;
            }
            let mut bytes = &buf[..count as usize];
            let size = std::mem::size_of::<libc::inotify_event>();
            while bytes.len() >= size {
                let event = unsafe {
                    bytes
                        .as_ptr()
                        .cast::<libc::inotify_event>()
                        .read_unaligned()
                };
                changed = true;
                rescan |= self.directory == Some(event.wd)
                    || event.mask
                        & (libc::IN_Q_OVERFLOW
                            | libc::IN_DELETE_SELF
                            | libc::IN_MOVE_SELF
                            | libc::IN_IGNORED)
                        != 0;
                let Some(remaining) = bytes.get(size + event.len as usize..) else {
                    break;
                };
                bytes = remaining;
            }
        }
        Ok((changed, rescan))
    }
}

struct Fade {
    level: f32,
    anchor: f32,
}

#[derive(Default)]
struct Schedule {
    next: Option<SystemTime>,
    phase: Option<bool>,
    starts: HashMap<String, Fade>,
    baseline: HashMap<String, f32>,
    applied: HashMap<String, f32>,
}

pub struct BrightnessService {
    paths: BrightnessPaths,
    config: BrightnessConfig,
    location: LocationConfig,
    coordinates: GeoCoordinates,
    timing: BrightnessScheduleTiming,
    retry_delays: [Duration; 3],
    retry: usize,
    outputs: Vec<BrightnessOutput>,
    displays: Vec<BrightnessDisplay>,
    controls: BTreeMap<String, Control>,
    watch: Option<Watch>,
    serial: u64,
    inflight: Option<Inflight>,
    detect_due: Option<Instant>,
    writes: BTreeMap<String, Write>,
    refreshes: BTreeSet<String>,
    schedule: Schedule,
    last_scheduled: bool,
    callback: Option<Box<dyn FnMut() + Send>>,
    transport: Arc<dyn DdcTransport>,
}

impl Drop for BrightnessService {
    fn drop(&mut self) {
        self.cancel_job();
    }
}

impl BrightnessService {
    pub fn new(config: BrightnessConfig, location: LocationConfig) -> Self {
        Self::with_paths(config, location, BrightnessPaths::default())
    }
    pub fn with_paths(
        config: BrightnessConfig,
        location: LocationConfig,
        paths: BrightnessPaths,
    ) -> Self {
        let transport = Arc::new(SystemDdcTransport::new(&paths.drm));
        Self::with_transport(config, location, paths, transport)
    }
    pub fn with_transport(
        config: BrightnessConfig,
        location: LocationConfig,
        paths: BrightnessPaths,
        transport: Arc<dyn DdcTransport>,
    ) -> Self {
        Self {
            paths,
            config,
            location,
            coordinates: GeoCoordinates::default(),
            timing: BrightnessScheduleTiming::default(),
            retry_delays: [1, 2, 4].map(Duration::from_secs),
            retry: 0,
            outputs: Vec::new(),
            displays: Vec::new(),
            controls: BTreeMap::new(),
            watch: None,
            serial: 0,
            inflight: None,
            detect_due: None,
            writes: BTreeMap::new(),
            refreshes: BTreeSet::new(),
            schedule: Schedule::default(),
            last_scheduled: false,
            callback: None,
            transport,
        }
    }
    pub fn set_timing(&mut self, timing: BrightnessScheduleTiming, retry_delays: [Duration; 3]) {
        self.timing = timing;
        self.retry_delays = retry_delays;
    }
    pub fn displays(&self) -> &[BrightnessDisplay] {
        &self.displays
    }
    pub fn find_display(&self, id: &str) -> Option<&BrightnessDisplay> {
        self.displays.iter().find(|display| display.id == id)
    }
    pub fn available(&self) -> bool {
        !self.controls.is_empty()
    }
    pub fn last_change_was_scheduled(&self) -> bool {
        self.last_scheduled
    }
    pub fn list_backlight_devices(&self) -> Vec<String> {
        let mut devices: Vec<_> = entries(&self.paths.backlight)
            .filter_map(|path| path.file_name()?.to_str().map(str::to_owned))
            .collect();
        devices.sort();
        devices
    }
    pub fn set_change_callback(&mut self, cb: impl FnMut() + Send + 'static) {
        self.callback = Some(Box::new(cb));
    }
    fn notify(&mut self, scheduled: bool) {
        self.last_scheduled = scheduled;
        if let Some(cb) = &mut self.callback {
            cb();
        }
    }
    pub fn watch_fd(&self) -> Option<BorrowedFd<'_>> {
        self.watch.as_ref().map(|watch| watch.fd.as_fd())
    }

    pub fn reload(
        &mut self,
        config: BrightnessConfig,
        location: LocationConfig,
        now: Instant,
        wall: SystemTime,
    ) {
        let controls_changed = self.config.enable_ddcutil != config.enable_ddcutil
            || self.config.monitor_overrides != config.monitor_overrides
            || self.config.ddcutil_ignore_mmids != config.ddcutil_ignore_mmids;
        self.config = config;
        self.location = location;
        self.schedule = Schedule::default();
        if controls_changed {
            self.rebuild(now, false);
        }
        self.tick_schedule(now, wall);
    }
    pub fn set_resolved_coordinates(
        &mut self,
        coordinates: GeoCoordinates,
        now: Instant,
        wall: SystemTime,
    ) {
        if self.coordinates != coordinates {
            self.coordinates = coordinates;
            self.tick_schedule(now, wall);
        }
    }
    pub fn on_outputs_changed(
        &mut self,
        outputs: Vec<BrightnessOutput>,
        now: Instant,
        wall: SystemTime,
    ) {
        self.outputs = outputs;
        self.rebuild(now, true);
        self.tick_schedule(now, wall);
    }

    fn cancel_job(&self) {
        if let Some(job) = &self.inflight {
            job.cancel.cancel();
        }
    }

    fn matching<'a>(
        &'a self,
        output: &'a BrightnessOutput,
    ) -> impl Iterator<Item = &'a MonitorOverride> {
        self.config
            .monitor_overrides
            .iter()
            .filter(move |entry| output.matches(&entry.selector))
    }

    fn preference(&self, output: &BrightnessOutput) -> BackendPreference {
        self.matching(output)
            .next()
            .map_or(BackendPreference::Auto, |entry| entry.backend)
    }

    fn backlights(&self) -> BTreeMap<String, Control> {
        type Rank = (bool, u8, u8, Reverse<u32>, String);
        let mut best = BTreeMap::<String, (Rank, Control)>::new();
        let drm: Vec<_> = entries(&self.paths.drm)
            .filter_map(|path| {
                let id = path.file_name()?.to_str()?.split_once('-')?.1.to_owned();
                Some((id, fs::canonicalize(path).ok()?))
            })
            .collect();
        for path in entries(&self.paths.backlight) {
            let Some(level) = read_level(&path) else {
                continue;
            };
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let device = fs::canonicalize(path.join("device")).ok();
            let exact = self.outputs.iter().find(|output| {
                drm.iter().any(|(id, path)| {
                    id == &output.connector
                        && device
                            .as_ref()
                            .is_some_and(|device| device.starts_with(path))
                })
            });
            let explicit = |output: &BrightnessOutput| {
                self.matching(output)
                    .next()
                    .and_then(|entry| entry.backlight_device.as_ref())
                    .and_then(|path| path.file_name())
                    .map(|device| device == name)
            };
            let output = exact
                .or_else(|| {
                    self.outputs.iter().find(|output| {
                        explicit(output) == Some(true)
                            && matches!(
                                self.preference(output),
                                BackendPreference::Auto | BackendPreference::Backlight
                            )
                    })
                })
                .or_else(|| {
                    self.outputs
                        .iter()
                        .find(|output| output.connector.starts_with("eDP"))
                });
            let Some(output) = output else {
                continue;
            };
            if !matches!(
                self.preference(output),
                BackendPreference::Auto | BackendPreference::Backlight
            ) || explicit(output) == Some(false)
            {
                continue;
            }
            let ty = fs::read_to_string(path.join("type"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let rank = (
                !exact.is_some_and(|exact| exact == output),
                match ty.as_str() {
                    "raw" => 0,
                    "platform" => 1,
                    "firmware" => 2,
                    _ => 3,
                },
                if name.starts_with("nvidia") {
                    2
                } else {
                    u8::from(name.starts_with("acpi_video"))
                },
                Reverse(level.max),
                name.to_owned(),
            );
            if best
                .get(&output.connector)
                .is_none_or(|(previous, _)| rank < *previous)
            {
                best.insert(
                    output.connector.clone(),
                    (
                        rank,
                        Control {
                            backend: Backend::Backlight(path),
                            level,
                            epoch: 0,
                            failures: 0,
                            cooldown_until: None,
                        },
                    ),
                );
            }
        }
        best.into_iter()
            .map(|(id, (_, control))| (id, control))
            .collect()
    }

    fn rebuild(&mut self, now: Instant, keep_ddc: bool) {
        self.cancel_job();
        self.writes.clear();
        self.refreshes.clear();
        let backlights = self.backlights();
        let previous = std::mem::replace(&mut self.controls, backlights);
        if keep_ddc && self.config.enable_ddcutil {
            for id in self.eligible_ddc() {
                if let Some(Control {
                    backend: Backend::Ddc(bus),
                    level,
                    ..
                }) = previous.get(&id)
                {
                    self.controls.insert(
                        id,
                        Control {
                            backend: Backend::Ddc(*bus),
                            level: *level,
                            epoch: 0,
                            failures: 0,
                            cooldown_until: None,
                        },
                    );
                }
            }
        }
        self.watch = Watch::new(&self.paths, &self.controls).ok();
        self.schedule.applied.retain(|id, _| {
            self.controls
                .get(id)
                .zip(previous.get(id))
                .is_some_and(|(a, b)| a.backend == b.backend)
        });
        self.request_ddc_rescan(now);
        self.publish(false);
    }

    pub fn dispatch_watch(&mut self, now: Instant, wall: SystemTime) -> io::Result<bool> {
        let Some(watch) = &self.watch else {
            return Ok(false);
        };
        let (changed, rescan) = watch.drain()?;
        if rescan {
            self.rebuild(now, true);
            self.tick_schedule(now, wall);
        } else if changed {
            for control in self.controls.values_mut() {
                if let Backend::Backlight(path) = &control.backend {
                    control.level = read_level(path).unwrap_or(control.level);
                }
            }
            self.publish(false);
        }
        Ok(changed)
    }

    fn publish(&mut self, scheduled: bool) {
        let next: Vec<_> = self
            .outputs
            .iter()
            .filter(|out| !out.connector.is_empty())
            .map(|output| {
                let control = self.controls.get(&output.connector);
                BrightnessDisplay {
                    id: output.connector.clone(),
                    label: if output.description.is_empty() {
                        output.connector.clone()
                    } else {
                        output.description.clone()
                    },
                    brightness: control.map_or(0.0, |ctrl| ctrl.level.normalized()),
                    controllable: control.is_some(),
                    physical_size: output.physical_size,
                    logical_size: output.logical_size,
                    scale: output.scale.max(1),
                }
            })
            .collect();
        if next != self.displays {
            self.displays = next;
            self.notify(scheduled);
        }
    }

    fn eligible_ddc(&self) -> BTreeSet<String> {
        self.outputs
            .iter()
            .filter(|output| {
                !output.connector.is_empty()
                    && match self.preference(output) {
                        BackendPreference::None | BackendPreference::Backlight => false,
                        BackendPreference::Ddcutil => true,
                        BackendPreference::Auto => {
                            !self.controls.get(&output.connector).is_some_and(|control| {
                                matches!(control.backend, Backend::Backlight(_))
                            })
                        }
                    }
            })
            .map(|output| output.connector.clone())
            .collect()
    }

    fn detect(&self) -> Detect {
        let eligible = self.eligible_ddc();
        let mut pinned = BTreeMap::<u32, Option<String>>::new();
        for output in &self.outputs {
            if let Some(bus) = self
                .matching(output)
                .next()
                .and_then(|entry| entry.ddc_bus)
                .filter(|_| eligible.contains(&output.connector))
            {
                pinned
                    .entry(bus)
                    .and_modify(|v| *v = None)
                    .or_insert_with(|| Some(output.connector.clone()));
            }
        }
        let known = self
            .controls
            .iter()
            .filter_map(|(id, control)| match control.backend {
                Backend::Ddc(bus) if control.cooldown_until.is_none() => Some((id.clone(), bus)),
                _ => None,
            })
            .collect();
        Detect {
            eligible,
            pinned: pinned
                .into_iter()
                .filter_map(|(bus, id)| Some((bus, id?)))
                .collect(),
            known,
            ignored: self.config.ddcutil_ignore_mmids.clone(),
        }
    }

    pub fn request_ddc_rescan(&mut self, now: Instant) {
        self.retry = 0;
        self.detect_due =
            (self.config.enable_ddcutil && !self.eligible_ddc().is_empty()).then_some(now);
    }

    pub fn request_ddc_refresh(&mut self, now: Instant) {
        for (id, control) in &self.controls {
            if matches!(control.backend, Backend::Ddc(_))
                && !self.writes.contains_key(id)
                && control.cooldown_until.is_none_or(|at| at <= now)
            {
                self.refreshes.insert(id.clone());
            }
        }
    }

    pub fn work_deadline(&self, now: Instant) -> Option<Instant> {
        if self.inflight.is_some() {
            return None;
        }
        if !self.writes.is_empty() || !self.refreshes.is_empty() {
            Some(now)
        } else {
            self.detect_due
        }
    }

    pub fn take_job(&mut self, now: Instant) -> Option<BrightnessJob> {
        if self.inflight.is_some() {
            return None;
        }
        let job = if let Some((id, write)) = self.writes.pop_first() {
            self.refreshes.remove(&id);
            let backend = self.controls.get(&id)?.backend.clone();
            Job::Write { id, backend, write }
        } else if self.detect_due.is_some_and(|at| at <= now) {
            self.detect_due = None;
            Job::Detect(self.detect())
        } else {
            let id = self.refreshes.pop_first()?;
            let control = self.controls.get(&id)?;
            let Backend::Ddc(bus) = control.backend else {
                return None;
            };
            Job::Refresh {
                id,
                bus,
                epoch: control.epoch,
            }
        };
        self.serial = self.serial.wrapping_add(1);
        let write = match &job {
            Job::Write { id, write, .. } => Some((id.clone(), write.raw)),
            _ => None,
        };
        let cancel = Arc::new(JobCancellation {
            stale: AtomicBool::new(false),
            process: if matches!(
                job,
                Job::Write {
                    backend: Backend::Backlight(_),
                    ..
                }
            ) {
                None
            } else {
                Cancellation::new().ok()
            },
        });
        self.inflight = Some(Inflight {
            serial: self.serial,
            write,
            cancel: cancel.clone(),
        });
        Some(BrightnessJob {
            serial: self.serial,
            job,
            cancel,
            transport: Arc::clone(&self.transport),
        })
    }

    pub fn complete(
        &mut self,
        completion: BrightnessCompletion,
        now: Instant,
        wall: SystemTime,
    ) -> bool {
        let Some(job) = self
            .inflight
            .as_ref()
            .filter(|job| job.serial == completion.serial)
        else {
            return false;
        };
        let stale = job.cancel.stale();
        self.inflight = None;
        if stale {
            return false;
        }
        let mut scheduled = false;
        match completion.result {
            JobResult::Detect(result) => {
                let can_retry = !result
                    .as_ref()
                    .is_err_and(|err| err.kind() == io::ErrorKind::NotFound);
                if let Ok(displays) = result {
                    self.controls.retain(|id, ctrl| match ctrl.backend {
                        Backend::Backlight(_) => true,
                        Backend::Ddc(bus) => {
                            displays.iter().any(|d| &d.connector == id && d.bus == bus)
                        }
                    });
                    self.writes.retain(|id, _| self.controls.contains_key(id));
                    self.refreshes.retain(|id| self.controls.contains_key(id));
                    for Detected {
                        connector: id,
                        bus,
                        level,
                    } in displays
                    {
                        if let Some(level) = level.filter(|_| !self.writes.contains_key(&id)) {
                            self.schedule.applied.remove(&id);
                            self.controls.insert(
                                id,
                                Control {
                                    backend: Backend::Ddc(bus),
                                    level,
                                    epoch: 0,
                                    failures: 0,
                                    cooldown_until: None,
                                },
                            );
                        }
                    }
                }
                if let Some(delay) = self.retry_delays.get(self.retry).filter(|_| {
                    can_retry
                        && self.detect_due.is_none()
                        && self
                            .eligible_ddc()
                            .iter()
                            .any(|id| !self.controls.contains_key(id))
                }) {
                    self.retry += 1;
                    self.detect_due = now.checked_add(*delay);
                }
                self.tick_schedule(now, wall);
            }
            JobResult::Refresh {
                id,
                bus,
                epoch,
                level,
            } => {
                if let Some(control) = self.controls.get_mut(&id).filter(|control| {
                    control.backend == Backend::Ddc(bus) && control.epoch == epoch
                }) {
                    match level {
                        Ok(level) => {
                            control.level = level;
                            control.reset_failures();
                        }
                        Err(_) => {
                            self.schedule.applied.remove(&id);
                            control.fail_ddc(now);
                        }
                    }
                }
            }
            JobResult::Write {
                id,
                backend,
                write,
                result,
            } => {
                if let Some(control) = self
                    .controls
                    .get_mut(&id)
                    .filter(|control| control.backend == backend)
                {
                    if result.is_ok() {
                        control.level.current = write.raw.min(control.level.max);
                        control.reset_failures();
                        scheduled = write.scheduled;
                    } else if control.epoch == write.epoch {
                        self.schedule.applied.remove(&id);
                        if matches!(backend, Backend::Ddc(_)) {
                            control.fail_ddc(now);
                        }
                    }
                }
            }
            JobResult::Aborted => {}
        }
        self.publish(scheduled);
        true
    }

    fn clamped(&self, value: f32) -> f32 {
        let minimum = if self.config.minimum_brightness.is_finite() {
            self.config.minimum_brightness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        value.clamp(minimum, 1.0)
    }

    fn queue(&mut self, id: &str, value: f32, scheduled: bool, now: Instant) -> bool {
        if !value.is_finite() {
            return false;
        }
        let value = self.clamped(value);
        let inflight_raw = self.inflight_raw(id);
        let Some(control) = self.controls.get_mut(id) else {
            return false;
        };
        if control.cooldown_until.is_some_and(|at| at > now) {
            return false;
        }
        let raw = control.level.raw(value);
        if let Some(write) = self.writes.get_mut(id).filter(|w| w.raw == raw) {
            if !scheduled {
                write.scheduled = false;
            }
        } else if raw == inflight_raw.unwrap_or(control.level.current) {
            self.writes.remove(id);
        } else {
            control.epoch = control.epoch.wrapping_add(1);
            self.writes.insert(
                id.to_owned(),
                Write {
                    raw,
                    scheduled,
                    epoch: control.epoch,
                },
            );
        }
        true
    }

    fn inflight_raw(&self, id: &str) -> Option<u32> {
        let job = self.inflight.as_ref().filter(|job| !job.cancel.stale())?;
        job.write
            .as_ref()
            .filter(|(target, _)| target == id)
            .map(|(_, raw)| *raw)
    }

    fn manual(&mut self, id: &str, value: f32, now: Instant, wall: SystemTime) -> bool {
        if !self.queue(id, value, false, now) {
            return false;
        }
        let progress = self.fade_progress(
            day_night_schedule::evaluate(&self.location, self.coordinates, wall).until_boundary,
        );
        let value = self.clamped(value);
        if let (Some(fade), Some(anchor)) = (self.schedule.starts.get_mut(id), progress) {
            *fade = Fade {
                level: value,
                anchor,
            };
        }
        true
    }

    fn ids(&self) -> Vec<String> {
        self.controls.keys().cloned().collect()
    }
    pub fn set_brightness(&mut self, id: &str, value: f32, now: Instant, wall: SystemTime) -> bool {
        if !self.controls.contains_key(id) {
            self.request_ddc_rescan(now);
            return false;
        }
        if self.config.sync_all_monitors {
            self.set_all_brightness(value, now, wall)
        } else {
            self.manual(id, value, now, wall)
        }
    }
    pub fn set_all_brightness(&mut self, value: f32, now: Instant, wall: SystemTime) -> bool {
        let mut accepted = false;
        for id in self.ids() {
            accepted |= self.manual(&id, value, now, wall);
        }
        accepted
    }

    pub fn schedule_deadline(&self) -> Option<SystemTime> {
        self.schedule.next
    }
    fn fade_progress(&self, until: Duration) -> Option<f32> {
        (until < self.timing.half_fade)
            .then(|| 1.0 - until.as_secs_f32() / self.timing.half_fade.as_secs_f32())
    }

    fn target(&self, id: &str, day: bool) -> f32 {
        let base = if day {
            self.config.scheduled_day_brightness
        } else {
            self.config.scheduled_night_brightness
        };
        if self.config.sync_all_monitors {
            return base;
        }
        self.outputs
            .iter()
            .find(|out| out.connector == id)
            .and_then(|output| {
                self.matching(output).find_map(|entry| {
                    if day {
                        entry.scheduled_day_brightness
                    } else {
                        entry.scheduled_night_brightness
                    }
                })
            })
            .unwrap_or(base)
    }

    pub fn tick_schedule(&mut self, now: Instant, wall: SystemTime) {
        let coords = day_night_schedule::resolve_coordinates(&self.location, self.coordinates);
        if !self.config.enable_scheduled_brightness
            || self.controls.is_empty()
            || (!day_night_schedule::is_manual_mode(&self.location) && coords.latitude.is_none())
        {
            self.schedule = Schedule::default();
            return;
        }
        let eval = day_night_schedule::evaluate(&self.location, self.coordinates, wall);
        let progress = self.fade_progress(eval.until_boundary);
        let new_fade = progress.is_some() && self.schedule.phase != Some(eval.night);
        let phase_flip = self.schedule.phase.is_some() && new_fade;
        if new_fade || progress.is_none() {
            self.schedule.starts.clear();
        }
        self.schedule.phase = progress.map(|_| eval.night);
        let mut delay = if progress.is_some() {
            eval.until_boundary
        } else {
            eval.until_boundary.saturating_sub(self.timing.half_fade)
        };
        for id in self.ids() {
            let Some(control) = self.controls.get(&id) else {
                continue;
            };
            let level = control.level;
            let day = if progress.is_some() {
                eval.night
            } else {
                !eval.night
            };
            let current = self.clamped(level.normalized());
            if new_fade && !eval.night {
                self.schedule.baseline.insert(id.clone(), current);
            }
            let mut target = self.target(&id, day);
            if let Some(base) = self.schedule.baseline.get(&id).filter(|_| day) {
                target = target.max(*base);
            }
            let target = self.clamped(target);
            if !target.is_finite() {
                continue;
            }
            if let Some(progress) = progress {
                let start = self.schedule.starts.entry(id.clone()).or_insert(Fade {
                    level: current,
                    anchor: if new_fade && !phase_flip {
                        0.0
                    } else {
                        progress
                    },
                });
                let factor =
                    ((progress - start.anchor) / (1.0 - start.anchor).max(1e-6)).clamp(0.0, 1.0);
                let value = start.level + (target - start.level) * factor;
                let step = (1.0 / level.max as f32).max(0.01);
                let remaining = (value - target).abs();
                if remaining >= step * 0.5 {
                    let seconds = eval.until_boundary.as_secs_f64() * f64::from(step / remaining);
                    delay = delay.min(
                        Duration::from_secs_f64(seconds)
                            .max(self.timing.min_tick)
                            .min(self.timing.max_tick.max(self.timing.min_tick)),
                    );
                }
                if self.queue(&id, value, true, now) {
                    self.schedule.applied.insert(id, value);
                }
            } else if self.schedule.applied.get(&id) != Some(&target)
                && self.queue(&id, target, true, now)
            {
                self.schedule.applied.insert(id, target);
            }
        }
        self.schedule.next = wall.checked_add(delay.max(Duration::from_millis(1)));
    }

    pub fn handle_ipc_command(
        &mut self,
        command: &str,
        args: &str,
        current_output: Option<&str>,
        clocks: (Instant, SystemTime),
        mut batch: impl FnMut(BatchChangePhase),
    ) -> String {
        let (now, wall) = clocks;
        if command == "brightness-list-backlight-devices" {
            let devices = self.list_backlight_devices();
            return if devices.is_empty() {
                "error: no backlight devices available\n".into()
            } else {
                format!("{}\n", devices.join("\n"))
            };
        }
        let Some(parts) = shlex::split(args) else {
            return "error: invalid arguments\n".into();
        };
        let (target, value, delta) = match (command, parts.as_slice()) {
            ("brightness-set", [value]) => ("current", amount(value), 0.0),
            ("brightness-set", [target, value]) => (target.as_str(), amount(value), 0.0),
            ("brightness-up" | "brightness-down", parts) => {
                let (target, step) = match parts {
                    [] => ("current", Some(0.05)),
                    [part] => {
                        amount(part).map_or((part.as_str(), Some(0.05)), |v| ("current", Some(v)))
                    }
                    [target, step] => (target.as_str(), amount(step)),
                    _ => return "error: expected at most [target] [step]\n".into(),
                };
                (
                    target,
                    step,
                    if command == "brightness-up" {
                        1.0
                    } else {
                        -1.0
                    },
                )
            }
            _ => return "error: expected brightness-set <value> or <target> <value>\n".into(),
        };
        let Some(value) = value else {
            return "error: invalid brightness value\n".into();
        };
        let targets = if matches!(target, "all" | "*") {
            self.ids()
        } else if target == "current" {
            current_output
                .filter(|id| self.controls.contains_key(*id))
                .into_iter()
                .map(str::to_owned)
                .collect()
        } else if self.controls.contains_key(target) {
            vec![target.to_owned()]
        } else {
            self.outputs
                .iter()
                .filter(|out| out.matches(target) && self.controls.contains_key(&out.connector))
                .map(|out| out.connector.clone())
                .collect()
        };
        let Some(first) = targets.first() else {
            self.request_ddc_rescan(now);
            return format!("error: brightness control unavailable for '{target}'\n");
        };
        let actual = if self.config.sync_all_monitors {
            self.ids()
        } else {
            targets.clone()
        };
        if actual.len() > 1 {
            batch(BatchChangePhase::Begin);
        }
        let reference = |id: &str| {
            self.controls.get(id).map_or(0.0, |control| {
                self.writes
                    .get(id)
                    .map(|write| write.raw)
                    .or_else(|| self.inflight_raw(id))
                    .map_or(control.level.normalized(), |raw| {
                        raw as f32 / control.level.max as f32
                    })
            })
        };
        let sync_value = if delta == 0.0 {
            value
        } else {
            reference(first) + delta * value
        };
        let requests: Vec<_> = actual
            .iter()
            .map(|id| {
                (
                    id,
                    if self.config.sync_all_monitors || delta == 0.0 {
                        sync_value
                    } else {
                        reference(id) + delta * value
                    },
                )
            })
            .collect();
        for (id, value) in requests {
            self.manual(id, value, now, wall);
        }
        if actual.len() > 1 {
            batch(BatchChangePhase::End);
        }
        "ok\n".into()
    }
}

fn amount(value: &str) -> Option<f32> {
    let number = value.strip_suffix('%').unwrap_or(value);
    let parsed = number.parse::<f32>().ok()?;
    (0.0..=100.0).contains(&parsed).then(|| {
        if parsed > 1.0 || value.ends_with('%') || !number.contains('.') {
            parsed / 100.0
        } else {
            parsed
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn chooses_native_backlight_queues_writes_and_reads_external_changes() {
        let dir = tempfile::tempdir().expect("directory");
        let paths = BrightnessPaths {
            backlight: dir.path().join("backlight"),
            drm: dir.path().join("drm"),
        };
        let native = paths.backlight.join("intel_backlight");
        for (path, ty) in [
            (&native, "raw"),
            (&paths.backlight.join("acpi_video0"), "firmware"),
        ] {
            fs::create_dir_all(path).expect("device");
            fs::write(path.join("brightness"), "50").expect("brightness");
            fs::write(path.join("max_brightness"), "100").expect("max");
            fs::write(path.join("type"), ty).expect("type");
        }
        let now = Instant::now();
        let wall = SystemTime::UNIX_EPOCH;
        let mut service = BrightnessService::with_paths(
            BrightnessConfig {
                minimum_brightness: 0.1,
                ..Default::default()
            },
            LocationConfig::default(),
            paths,
        );
        service.on_outputs_changed(
            vec![BrightnessOutput {
                connector: "eDP-1".into(),
                ..Default::default()
            }],
            now,
            wall,
        );
        assert_eq!(
            service.handle_ipc_command("brightness-set", "1%", Some("eDP-1"), (now, wall), |_| {}),
            "ok\n"
        );
        let job = service.take_job(now).expect("queued write");
        assert!(service.complete(job.run(None).await, now, wall));
        let brightness = native.join("brightness");
        assert_eq!(read_number(&brightness), Some(10));
        fs::write(&brightness, "70").expect("external update");
        assert!(service.dispatch_watch(now, wall).expect("dispatch"));
        assert_eq!(
            service.find_display("eDP-1").expect("display").brightness,
            0.7
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn scheduled_fade_and_topology_change_cancel_stale_write() {
        let dir = tempfile::tempdir().expect("directory");
        let device = dir.path().join("panel");
        fs::create_dir(&device).expect("device");
        fs::write(device.join("brightness"), "80").expect("brightness");
        fs::write(device.join("max_brightness"), "100").expect("max");
        let config = BrightnessConfig {
            enable_scheduled_brightness: true,
            scheduled_night_brightness: 0.3,
            ..Default::default()
        };
        let paths = BrightnessPaths {
            backlight: dir.path().into(),
            drm: dir.path().join("drm"),
        };
        let location = LocationConfig {
            custom_schedule: true,
            sunrise: "06:00".into(),
            sunset: "18:00".into(),
            ..Default::default()
        };
        let mut local = libc::tm {
            tm_year: 124,
            tm_mon: 0,
            tm_mday: 15,
            tm_hour: 17,
            tm_min: 45,
            tm_isdst: -1,
            ..unsafe { std::mem::zeroed() }
        };
        let wall = SystemTime::UNIX_EPOCH
            + Duration::from_secs(
                u64::try_from(unsafe { libc::mktime(&mut local) }).expect("local time"),
            );
        let now = Instant::now();
        let mut service = BrightnessService::with_paths(config, location, paths);
        service.on_outputs_changed(
            vec![BrightnessOutput {
                connector: "eDP-1".into(),
                ..Default::default()
            }],
            now,
            wall,
        );
        assert!(service.schedule_deadline().is_some_and(|t| t > wall));
        let job = service.take_job(now).expect("midfade write");
        assert!(service.complete(job.run(None).await, now, wall));
        assert_eq!(read_number(&device.join("brightness")), Some(55));
        assert!(service.last_change_was_scheduled());
        assert!(service.set_brightness("eDP-1", 0.90, now, wall));
        let stale = service.take_job(now).expect("manual write");
        service.on_outputs_changed(Vec::new(), now, wall);
        assert!(!service.complete(stale.run(None).await, now, wall));
        assert_eq!(read_number(&device.join("brightness")), Some(55));
        assert_eq!(service.work_deadline(now), None);
    }

    #[test]
    fn discovery_stops_after_bounded_retries_and_can_be_restarted() {
        let dir = tempfile::tempdir().expect("directory");
        let paths = BrightnessPaths {
            backlight: dir.path().into(),
            drm: dir.path().join("drm"),
        };
        let config = BrightnessConfig {
            enable_ddcutil: true,
            ..Default::default()
        };
        let mut service = BrightnessService::with_paths(config, LocationConfig::default(), paths);
        let mut now = Instant::now();
        let wall = SystemTime::UNIX_EPOCH;
        service.on_outputs_changed(
            vec![BrightnessOutput {
                connector: "DP-1".into(),
                ..Default::default()
            }],
            now,
            wall,
        );
        for delay in [Some(1), Some(2), Some(4), None] {
            let job = service.take_job(now).expect("discovery job");
            assert!(service.complete(
                BrightnessCompletion {
                    serial: job.serial,
                    result: JobResult::Detect(Ok(Vec::new()))
                },
                now,
                wall
            ));
            assert_eq!(
                service.work_deadline(now),
                delay.map(|d| now + Duration::from_secs(d))
            );
            now += Duration::from_secs(delay.unwrap_or(0));
        }
        assert!(!service.set_brightness("DP-1", 0.4, now, wall));
        assert!(service.take_job(now).is_some());
    }

    #[test]
    fn parses_ddc_and_applies_bus_pins() {
        let detect = Detect {
            eligible: ["DP-1".into(), "DP-2".into()].into(),
            pinned: [(4, "DP-2".into())].into(),
            known: BTreeSet::new(),
            ignored: Vec::new(),
        };
        let output = "Display 1\n I2C bus: /dev/i2c-4\n DRM connector: card0-DP-1\nInvalid display\n I2C bus: /dev/i2c-8\n DRM connector: card1-DP-1\n";
        assert_eq!(
            parse_detect(output, &detect),
            BTreeMap::from([("DP-2".into(), 4)])
        );
        assert_eq!(
            parse_getvcp("VCP code 0x10 (Brightness): current value = 40, max value = 100"),
            Level::new(40, 100)
        );
    }

    #[test]
    fn ddcci_vcp_framing_codec_round_trips_and_rejects_bad_checksum() {
        let get_pkt = encode_vcp_get(DDC_VCP_BRIGHTNESS);
        assert_eq!(
            get_pkt,
            vec![0x51, 0x82, 0x01, 0x10, 0x6E ^ 0x51 ^ 0x82 ^ 0x01 ^ 0x10]
        );

        let set_pkt = encode_vcp_set(DDC_VCP_BRIGHTNESS, 0x004B);
        assert_eq!(
            set_pkt,
            vec![
                0x51,
                0x84,
                0x03,
                0x10,
                0x00,
                0x4B,
                0x6E ^ 0x51 ^ 0x84 ^ 0x03 ^ 0x10 ^ 0x4B
            ]
        );

        let mut reply = vec![0x6E, 0x88, 0x02, 0x00, 0x10, 0x00, 0x00, 100, 0x00, 42];
        let chk = reply.iter().fold(DDC_READ_CHECKSUM_SEED, |acc, &b| acc ^ b);
        reply.push(chk);
        let decoded = decode_vcp_reply(&reply, DDC_VCP_BRIGHTNESS).expect("valid reply");
        assert_eq!(decoded.max, 100);
        assert_eq!(decoded.current, 42);

        let mut bad = reply;
        if let Some(last) = bad.last_mut() {
            *last ^= 0x01;
        }
        assert_eq!(
            decode_vcp_reply(&bad, DDC_VCP_BRIGHTNESS)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );
    }

    struct MockDdcTransport {
        detected: Vec<DdcDetectedDisplay>,
        levels: std::sync::Mutex<HashMap<u32, DdcLevel>>,
        writes: std::sync::Mutex<Vec<(u32, u16)>>,
        fail_writes: std::sync::Mutex<bool>,
    }

    impl DdcTransport for MockDdcTransport {
        fn detect(
            &self,
            ignored_mmids: &[String],
            _cancel: Option<&Cancellation>,
        ) -> io::Result<Vec<DdcDetectedDisplay>> {
            Ok(self
                .detected
                .iter()
                .filter(|d| {
                    d.mmid
                        .as_deref()
                        .is_none_or(|m| !ignored_mmids.iter().any(|i| i.eq_ignore_ascii_case(m)))
                })
                .cloned()
                .collect())
        }

        fn get_vcp(
            &self,
            bus: u32,
            _vcp: u8,
            _cancel: Option<&Cancellation>,
        ) -> io::Result<DdcLevel> {
            self.levels
                .lock()
                .map_err(|_| io::Error::other("lock"))?
                .get(&bus)
                .copied()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing bus"))
        }

        fn set_vcp(
            &self,
            bus: u32,
            _vcp: u8,
            value: u16,
            _cancel: Option<&Cancellation>,
        ) -> io::Result<()> {
            if *self
                .fail_writes
                .lock()
                .map_err(|_| io::Error::other("lock"))?
            {
                return Err(io::Error::other("simulated i2c nack"));
            }
            self.writes
                .lock()
                .map_err(|_| io::Error::other("lock"))?
                .push((bus, value));
            if let Ok(mut levels) = self.levels.lock() {
                if let Some(level) = levels.get_mut(&bus) {
                    level.current = u32::from(value);
                }
            }
            Ok(())
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn mock_ddc_transport_covers_edid_matching_pinning_ignore_min_floor_and_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = BrightnessPaths {
            backlight: dir.path().join("backlight"),
            drm: dir.path().join("drm"),
        };
        let transport = Arc::new(MockDdcTransport {
            detected: vec![
                DdcDetectedDisplay {
                    connector: "HDMI-A-1".into(),
                    bus: 7,
                    mmid: Some("DEL:U2723QE".into()),
                },
                DdcDetectedDisplay {
                    connector: "DP-1".into(),
                    bus: 9,
                    mmid: Some("BAD:IGNORED".into()),
                },
            ],
            levels: std::sync::Mutex::new(HashMap::from([
                (
                    7,
                    DdcLevel {
                        current: 50,
                        max: 100,
                    },
                ),
                (
                    9,
                    DdcLevel {
                        current: 80,
                        max: 100,
                    },
                ),
            ])),
            writes: std::sync::Mutex::new(Vec::new()),
            fail_writes: std::sync::Mutex::new(false),
        });
        let config = BrightnessConfig {
            enable_ddcutil: true,
            minimum_brightness: 0.25,
            ddcutil_ignore_mmids: vec!["BAD:IGNORED".into()],
            monitor_overrides: vec![MonitorOverride {
                selector: "U2723QE".into(),
                backend: BackendPreference::Ddcutil,
                ddc_bus: Some(7),
                ..Default::default()
            }],
            ..Default::default()
        };
        let output = BrightnessOutput {
            connector: "DP-2".into(),
            description: "Dell Inc. U2723QE SER999".into(),
            make: "Dell Inc.".into(),
            model: "U2723QE".into(),
            serial: "SER999".into(),
            physical_size: (600, 340),
            logical_size: (3840, 2160),
            scale: 2,
        };
        assert!(output.matches("Dell Inc."));
        assert!(output.matches("U2723QE"));
        assert!(output.matches("SER999"));
        assert!(!output.matches("U272"));

        let mut now = Instant::now();
        let wall = SystemTime::UNIX_EPOCH;
        let mut service = BrightnessService::with_transport(
            config,
            LocationConfig::default(),
            paths,
            transport.clone(),
        );
        service.on_outputs_changed(
            vec![
                output,
                BrightnessOutput {
                    connector: "DP-1".into(),
                    ..Default::default()
                },
            ],
            now,
            wall,
        );
        let detect_job = service.take_job(now).expect("detect job");
        assert!(service.complete(detect_job.run(None).await, now, wall));
        assert!(service.find_display("DP-2").is_some_and(|d| d.controllable));
        assert!(service
            .find_display("DP-1")
            .is_some_and(|d| !d.controllable));

        assert!(service.set_brightness("DP-2", 0.05, now, wall));
        let write_job = service.take_job(now).expect("min floor write");
        assert!(service.complete(write_job.run(None).await, now, wall));
        assert_eq!(
            transport.writes.lock().expect("writes").as_slice(),
            &[(7, 25)]
        );

        *transport.fail_writes.lock().expect("fail") = true;
        for target in [0.4, 0.5, 0.6] {
            assert!(service.set_brightness("DP-2", target, now, wall));
            let job = service.take_job(now).expect("failing write");
            assert!(service.complete(job.run(None).await, now, wall));
        }
        assert!(!service.set_brightness("DP-2", 0.7, now, wall));

        now += Duration::from_secs(31);
        *transport.fail_writes.lock().expect("recover") = false;
        assert!(service.set_brightness("DP-2", 0.7, now, wall));
        let recovery_job = service.take_job(now).expect("recovery write");
        assert!(service.complete(recovery_job.run(None).await, now, wall));
        assert_eq!(
            transport.writes.lock().expect("writes").last().copied(),
            Some((7, 70))
        );
    }

    #[test]
    fn ddcci_framing_rejects_malformed_packets_and_oversized_payload() {
        assert_eq!(
            encode_ddc_packet(&[0u8; 33]).err().map(|e| e.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
        let valid_reply = || {
            let mut reply = vec![0x6E, 0x88, 0x02, 0x00, 0x10, 0x00, 0x00, 100, 0x00, 50];
            let chk = reply.iter().fold(DDC_READ_CHECKSUM_SEED, |acc, &b| acc ^ b);
            reply.push(chk);
            reply
        };
        assert!(decode_vcp_reply(&valid_reply()[..10], DDC_VCP_BRIGHTNESS).is_err());

        for mutate in [
            |p: &mut Vec<u8>| p[0] = 0x51,
            |p: &mut Vec<u8>| p[1] = 0x08,
            |p: &mut Vec<u8>| p[3] = 0x01,
            |p: &mut Vec<u8>| p[4] = 0x12,
            |p: &mut Vec<u8>| p[7] = 0x00,
        ] {
            let mut pkt = valid_reply();
            mutate(&mut pkt);
            let chk = pkt[..10]
                .iter()
                .fold(DDC_READ_CHECKSUM_SEED, |acc, &b| acc ^ b);
            pkt[10] = chk;
            assert_eq!(
                decode_vcp_reply(&pkt, DDC_VCP_BRIGHTNESS)
                    .err()
                    .map(|e| e.kind()),
                Some(io::ErrorKind::InvalidData)
            );
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn ipc_brightness_down_clamps_to_minimum_and_backlight_list_is_sorted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = BrightnessPaths {
            backlight: dir.path().join("backlight"),
            drm: dir.path().join("drm"),
        };
        for name in ["zeta_bl", "alpha_bl", "mid_bl"] {
            let dev = paths.backlight.join(name);
            fs::create_dir_all(&dev).expect("device");
            fs::write(dev.join("brightness"), "30").expect("brightness");
            fs::write(dev.join("max_brightness"), "100").expect("max");
            fs::write(dev.join("type"), "raw").expect("type");
        }
        let now = Instant::now();
        let wall = SystemTime::UNIX_EPOCH;
        let mut service = BrightnessService::with_paths(
            BrightnessConfig {
                minimum_brightness: 0.25,
                ..Default::default()
            },
            LocationConfig::default(),
            paths,
        );
        service.on_outputs_changed(
            vec![BrightnessOutput {
                connector: "eDP-1".into(),
                ..Default::default()
            }],
            now,
            wall,
        );
        assert_eq!(
            service.list_backlight_devices(),
            vec!["alpha_bl", "mid_bl", "zeta_bl"]
        );
        assert_eq!(
            service.handle_ipc_command(
                "brightness-list-backlight-devices",
                "",
                None,
                (now, wall),
                |_| {}
            ),
            "alpha_bl\nmid_bl\nzeta_bl\n"
        );
        assert_eq!(
            service.handle_ipc_command("brightness-down", "20", Some("eDP-1"), (now, wall), |_| {}),
            "ok\n"
        );
        let job = service.take_job(now).expect("clamped write");
        assert!(service.complete(job.run(None).await, now, wall));
        assert_eq!(
            read_number(&dir.path().join("backlight/alpha_bl/brightness")),
            Some(25)
        );
        assert_eq!(
            service.handle_ipc_command("brightness-set", "0", Some("eDP-1"), (now, wall), |_| {}),
            "ok\n"
        );
        assert!(service.take_job(now).is_none());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn ddc_refresh_failures_quarantine_and_recover_after_cooldown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = BrightnessPaths {
            backlight: dir.path().join("backlight"),
            drm: dir.path().join("drm"),
        };
        let transport = Arc::new(MockDdcTransport {
            detected: vec![DdcDetectedDisplay {
                connector: "DP-1".into(),
                bus: 3,
                mmid: None,
            }],
            levels: std::sync::Mutex::new(HashMap::from([(
                3,
                DdcLevel {
                    current: 60,
                    max: 100,
                },
            )])),
            writes: std::sync::Mutex::new(Vec::new()),
            fail_writes: std::sync::Mutex::new(false),
        });
        let mut now = Instant::now();
        let wall = SystemTime::UNIX_EPOCH;
        let mut service = BrightnessService::with_transport(
            BrightnessConfig {
                enable_ddcutil: true,
                ..Default::default()
            },
            LocationConfig::default(),
            paths,
            transport.clone(),
        );
        service.on_outputs_changed(
            vec![BrightnessOutput {
                connector: "DP-1".into(),
                ..Default::default()
            }],
            now,
            wall,
        );
        let detect = service.take_job(now).expect("detect");
        assert!(service.complete(detect.run(None).await, now, wall));

        if let Ok(mut levels) = transport.levels.lock() {
            levels.remove(&3);
        }
        for _ in 0..3 {
            service.request_ddc_refresh(now);
            let job = service.take_job(now).expect("refresh");
            assert!(service.complete(job.run(None).await, now, wall));
        }
        service.request_ddc_refresh(now);
        assert!(service.take_job(now).is_none());

        now += Duration::from_secs(31);
        if let Ok(mut levels) = transport.levels.lock() {
            levels.insert(
                3,
                DdcLevel {
                    current: 85,
                    max: 100,
                },
            );
        }
        service.request_ddc_refresh(now);
        let recovery = service.take_job(now).expect("recovery refresh");
        assert!(service.complete(recovery.run(None).await, now, wall));
        assert_eq!(
            service.find_display("DP-1").map(|d| d.brightness),
            Some(0.85)
        );
    }
}
