use crate::pipewire_context::{Context, Stream, StreamData, StreamSpec};
use crate::pipewire_error::PipeWireError;
use libc::{c_char, c_int, c_void};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CStr;
use std::fs;
use std::io::Read;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const VOLUME_CHANGE: &str = "audio-volume-change";
pub const NOTIFICATION: &str = "message-new-instant";
pub const POWER_PLUG: &str = "power-plug";
pub const POWER_UNPLUG: &str = "power-unplug";
pub const SCREEN_CAPTURE: &str = "screen-capture";
const EVENTS: [&str; 5] = [
    VOLUME_CHANGE,
    NOTIFICATION,
    POWER_PLUG,
    POWER_UNPLUG,
    SCREEN_CAPTURE,
];
const START_TIMEOUT: Duration = Duration::from_secs(5);
const DRAIN_MARGIN: Duration = Duration::from_secs(5);
const MAX_ACTIVE: usize = 16;
const MAX_SAMPLES: usize = 8 * 1024 * 1024;
const MAX_CACHE_SAMPLES: usize = 16 * 1024 * 1024;
const MAX_SOUND_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_INDEX_BYTES: u64 = 256 * 1024;

#[repr(C)]
#[derive(Default)]
struct SoundInfo {
    frames: i64,
    rate: c_int,
    channels: c_int,
    format: c_int,
    sections: c_int,
    seekable: c_int,
}

#[link(name = "sndfile")]
unsafe extern "C" {
    fn sf_open_fd(fd: c_int, mode: c_int, info: *mut SoundInfo, close_desc: c_int) -> *mut c_void;
    fn sf_close(file: *mut c_void) -> c_int;
    fn sf_readf_float(file: *mut c_void, samples: *mut f32, frames: i64) -> i64;
    fn sf_strerror(file: *mut c_void) -> *const c_char;
}

struct SoundFile {
    handle: NonNull<c_void>,
    _file: fs::File,
}

impl Drop for SoundFile {
    fn drop(&mut self) {
        unsafe { sf_close(self.handle.as_ptr()) };
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SoundError {
    #[error("could not open sound: {0}")]
    Open(String),
    #[error("invalid, empty or oversized sound")]
    Format,
    #[error("sound cache is full")]
    Capacity,
}

#[derive(Debug)]
pub struct SoundBuffer {
    pub rate: u32,
    pub channels: u32,
    pub samples: Vec<f32>,
}

impl SoundBuffer {
    pub fn decode(path: &Path) -> Result<Self, SoundError> {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .map_err(|error| SoundError::Open(error.to_string()))?;
        let meta = file
            .metadata()
            .map_err(|error| SoundError::Open(error.to_string()))?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SOUND_FILE_BYTES {
            return Err(SoundError::Format);
        }
        let raw_fd = file.as_raw_fd();
        let flags = unsafe { libc::fcntl(raw_fd, libc::F_GETFL) };
        if flags >= 0 {
            let _ = unsafe { libc::fcntl(raw_fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) };
        }
        let mut info = SoundInfo::default();
        let raw = unsafe { sf_open_fd(raw_fd, 0x10, &mut info, 0) };
        let Some(handle) = NonNull::new(raw) else {
            let error = unsafe { sf_strerror(ptr::null_mut()) };
            return Err(SoundError::Open(if error.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(error).to_string_lossy().into_owned() }
            }));
        };
        let file = SoundFile {
            handle,
            _file: file,
        };
        if !(1..=64).contains(&info.channels)
            || !(1_000..=384_000).contains(&info.rate)
            || info.frames <= 0
        {
            return Err(SoundError::Format);
        }
        let channels = info.channels as usize;
        let size = usize::try_from(info.frames)
            .ok()
            .and_then(|frames| frames.checked_mul(channels))
            .filter(|&count| count <= MAX_SAMPLES)
            .ok_or(SoundError::Format)?;
        let mut samples = vec![0.; size];
        let frames =
            unsafe { sf_readf_float(file.handle.as_ptr(), samples.as_mut_ptr(), info.frames) };
        if frames <= 0 || frames > info.frames {
            return Err(SoundError::Format);
        }
        samples.truncate(frames as usize * channels);
        for sample in &mut samples {
            *sample = if sample.is_finite() {
                sample.clamp(-1., 1.)
            } else {
                0.
            };
        }
        Ok(Self {
            rate: info.rate as u32,
            channels: info.channels as u32,
            samples,
        })
    }
}

