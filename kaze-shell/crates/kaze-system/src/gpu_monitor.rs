use crate::intel_gpu;
use std::collections::HashMap;
use std::ffi::{c_int, c_void, CStr};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct GpuReading {
    pub temperature: Option<f64>,
    pub usage: Option<f64>,
    pub vram: Option<(u64, u64)>,
}

impl GpuReading {
    fn add_vram(&mut self, used: u64, total: u64) {
        if total == 0 || used > total {
            return;
        }
        let (old_used, old_total) = self.vram.unwrap_or_default();
        self.vram = Some((
            old_used.saturating_add(used),
            old_total.saturating_add(total),
        ));
    }

    fn temperature(&mut self, value: f64) {
        self.temperature = Some(self.temperature.map_or(value, |old| old.max(value)));
    }
    fn usage(&mut self, value: u32) {
        let value = f64::from(value.min(100));
        self.usage = Some(self.usage.map_or(value, |old| old.max(value)));
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GpuMetrics {
    pub temp: bool,
    pub usage: bool,
    pub vram: bool,
}

struct Library(NonNull<c_void>);

impl Library {
    fn open(names: &[&CStr]) -> Option<Self> {
        names.iter().find_map(|name| {
            NonNull::new(unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) })
                .map(Self)
        })
    }

    fn symbol(&self, name: &CStr) -> Option<NonNull<c_void>> {
        NonNull::new(unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            libc::dlclose(self.0.as_ptr());
        }
    }
}

macro_rules! symbol {
    ($library:expr, $first:expr $(, $fallback:expr)? => $ty:ty) => {{
        let pointer = $library.symbol($first)$(.or_else(|| $library.symbol($fallback)))?;
        let pointer = pointer?;
        unsafe { std::mem::transmute::<*mut c_void, $ty>(pointer.as_ptr()) }
    }};
}

type Shutdown = unsafe extern "C" fn() -> c_int;
type Count = unsafe extern "C" fn(*mut u32) -> c_int;
type Handle = unsafe extern "C" fn(u32, *mut *mut c_void) -> c_int;
type NvidiaTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> c_int;
type NvidiaUsage = unsafe extern "C" fn(*mut c_void, *mut NvUsage) -> c_int;
type NvidiaMemory = unsafe extern "C" fn(*mut c_void, *mut NvMemory) -> c_int;
type AmdTemp = unsafe extern "C" fn(u32, u32, c_int, *mut i64) -> c_int;
type AmdUsage = unsafe extern "C" fn(u32, *mut u32) -> c_int;

#[repr(C)]
#[derive(Default)]
struct NvUsage {
    gpu: u32,
    memory: u32,
}
#[repr(C)]
#[derive(Default)]
struct NvMemory {
    total: u64,
    free: u64,
    used: u64,
}

struct Nvidia {
    _library: Library,
    shutdown: Shutdown,
    count: Count,
    handle: Handle,
    temperature: NvidiaTemp,
    usage: NvidiaUsage,
    memory: NvidiaMemory,
}

impl Nvidia {
    fn open() -> Option<Self> {
        let library = Library::open(&[c"libnvidia-ml.so.1"])?;
        let init = symbol!(library, c"nvmlInit_v2", c"nvmlInit" => unsafe extern "C" fn() -> c_int);
        let shutdown = symbol!(library, c"nvmlShutdown" => Shutdown);
        let count = symbol!(library, c"nvmlDeviceGetCount_v2", c"nvmlDeviceGetCount" => Count);
        let handle = symbol!(library, c"nvmlDeviceGetHandleByIndex_v2", c"nvmlDeviceGetHandleByIndex" => Handle);
        let temperature = symbol!(library, c"nvmlDeviceGetTemperature" => NvidiaTemp);
        let usage = symbol!(library, c"nvmlDeviceGetUtilizationRates" => NvidiaUsage);
        let memory = symbol!(library, c"nvmlDeviceGetMemoryInfo" => NvidiaMemory);
        if unsafe { init() } != 0 {
            return None;
        }
        Some(Self {
            _library: library,
            shutdown,
            count,
            handle,
            temperature,
            usage,
            memory,
        })
    }

