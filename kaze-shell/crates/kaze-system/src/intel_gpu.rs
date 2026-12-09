use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

const INTEL_PCI_VENDOR: &str = "0x8086";
const DRM_NODE_DIR: &str = "/dev/dri/";
const DRM_COMMAND_BASE: u32 = 0x40;
const DRM_XE_DEVICE_QUERY: u32 = 0x00;
const DRM_XE_QUERY_MEM_REGIONS: u32 = 1;
const DRM_XE_MEM_REGION_CLASS_VRAM: u16 = 1;
const MAX_XE_QUERY_BYTES: usize = 1024 * 1024;
const ENGINE_CLASS_COUNT: usize = 2;

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct DrmXeDeviceQuery {
    extensions: u64,
    query: u32,
    size: u32,
    data: u64,
    reserved: [u64; 2],
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct DrmXeMemRegion {
    mem_class: u16,
    instance: u16,
    min_page_size: u32,
    total_size: u64,
    used: u64,
    cpu_visible_size: u64,
    cpu_visible_used: u64,
    reserved: [u64; 6],
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct DrmXeQueryMemRegions {
    num_mem_regions: u32,
    pad: u32,
}

const _: () = {
    assert!(size_of::<DrmXeDeviceQuery>() == 40);
    assert!(size_of::<DrmXeMemRegion>() == 88);
    assert!(size_of::<DrmXeQueryMemRegions>() == 8);
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    I915,
    Xe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub device_path: PathBuf,
    pub render_node: PathBuf,
    pub pci_slot: String,
    pub driver: Driver,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VramReading {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageReading {
    pub percent: f64,
    pub source: String,
}

struct EngineKeys {
    busy: &'static str,
    gpu_ticks: &'static str,
    capacity: &'static str,
}

const XE_ENGINE_KEYS: [EngineKeys; ENGINE_CLASS_COUNT] = [
    EngineKeys {
        busy: "drm-cycles-rcs",
        gpu_ticks: "drm-total-cycles-rcs",
        capacity: "drm-engine-capacity-rcs",
    },
    EngineKeys {
        busy: "drm-cycles-ccs",
        gpu_ticks: "drm-total-cycles-ccs",
        capacity: "drm-engine-capacity-ccs",
    },
];

const I915_ENGINE_KEYS: [EngineKeys; ENGINE_CLASS_COUNT] = [
    EngineKeys {
        busy: "drm-engine-render",
        gpu_ticks: "",
        capacity: "drm-engine-capacity-render",
    },
    EngineKeys {
        busy: "drm-engine-compute",
        gpu_ticks: "",
        capacity: "drm-engine-capacity-compute",
    },
];

fn engine_keys_for(driver: Driver) -> &'static [EngineKeys; ENGINE_CLASS_COUNT] {
    match driver {
        Driver::Xe => &XE_ENGINE_KEYS,
        Driver::I915 => &I915_ENGINE_KEYS,
    }
}

fn driver_name(driver: Driver) -> &'static str {
    match driver {
        Driver::Xe => "xe",
        Driver::I915 => "i915",
    }
}

fn is_drm_card_name(name: &str) -> bool {
    name.len() > 4
        && name.starts_with("card")
        && name[4..].bytes().all(|byte| byte.is_ascii_digit())
}

fn is_pid_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit())
}

fn parse_leading_uint(value: &str) -> Option<u64> {
    let trimmed = value.trim_start_matches([' ', '\t']);
    let digits: String = trimmed
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
}

fn find_render_node(device_path: &Path) -> PathBuf {
    let drm_dir = device_path.join("drm");
    let Ok(entries) = fs::read_dir(&drm_dir) else {
        return PathBuf::new();
    };
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            if name.starts_with("renderD") {
                return Path::new(DRM_NODE_DIR).join(name);
            }
        }
    }
    PathBuf::new()
}

#[derive(Debug, Clone, Copy)]
struct FdinfoClient {
    client_id: u64,
    busy: [u64; ENGINE_CLASS_COUNT],
    gpu_ticks: [u64; ENGINE_CLASS_COUNT],
    capacity: [u64; ENGINE_CLASS_COUNT],
}