pub fn sound_base_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![];
    if let Some(home) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(home).join("sounds"));
    } else if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(home).join(".local/share/sounds"));
    }
    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(
        std::env::split_paths(&data_dirs)
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| path.join("sounds")),
    );
    dirs
}

type Index = BTreeMap<String, BTreeMap<String, String>>;

fn read_index(path: &Path) -> Option<Index> {
    let mut result = Index::new();
    let mut section = String::new();
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_INDEX_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_INDEX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = name.to_owned();
        } else if !line.starts_with('#') && !section.is_empty() {
            if let Some((key, value)) = line.split_once('=') {
                result
                    .entry(section.clone())
                    .or_default()
                    .insert(key.trim().to_owned(), value.trim().to_owned());
            }
        }
    }
    result.contains_key("Sound Theme").then_some(result)
}

fn clean_relative(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn simple_name(name: &str) -> bool {
    clean_relative(name) && !name.contains('/')
}

pub fn available_themes(dirs: &[PathBuf]) -> Vec<(String, String)> {
    let mut themes = BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            if themes.contains_key(&id) {
                continue;
            }
            if let Some(index) = read_index(&entry.path().join("index.theme")) {
                let name = index
                    .get("Sound Theme")
                    .and_then(|section| section.get("Name"))
                    .filter(|label| !label.is_empty());
                themes.insert(id.clone(), name.cloned().unwrap_or(id));
            }
        }
    }
    let mut themes: Vec<_> = themes.into_iter().collect();
    themes.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    themes
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeSound {
    Missing,
    Disabled,
    Found(PathBuf),
}

fn lookup(
    dirs: &[PathBuf],
    theme: &str,
    event: &str,
    visited: &mut BTreeSet<String>,
) -> ThemeSound {
    if !simple_name(theme) || visited.len() >= 64 || !visited.insert(theme.to_owned()) {
        return ThemeSound::Missing;
    }
    let Some(index) = dirs
        .iter()
        .map(|dir| dir.join(theme).join("index.theme"))
        .find(|path| path.is_file())
        .and_then(|path| read_index(&path))
    else {
        return ThemeSound::Missing;
    };
    let Some(header) = index.get("Sound Theme") else {
        return ThemeSound::Missing;
    };
    let directories = header.get("Directories").map_or("stereo", String::as_str);
    let mut name = event;
    while !name.is_empty() {
        for dir in dirs {
            for sub in directories
                .split([' ', ','])
                .filter(|part| clean_relative(part))
            {
                let profile = index
                    .get(sub)
                    .and_then(|section| section.get("OutputProfile"))
                    .map_or("stereo", String::as_str);
                if profile != "stereo" {
                    continue;
                }
                for ext in [".disabled", ".oga", ".ogg", ".wav"] {
                    let path = dir.join(theme).join(sub).join(format!("{name}{ext}"));
                    if path.is_file() || (ext == ".disabled" && fs::symlink_metadata(&path).is_ok())
                    {
                        return if ext == ".disabled" {
                            ThemeSound::Disabled
                        } else {
                            ThemeSound::Found(path)
                        };
                    }
                }
            }
        }
        name = name.rsplit_once('-').map_or("", |(parent, _)| parent);
    }
    if let Some(parents) = header.get("Inherits") {
        for parent in parents.split([' ', ',']) {
            let result = lookup(dirs, parent, event, visited);
            if result != ThemeSound::Missing {
                return result;
            }
        }
    }
    ThemeSound::Missing
}

pub fn find_theme_sound(dirs: &[PathBuf], theme: &str, event: &str) -> ThemeSound {
    if !simple_name(event) {
        return ThemeSound::Missing;
    }
    let mut visited = BTreeSet::new();
    match lookup(dirs, theme, event, &mut visited) {
        ThemeSound::Missing => lookup(dirs, "freedesktop", event, &mut visited),
        found => found,
    }
}

struct Playback {
    audio: Rc<SoundBuffer>,
    offset: usize,
    gain: f32,
    finished: bool,
    started: bool,
}

impl StreamData for Playback {
    fn state(&mut self, state: i32) {
        self.started |= state == 3;
        self.finished |= state <= 0;
    }

    fn capture(&mut self, _: &[f32], _: usize, _: u32) {}

    fn play(&mut self, output: &mut [MaybeUninit<f32>]) -> usize {
        let remaining = &self.audio.samples[self.offset..];
        let count = remaining.len().min(output.len());
        for (out, input) in output.iter_mut().zip(remaining) {
            out.write(input * self.gain);
        }
        self.offset += count;
        count
    }