    fn sample(&self, metrics: GpuMetrics) -> GpuReading {
        let mut reading = GpuReading::default();
        let mut count = 0;
        if unsafe { (self.count)(&mut count) } != 0 {
            return reading;
        }
        for index in 0..count.min(128) {
            let mut handle = std::ptr::null_mut();
            if unsafe { (self.handle)(index, &mut handle) } != 0 || handle.is_null() {
                continue;
            }
            let mut temp = 0;
            if metrics.temp
                && unsafe { (self.temperature)(handle, 0, &mut temp) } == 0
                && temp <= 150
            {
                reading.temperature(f64::from(temp));
            }
            let mut usage = NvUsage::default();
            if metrics.usage && unsafe { (self.usage)(handle, &mut usage) } == 0 {
                reading.usage(usage.gpu);
            }
            let mut memory = NvMemory::default();
            if metrics.vram && unsafe { (self.memory)(handle, &mut memory) } == 0 {
                reading.add_vram(memory.used, memory.total);
            }
        }
        reading
    }
}

impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}

struct Amd {
    _library: Library,
    shutdown: Shutdown,
    count: Count,
    temperature: AmdTemp,
    usage: AmdUsage,
}

impl Amd {
    fn open() -> Option<Self> {
        let library = Library::open(&[
            c"librocm_smi64.so",
            c"librocm_smi64.so.7",
            c"librocm_smi64.so.6",
            c"librocm_smi64.so.5",
            c"librocm_smi64.so.1.0",
            c"/opt/rocm/lib/librocm_smi64.so",
        ])?;
        let init = symbol!(library, c"rsmi_init" => unsafe extern "C" fn(u64) -> c_int);
        let shutdown = symbol!(library, c"rsmi_shut_down" => Shutdown);
        let count = symbol!(library, c"rsmi_num_monitor_devices" => Count);
        let temperature = symbol!(library, c"rsmi_dev_temp_metric_get" => AmdTemp);
        let usage = symbol!(library, c"rsmi_dev_busy_percent_get" => AmdUsage);
        if unsafe { init(0) } != 0 {
            return None;
        }
        Some(Self {
            _library: library,
            shutdown,
            count,
            temperature,
            usage,
        })
    }

    fn sample(&self, reading: &mut GpuReading, metrics: GpuMetrics) {
        let mut count = 0;
        if unsafe { (self.count)(&mut count) } != 0 {
            return;
        }
        for index in 0..count.min(128) {
            let mut temp = 0;
            if metrics.temp
                && unsafe { (self.temperature)(index, 0, 0, &mut temp) } == 0
                && (-40_000..=150_000).contains(&temp)
            {
                reading.temperature(temp as f64 / 1000.0);
            }
            let mut busy = 0;
            if metrics.usage && unsafe { (self.usage)(index, &mut busy) } == 0 {
                reading.usage(busy);
            }
        }
    }
}

impl Drop for Amd {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}

fn directories(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
}

fn text_is(path: &Path, predicate: impl FnOnce(&str) -> bool) -> bool {
    fs::read_to_string(path).is_ok_and(|text| predicate(text.trim()))
}

fn asleep(device: &Path) -> bool {
    text_is(&device.join("power/runtime_status"), |s| {
        matches!(s, "suspended" | "suspending")
    })
}

fn value<T: std::str::FromStr>(path: &Path) -> Option<T> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[derive(Default)]
pub(crate) struct GpuMonitor {
    nvidia: Option<Option<Nvidia>>,
    amd: Option<Option<Amd>>,
    intel: HashMap<PathBuf, intel_gpu::UsageSampler>,
}

impl GpuMonitor {
    pub fn release_usage(&mut self) {
        self.intel.clear();
    }