fn parse_fdinfo(
    path: &Path,
    device: &Device,
    keys: &[EngineKeys; ENGINE_CLASS_COUNT],
) -> Option<FdinfoClient> {
    let content = fs::read_to_string(path).ok()?;
    let mut client = FdinfoClient {
        client_id: 0,
        busy: [0; ENGINE_CLASS_COUNT],
        gpu_ticks: [0; ENGINE_CLASS_COUNT],
        capacity: [1; ENGINE_CLASS_COUNT],
    };
    let mut matched_driver = false;
    let mut matched_device = false;
    let mut have_client_id = false;

    for line in content.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key == "drm-driver" {
            matched_driver = value.contains(driver_name(device.driver));
            continue;
        }
        if key == "drm-pdev" {
            matched_device = value.contains(&device.pci_slot);
            continue;
        }
        if key == "drm-client-id" {
            if let Some(parsed) = parse_leading_uint(value) {
                client.client_id = parsed;
                have_client_id = true;
            }
            continue;
        }
        let Some(parsed) = parse_leading_uint(value) else {
            continue;
        };
        for engine in 0..ENGINE_CLASS_COUNT {
            if key == keys[engine].busy {
                client.busy[engine] = parsed;
            } else if !keys[engine].gpu_ticks.is_empty() && key == keys[engine].gpu_ticks {
                client.gpu_ticks[engine] = parsed;
            } else if key == keys[engine].capacity && parsed > 0 {
                client.capacity[engine] = parsed;
            }
        }
    }

    if !matched_driver || !matched_device || !have_client_id {
        return None;
    }
    Some(client)
}

fn collect_fdinfo_clients(proc_root: &Path, device: &Device, out: &mut HashMap<u64, FdinfoClient>) {
    let keys = engine_keys_for(device.driver);
    let Ok(proc_entries) = fs::read_dir(proc_root) else {
        return;
    };
    for proc_entry in proc_entries.flatten() {
        let pid_name = proc_entry.file_name();
        let Some(pid_str) = pid_name.to_str() else {
            continue;
        };
        if !is_pid_name(pid_str) {
            continue;
        }
        let fd_dir = proc_entry.path().join("fd");
        let Ok(fd_entries) = fs::read_dir(&fd_dir) else {
            continue;
        };
        for fd_entry in fd_entries.flatten() {
            let Ok(target) = fs::read_link(fd_entry.path()) else {
                continue;
            };
            if !target.to_string_lossy().starts_with(DRM_NODE_DIR) {
                continue;
            }
            let fdinfo_path = proc_entry.path().join("fdinfo").join(fd_entry.file_name());
            if let Some(client) = parse_fdinfo(&fdinfo_path, device, keys) {
                out.insert(client.client_id, client);
            }
        }
    }
}

fn monotonic_delta(current: u64, previous: u64) -> u64 {
    current.saturating_sub(previous)
}

pub fn find_devices(drm_root: &Path) -> Vec<Device> {
    let mut devices = Vec::new();
    let Ok(entries) = fs::read_dir(drm_root) else {
        return devices;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_drm_card_name(name) {
            continue;
        }
        let device_path = path.join("device");
        let vendor = fs::read_to_string(device_path.join("vendor"))
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if vendor != INTEL_PCI_VENDOR {
            continue;
        }
        let Ok(driver_link) = fs::read_link(device_path.join("driver")) else {
            continue;
        };
        let Some(driver_base) = driver_link.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let driver = match driver_base {
            "xe" => Driver::Xe,
            "i915" => Driver::I915,
            _ => continue,
        };
        let Ok(device_link) = fs::read_link(&device_path) else {
            continue;
        };
        let Some(pci_slot) = device_link.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let render_node = find_render_node(&device_path);
        devices.push(Device {
            device_path,
            render_node,
            pci_slot: pci_slot.to_string(),
            driver,
        });
    }
    devices
}

pub fn usage_source(device: &Device) -> String {
    format!("{} fdinfo:{}", driver_name(device.driver), device.pci_slot)
}

fn drm_iowr_xe_device_query() -> libc::Ioctl {
    const IOC_READ: u64 = 2;
    const IOC_WRITE: u64 = 1;
    let nr = u64::from(DRM_COMMAND_BASE + DRM_XE_DEVICE_QUERY);
    let ty = u64::from(b'd');
    let sz = size_of::<DrmXeDeviceQuery>() as u64;
    (((IOC_READ | IOC_WRITE) << 30) | (sz << 16) | (ty << 8) | nr) as libc::Ioctl
}

pub fn read_vram(device: &Device) -> Option<VramReading> {
    if device.driver != Driver::Xe || device.render_node.as_os_str().is_empty() {
        return None;
    }
    let c_path = CString::new(device.render_node.as_os_str().as_bytes()).ok()?;
    let raw_fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if raw_fd < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let request = drm_iowr_xe_device_query();

    let mut query = DrmXeDeviceQuery {
        query: DRM_XE_QUERY_MEM_REGIONS,
        ..DrmXeDeviceQuery::default()
    };
    let rc = unsafe { libc::ioctl(fd.as_raw_fd(), request, &mut query) };
    let query_len = query.size as usize;
    if rc != 0 || query_len < size_of::<DrmXeQueryMemRegions>() || query_len > MAX_XE_QUERY_BYTES {
        return None;
    }

    let words = query_len.div_ceil(size_of::<u64>());
    let mut buffer = vec![0u64; words];
    query.data = buffer.as_mut_ptr() as usize as u64;
    let rc = unsafe { libc::ioctl(fd.as_raw_fd(), request, &mut query) };
    if rc != 0 {
        return None;
    }

    let bytes = unsafe {
        std::slice::from_raw_parts(
            buffer.as_ptr().cast::<u8>(),
            buffer.len() * size_of::<u64>(),
        )
    };
    parse_xe_mem_regions(bytes, query.size as usize, &device.pci_slot)
}