    fn drained(&mut self) {
        self.finished = true;
    }
}

struct Active {
    stream: Stream<Playback>,
    start_deadline: Instant,
    finish_deadline: Instant,
}

pub struct SoundPlayer {
    themed: BTreeMap<String, Rc<SoundBuffer>>,
    plugins: BTreeMap<(u64, String), Rc<SoundBuffer>>,
    active: Vec<Active>,
    disabled: BTreeSet<String>,
    volume: f32,
    enabled: bool,
}

impl Default for SoundPlayer {
    fn default() -> Self {
        Self {
            themed: BTreeMap::new(),
            plugins: BTreeMap::new(),
            active: vec![],
            disabled: BTreeSet::new(),
            volume: 1.,
            enabled: true,
        }
    }
}

impl SoundPlayer {
    pub fn set_theme(&mut self, dirs: &[PathBuf], theme: &str) -> Vec<(&'static str, SoundError)> {
        let mut errors = vec![];
        self.themed.clear();
        if theme.is_empty() {
            return errors;
        }
        for event in EVENTS {
            if let ThemeSound::Found(path) = find_theme_sound(dirs, theme, event) {
                match SoundBuffer::decode(&path).and_then(|audio| self.room_for(audio, 0)) {
                    Ok(audio) => {
                        self.themed.insert(event.to_owned(), audio);
                    }
                    Err(error) => errors.push((event, error)),
                }
            }
        }
        errors
    }

    fn room_for(&self, audio: SoundBuffer, replaced: usize) -> Result<Rc<SoundBuffer>, SoundError> {
        let total: usize = self
            .themed
            .values()
            .chain(self.plugins.values())
            .map(|value| value.samples.len())
            .sum();
        if total
            .saturating_sub(replaced)
            .saturating_add(audio.samples.len())
            > MAX_CACHE_SAMPLES
        {
            return Err(SoundError::Capacity);
        }
        Ok(Rc::new(audio))
    }

