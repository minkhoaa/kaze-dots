use std::collections::HashMap;
use std::ffi::{CStr, OsStr};
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::log::Logger;

const LOG: Logger<'static> = Logger::new("fdlimit");
pub const DEFAULT_MAX_TARGETS: usize = 8;

fn nofile_limit() -> io::Result<libc::rlimit> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(limit)
}

fn limit_value(value: libc::rlim_t) -> String {
    if value == libc::RLIM_INFINITY {
        "infinity".into()
    } else {
        value.to_string()
    }
}

fn limit_summary() -> String {
    nofile_limit().map_or_else(
        |_| "rlimit_nofile=unavailable".into(),
        |limit| {
            format!(
                "rlimit_nofile={}/{}",
                limit_value(limit.rlim_cur),
                limit_value(limit.rlim_max)
            )
        },
    )
}

pub fn raise_open_file_limit() -> io::Result<()> {
    let mut limit = nofile_limit()
        .inspect_err(|error| LOG.error(format_args!("RLIMIT_NOFILE getrlimit failed: {error}")))?;
    let previous = limit_value(limit.rlim_cur);
    let hard = limit_value(limit.rlim_max);
    if limit.rlim_cur >= limit.rlim_max {
        LOG.info(format_args!(
            "RLIMIT_NOFILE already at hard limit ({previous})"
        ));
        return Ok(());
    }
    limit.rlim_cur = limit.rlim_max;
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } < 0 {
        let error = io::Error::last_os_error();
        LOG.error(format_args!(
            "RLIMIT_NOFILE setrlimit to {hard} failed: {error} (soft limit stays {previous})"
        ));
        return Err(error);
    }
    LOG.info(format_args!(
        "RLIMIT_NOFILE soft limit raised {previous} -> {hard}"
    ));
    Ok(())
}

struct Directory(std::ptr::NonNull<libc::DIR>);

impl Directory {
    fn open_fd_dir() -> io::Result<Self> {
        std::ptr::NonNull::new(unsafe { libc::opendir(c"/proc/self/fd".as_ptr()) })
            .map(Self)
            .ok_or_else(io::Error::last_os_error)
    }

    fn each_fd(&mut self, mut visit: impl FnMut(RawFd)) {
        let own_fd = unsafe { libc::dirfd(self.0.as_ptr()) };
        loop {
            let entry = unsafe { libc::readdir(self.0.as_ptr()) };
            if entry.is_null() {
                break;
            }
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
            if name.is_empty() || !name.iter().all(u8::is_ascii_digit) {
                continue;
            }
            if let Ok(fd) = std::str::from_utf8(name)
                .expect("numeric descriptor")
                .parse::<RawFd>()
            {
                if fd != own_fd {
                    visit(fd);
                }
            }
        }
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        unsafe { libc::closedir(self.0.as_ptr()) };
    }
}

fn bucket_target(target: &str) -> String {
    for (prefix, bucket) in [
        ("socket:", "socket"),
        ("pipe:", "pipe"),
        ("memfd:", "memfd"),
        ("/memfd:", "memfd"),
    ] {
        if target.starts_with(prefix) {
            return bucket.into();
        }
    }
    if target.starts_with("anon_inode:") {
        return target.into();
    }
    if target.ends_with(" (deleted)") {
        if let Some((dir, _)) = target.rsplit_once('/') {
            return format!("{dir}/{} (deleted)", '*');
        }
    }
    if target.len() > 120 {
        format!("{}...", &target[..target.floor_char_boundary(117)])
    } else {
        target.into()
    }
}

fn read_fd_target(fd: RawFd) -> String {
    let path = format!("/proc/self/fd/{fd}\0");
    let mut buffer = vec![0u8; 512];
    while buffer.len() <= 8192 {
        let count = unsafe {
            libc::readlink(
                path.as_ptr().cast(),
                buffer.as_mut_ptr().cast(),
                buffer.len() - 1,
            )
        };
        if count < 0 {
            return format!("readlink failed: {}", io::Error::last_os_error());
        }
        if (count as usize) < buffer.len() - 1 {
            return OsStr::from_bytes(&buffer[..count as usize])
                .to_string_lossy()
                .into_owned();
        }
        buffer.resize(buffer.len() * 2, 0);
    }
    "<fd target too long>".into()
}

