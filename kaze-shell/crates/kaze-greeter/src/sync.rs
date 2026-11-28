use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use kaze_core::greeter::{GreeterBundle, BUNDLE};
use kaze_core::Color;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{Cursor, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
pub struct SyncSource {
    pub bundle: GreeterBundle,
    pub wallpaper: Option<PathBuf>,
    pub avatar: Option<PathBuf>,
}

impl SyncSource {
    pub fn from_state(state: &kaze_core::AppState) -> Self {
        Self {
            bundle: GreeterBundle::new(
                &state.config.bar.font,
                state.effective_font_scale,
                state.layout_preset,
                state.locale,
                state.palette.for_mode(state.theme_mode),
            ),
            wallpaper: state
                .wallpaper_path
                .clone()
                .or_else(|| state.config.wallpaper.path.clone()),
            avatar: state
                .config
                .greeter
                .avatar
                .clone()
                .or_else(|| state.user_account.icon_path.clone()),
        }
    }
}

fn open_dir(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|err| format!("{}: {err}", path.display()))
}

fn open_asset(path: &Path, max: u64) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    let data = file.metadata().map_err(|err| err.to_string())?;
    if !data.is_file() || data.len() > max {
        return Err("expected a bounded regular asset".into());
    }
    Ok(file)
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn load_source(path: &Path) -> Result<DynamicImage, String> {
    let path = kaze_ext_wallpaper::expand_tilde(&path.to_string_lossy());
    if path.as_os_str().as_encoded_bytes().starts_with(b"color:") {
        return kaze_ext_wallpaper::load_public_image(&path);
    }
    let file = open_asset(&path, 96 * 1024 * 1024)?;
    kaze_ext_wallpaper::load_public_image(&fd_path(&file))
}

fn plain_color(color: &str) -> DynamicImage {
    let Color { r, g, b, .. } = Color::from_hex_or(color, Color::rgba(31, 31, 40, 255));
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(2, 2, Rgba([r, g, b, 255])))
}

