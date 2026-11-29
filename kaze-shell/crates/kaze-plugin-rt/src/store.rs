use kaze_core::plugin::{valid_id, Permission, PluginManifest};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const MANIFEST: &str = "plugin.toml";
const ENABLED: &str = "enabled.toml";
const MAX_INSTALLED: usize = 32;
const MAX_CODE: u64 = 64 * 1024;
const MAX_MANIFEST: u64 = 16 * 1024;
static TEMP_ID: AtomicU64 = AtomicU64::new(0);

type Grants = BTreeMap<String, BTreeSet<Permission>>;
type InstalledSources = Vec<(String, Result<Source, String>)>;

#[derive(Clone)]
pub struct PluginStore {
    root: PathBuf,
}

pub struct Source {
    pub manifest: PluginManifest,
    pub code: String,
    pub fingerprint: [u8; 32],
}

impl Source {
    pub fn revision(&self) -> String {
        use std::fmt::Write;
        let mut revision = String::with_capacity(64);
        for byte in self.fingerprint {
            let _ = write!(revision, "{byte:02x}");
        }
        revision
    }
}

impl PluginStore {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self::at(kaze_core::xdg_state_home()?.join("kaze/plugins")))
    }

    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn prepare(&self) -> Result<(), String> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)
            .map_err(|err| err.to_string())?;
        if !self.root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err("plugin root must not be a symlink".into());
        }
        Ok(())
    }

    fn directory(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err(format!("invalid plugin id {id:?}"));
        }
        self.prepare()?;
        let dir = self.root.join(id);
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(format!("plugin {id:?} is not installed"));
        }
        Ok(dir)
    }

    pub fn list(&self) -> Result<InstalledSources, String> {
        self.prepare()?;
        let mut ids: Vec<_> = fs::read_dir(&self.root)
            .map_err(|err| err.to_string())?
            .flatten()
            .filter_map(|entry| {
                if !entry.file_type().ok()?.is_dir() {
                    return None;
                }
                let id = entry.file_name().into_string().ok()?;
                valid_id(&id).then_some(id)
            })
            .collect();
        ids.sort_unstable();
        if ids.len() > MAX_INSTALLED {
            return Err(format!("at most {MAX_INSTALLED} plugins can be installed"));
        }
        Ok(ids
            .into_iter()
            .map(|id| {
                let source = self
                    .directory(&id)
                    .and_then(|dir| read_source(&dir).map(|(_, source)| source))
                    .and_then(|source| {
                        if source.manifest.id == id {
                            Ok(source)
                        } else {
                            Err("manifest ID does not match its directory".into())
                        }
                    });
                (id, source)
            })
            .collect())
    }

    pub fn grants(&self) -> Result<Grants, String> {
        self.prepare()?;
        match read_regular(&self.root.join(ENABLED), MAX_MANIFEST) {
            Ok(raw) => toml::from_str(&raw).map_err(|err| err.to_string()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Grants::new()),
            Err(err) => Err(err.to_string()),
        }
    }

    pub fn set_enabled(
        &self,
        id: &str,
        enable: bool,
        permissions: Option<BTreeSet<Permission>>,
    ) -> Result<(), String> {
        let _lock = self.lock()?;
        let dir = self.directory(id)?;
        let mut grants = self.grants()?;
        if enable {
            let manifest = read_source(&dir)?.1.manifest;
            if manifest.id != id {
                return Err("manifest ID does not match directory".into());
            }
            let permissions = permissions
                .or_else(|| grants.get(id).cloned())
                .unwrap_or_default();
            if !permissions.is_subset(&manifest.permissions) {
                return Err("grant is not declared by plugin.toml".into());
            }
            grants.insert(id.into(), permissions);
        } else {
            grants.remove(id);
        }
        self.write_grants(&grants)
    }

    fn write_grants(&self, grants: &Grants) -> Result<(), String> {
        let data = toml::to_string(grants).map_err(|err| err.to_string())?;
        kaze_core::theme::write_atomic_bytes(&self.root.join(ENABLED), data.as_bytes(), Some(0o600))
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let _lock = self.lock()?;
        let dir = self.directory(id)?;
        let mut grants = self.grants()?;
        grants.remove(id);
        self.write_grants(&grants)?;
        fs::remove_dir_all(dir).map_err(|err| err.to_string())
    }

    pub fn install(&self, source: &str, revision: Option<&str>) -> Result<String, String> {
        let _lock = self.lock()?;
        if self.list()?.len() >= MAX_INSTALLED {
            return Err("plugin limit reached".into());
        }
        let tmp = self.temporary()?;
        let local = Path::new(source);
        let (manifest, plugin) = if local.is_dir() && revision.is_none() {
            read_source(local)?
        } else {
            let dir = tmp.0.join("checkout");
            fetch_git(
                source,
                revision.ok_or("Git installs require --rev <commit|tag>")?,
                &dir,
            )?;
            read_source(&dir)?
        };
        let id = plugin.manifest.id;
        let output = self.root.join(&id);
        if output.symlink_metadata().is_ok() {
            return Err(format!("plugin {id:?} is already installed"));
        }
        let package = tmp.0.join("package");
        DirBuilder::new()
            .mode(0o700)
            .create(&package)
            .map_err(|err| err.to_string())?;
        fs::write(package.join(MANIFEST), manifest)
            .and_then(|()| fs::write(package.join(plugin.manifest.entry), plugin.code))
            .map_err(|err| err.to_string())?;
        fs::rename(package, output).map_err(|err| err.to_string())?;
        Ok(id)
    }

    fn lock(&self) -> Result<fs::File, String> {
        use std::os::fd::AsRawFd;
        self.prepare()?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.root.join(".lock"))
            .map_err(|err| err.to_string())?;
        // SAFETY: the fd is live until the returned guard is dropped.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("another plugin operation is running".into());
        }
        Ok(file)
    }

    fn temporary(&self) -> Result<Temp, String> {
        for _ in 0..32 {
            let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path = self
                .root
                .join(format!(".install-{}-{id}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Temp(path)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err.to_string()),
            }
        }
        Err("cannot create plugin staging directory".into())
    }
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn read_regular(path: &Path, limit: u64) -> io::Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(io::Error::other("not a bounded regular file"));
    }
    let mut raw = String::new();
    file.take(limit + 1).read_to_string(&mut raw)?;
    if raw.len() as u64 > limit {
        return Err(io::Error::other("file too large"));
    }
    Ok(raw)
}