    pub fn sample(
        &mut self,
        sys: &Path,
        proc: &Path,
        metrics: GpuMetrics,
        now: Instant,
    ) -> GpuReading {
        let mut nvidia_awake = false;
        let mut nvidia_asleep = false;
        for device in directories(&sys.join("bus/pci/devices")) {
            if text_is(&device.join("vendor"), |v| v == "0x10de")
                && text_is(&device.join("class"), |c| c.starts_with("0x03"))
            {
                if asleep(&device) {
                    nvidia_asleep = true;
                } else {
                    nvidia_awake = true;
                }
            }
        }
        if nvidia_awake && !nvidia_asleep {
            self.amd = None;
            self.intel.clear();
            return self
                .nvidia
                .get_or_insert_with(Nvidia::open)
                .as_ref()
                .map_or_else(GpuReading::default, |gpu| gpu.sample(metrics));
        }
        self.nvidia = None;
        let mut reading = GpuReading::default();
        let drm = sys.join("class/drm");
        let amd: Vec<_> = directories(&drm)
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_prefix("card"))
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .map(|path| path.join("device"))
            .filter(|device| text_is(&device.join("vendor"), |v| v == "0x1002"))
            .collect();
        let use_amd =
            (metrics.temp || metrics.usage) && !amd.is_empty() && !amd.iter().any(|d| asleep(d));
        let rsmi = if use_amd {
            self.amd.get_or_insert_with(Amd::open).as_ref()
        } else {
            self.amd = None;
            None
        };
        if let Some(rsmi) = rsmi {
            rsmi.sample(&mut reading, metrics);
        }
        for device in amd.iter().filter(|d| !asleep(d)) {
            if let Some(busy) = (metrics.usage && rsmi.is_none())
                .then(|| value(&device.join("gpu_busy_percent")))
                .flatten()
            {
                reading.usage(busy);
            }
            if let Some((used, total)) = metrics
                .vram
                .then(|| {
                    value(&device.join("mem_info_vram_used"))
                        .zip(value(&device.join("mem_info_vram_total")))
                })
                .flatten()
            {
                reading.add_vram(used, total);
            }
        }
        if metrics.temp && reading.temperature.is_none() {
            for path in directories(&sys.join("class/hwmon")) {
                if asleep(&path.join("device"))
                    || !text_is(&path.join("name"), |n| {
                        matches!(
                            n,
                            "amdgpu"
                                | "radeon"
                                | "nouveau"
                                | "nvidia"
                                | "i915"
                                | "xe"
                                | "intel_gpu"
                        )
                    })
                {
                    continue;
                }
                for input in directories(&path).filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("temp") && n.ends_with("_input"))
                }) {
                    if let Some(temp) =
                        value::<i64>(&input).filter(|t| (-40_000..=150_000).contains(t))
                    {
                        reading.temperature(temp as f64 / 1000.0);
                    }
                }
            }
        }
        if metrics.vram || (metrics.usage && reading.usage.is_none()) {
            let devices = intel_gpu::find_devices(&drm);
            self.intel.retain(|key, _| {
                devices
                    .iter()
                    .any(|device| &device.device_path == key && !asleep(key))
            });
            let fallback_usage = metrics.usage && reading.usage.is_none();
            for device in devices.iter().filter(|d| !asleep(&d.device_path)) {
                if let Some(vram) = metrics.vram.then(|| intel_gpu::read_vram(device)).flatten() {
                    reading.add_vram(vram.used_bytes, vram.total_bytes);
                }
                if fallback_usage {
                    let sampler = self.intel.entry(device.device_path.clone()).or_default();
                    if let Some(usage) = sampler.sample_from_proc(device, proc, now) {
                        reading.usage = Some(
                            reading
                                .usage
                                .map_or(usage.percent, |old| old.max(usage.percent)),
                        );
                    }
                }
            }
        }
        reading
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_amd_sysfs_only_while_awake() {
        let dir = tempfile::tempdir().expect("directory");
        let device = dir.path().join("class/drm/card0/device");
        fs::create_dir_all(device.join("power")).expect("device");
        fs::write(device.join("vendor"), "0x1002\n").expect("vendor");
        fs::write(device.join("mem_info_vram_used"), "4").expect("used");
        fs::write(device.join("mem_info_vram_total"), "8").expect("total");
        let mut gpu = GpuMonitor::default();
        let metrics = GpuMetrics {
            temp: false,
            usage: false,
            vram: true,
        };
        let sample =
            |gpu: &mut GpuMonitor| gpu.sample(dir.path(), dir.path(), metrics, Instant::now());
        assert_eq!(sample(&mut gpu).vram, Some((4, 8)));
        fs::write(device.join("power/runtime_status"), "suspended\n").expect("status");
        assert_eq!(sample(&mut gpu).vram, None);
    }
}