fn placeholder_avatar(accent: &str) -> DynamicImage {
    let Color { r, g, b, .. } = Color::from_hex_or(accent, Color::rgba(122, 162, 247, 255));
    DynamicImage::ImageRgba8(RgbaImage::from_fn(96, 96, |x, y| {
        let (x, y) = (x as i32 - 48, y as i32);
        if x * x + (y - 34) * (y - 34) <= 14 * 14 || x * x + (y - 79) * (y - 79) <= 26 * 26 {
            Rgba([r, g, b, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    }))
}

fn asset_name(name: &str, data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let suffix = digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{name}-{suffix}.png")
}

fn is_asset(file: &str, name: &str) -> bool {
    file.strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix(".png"))
        .is_some_and(|hash| hash.len() == 24 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub fn export(
    target: &Path,
    mut source: SyncSource,
    dynamic: Option<kaze_core::ThemeMode>,
) -> Result<(), String> {
    if !target.is_absolute() || target.file_name().is_none() {
        return Err("greeter target must be an absolute directory".into());
    }
    DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(target)
        .map_err(|err| format!("{}: {err}", target.display()))?;
    let directory = open_dir(target)?;
    let metadata = directory.metadata().map_err(|err| err.to_string())?;
    // SAFETY: geteuid has no arguments and does not touch memory.
    if metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
        || metadata.mode() & 0o005 != 0o005
    {
        return Err("greeter target must be owned by the caller, publicly readable and not group/world writable".into());
    }
    let paths = fd_path(&directory);
    let _lock = lock_export(&paths)?;
    let wallpaper = source.wallpaper.as_deref().map(load_source).transpose()?;
    if let (Some(wallpaper), Some(mode)) = (&wallpaper, dynamic) {
        let theme = kaze_ext_wallpaper::extract_dynamic_palette(wallpaper, "Wallpaper");
        source.bundle.colors = theme.for_mode(mode).into();
    }
    let wallpaper = wallpaper.unwrap_or_else(|| plain_color(&source.bundle.colors.surface));
    let avatar = source
        .avatar
        .as_deref()
        .map(load_source)
        .transpose()?
        .unwrap_or_else(|| placeholder_avatar(&source.bundle.colors.accent));
    let mut assets = Vec::new();
    for (name, image) in [
        ("wallpaper", wallpaper.thumbnail(1920, 1080)),
        ("avatar", avatar.thumbnail(128, 128)),
    ] {
        let mut bytes = Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, ImageFormat::Png)
            .map_err(|err| err.to_string())?;
        let data = bytes.into_inner();
        let filename = asset_name(name, &data);
        kaze_core::theme::write_atomic_bytes(&paths.join(&filename), &data, Some(0o644))?;
        assets.push(filename);
    }
    source.bundle.wallpaper = assets.first().cloned();
    source.bundle.avatar = assets.get(1).cloned();
    let manifest = toml::to_string(&source.bundle).map_err(|err| err.to_string())?;
    kaze_core::theme::write_atomic_bytes(&paths.join(BUNDLE), manifest.as_bytes(), Some(0o644))?;
    let entries = fs::read_dir(&paths).map_err(|err| err.to_string())?;
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            if (is_asset(name, "wallpaper") || is_asset(name, "avatar"))
                && !assets.iter().any(|known| name == known)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

fn lock_export(dir: &Path) -> Result<File, String> {
    // Lock the directory inode, not another public file.
    let file = File::open(dir).map_err(|err| err.to_string())?;
    // SAFETY: the descriptor remains open until the write is complete.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("another greeter sync is running".into());
    }
    Ok(file)
}

pub(crate) fn load(root: &Path) -> Result<(GreeterBundle, Option<File>, Option<File>), String> {
    let directory = open_dir(root)?;
    let metadata = directory.metadata().map_err(|err| err.to_string())?;
    if metadata.mode() & 0o022 != 0 {
        return Err("greeter directory is group or world writable".into());
    }
    // SAFETY: the descriptor stays valid for all three opens from this generation.
    if unsafe { libc::flock(directory.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } != 0 {
        return Err("greeter export is in progress".into());
    }
    let path = fd_path(&directory);
    let bound = open_asset(&path.join(BUNDLE), 16 * 1024)?;
    let mut raw = String::new();
    bound
        .take(16 * 1024 + 1)
        .read_to_string(&mut raw)
        .map_err(|err| err.to_string())?;
    if raw.len() > 16 * 1024 {
        return Err("greeter manifest too large".into());
    }
    let config: GreeterBundle = toml::from_str(&raw).map_err(|err| err.to_string())?;
    let asset = |name: Option<&str>, kind, limit| match name {
        Some(name) if is_asset(name, kind) => open_asset(&path.join(name), limit).map(Some),
        Some(_) => Err("invalid asset name in greeter bundle".into()),
        None => Ok(None),
    };
    let wallpaper = asset(config.wallpaper.as_deref(), "wallpaper", 12 * 1024 * 1024)?;
    let avatar = asset(config.avatar.as_deref(), "avatar", 512 * 1024)?;
    Ok((config, wallpaper, avatar))
}

pub(crate) fn public_pixels(
    file: Option<File>,
    max: u32,
    circular: bool,
) -> Option<(u32, u32, std::sync::Arc<[u8]>)> {
    let file = file?;
    if circular {
        return kaze_lock::load_circular_avatar(&fd_path(&file), max)
            .map(|pixels| (max, max, pixels));
    }
    let mut img = kaze_ext_wallpaper::load_public_image(&fd_path(&file))
        .ok()?
        .thumbnail(max, max)
        .into_rgba8();
    let (w, h) = img.dimensions();
    for pixel in img.pixels_mut() {
        let a = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * a + 127) / 255) as u8;
        }
    }
    Some((w, h, img.into_raw().into()))
}

pub fn verify(target: &Path) -> Result<(), String> {
    match load(target)? {
        (_, Some(_), Some(_)) => Ok(()),
        _ => Err("greeter bundle does not contain both public images".into()),
    }
}
