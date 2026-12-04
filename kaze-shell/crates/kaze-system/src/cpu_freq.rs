use std::ffi::CString;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const RESCAN_INTERVAL: usize = 60;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct CpuFreqs {
    pub cur_mhz: Option<f64>,
    pub max_mhz: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadStatus {
    Ok(u64),
    Missing,
    Failed,
}

fn is_cpu_dir_name(name: &str) -> bool {
    name.len() > 3 && name.starts_with("cpu") && name[3..].bytes().all(|byte| byte.is_ascii_digit())
}

fn open_read_only(path: &Path) -> Option<OwnedFd> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        None
    } else {
        Some(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

fn read_uint_fd(fd: Option<&OwnedFd>) -> ReadStatus {
    let Some(fd) = fd else {
        return ReadStatus::Missing;
    };
    let mut buf = [0u8; 32];
    let n = unsafe { libc::pread(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
    if n <= 0 {
        return ReadStatus::Failed;
    }
    let Ok(text) = std::str::from_utf8(&buf[..n as usize]) else {
        return ReadStatus::Failed;
    };
    let trimmed = text.trim_end();
    if trimmed.is_empty() {
        return ReadStatus::Failed;
    }
    match trimmed.parse::<u64>() {
        Ok(value) => ReadStatus::Ok(value),
        Err(_) => ReadStatus::Failed,
    }
}

struct Core {
    cur_fd: Option<OwnedFd>,
    max_fd: Option<OwnedFd>,
}

pub struct Reader {
    root: PathBuf,
    cores: Vec<Core>,
    scanned: bool,
    reads_since_scan: usize,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new(PathBuf::from("/sys/devices/system/cpu"))
    }
}

impl Reader {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            cores: Vec::new(),
            scanned: false,
            reads_since_scan: 0,
        }
    }

    fn scan(&mut self) {
        self.cores.clear();
        self.scanned = true;
        self.reads_since_scan = 0;

        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false) || path.is_dir();
            if !is_dir {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !is_cpu_dir_name(name) {
                continue;
            }
            let base = path.join("cpufreq");
            let cur_fd = open_read_only(&base.join("scaling_cur_freq"));
            let max_fd = open_read_only(&base.join("scaling_max_freq"));
            if cur_fd.is_some() || max_fd.is_some() {
                self.cores.push(Core { cur_fd, max_fd });
            }
        }
    }

    pub fn read(&mut self) -> CpuFreqs {
        if !self.scanned || self.reads_since_scan >= RESCAN_INTERVAL {
            self.scan();
        }
        self.reads_since_scan += 1;

        let mut total_mhz = 0.0;
        let mut count = 0usize;
        let mut best = 0u64;
        let mut failed = false;

        for core in &self.cores {
            match read_uint_fd(core.cur_fd.as_ref()) {
                ReadStatus::Ok(khz) => {
                    if khz != 0 {
                        total_mhz += khz as f64 / 1000.0;
                        count += 1;
                    }
                }
                ReadStatus::Failed => failed = true,
                ReadStatus::Missing => {}
            }
            match read_uint_fd(core.max_fd.as_ref()) {
                ReadStatus::Ok(khz) => best = best.max(khz),
                ReadStatus::Failed => failed = true,
                ReadStatus::Missing => {}
            }
        }

        if failed {
            self.scanned = false;
        }

        CpuFreqs {
            cur_mhz: (count > 0).then_some(total_mhz / count as f64),
            max_mhz: (best > 0).then_some(best as f64 / 1000.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_nonzero_cores_and_tracks_highest_ceiling() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (cpu, cur, max) in [
            ("cpu0", "2400000\n", "4800000\n"),
            ("cpu1", "3600000\n", "5000000\n"),
            ("cpu2", "0\n", "4600000\n"),
        ] {
            let freq = dir.path().join(cpu).join("cpufreq");
            fs::create_dir_all(&freq).expect("cpufreq dir");
            fs::write(freq.join("scaling_cur_freq"), cur).expect("cur");
            fs::write(freq.join("scaling_max_freq"), max).expect("max");
        }
        fs::create_dir_all(dir.path().join("cpuidle")).expect("non-core");

        let mut reader = Reader::new(dir.path());
        let first = reader.read();
        assert_eq!(first.cur_mhz, Some(3000.0));
        assert_eq!(first.max_mhz, Some(5000.0));

        fs::write(
            dir.path().join("cpu0/cpufreq/scaling_cur_freq"),
            "4000000\n",
        )
        .expect("update cur");
        let second = reader.read();
        assert_eq!(second.cur_mhz, Some(3800.0));
        assert_eq!(second.max_mhz, Some(5000.0));
    }

    #[test]
    fn returns_none_when_no_cpufreq_files_exist() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut reader = Reader::new(dir.path());
        assert_eq!(reader.read(), CpuFreqs::default());
    }
}