    pub fn set_notification_buffer(&mut self, buffer: SoundBuffer) -> Result<(), SoundError> {
        let replaced = self
            .themed
            .get(NOTIFICATION)
            .map_or(0, |audio| audio.samples.len());
        let audio = self.room_for(buffer, replaced)?;
        self.themed.insert(NOTIFICATION.to_owned(), audio);
        Ok(())
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn set_event_enabled(&mut self, name: &str, enabled: bool) {
        if enabled {
            self.disabled.remove(name);
        } else {
            self.disabled.insert(name.to_owned());
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_finite() {
            volume.clamp(0., 1.)
        } else {
            0.
        };
        for active in &self.active {
            active.stream.data().borrow_mut().gain = self.volume.powf(2.2);
        }
    }

    pub fn load_plugin_sound(
        &mut self,
        owner: u64,
        name: &str,
        path: &Path,
    ) -> Result<(), SoundError> {
        let key = (owner, name.to_owned());
        let replaced = self
            .plugins
            .get(&key)
            .map_or(0, |audio| audio.samples.len());
        let audio = self.room_for(SoundBuffer::decode(path)?, replaced)?;
        self.plugins.insert(key, audio);
        Ok(())
    }

    pub fn unload_plugin_sounds(&mut self, owner: u64) {
        self.plugins.retain(|(id, _), _| *id != owner);
    }

    pub(crate) fn play(
        &mut self,
        context: Option<&Rc<Context>>,
        owner: Option<u64>,
        name: &str,
        now: Instant,
    ) -> Result<bool, PipeWireError> {
        let audio = match owner {
            Some(owner) => self.plugins.get(&(owner, name.to_owned())),
            None if self.enabled && !self.disabled.contains(name) => self.themed.get(name),
            None => None,
        }
        .cloned();
        let Some(audio) = audio.filter(|_| self.volume > 0.) else {
            return Ok(false);
        };
        self.tick(now);
        if self
            .active
            .iter()
            .any(|active| Rc::ptr_eq(&active.stream.data().borrow().audio, &audio))
        {
            return Ok(false);
        }
        if self.active.len() >= MAX_ACTIVE {
            return Err(PipeWireError::Capacity);
        }
        let context = context.ok_or(PipeWireError::NotReady)?;
        let duration = Duration::from_secs_f64(
            audio.samples.len() as f64 / f64::from(audio.channels) / f64::from(audio.rate),
        );
        let spec = StreamSpec {
            name: c"kaze-sound",
            target: None,
            rate: audio.rate,
            channels: audio.channels,
        };
        let data = Playback {
            audio,
            offset: 0,
            gain: self.volume.powf(2.2),
            finished: false,
            started: false,
        };
        let stream = Stream::create(Rc::clone(context), spec, data)?;
        self.active.push(Active {
            stream,
            start_deadline: now + START_TIMEOUT,
            finish_deadline: now + START_TIMEOUT + duration + DRAIN_MARGIN,
        });
        Ok(true)
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        self.active.retain(|active| {
            let playback = active.stream.data().borrow();
            !playback.finished
                && (playback.started || now < active.start_deadline)
                && now < active.finish_deadline
        });
    }

    pub(crate) fn disconnect(&mut self) {
        self.active.clear();
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.active
            .iter()
            .map(|active| {
                if active.stream.data().borrow().started {
                    active.finish_deadline
                } else {
                    active.start_deadline
                }
            })
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_initializes_only_remaining_samples_with_gain() {
        let mut playback = Playback {
            audio: Rc::new(SoundBuffer {
                rate: 48_000,
                channels: 2,
                samples: vec![1.0, -1.0, 0.5, -0.25],
            }),
            offset: 0,
            gain: 0.5,
            finished: false,
            started: false,
        };
        let mut first = [MaybeUninit::uninit(); 2];
        assert_eq!(playback.play(&mut first), 2);
        assert_eq!(
            first.map(|sample| unsafe { sample.assume_init() }),
            [0.5, -0.5]
        );

        let poison = 0x7f80_0001;
        let mut last = [MaybeUninit::new(f32::from_bits(poison)); 4];
        assert_eq!(playback.play(&mut last), 2);
        assert_eq!(playback.offset, 4);
        assert_eq!(unsafe { last[0].assume_init() }, 0.25);
        assert_eq!(unsafe { last[1].assume_init() }, -0.125);
        assert_eq!(unsafe { last[2].assume_init() }.to_bits(), poison);
        assert_eq!(unsafe { last[3].assume_init() }.to_bits(), poison);
        assert_eq!(playback.play(&mut last), 0);
    }

    #[test]
    fn resolves_inheritance_dash_fallback_and_disabled_marker() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        for name in ["private", "parent", "freedesktop"] {
            fs::create_dir_all(dir.path().join(name).join("stereo"))?;
        }
        fs::write(
            dir.path().join("private/index.theme"),
            "[Sound Theme]\nInherits=parent\n",
        )?;
        fs::write(
            dir.path().join("parent/index.theme"),
            "[Sound Theme]\nInherits=private\n",
        )?;
        fs::write(
            dir.path().join("freedesktop/index.theme"),
            "[Sound Theme]\n",
        )?;
        let dirs = &[dir.path().to_owned()];
        let sound = dir.path().join("parent/stereo/power.wav");
        fs::write(&sound, [])?;
        assert_eq!(
            find_theme_sound(dirs, "private", POWER_PLUG),
            ThemeSound::Found(sound)
        );
        fs::write(dir.path().join("private/stereo/power.disabled"), [])?;
        assert_eq!(
            find_theme_sound(dirs, "private", POWER_PLUG),
            ThemeSound::Disabled
        );
        assert_eq!(
            find_theme_sound(dirs, "private", "../power"),
            ThemeSound::Missing
        );
        Ok(())
    }

    #[test]
    fn decode_and_read_index_reject_fifos_and_decode_valid_wav() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let fifo = dir.path().join("pipe.wav");
        let c_fifo = std::ffi::CString::new(fifo.to_string_lossy().as_bytes())
            .map_err(std::io::Error::other)?;
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(matches!(
            SoundBuffer::decode(&fifo),
            Err(SoundError::Format)
        ));
        assert!(read_index(&fifo).is_none());

        let wav = dir.path().join("tone.wav");
        let mut data = Vec::new();
        let samples = 4u32;
        let data_bytes = samples * 2;
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        data.extend_from_slice(b"WAVE");
        data.extend_from_slice(b"fmt ");
        data.extend_from_slice(&16u32.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&8000u32.to_le_bytes());
        data.extend_from_slice(&16000u32.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&16u16.to_le_bytes());
        data.extend_from_slice(b"data");
        data.extend_from_slice(&data_bytes.to_le_bytes());
        for s in [0i16, 16384, -16384, 0] {
            data.extend_from_slice(&s.to_le_bytes());
        }
        fs::write(&wav, &data)?;
        let decoded = SoundBuffer::decode(&wav).expect("valid wav");
        assert_eq!(decoded.rate, 8000);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.samples.len(), 4);
        Ok(())
    }
}
