use serde::{de::DeserializeOwned, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};
use tokio::io::AsyncReadExt;

const MAX_BODY: usize = 2_000_000;

pub(crate) fn cache_path(name: &str) -> Option<PathBuf> {
    let root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".cache"))
        })?;
    Some(root.join("kaze-shell").join(name))
}

pub(crate) fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BODY as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_BODY {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = serde_json::to_writer(file, value)
        .map_err(io::Error::other)
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

pub(crate) fn timeout_ms(deadline: Option<SystemTime>, now: SystemTime) -> i32 {
    deadline.map_or(-1, |deadline| {
        let nanos = deadline.duration_since(now).unwrap_or_default().as_nanos();
        i32::try_from(nanos.div_ceil(1_000_000)).unwrap_or(i32::MAX)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    pub serial: u64,
    pub url: String,
}

impl FetchRequest {
    pub async fn download(&self) -> io::Result<Vec<u8>> {
        tokio::time::timeout(Duration::from_secs(35), async {
            let mut child = tokio::process::Command::new("curl")
                .kill_on_drop(true)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .args([
                    "-q",
                    "--silent",
                    "--fail",
                    "--proto",
                    "=https",
                    "--max-time",
                    "30",
                    "--",
                    &self.url,
                ])
                .spawn()?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("missing HTTPS response stream"))?;
            let mut bytes = Vec::new();
            stdout
                .take(MAX_BODY as u64 + 1)
                .read_to_end(&mut bytes)
                .await?;
            if bytes.len() > MAX_BODY {
                let _ = child.kill().await;
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "HTTPS response too large",
                ));
            }
            if !child.wait().await?.success() {
                return Err(io::Error::other("HTTPS request failed"));
            }
            Ok(bytes)
        })
        .await?
    }
}