fn read_source(dir: &Path) -> Result<(String, Source), String> {
    let raw = read_regular(&dir.join(MANIFEST), MAX_MANIFEST)
        .map_err(|err| format!("plugin.toml: {err}"))?;
    let manifest: PluginManifest = toml::from_str(&raw).map_err(|err| err.to_string())?;
    manifest.validate()?;
    let code = read_regular(&dir.join(&manifest.entry), MAX_CODE)
        .map_err(|err| format!("{}: {err}", manifest.entry.display()))?;
    let mut hash = Sha256::new();
    hash.update(raw.as_bytes());
    hash.update([0]);
    hash.update(code.as_bytes());
    Ok((
        raw,
        Source {
            manifest,
            code,
            fingerprint: hash.finalize().into(),
        },
    ))
}

fn fetch_git(url: &str, rev: &str, dir: &Path) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("ssh://") || url.starts_with("file://"))
        || url.chars().any(char::is_whitespace)
    {
        return Err("plugin Git URL must use https://, ssh:// or file://".into());
    }
    let commit = rev.len() == 40 && rev.bytes().all(|ch| ch.is_ascii_hexdigit());
    if !commit
        && (rev.is_empty()
            || rev.len() > 128
            || rev.starts_with('-')
            || rev.contains("..")
            || !rev
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.' | b'/')))
    {
        return Err("invalid Git tag or commit".into());
    }
    let reference = if commit {
        rev.to_string()
    } else {
        format!("refs/tags/{rev}")
    };
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "protocol.ext.allow=never",
            ])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .map_err(|err| err.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("plugin Git {} failed: {status}", args[0]))
        }
    };
    fs::create_dir(dir).map_err(|err| err.to_string())?;
    git(&["init", "--quiet", "--template="])?;
    git(&[
        "fetch",
        "--quiet",
        "--no-tags",
        "--depth=1",
        "--no-recurse-submodules",
        "--",
        url,
        &reference,
    ])?;
    git(&["checkout", "--quiet", "--detach", "FETCH_HEAD"])
}