fn parse_xe_mem_regions(bytes: &[u8], reported_size: usize, pci_slot: &str) -> Option<VramReading> {
    let effective_len = reported_size.min(bytes.len());
    if effective_len < size_of::<DrmXeQueryMemRegions>() {
        return None;
    }
    let header = unsafe {
        bytes
            .as_ptr()
            .cast::<DrmXeQueryMemRegions>()
            .read_unaligned()
    };

    for i in 0..header.num_mem_regions {
        let Some(stride) = (i as usize).checked_mul(size_of::<DrmXeMemRegion>()) else {
            break;
        };
        let Some(offset) = size_of::<DrmXeQueryMemRegions>().checked_add(stride) else {
            break;
        };
        let Some(end) = offset.checked_add(size_of::<DrmXeMemRegion>()) else {
            break;
        };
        if end > effective_len {
            break;
        }
        let region = unsafe {
            bytes
                .as_ptr()
                .add(offset)
                .cast::<DrmXeMemRegion>()
                .read_unaligned()
        };
        if region.mem_class != DRM_XE_MEM_REGION_CLASS_VRAM || region.total_size == 0 {
            continue;
        }
        if region.used == 0 || region.used > region.total_size {
            return None;
        }
        return Some(VramReading {
            used_bytes: region.used,
            total_bytes: region.total_size,
            source: format!("xe drm query:{pci_slot}"),
        });
    }

    None
}

#[derive(Debug, Default)]
pub struct UsageSampler {
    clients: HashMap<u64, [u64; ENGINE_CLASS_COUNT]>,
    gpu_ticks: [u64; ENGINE_CLASS_COUNT],
    sampled_at: Option<Instant>,
}

