use crate::{
    annotation_document::AnnotationRect,
    annotation_overlay::{
        AnnotationExport, AnnotationMode, AnnotationOverlay, AnnotationToolState,
    },
    canvas,
    color_picker_overlay::{ColorPickerOverlay, PickedColor},
    screencopy_util::Transform,
    screenshot_backdrop::{
        apply_screenshot_backdrop, ScreenshotBackdrop, ScreenshotBackdropSettings,
    },
    screenshot_capture::{capture, CaptureBackend, CaptureRequest},
    screenshot_geometry::{
        device_pixels_per_logical_unit, region_canvas_scale, region_canvas_size, LogicalRect,
        RegionPieceRatio,
    },
    screenshot_image::{
        crop_screenshot_image, encode, CursorToggleStatus, FrozenScreenshot, ScreenshotFormat,
        ScreenshotImage,
    },
    screenshot_region_overlay::{ConfirmAction, RegionOutcome, ScreenshotRegionOverlay},
    CaptureError, Result, ScreencopyImage,
};
use image::{
    imageops::{self, FilterType},
    ImageDecoder, ImageReader, Limits,
};
use kaze_core::{
    time::time_format::format_local_unix_time,
    util::{
        file_utils::{default_pictures_directory, resolve_path},
        string_utils::split_shell_words,
    },
};
use kaze_wayland::core_wl::wayland_connection::{OutputId, WaylandConnection, WaylandOutput};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::{
    collections::{BTreeSet, VecDeque},
    fs::{self, OpenOptions},
    io::{BufReader, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static SAVE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
const MAX_OPEN_IMAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OPEN_IMAGE_DIM: u32 = 16_384;
const MAX_OPEN_IMAGE_ALLOC_BYTES: u64 = 160 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct OutputOptions {
    pub save_to_file: bool,
    pub copy_to_clipboard: bool,
    pub pipe_to_command: bool,
    pub freeze_screen: bool,
    pub confirm_region: bool,
    pub remember_last_region: bool,
    pub show_cursor: bool,
    pub annotate: bool,
    pub skip_annotate_on_copy_save: bool,
    pub close_on_copy: bool,
    pub close_on_save: bool,
    pub copy_on_close: bool,
    pub pipe_command: String,
    pub directory: PathBuf,
    pub filename_pattern: String,
    pub append_mode_suffix: bool,
    pub format: ScreenshotFormat,
    pub quality: u8,
    pub backdrop: Option<ScreenshotBackdrop>,
    pub geom_only: bool,
    pub save_only_path: Option<PathBuf>,
}

impl Default for OutputOptions {
    fn default() -> Self {
        Self {
            save_to_file: true,
            copy_to_clipboard: false,
            pipe_to_command: false,
            freeze_screen: false,
            confirm_region: false,
            remember_last_region: false,
            show_cursor: false,
            annotate: false,
            skip_annotate_on_copy_save: false,
            close_on_copy: true,
            close_on_save: true,
            copy_on_close: false,
            pipe_command: String::new(),
            directory: PathBuf::new(),
            filename_pattern: String::new(),
            append_mode_suffix: true,
            format: ScreenshotFormat::Png,
            quality: 90,
            backdrop: None,
            geom_only: false,
            save_only_path: None,
        }
    }
}

impl OutputOptions {
    pub fn confirm_action(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::Default => return,
            ConfirmAction::ForceClipboard => {
                self.copy_to_clipboard = true;
                self.save_to_file = false;
            }
            ConfirmAction::ForceSave => {
                self.save_to_file = true;
                self.copy_to_clipboard = false;
            }
            ConfirmAction::Annotate => {
                self.annotate = true;
                return;
            }
            ConfirmAction::Pin | ConfirmAction::Ocr | ConfirmAction::Qr => return,
        }
        self.pipe_to_command = false;
        if self.skip_annotate_on_copy_save {
            self.annotate = false;
        }
    }
    fn pipe_enabled(&self) -> bool {
        self.pipe_to_command && !self.pipe_command.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct ScreenshotIpcRequest {
    pub options: OutputOptions,
    pub target: String,
}

pub fn parse_screenshot_ipc_request(
    args: &str,
    mut options: OutputOptions,
    cwd: Option<&Path>,
) -> Result<ScreenshotIpcRequest> {
    let tokens = split_shell_words(args).map_err(|err| CaptureError::Protocol(err.into()))?;
    let mut tokens = tokens.into_iter();
    let mut target = Vec::new();
    let mut seen = BTreeSet::new();
    while let Some(token) = tokens.next() {
        if token == "--" {
            target.extend(tokens);
            break;
        }
        if !token.starts_with("--") {
            target.push(token);
            continue;
        }
        let (name, inline) = token
            .split_once('=')
            .map_or((token.as_str(), None), |(name, value)| (name, Some(value)));
        let (on, key) = name
            .strip_prefix("--no-")
            .map_or((true, &name[2..]), |key| (false, key));
        let boolean = match key {
            "save-to-file" => Some(&mut options.save_to_file),
            "copy-to-clipboard" => Some(&mut options.copy_to_clipboard),
            "pipe-to-command" => Some(&mut options.pipe_to_command),
            "freeze-screen" => Some(&mut options.freeze_screen),
            "confirm-region" => Some(&mut options.confirm_region),
            "remember-last-region" => Some(&mut options.remember_last_region),
            "show-cursor" => Some(&mut options.show_cursor),
            "annotate" => Some(&mut options.annotate),
            "skip-annotate-on-copy-save" => Some(&mut options.skip_annotate_on_copy_save),
            "close-on-copy" => Some(&mut options.close_on_copy),
            "close-on-save" => Some(&mut options.close_on_save),
            "copy-on-close" => Some(&mut options.copy_on_close),
            "append-mode-suffix" => Some(&mut options.append_mode_suffix),
            "geom-only" => Some(&mut options.geom_only),
            _ => None,
        };
        if let Some(field) = boolean {
            if inline.is_some() || seen.contains(&(key.to_owned(), !on)) {
                return Err(CaptureError::Protocol(format!("conflicting flag {name}")));
            }
            seen.insert((key.to_owned(), on));
            *field = on;
            continue;
        }
        if !on
            || !matches!(
                key,
                "pipe-command"
                    | "directory"
                    | "filename-pattern"
                    | "format"
                    | "quality"
                    | "save-only"
            )
        {
            return Err(CaptureError::Protocol(format!("unknown option {name}")));
        }
        let value = inline
            .map(str::to_owned)
            .or_else(|| tokens.next())
            .ok_or_else(|| CaptureError::Protocol(format!("missing value for {name}")))?;
        match key {
            "pipe-command" => options.pipe_command = value,
            "directory" => {
                options.directory = if value.is_empty() {
                    PathBuf::new()
                } else {
                    resolve_path(&value, cwd)
                }
            }
            "filename-pattern" => options.filename_pattern = value,
            "format" => {
                options.format = match value.as_str() {
                    "png" => ScreenshotFormat::Png,
                    "jpg" | "jpeg" => ScreenshotFormat::Jpeg,
                    _ => return Err(CaptureError::Protocol(format!("invalid format {value}"))),
                }
            }
            "quality" => {
                options.quality = value
                    .parse::<u8>()
                    .ok()
                    .filter(|q| (1..=100).contains(q))
                    .ok_or_else(|| CaptureError::Protocol(format!("invalid quality {value}")))?
            }
            "save-only" => {
                if value.trim().is_empty() {
                    return Err(CaptureError::Protocol(format!("missing value for {name}")));
                }
                let resolved = resolve_path(&value, cwd);
                if resolved
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| {
                        e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg")
                    })
                {
                    options.format = ScreenshotFormat::Jpeg;
                }
                options.save_only_path = Some(resolved);
                options.save_to_file = true;
                options.copy_to_clipboard = false;
                options.pipe_to_command = false;
                options.annotate = false;
            }
            _ => return Err(CaptureError::Protocol(format!("unknown option {name}"))),
        }
    }
    Ok(ScreenshotIpcRequest {
        options,
        target: target.join(" "),
    })
}

#[derive(Clone, Debug)]
pub struct OutputGeometry {
    pub id: OutputId,
    pub name: String,
    pub rect: LogicalRect,
    pub density: (f64, f64),
}

impl From<&WaylandOutput> for OutputGeometry {
    fn from(out: &WaylandOutput) -> Self {
        let rect = LogicalRect {
            x: out.logical_x,
            y: out.logical_y,
            width: out.effective_logical_width(),
            height: out.effective_logical_height(),
        };
        let (w, h) = if Transform::from(out.effective_transform()).swaps_axes() {
            (out.height, out.width)
        } else {
            (out.width, out.height)
        };
        let fallback = f64::from(out.configured_scale());
        Self {
            id: out.id,
            name: out.connector_name.clone(),
            rect,
            density: (
                device_pixels_per_logical_unit(w, rect.width, fallback),
                device_pixels_per_logical_unit(h, rect.height, fallback),
            ),
        }
    }
}

pub fn desktop_bounds(outputs: &[OutputGeometry]) -> Option<LogicalRect> {
    let mut outputs = outputs
        .iter()
        .map(|out| out.rect)
        .filter(|r| r.width > 0 && r.height > 0);
    let first = outputs.next()?;
    Some(outputs.fold(first, |a, b| {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        LogicalRect {
            x,
            y,
            width: a.right().max(b.right()).saturating_sub(x),
            height: a.bottom().max(b.bottom()).saturating_sub(y),
        }
    }))
}

#[derive(Clone, Debug)]
pub struct CapturePiece {
    pub rect: LogicalRect,
    pub scale: (f64, f64),
    pub frame: ScreenshotImage,
}

pub fn compose_global_region(
    region: LogicalRect,
    mut pieces: Vec<CapturePiece>,
    show_cursor: bool,
) -> Result<ScreenshotImage> {
    if pieces.is_empty() || region.width <= 0 || region.height <= 0 {
        return Err(CaptureError::Geometry);
    }
    if pieces.len() == 1 {
        let mut frame = pieces.swap_remove(0).frame;
        if frame.image.width() == 0 || frame.image.height() == 0 {
            return Err(CaptureError::Geometry);
        }
        frame.select_cursor(show_cursor);
        return Ok(frame);
    }
    let ratios: Vec<_> = pieces
        .iter()
        .map(|p| RegionPieceRatio {
            crop: p.frame.image.dimensions(),
            scale: p.scale,
        })
        .collect();
    let scale = region_canvas_scale(&ratios);
    let (w, h) = region_canvas_size(region.width, region.height, &ratios);
    let mut image = canvas(w, h)?;
    let mut alternative = pieces
        .iter()
        .any(|p| p.frame.alternative.is_some())
        .then(|| canvas(w, h))
        .transpose()?;
    let cursor_status = if pieces
        .iter()
        .any(|p| p.frame.cursor_status == CursorToggleStatus::CaptureFailed)
    {
        CursorToggleStatus::CaptureFailed
    } else if pieces
        .iter()
        .any(|p| p.frame.cursor_status == CursorToggleStatus::Available)
    {
        CursorToggleStatus::Available
    } else {
        CursorToggleStatus::NotCaptured
    };
    for piece in pieces {
        if piece.frame.image.width() == 0 || piece.frame.image.height() == 0 {
            return Err(CaptureError::Geometry);
        }
        let x = f64::from(piece.rect.x) - f64::from(region.x);
        let y = f64::from(piece.rect.y) - f64::from(region.y);
        let (left, top) = ((x * scale).floor() as i64, (y * scale).floor() as i64);
        let width = ((x + f64::from(piece.rect.width)) * scale).ceil() as i64 - left;
        let height = ((y + f64::from(piece.rect.height)) * scale).ceil() as i64 - top;
        if width <= 0 || height <= 0 || width > i64::from(w) || height > i64::from(h) {
            return Err(CaptureError::Geometry);
        }
        let blit = |dst: &mut ScreencopyImage, show| {
            let src = piece.frame.with_cursor(show);
            if src.dimensions() == (width as u32, height as u32) {
                imageops::replace(dst, src, left, top);
            } else {
                let resized =
                    imageops::resize(src, width as u32, height as u32, FilterType::Triangle);
                imageops::replace(dst, &resized, left, top);
            }
        };
        blit(&mut image, show_cursor);
        if let Some(other) = alternative.as_mut() {
            blit(other, !show_cursor);
        }
    }
    Ok(ScreenshotImage {
        image,
        alternative,
        cursor_visible: show_cursor,
        cursor_status,
    })
}

pub trait DeliveryHost {
    fn copy(&mut self, mime: &str, bytes: &[u8]) -> Result<()>;
    fn pipe(&mut self, command: &str, png: Vec<u8>, path: Option<&Path>) -> Result<()>;
    fn saved(&mut self, path: &Path);
    fn error(&mut self, error: &CaptureError);
    fn capture_sound(&mut self);
}

#[derive(Debug, Default)]
pub struct DeliveryReport {
    pub saved: Option<PathBuf>,
    pub copied: bool,
    pub piped: bool,
    pub errors: Vec<CaptureError>,
}

impl DeliveryReport {
    pub fn delivered(&self) -> bool {
        self.saved.is_some() || self.copied || self.piped
    }
}

fn filename_stem(options: &OutputOptions, label: &str, timestamp: i64, suffix: u32) -> String {
    let pattern = if options.filename_pattern.is_empty() {
        "screenshot_%Y%m%d_%H%M%S"
    } else {
        &options.filename_pattern
    };
    let safe = |s: &str| {
        s.chars()
            .map(|c| {
                if c == '/' || c == '\\' || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect::<String>()
    };
    let mut stem = safe(&format_local_unix_time(timestamp, pattern));
    if stem.is_empty() || stem == "." || stem == ".." {
        stem = "screenshot".into();
    }
    if suffix > 0 {
        stem.push_str(&format!("-{suffix}"));
    }
    if options.append_mode_suffix && !label.is_empty() && label != "screenshot" {
        stem.push('-');
        stem.push_str(&safe(label));
    }
    stem
}

pub fn deliver(
    host: &mut impl DeliveryHost,
    image: ScreencopyImage,
    options: &OutputOptions,
    label: &str,
    timestamp: i64,
) -> Result<DeliveryReport> {
    let image = match options.backdrop.as_ref() {
        Some(style) => apply_screenshot_backdrop(&image, style)?,
        None => image,
    };
    let pipe = options.pipe_enabled();
    let mut png = Vec::new();
    if options.copy_to_clipboard
        || pipe
        || (options.save_to_file && options.format == ScreenshotFormat::Png)
    {
        encode(&image, ScreenshotFormat::Png, options.quality, &mut png)?;
    }
    let mut report = DeliveryReport::default();
    let dir = if options.directory.as_os_str().is_empty() {
        default_pictures_directory()
    } else {
        options.directory.clone()
    };
    let path = |suffix| {
        dir.join(format!(
            "{}.{}",
            filename_stem(options, label, timestamp, suffix),
            options.format.extension()
        ))
    };
    if options.save_to_file || options.save_only_path.is_some() {
        let save = (|| -> Result<PathBuf> {
            let mut jpeg = Vec::new();
            let bytes = if options.format == ScreenshotFormat::Png {
                if png.is_empty() {
                    encode(&image, ScreenshotFormat::Png, options.quality, &mut png)?;
                }
                &png
            } else {
                encode(&image, options.format, options.quality, &mut jpeg)?;
                &jpeg
            };
            if let Some(explicit) = options.save_only_path.as_ref() {
                if let Some(parent) = explicit.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)?;
                }
                let parent = explicit
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                let mut created = None;
                for _ in 0..64 {
                    let seq = SAVE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
                    let candidate =
                        parent.join(format!(".kaze-shot-{}-{seq}.tmp", std::process::id()));
                    match OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&candidate)
                    {
                        Ok(file) => {
                            created = Some((candidate, file));
                            break;
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(err) => return Err(err.into()),
                    }
                }
                let (tmp, mut file) = created.ok_or_else(|| {
                    CaptureError::Protocol("screenshot temporary file collision".into())
                })?;
                if let Err(err) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&tmp);
                    return Err(err.into());
                }
                drop(file);
                if let Err(err) = fs::rename(&tmp, explicit) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err.into());
                }
                return Ok(explicit.clone());
            }
            fs::create_dir_all(&dir)?;
            for suffix in 0..=10000 {
                let dest = path(suffix);
                match OpenOptions::new().write(true).create_new(true).open(&dest) {
                    Ok(mut file) => {
                        if let Err(err) = file.write_all(bytes) {
                            drop(file);
                            let _ = fs::remove_file(&dest);
                            return Err(err.into());
                        }
                        return Ok(dest);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(err) => return Err(err.into()),
                }
            }
            Err(CaptureError::Protocol(
                "screenshot filename collision limit reached".into(),
            ))
        })();
        match save {
            Ok(dest) => {
                host.saved(&dest);
                report.saved = Some(dest);
            }
            Err(err) => report.errors.push(err),
        }
    }
    if options.copy_to_clipboard {
        match host.copy(ScreenshotFormat::Png.mime(), &png) {
            Ok(()) => report.copied = true,
            Err(err) => report.errors.push(err),
        }
    }
    if pipe {
        let proposed = path(0);
        match host.pipe(
            &options.pipe_command,
            png,
            Some(report.saved.as_deref().unwrap_or(&proposed)),
        ) {
            Ok(()) => report.piped = true,
            Err(err) => report.errors.push(err),
        }
    }
    if !report.delivered() && report.errors.is_empty() {
        report.errors.push(CaptureError::Protocol(
            "no screenshot output enabled".into(),
        ));
    }
    for err in &report.errors {
        host.error(err);
    }
    Ok(report)
}

