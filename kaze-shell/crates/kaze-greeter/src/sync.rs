use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use kaze_core::design::DesignTokens;
use kaze_core::greeter::{AuthPresentation, GreeterBundle, AUTH_PRESENTATION_LIMIT, BUNDLE};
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presentation: Option<AuthPresentation>,
}

const PRESENTATION: &str = "greeter-design-v1.toml";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestGeneration {
    device: u64,
    inode: u64,
    changed_seconds: i64,
    changed_nanos: i64,
    sha256: String,
}

impl ManifestGeneration {
    fn new(file: &File, bytes: &[u8]) -> std::io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            changed_seconds: metadata.ctime(),
            changed_nanos: metadata.ctime_nsec(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar {
    generation: ManifestGeneration,
    presentation: AuthPresentation,
}

#[derive(Default)]
pub(crate) struct Loaded {
    pub(crate) bundle: GreeterBundle,
    pub(crate) design: DesignTokens,
    pub(crate) wallpaper: Option<File>,
    pub(crate) avatar: Option<File>,
}

impl SyncSource {
    pub fn from_state(state: &kaze_core::AppState) -> Self {
        Self {
            bundle: GreeterBundle::with_fonts(
                &state.config.bar.font,
                &state.config.theme.font,
                &state.config.theme.clock_font,
                state.effective_font_scale,
                state.layout_preset,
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
            presentation: Some(AuthPresentation::from_state(state)),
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
        let (theme, seed) =
            kaze_ext_wallpaper::extract_dynamic_palette_with_seed(wallpaper, "Wallpaper");
        source.bundle.colors = theme.for_mode(mode).into();
        source.presentation = source
            .presentation
            .map(|presentation| presentation.with_wallpaper_seed(seed, mode));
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
    if let Some(presentation) = source
        .presentation
        .filter(|snapshot| snapshot.resolve().is_some())
    {
        let legacy = open_asset(&paths.join(BUNDLE), 16 * 1024)?;
        let generation =
            ManifestGeneration::new(&legacy, manifest.as_bytes()).map_err(|err| err.to_string())?;
        let sidecar = toml::to_string(&Sidecar {
            generation,
            presentation,
        })
        .map_err(|err| err.to_string())?;
        if sidecar.len() > AUTH_PRESENTATION_LIMIT {
            return Err("greeter presentation exceeds its byte budget".into());
        }
        kaze_core::theme::write_atomic_bytes(
            &paths.join(PRESENTATION),
            sidecar.as_bytes(),
            Some(0o644),
        )?;
    }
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

pub(crate) fn load(root: &Path) -> Result<Loaded, String> {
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
    (&bound)
        .take(16 * 1024 + 1)
        .read_to_string(&mut raw)
        .map_err(|err| err.to_string())?;
    if raw.len() > 16 * 1024 {
        return Err("greeter manifest too large".into());
    }
    let config: GreeterBundle = toml::from_str(&raw).map_err(|err| err.to_string())?;
    let design = ManifestGeneration::new(&bound, raw.as_bytes())
        .ok()
        .and_then(|generation| load_presentation(&path, metadata.uid(), &generation))
        .or_else(|| AuthPresentation::from_legacy_bundle(&config).resolve())
        .unwrap_or_default();
    let asset = |name: Option<&str>, kind, limit| match name {
        Some(name) if is_asset(name, kind) => open_asset(&path.join(name), limit).map(Some),
        Some(_) => Err("invalid asset name in greeter bundle".into()),
        None => Ok(None),
    };
    let wallpaper = asset(config.wallpaper.as_deref(), "wallpaper", 12 * 1024 * 1024)?;
    let avatar = asset(config.avatar.as_deref(), "avatar", 512 * 1024)?;
    Ok(Loaded {
        bundle: config,
        design,
        wallpaper,
        avatar,
    })
}

fn load_presentation(
    path: &Path,
    owner: u32,
    generation: &ManifestGeneration,
) -> Option<DesignTokens> {
    let file = open_asset(&path.join(PRESENTATION), AUTH_PRESENTATION_LIMIT as u64).ok()?;
    let metadata = file.metadata().ok()?;
    if metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
        return None;
    }
    let mut data = String::new();
    file.take(AUTH_PRESENTATION_LIMIT as u64 + 1)
        .read_to_string(&mut data)
        .ok()?;
    if data.len() > AUTH_PRESENTATION_LIMIT {
        return None;
    }
    let sidecar: Sidecar = toml::from_str(&data).ok()?;
    if &sidecar.generation != generation {
        return None;
    }
    sidecar.presentation.resolve()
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
        Loaded {
            wallpaper: Some(_),
            avatar: Some(_),
            ..
        } => Ok(()),
        _ => Err("greeter bundle does not contain both public images".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{LayoutPreset, PaletteColors, ThemeMode};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "kaze-greeter-sync-{tag}-{}-{seq}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create isolated temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_png(path: &Path, width: u32, height: u32, rgba: [u8; 4]) {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(width, height, Rgba(rgba)));
        img.save_with_format(path, ImageFormat::Png)
            .expect("write fixture png");
    }

    fn sample_source(wallpaper: Option<PathBuf>, avatar: Option<PathBuf>) -> SyncSource {
        SyncSource {
            bundle: GreeterBundle::with_fonts(
                "CaskaydiaCove Nerd Font",
                "Rubik",
                "Rubik",
                1.25,
                LayoutPreset::Omarchy,
                &PaletteColors::default(),
            ),
            wallpaper,
            avatar,
            presentation: None,
        }
    }

    #[test]
    fn presentation_tracks_the_published_generation_and_falls_back_for_legacy() {
        let dir = TempDir::new("presentation");
        let target = dir.path().join("public");
        let mut source = sample_source(None, None);
        source.presentation = Some(
            AuthPresentation::from_legacy_bundle(&source.bundle)
                .with_wallpaper_seed(Color::rgba(80, 130, 185, 255), ThemeMode::Light),
        );
        export(&target, source, None).expect("export new greeter bundle");
        assert_eq!(
            load(&target).expect("load v1").design.mode,
            ThemeMode::Light
        );
        let old_schema = fs::read_to_string(target.join(BUNDLE)).expect("legacy manifest");
        assert!(toml::from_str::<GreeterBundle>(&old_schema).is_ok());

        export(&target, sample_source(None, None), None).expect("republish legacy bundle");
        assert_eq!(
            old_schema,
            fs::read_to_string(target.join(BUNDLE)).expect("republished bytes")
        );
        assert_eq!(
            load(&target).expect("ignore stale sidecar").design.mode,
            ThemeMode::Dark
        );
    }

    #[test]
    fn export_allowlist_strips_secrets_and_enforces_public_permissions() {
        let root = TempDir::new("allowlist");
        let state = root.path().join("state");
        DirBuilder::new()
            .mode(0o700)
            .create(&state)
            .expect("create private state dir");

        let wallpaper = state.join("wallpaper.png");
        let avatar = state.join("avatar.png");
        write_png(&wallpaper, 320, 180, [48, 92, 160, 255]);
        write_png(&avatar, 256, 256, [220, 120, 72, 255]);

        let secrets = [
            ("master.key", "SECRET_MASTER_KEY_DO_NOT_LEAK"),
            ("clipboard.db", "SECRET_CLIPBOARD_HISTORY_BYTES"),
            ("notifications.json", "SECRET_NOTIFICATION_PAYLOAD"),
            ("caldav.token", "SECRET_CALDAV_BEARER_TOKEN"),
            ("oauth.json", "SECRET_OAUTH_REFRESH_TOKEN"),
        ];
        for (name, body) in secrets {
            fs::write(state.join(name), body).expect("write secret fixture");
        }

        let dst = root.path().join("public");
        export(
            &dst,
            sample_source(Some(wallpaper), Some(avatar)),
            Some(ThemeMode::Dark),
        )
        .expect("export public bundle");
        verify(&dst).expect("verify exported bundle");

        let dst_meta = fs::symlink_metadata(&dst).expect("dst metadata");
        assert!(dst_meta.is_dir() && !dst_meta.file_type().is_symlink());
        assert_eq!(
            dst_meta.mode() & 0o777,
            0o755,
            "public greeter cache directory must be 0755"
        );

        let mut names = Vec::new();
        for entry in fs::read_dir(&dst).expect("read exported dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).expect("entry metadata");
            assert!(
                meta.is_file() && !meta.file_type().is_symlink(),
                "exported entry {} must be a regular file",
                path.display()
            );
            assert_eq!(
                meta.mode() & 0o777,
                0o644,
                "exported file {} must have 0644 permissions",
                path.display()
            );

            let name = entry.file_name().into_string().expect("utf8 filename");
            let allowed =
                name == BUNDLE || is_asset(&name, "wallpaper") || is_asset(&name, "avatar");
            assert!(allowed, "unexpected non-allowlisted file exported: {name}");

            let raw = fs::read(&path).expect("read exported file");
            for (secret_name, secret_body) in secrets {
                assert_ne!(name, secret_name, "secret file leaked: {secret_name}");
                assert!(
                    !raw.windows(secret_name.len())
                        .any(|w| w == secret_name.as_bytes()),
                    "secret filename {secret_name} leaked in {name}"
                );
                assert!(
                    !raw.windows(secret_body.len())
                        .any(|w| w == secret_body.as_bytes()),
                    "secret content of {secret_name} leaked in {name}"
                );
            }
            names.push(name);
        }

        assert_eq!(
            names.len(),
            3,
            "expected exactly bundle + wallpaper + avatar"
        );
        let manifest_raw = fs::read_to_string(dst.join(BUNDLE)).expect("read bundle");
        let parsed: GreeterBundle = toml::from_str(&manifest_raw).expect("parse greeter bundle");
        let exported_wall = parsed.wallpaper.expect("wallpaper asset name");
        let exported_avatar = parsed.avatar.expect("avatar asset name");
        assert!(is_asset(&exported_wall, "wallpaper"));
        assert!(is_asset(&exported_avatar, "avatar"));

        let avatar_img = image::open(dst.join(&exported_avatar)).expect("decode exported avatar");
        assert!(avatar_img.width() <= 128 && avatar_img.height() <= 128);
    }

    #[test]
    fn rejects_symlinks_in_sources_and_destination() {
        let root = TempDir::new("symlink");
        let state = root.path().join("state");
        fs::create_dir_all(&state).expect("create state dir");

        let wallpaper = state.join("wallpaper.png");
        let avatar = state.join("avatar.png");
        let master_key = state.join("master.key");
        write_png(&wallpaper, 64, 64, [20, 40, 60, 255]);
        write_png(&avatar, 64, 64, [80, 100, 120, 255]);
        fs::write(&master_key, "TOP_SECRET_MASTER_KEY").expect("write master.key");

        let dst = root.path().join("public");

        // 1. Reject symlinked wallpaper (pointing to /etc/passwd or even a valid PNG).
        let wall_passwd = state.join("wall-passwd-link.png");
        std::os::unix::fs::symlink("/etc/passwd", &wall_passwd).expect("symlink /etc/passwd");
        assert!(export(
            &dst,
            sample_source(Some(wall_passwd), Some(avatar.clone())),
            None
        )
        .is_err());

        let wall_png_link = state.join("wall-png-link.png");
        std::os::unix::fs::symlink(&wallpaper, &wall_png_link).expect("symlink wallpaper");
        assert!(export(
            &dst,
            sample_source(Some(wall_png_link), Some(avatar.clone())),
            None
        )
        .is_err());

        // 2. Reject symlinked avatar (pointing to master.key or even a valid PNG).
        let avatar_secret = state.join("avatar-secret-link.png");
        std::os::unix::fs::symlink(&master_key, &avatar_secret).expect("symlink master.key");
        assert!(export(
            &dst,
            sample_source(Some(wallpaper.clone()), Some(avatar_secret)),
            None
        )
        .is_err());

        let avatar_png_link = state.join("avatar-png-link.png");
        std::os::unix::fs::symlink(&avatar, &avatar_png_link).expect("symlink avatar");
        assert!(export(
            &dst,
            sample_source(Some(wallpaper.clone()), Some(avatar_png_link)),
            None
        )
        .is_err());
        assert!(
            fs::read_dir(&dst).expect("read dst").next().is_none(),
            "rejected symlink exports must not copy anything into dst"
        );

        // 3. Reject symlinked destination directory itself.
        let real_dir = root.path().join("real-target");
        DirBuilder::new()
            .mode(0o755)
            .create(&real_dir)
            .expect("create real target");
        let symlink_dst = root.path().join("dst-symlink");
        std::os::unix::fs::symlink(&real_dir, &symlink_dst).expect("symlink dst");
        assert!(export(
            &symlink_dst,
            sample_source(Some(wallpaper.clone()), Some(avatar.clone())),
            None
        )
        .is_err());
        assert!(verify(&symlink_dst).is_err());

        // 4. Pre-placed symlink at dst/greeter.toml: verify rejects it, and export must never
        // overwrite through the symlink (atomic rename replaces the link without touching victim).
        let victim = root.path().join("victim.txt");
        fs::write(&victim, "VICTIM_UNTOUCHED").expect("write victim");
        let dst_bundle = dst.join(BUNDLE);
        let _ = fs::remove_file(&dst_bundle);
        std::os::unix::fs::symlink(&victim, &dst_bundle).expect("pre-place bundle symlink");
        assert!(
            verify(&dst).is_err(),
            "verify must reject symlinked greeter.toml"
        );
        export(&dst, sample_source(Some(wallpaper), Some(avatar)), None)
            .expect("atomic export replaces pre-placed symlink safely");
        assert_eq!(
            fs::read_to_string(&victim).expect("read victim after export"),
            "VICTIM_UNTOUCHED",
            "export must not overwrite through pre-placed symlink"
        );
        assert!(
            !fs::symlink_metadata(&dst_bundle)
                .expect("bundle metadata")
                .file_type()
                .is_symlink(),
            "greeter.toml must be a regular file after export"
        );
        verify(&dst).expect("verify succeeds on clean export");

        // 5. Replacing an exported asset in dst with a symlink must fail verify.
        let parsed: GreeterBundle =
            toml::from_str(&fs::read_to_string(&dst_bundle).expect("read bundle"))
                .expect("parse bundle");
        let exported_wall = dst.join(parsed.wallpaper.expect("wallpaper name"));
        fs::remove_file(&exported_wall).expect("remove exported wallpaper");
        std::os::unix::fs::symlink(&master_key, &exported_wall)
            .expect("replace wallpaper with symlink");
        assert!(
            verify(&dst).is_err(),
            "verify must reject symlinked wallpaper asset"
        );

        // 6. Group/world writable target directory must be rejected by both export and verify.
        let writable_dst = root.path().join("world-writable");
        DirBuilder::new()
            .mode(0o755)
            .create(&writable_dst)
            .expect("create writable dir");
        fs::set_permissions(&writable_dst, fs::Permissions::from_mode(0o775)).expect("chmod 0775");
        assert!(export(&writable_dst, sample_source(None, None), None).is_err());
        assert!(verify(&writable_dst).is_err());
    }
}