impl UsageSampler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_baseline(&self) -> bool {
        self.sampled_at.is_some()
    }

    pub fn sample(&mut self, device: &Device) -> Option<UsageReading> {
        self.sample_from_proc(device, Path::new("/proc"), Instant::now())
    }

    pub fn sample_from_proc(
        &mut self,
        device: &Device,
        proc_root: &Path,
        now: Instant,
    ) -> Option<UsageReading> {
        let mut clients = HashMap::new();
        collect_fdinfo_clients(proc_root, device, &mut clients);

        let mut busy_delta = [0u64; ENGINE_CLASS_COUNT];
        let mut gpu_ticks = [0u64; ENGINE_CLASS_COUNT];
        let mut capacity = [1u64; ENGINE_CLASS_COUNT];
        let mut current = HashMap::with_capacity(clients.len());

        for (&client_id, client) in &clients {
            let previous = self.clients.get(&client_id);
            for engine in 0..ENGINE_CLASS_COUNT {
                capacity[engine] = capacity[engine].max(client.capacity[engine]);
                gpu_ticks[engine] = gpu_ticks[engine].max(client.gpu_ticks[engine]);
                if let Some(prev_busy) = previous {
                    busy_delta[engine] = busy_delta[engine]
                        .saturating_add(monotonic_delta(client.busy[engine], prev_busy[engine]));
                }
            }
            current.insert(client_id, client.busy);
        }

        let previous_ticks = self.gpu_ticks;
        let previous_at = self.sampled_at;

        self.clients = current;
        self.gpu_ticks = gpu_ticks;
        self.sampled_at = Some(now);

        let previous_at = previous_at?;

        let mut percent = 0.0f64;
        for engine in 0..ENGINE_CLASS_COUNT {
            let span = capacity[engine] as f64;
            let engine_percent = match device.driver {
                Driver::Xe => {
                    let ticks_delta = monotonic_delta(gpu_ticks[engine], previous_ticks[engine]);
                    if ticks_delta == 0 {
                        continue;
                    }
                    100.0 * busy_delta[engine] as f64 / (ticks_delta as f64 * span)
                }
                Driver::I915 => {
                    let elapsed_ns = now.saturating_duration_since(previous_at).as_nanos();
                    if elapsed_ns == 0 {
                        continue;
                    }
                    100.0 * busy_delta[engine] as f64 / (elapsed_ns as f64 * span)
                }
            };
            percent = percent.max(engine_percent);
        }

        Some(UsageReading {
            percent: percent.clamp(0.0, 100.0),
            source: usage_source(device),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::time::Duration;

    #[test]
    fn discovers_intel_xe_device_and_samples_fdinfo_deltas() {
        let dir = tempfile::tempdir().expect("tempdir");
        let drm = dir.path().join("drm");
        let pci_dev = dir.path().join("0000:03:00.0");
        let driver_target = dir.path().join("drivers/xe");
        fs::create_dir_all(&driver_target).expect("driver");
        fs::create_dir_all(pci_dev.join("drm/renderD128")).expect("render");
        fs::write(pci_dev.join("vendor"), "0x8086\n").expect("vendor");
        symlink(&driver_target, pci_dev.join("driver")).expect("driver link");
        fs::create_dir_all(drm.join("card1")).expect("card1");
        symlink(&pci_dev, drm.join("card1/device")).expect("dev link");

        let devices = find_devices(&drm);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].driver, Driver::Xe);
        assert_eq!(devices[0].pci_slot, "0000:03:00.0");
        assert_eq!(devices[0].render_node, PathBuf::from("/dev/dri/renderD128"));

        let proc = dir.path().join("proc");
        fs::create_dir_all(proc.join("123/fd")).expect("fd");
        fs::create_dir_all(proc.join("123/fdinfo")).expect("fdinfo");
        symlink("/dev/dri/renderD128", proc.join("123/fd/7")).expect("fd link");
        fs::write(
            proc.join("123/fdinfo/7"),
            "drm-driver:\txe\ndrm-pdev:\t0000:03:00.0\ndrm-client-id:\t42\ndrm-cycles-rcs:\t1000\ndrm-total-cycles-rcs:\t10000\n",
        )
        .expect("fdinfo1");

        let t0 = Instant::now();
        let mut sampler = UsageSampler::new();
        assert!(sampler.sample_from_proc(&devices[0], &proc, t0).is_none());
        assert!(sampler.has_baseline());

        fs::write(
            proc.join("123/fdinfo/7"),
            "drm-driver:\txe\ndrm-pdev:\t0000:03:00.0\ndrm-client-id:\t42\ndrm-cycles-rcs:\t1500\ndrm-total-cycles-rcs:\t11000\n",
        )
        .expect("fdinfo2");
        let reading = sampler
            .sample_from_proc(&devices[0], &proc, t0 + Duration::from_secs(1))
            .expect("usage");
        assert!((reading.percent - 50.0).abs() < 1e-6);
        assert_eq!(reading.source, "xe fdinfo:0000:03:00.0");
    }

    #[test]
    fn parse_xe_mem_regions_handles_valid_truncated_and_inflated_buffers() {
        assert!(parse_xe_mem_regions(&[0u8; 4], 4, "0000:03:00.0").is_none());

        let header = DrmXeQueryMemRegions {
            num_mem_regions: 2,
            pad: 0,
        };
        let sys_region = DrmXeMemRegion {
            mem_class: 0,
            total_size: 8192,
            used: 1024,
            ..DrmXeMemRegion::default()
        };
        let vram_region = DrmXeMemRegion {
            mem_class: DRM_XE_MEM_REGION_CLASS_VRAM,
            total_size: 4096,
            used: 1024,
            ..DrmXeMemRegion::default()
        };
        let mut buf = Vec::new();
        buf.extend_from_slice(unsafe {
            std::slice::from_raw_parts(
                (&header as *const DrmXeQueryMemRegions).cast::<u8>(),
                size_of::<DrmXeQueryMemRegions>(),
            )
        });
        buf.extend_from_slice(unsafe {
            std::slice::from_raw_parts(
                (&sys_region as *const DrmXeMemRegion).cast::<u8>(),
                size_of::<DrmXeMemRegion>(),
            )
        });
        buf.extend_from_slice(unsafe {
            std::slice::from_raw_parts(
                (&vram_region as *const DrmXeMemRegion).cast::<u8>(),
                size_of::<DrmXeMemRegion>(),
            )
        });

        let reading =
            parse_xe_mem_regions(&buf, buf.len(), "0000:03:00.0").expect("valid vram reading");
        assert_eq!(reading.used_bytes, 1024);
        assert_eq!(reading.total_bytes, 4096);
        assert_eq!(reading.source, "xe drm query:0000:03:00.0");

        let overflow_header = DrmXeQueryMemRegions {
            num_mem_regions: u32::MAX,
            pad: 0,
        };
        let mut short_buf = Vec::new();
        short_buf.extend_from_slice(unsafe {
            std::slice::from_raw_parts(
                (&overflow_header as *const DrmXeQueryMemRegions).cast::<u8>(),
                size_of::<DrmXeQueryMemRegions>(),
            )
        });
        assert!(parse_xe_mem_regions(&short_buf, 1024 * 1024, "0000:03:00.0").is_none());
    }
}