pub fn describe_open_file_descriptors(max_targets: usize) -> String {
    let limit = limit_summary();
    let mut dir = match Directory::open_fd_dir() {
        Ok(dir) => dir,
        Err(error) => {
            return format!("open_fds=unavailable (opendir /proc/self/fd failed: {error}), {limit}")
        }
    };
    let mut count = 0;
    let mut targets = HashMap::new();
    dir.each_fd(|fd| {
        count += 1;
        *targets
            .entry(bucket_target(&read_fd_target(fd)))
            .or_insert(0usize) += 1;
    });
    drop(dir);
    let mut out = format!("open_fds={count}, {limit}");
    if max_targets > 0 && !targets.is_empty() {
        let mut targets: Vec<_> = targets.into_iter().collect();
        targets.sort_unstable_by(|(a, n), (b, m)| m.cmp(n).then_with(|| a.cmp(b)));
        let buckets: Vec<_> = targets
            .into_iter()
            .take(max_targets)
            .map(|(name, count)| format!("{name}={count}"))
            .collect();
        out.push_str(", top_fd_targets=[");
        out.push_str(&buckets.join(", "));
        out.push(']');
    }
    out
}

pub fn close_on_exec_from(first: u32) -> io::Result<()> {
    if unsafe {
        libc::syscall(
            libc::SYS_close_range,
            first,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        )
    } == 0
    {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if !matches!(error.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL)) {
        return Err(error);
    }
    let mut result = Ok(());
    Directory::open_fd_dir()?.each_fd(|fd| {
        if fd as u32 >= first && unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EBADF) && result.is_ok() {
                result = Err(error);
            }
        }
    });
    result
}

#[expect(clippy::missing_safety_doc, reason = "source comments are prohibited")]
pub unsafe fn close_unowned_fds_from(first: u32) -> io::Result<()> {
    if unsafe { libc::syscall(libc::SYS_close_range, first, u32::MAX, 0u32) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(libc::ENOSYS) {
        return Err(error);
    }
    Directory::open_fd_dir()?.each_fd(|fd| {
        if fd as u32 >= first {
            unsafe { libc::close(fd) };
        }
    });
    Ok(())
}

pub fn fd_target(fd: RawFd) -> io::Result<std::path::PathBuf> {
    std::fs::read_link(Path::new("/proc/self/fd").join(fd.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_targets_and_reports_limits_and_counts() -> io::Result<()> {
        assert_eq!(bucket_target("/memfd:pool (deleted)"), "memfd");
        assert_eq!(
            bucket_target("/tmp/random (deleted)"),
            "/tmp/\x2a (deleted)"
        );
        assert_eq!(
            bucket_target("anon_inode:[eventfd]"),
            "anon_inode:[eventfd]"
        );
        assert_eq!(bucket_target(&"a".repeat(121)).len(), 120);
        let file = tempfile::NamedTempFile::new()?;
        let summary = describe_open_file_descriptors(100);
        assert!(summary.starts_with("open_fds="));
        assert!(summary.contains("rlimit_nofile="));
        assert!(summary.contains(&*file.path().to_string_lossy()));
        assert!(!describe_open_file_descriptors(0).contains("top_fd_targets"));
        Ok(())
    }

    #[test]
    fn close_range_closes_unowned_descriptors_in_child() -> io::Result<()> {
        const CHILD: &str = "KAZE_SHELL_TEST_CLOSE_FDS_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let fd = unsafe { libc::dup(libc::STDERR_FILENO) };
            assert!(fd >= 3);
            close_on_exec_from(fd as u32)?;
            assert_eq!(unsafe { libc::fcntl(fd, libc::F_GETFD) }, libc::FD_CLOEXEC);
            unsafe { close_unowned_fds_from(fd as u32)? };
            assert_eq!(unsafe { libc::fcntl(fd, libc::F_GETFD) }, -1);
            return Ok(());
        }
        let output = std::process::Command::new(std::env::current_exe()?)
            .env(CHILD, "1")
            .args([
                "--exact",
                "core::process_fds::tests::close_range_closes_unowned_descriptors_in_child",
            ])
            .output()?;
        assert!(output.status.success(), "{output:?}");
        Ok(())
    }
}