#[derive(Clone, Debug)]
pub enum CaptureTarget {
    Preferred,
    Output(OutputId),
    AllOutputs,
    Region(LogicalRect),
    Window(String),
}

#[derive(Clone, Debug)]
pub struct ScreenshotJob {
    pub target: CaptureTarget,
    pub options: OutputOptions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreezeTarget {
    Region,
    Fullscreen,
    Annotation,
    ColorPicker,
}

pub enum InteractiveCapture {
    Region {
        overlay: ScreenshotRegionOverlay,
        frames: Vec<FrozenScreenshot>,
        options: OutputOptions,
    },
    Annotation {
        editor: Box<AnnotationOverlay>,
        options: OutputOptions,
        label: String,
    },
    ColorPicker(ColorPickerOverlay),
}

pub enum CaptureOutcome {
    Delivered(DeliveryReport),
    Annotate(Box<InteractiveCapture>),
}

pub struct ScreenshotService<B, H> {
    pub backend: B,
    pub host: H,
    pub remembered_region: Option<LogicalRect>,
    pub tools: AnnotationToolState,
    pub backdrop: ScreenshotBackdropSettings,
    outputs: Vec<OutputGeometry>,
    preferred: Option<OutputId>,
    queue: VecDeque<ScreenshotJob>,
}

impl<B: CaptureBackend, H: DeliveryHost> ScreenshotService<B, H> {
    pub fn new(backend: B, host: H) -> Self {
        Self {
            backend,
            host,
            remembered_region: None,
            tools: AnnotationToolState::default(),
            backdrop: ScreenshotBackdropSettings::default(),
            outputs: Vec::new(),
            preferred: None,
            queue: VecDeque::new(),
        }
    }
    pub fn synchronize(&mut self, wayland: &WaylandConnection) {
        self.set_outputs(
            wayland
                .outputs()
                .iter()
                .filter(|out| out.has_usable_geometry())
                .map(OutputGeometry::from)
                .collect(),
            wayland.last_pointer_output(),
        );
    }
    pub fn set_outputs(&mut self, outputs: Vec<OutputGeometry>, preferred: Option<OutputId>) {
        self.outputs = outputs;
        self.preferred = preferred;
    }
    pub fn enqueue(&mut self, job: ScreenshotJob) {
        self.queue.push_back(job);
    }
    pub fn cancel_queue(&mut self) {
        self.queue.clear();
    }
    pub fn run_next(&mut self) -> Result<Option<CaptureOutcome>> {
        self.queue.pop_front().map(|job| self.run(job)).transpose()
    }
    fn preferred(&self) -> Result<&OutputGeometry> {
        self.preferred
            .and_then(|id| self.outputs.iter().find(|o| o.id == id))
            .or_else(|| self.outputs.first())
            .ok_or(CaptureError::Unavailable)
    }
    fn output(&self, id: OutputId) -> Result<&OutputGeometry> {
        self.outputs
            .iter()
            .find(|out| out.id == id)
            .ok_or(CaptureError::Unavailable)
    }
    fn frame(
        &mut self,
        out: &OutputGeometry,
        options: &OutputOptions,
        retain_cursor: bool,
        region: Option<LogicalRect>,
    ) -> Result<ScreenshotImage> {
        capture(
            &mut self.backend,
            CaptureRequest {
                output: out.id,
                logical_size: (out.rect.width, out.rect.height),
                region,
                show_cursor: options.show_cursor,
                retain_cursor,
                deadline: Instant::now() + Duration::from_secs(1),
            },
        )
    }
    fn collect(&mut self, options: &OutputOptions) -> Result<Vec<FrozenScreenshot>> {
        if self.outputs.is_empty() {
            return Err(CaptureError::Unavailable);
        }
        self.outputs
            .clone()
            .iter()
            .map(|out| {
                Ok(FrozenScreenshot {
                    output: out.id,
                    image: self.frame(out, options, true, None)?,
                })
            })
            .collect()
    }
    pub fn begin_interactive(
        &mut self,
        target: FreezeTarget,
        options: OutputOptions,
    ) -> Result<InteractiveCapture> {
        let desktop = desktop_bounds(&self.outputs).ok_or(CaptureError::Unavailable)?;
        let frames = if options.freeze_screen || target == FreezeTarget::ColorPicker {
            self.collect(&options)?
        } else {
            Vec::new()
        };
        match target {
            FreezeTarget::ColorPicker => Ok(InteractiveCapture::ColorPicker(
                ColorPickerOverlay::new(frames, self.preferred),
            )),
            FreezeTarget::Region | FreezeTarget::Fullscreen => {
                let remembered = if options.remember_last_region {
                    self.remembered_region
                } else {
                    None
                };
                Ok(InteractiveCapture::Region {
                    overlay: ScreenshotRegionOverlay::new(
                        desktop,
                        remembered,
                        options.confirm_region,
                        target == FreezeTarget::Fullscreen,
                    ),
                    frames,
                    options,
                })
            }
            FreezeTarget::Annotation => {
                let target = self.preferred()?;
                let background = frames
                    .into_iter()
                    .find(|frame| frame.output == target.id)
                    .map(|frame| frame.image);
                let mode = if background.is_some() {
                    AnnotationMode::Frozen
                } else {
                    AnnotationMode::Live
                };
                let mut editor = AnnotationOverlay::new(
                    mode,
                    (target.rect.width.into(), target.rect.height.into()),
                    background,
                    target.rect.as_rect(),
                );
                editor.tools = self.tools.clone();
                editor.backdrop = self.backdrop.clone();
                Ok(InteractiveCapture::Annotation {
                    editor: Box::new(editor),
                    options,
                    label: "annotate".into(),
                })
            }
        }
    }
    pub fn open_file(&self, path: &Path, options: OutputOptions) -> Result<InteractiveCapture> {
        let mut open_opts = OpenOptions::new();
        open_opts.read(true);
        #[cfg(unix)]
        open_opts.custom_flags(libc::O_NONBLOCK);
        let file = open_opts.open(path)?;
        let opened_meta = file.metadata()?;
        if !opened_meta.is_file() || opened_meta.len() > MAX_OPEN_IMAGE_FILE_BYTES {
            return Err(CaptureError::Geometry);
        }
        let mut reader = ImageReader::new(BufReader::new(file));
        if let Ok(format) = image::ImageFormat::from_path(path) {
            reader.set_format(format);
        }
        let mut reader = reader.with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_OPEN_IMAGE_DIM);
        limits.max_image_height = Some(MAX_OPEN_IMAGE_DIM);
        limits.max_alloc = Some(MAX_OPEN_IMAGE_ALLOC_BYTES);
        reader.limits(limits);
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation().ok();
        let mut decoded = image::DynamicImage::from_decoder(decoder)?;
        if let Some(orientation) = orientation {
            decoded.apply_orientation(orientation);
        }
        let image = decoded.into_rgba8();
        if image.width() == 0 || image.height() == 0 {
            return Err(CaptureError::Geometry);
        }
        let label = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_owned();
        self.image_editor(
            ScreenshotImage {
                image,
                ..Default::default()
            },
            options,
            label,
        )
    }
    fn image_editor(
        &self,
        frame: ScreenshotImage,
        options: OutputOptions,
        label: String,
    ) -> Result<InteractiveCapture> {
        let dims = (frame.image.width().into(), frame.image.height().into());
        let viewport = self.preferred().map_or(
            AnnotationRect {
                x: 0.0,
                y: 0.0,
                width: dims.0,
                height: dims.1,
            },
            |out| out.rect.as_rect(),
        );
        let mut editor = AnnotationOverlay::new(AnnotationMode::Image, dims, Some(frame), viewport);
        editor.tools = self.tools.clone();
        editor.backdrop = self.backdrop.clone();
        Ok(InteractiveCapture::Annotation {
            editor: Box::new(editor),
            options,
            label,
        })
    }
    pub fn deliver_color(&mut self, color: PickedColor) -> Result<()> {
        self.host
            .copy("text/plain;charset=utf-8", color.hex().as_bytes())
    }
    pub fn finish_region(
        &mut self,
        outcome: RegionOutcome,
        frames: Vec<FrozenScreenshot>,
        mut options: OutputOptions,
    ) -> Result<Option<CaptureOutcome>> {
        let target = match outcome {
            RegionOutcome::Cancelled(region) => {
                if options.remember_last_region && region.is_some() {
                    self.remembered_region = region;
                }
                return Ok(None);
            }
            RegionOutcome::Fullscreen(id) => CaptureTarget::Output(id),
            RegionOutcome::Selected(region, action) => {
                options.confirm_action(action);
                CaptureTarget::Region(region)
            }
        };
        self.run_with_frames(ScreenshotJob { target, options }, &frames)
            .map(Some)
    }
    pub fn run(&mut self, job: ScreenshotJob) -> Result<CaptureOutcome> {
        self.run_with_frames(job, &[])
    }
    fn run_with_frames(
        &mut self,
        job: ScreenshotJob,
        frames: &[FrozenScreenshot],
    ) -> Result<CaptureOutcome> {
        let ScreenshotJob { target, options } = job;
        let frozen = |id| {
            frames
                .iter()
                .find(|frame| frame.output == id)
                .map(|frame| frame.image.clone())
        };
        let (mut image, label) = match target {
            CaptureTarget::Preferred | CaptureTarget::Output(_) => {
                let out = match target {
                    CaptureTarget::Output(id) => self.output(id)?,
                    _ => self.preferred()?,
                }
                .clone();
                let frame = match frozen(out.id) {
                    Some(im) => im,
                    None => self.frame(&out, &options, options.annotate, None)?,
                };
                (frame, "fullscreen")
            }
            CaptureTarget::Window(handle) => (
                ScreenshotImage {
                    image: self
                        .backend
                        .toplevel_frame(&handle, Instant::now() + Duration::from_secs(1))?,
                    ..Default::default()
                },
                "window",
            ),
            CaptureTarget::AllOutputs => {
                let desktop = desktop_bounds(&self.outputs).ok_or(CaptureError::Unavailable)?;
                let mut pieces = Vec::new();
                for out in self.outputs.clone() {
                    if out.rect.width <= 0 || out.rect.height <= 0 {
                        continue;
                    }
                    let frame = match frozen(out.id) {
                        Some(im) => im,
                        None => self.frame(&out, &options, options.annotate, None)?,
                    };
                    let scale = (
                        f64::from(frame.image.width()) / f64::from(out.rect.width),
                        f64::from(frame.image.height()) / f64::from(out.rect.height),
                    );
                    pieces.push(CapturePiece {
                        rect: out.rect,
                        scale,
                        frame,
                    });
                }
                (
                    compose_global_region(desktop, pieces, options.show_cursor)?,
                    "all",
                )
            }
            CaptureTarget::Region(region) => {
                let mut pieces = Vec::new();
                for out in self.outputs.clone() {
                    let Some(rect) = region.intersection(out.rect) else {
                        continue;
                    };
                    let local = LogicalRect {
                        x: rect.x.saturating_sub(out.rect.x),
                        y: rect.y.saturating_sub(out.rect.y),
                        ..rect
                    };
                    let frame = match frozen(out.id) {
                        Some(im) => {
                            crop_screenshot_image(&im, (out.rect.width, out.rect.height), local)?
                        }
                        None => self.frame(&out, &options, options.annotate, Some(local))?,
                    };
                    pieces.push(CapturePiece {
                        rect,
                        scale: out.density,
                        frame,
                    });
                }
                let image = compose_global_region(region, pieces, options.show_cursor)?;
                if options.remember_last_region {
                    self.remembered_region = Some(region);
                }
                (image, "region")
            }
        };
        image.select_cursor(options.show_cursor);
        self.host.capture_sound();
        if options.annotate {
            Ok(CaptureOutcome::Annotate(Box::new(self.image_editor(
                image,
                options,
                label.into(),
            )?)))
        } else {
            Ok(CaptureOutcome::Delivered(deliver(
                &mut self.host,
                image.image,
                &options,
                label,
                now_unix(),
            )?))
        }
    }
    pub fn annotation_delivery(
        &mut self,
        action: AnnotationExport,
        image: ScreencopyImage,
        original: &OutputOptions,
        label: &str,
    ) -> Result<(DeliveryReport, bool)> {
        let mut options = original.clone();
        let close = match action {
            AnnotationExport::Copy => {
                options.confirm_action(ConfirmAction::ForceClipboard);
                options.close_on_copy
            }
            AnnotationExport::Save => {
                options.confirm_action(ConfirmAction::ForceSave);
                options.close_on_save
            }
            AnnotationExport::Done => true,
        };
        let report = deliver(&mut self.host, image, &options, label, now_unix())?;
        let close = close && report.delivered();
        Ok((report, close))
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs() as i64)
}
