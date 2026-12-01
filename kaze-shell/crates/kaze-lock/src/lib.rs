#![deny(clippy::unwrap_used)]

pub mod auth_view;
pub mod fprintd;
pub mod pam;

pub use auth_view::mask_password;
use auth_view::{paint_auth, AuthView};

use calloop::channel::{self, Sender as CalloopSender};
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use fprintd::{spawn_fprintd_listener, FingerprintEvent};
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, RgbaImage};
use kaze_core::config::{InputKeybindsConfig, LockscreenConfig};
use kaze_core::design::{BackgroundRole, ColorRole, DesignTokens, ThemeSeed};
use kaze_core::greeter::{AuthPresentation, AUTH_PRESENTATION_LIMIT};
use kaze_core::text_input::{TextInputOutcome, TextInputState};
use kaze_core::{
    t, Anchor, AppState, CanvasWidget, ClockTime, Color, Config, CornerRadii, EdgeInsets, I18nKey,
    KeyEvent, KeyModifiers, KeyboardMode, Layer, PaintCmd, Rect, SurfaceSpec,
};
use kaze_ext_canvas::{render_lockscreen_widgets, ImageCache};
use kaze_ui::buffer::BufferLayout;
use kaze_ui::primitives;
use kaze_ui::render::Renderer;
use pam::{authenticate, current_username, PamOutcome};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::backend::ObjectId;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{
    delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent as SctkKeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::session_lock::{
    SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
    SessionLockSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_keyboard, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_session_lock, delegate_shm,
};
use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use zeroize::Zeroizing;

pub const LOCK_COMMITTED: &[u8] = b"LOCKED_FRAME_COMMITTED\n";
const SHAKE_DURATION: Duration = Duration::from_millis(400);
const SHAKE_TICK: Duration = Duration::from_millis(16);

pub fn send_auth_presentation(mut sock: &UnixStream, presentation: &AuthPresentation) {
    if let Some(payload) = presentation.encode() {
        let _ = sock.write_all(&payload);
    }
}

fn recv_auth_presentation(sock: &UnixStream) -> Option<AuthPresentation> {
    let mut bytes = [0u8; AUTH_PRESENTATION_LIMIT + 1];
    let read = unsafe {
        libc::recv(
            sock.as_raw_fd(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            libc::MSG_DONTWAIT,
        )
    };
    let read = usize::try_from(read).ok()?;
    if read == 0 || read > AUTH_PRESENTATION_LIMIT {
        return None;
    }
    AuthPresentation::decode(&bytes[..read])
}

#[derive(Debug)]
pub struct LockWorkerConfig {
    pub ipc: Option<UnixStream>,
    pub pam_service: String,
    pub fprintd: bool,
    pub grace_secs: u64,
    pub media_controls: bool,
    pub media_keys: bool,
    pub blur: bool,
    pub background_color: String,
    pub wallpaper_path: Option<PathBuf>,
    pub username: String,
    pub real_name: String,
    pub avatar_path: Option<PathBuf>,
    pub font: String,
    pub sans_font: String,
    pub clock_font: String,
    pub font_scale: f32,
    pub high_contrast: bool,
    pub canvas_widgets: Vec<CanvasWidget>,
    pub canvas_theme: kaze_core::config::ThemeConfig,
    pub canvas_primary: Option<String>,
    pub canvas_monitor_ids: HashMap<String, String>,
}

impl Default for LockWorkerConfig {
    fn default() -> Self {
        Self {
            ipc: None,
            pam_service: "kaze-shell".to_string(),
            fprintd: true,
            grace_secs: 0,
            media_controls: true,
            media_keys: true,
            blur: true,
            background_color: "#1f1f28".to_string(),
            wallpaper_path: None,
            username: current_username(),
            real_name: String::new(),
            avatar_path: None,
            font: "CaskaydiaCove Nerd Font".to_string(),
            sans_font: "Rubik".to_string(),
            clock_font: "Rubik".to_string(),
            font_scale: 1.0,
            high_contrast: false,
            canvas_widgets: Vec::new(),
            canvas_theme: Default::default(),
            canvas_primary: None,
            canvas_monitor_ids: HashMap::new(),
        }
    }
}

enum LockAsyncMsg {
    PamRejected,
    PamResult(PamOutcome),
    Fingerprint(FingerprintEvent),
    Assets(Option<RgbaImage>, Option<(u32, Arc<[u8]>)>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PasswordAttempt {
    Idle,
    Authenticating,
    Rejected { retry: bool },
}

struct LockOutputSurface {
    fractional: Option<FractionalSurface>,
    lock_surface: SessionLockSurface,
    pool: SlotPool,
    logical_w: u32,
    logical_h: u32,
    scale: i32,
    configured: bool,
    dirty: bool,
}

struct FractionalSurface {
    viewport: WpViewport,
    scale: WpFractionalScaleV1,
    preferred: Option<u32>,
}

impl Drop for FractionalSurface {
    fn drop(&mut self) {
        self.scale.destroy();
        self.viewport.destroy();
    }
}

fn lock_buffer_layout(
    logical: (u32, u32),
    integer_scale: i32,
    viewport_scale: Option<Option<u32>>,
) -> Option<BufferLayout> {
    match viewport_scale {
        Some(preferred) => BufferLayout::viewport(logical, integer_scale, preferred),
        None => BufferLayout::integer(logical, integer_scale),
    }
}

struct LockKeyboard {
    proxy: wl_keyboard::WlKeyboard,
    modifiers: KeyModifiers,
}

#[derive(Clone)]
struct CachedWallpaper {
    width: u32,
    height: u32,
    rgba_premul: Arc<[u8]>,
}

pub fn compute_shake_offset(elapsed_secs: f32) -> f32 {
    if !elapsed_secs.is_finite()
        || elapsed_secs < 0.0
        || elapsed_secs >= SHAKE_DURATION.as_secs_f32()
    {
        return 0.0;
    }
    (elapsed_secs * std::f32::consts::TAU / 0.15).cos()
        * (-elapsed_secs * 4.5).exp()
        * 32.0
        * (1.0 - elapsed_secs / SHAKE_DURATION.as_secs_f32()).min(0.2)
        / 0.2
}

pub fn is_within_grace(locked_at: Instant, now: Instant, grace_secs: u64) -> bool {
    grace_secs > 0 && now.saturating_duration_since(locked_at) < Duration::from_secs(grace_secs)
}

fn prepare_blurred_base(path: &Path, blur: bool) -> Option<RgbaImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let decoded = reader.decode().ok()?;
    let (w, h) = (decoded.width().max(1), decoded.height().max(1));
    let work_w = if blur { w.min(480) } else { w.min(1920) };
    let work_h = ((u64::from(h) * u64::from(work_w)) / u64::from(w)).max(1) as u32;
    let mut img = DynamicImage::ImageRgba8(decoded.to_rgba8())
        .resize_exact(work_w, work_h, FilterType::Triangle)
        .to_rgba8();

    if blur {
        box_blur_rgba(&mut img, 8);
        box_blur_rgba(&mut img, 8);
    }
    // Slight scrim darkening for crisp card contrast.
    for px in img.as_mut().as_chunks_mut::<4>().0 {
        px[0] = ((u16::from(px[0]) * 145) >> 8) as u8;
        px[1] = ((u16::from(px[1]) * 145) >> 8) as u8;
        px[2] = ((u16::from(px[2]) * 145) >> 8) as u8;
        px[3] = 255;
    }
    Some(img)
}

fn box_blur_rgba(img: &mut RgbaImage, radius: usize) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w < 2 || h < 2 || radius == 0 {
        return;
    }
    let src = img.as_raw().clone();
    let mut tmp = vec![0u8; src.len()];
    let div = (radius * 2 + 1) as u32;

    // Horizontal pass
    for y in 0..h {
        let row_off = y * w * 4;
        for x in 0..w {
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            let left = x as isize - radius as isize;
            let right = x as isize + radius as isize;
            for sx in left..=right {
                let cx = sx.clamp(x0 as isize, x1 as isize) as usize;
                let idx = row_off + cx * 4;
                r += u32::from(src[idx]);
                g += u32::from(src[idx + 1]);
                b += u32::from(src[idx + 2]);
            }
            let out = row_off + x * 4;
            tmp[out] = (r / div) as u8;
            tmp[out + 1] = (g / div) as u8;
            tmp[out + 2] = (b / div) as u8;
            tmp[out + 3] = 255;
        }
    }

    // Vertical pass
    let dst = img.as_mut();
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        let top = y as isize - radius as isize;
        let bot = y as isize + radius as isize;
        for x in 0..w {
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            for sy in top..=bot {
                let cy = sy.clamp(y0 as isize, y1 as isize) as usize;
                let idx = (cy * w + x) * 4;
                r += u32::from(tmp[idx]);
                g += u32::from(tmp[idx + 1]);
                b += u32::from(tmp[idx + 2]);
            }
            let out = (y * w + x) * 4;
            dst[out] = (r / div) as u8;
            dst[out + 1] = (g / div) as u8;
            dst[out + 2] = (b / div) as u8;
            dst[out + 3] = 255;
        }
    }
}

fn cover_scale_premul(base: &RgbaImage, out_w: u32, out_h: u32) -> Arc<[u8]> {
    let (bw, bh) = base.dimensions();
    // Crop before scaling so a portrait output never needs a huge off-screen landscape buffer.
    let w = (u64::from(bh) * u64::from(out_w) / u64::from(out_h)).clamp(1, u64::from(bw)) as u32;
    let h = (u64::from(bw) * u64::from(out_h) / u64::from(out_w)).clamp(1, u64::from(bh)) as u32;
    let crop = image::imageops::crop_imm(base, (bw - w) / 2, (bh - h) / 2, w, h);
    image::imageops::resize(&*crop, out_w, out_h, FilterType::Triangle)
        .into_raw()
        .into()
}

pub fn load_circular_avatar(path: &Path, size: u32) -> Option<Arc<[u8]>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    let decoded = reader.decode().ok()?;
    let resized = decoded
        .resize_to_fill(size, size, FilterType::Triangle)
        .to_rgba8();
    let mut raw = resized.into_raw();
    let half = size as f32 * 0.5;
    let r2 = half * half;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - half;
            let dy = y as f32 + 0.5 - half;
            let idx = ((y * size + x) as usize) * 4;
            if dx * dx + dy * dy > r2 {
                raw[idx] = 0;
                raw[idx + 1] = 0;
                raw[idx + 2] = 0;
                raw[idx + 3] = 0;
            } else {
                let a = u16::from(raw[idx + 3]);
                raw[idx] = ((u16::from(raw[idx]) * a) / 255) as u8;
                raw[idx + 1] = ((u16::from(raw[idx + 1]) * a) / 255) as u8;
                raw[idx + 2] = ((u16::from(raw[idx + 2]) * a) / 255) as u8;
            }
        }
    }
    Some(Arc::<[u8]>::from(raw))
}

fn media_command(keysym: Keysym) -> Option<(&'static str, &'static [&'static str])> {
    Some(match keysym {
        Keysym::XF86_AudioPlay => ("playerctl", &["play-pause"]),
        Keysym::XF86_AudioPause => ("playerctl", &["pause"]),
        Keysym::XF86_AudioStop => ("playerctl", &["stop"]),
        Keysym::XF86_AudioPrev => ("playerctl", &["previous"]),
        Keysym::XF86_AudioNext => ("playerctl", &["next"]),
        Keysym::XF86_AudioLowerVolume => ("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "5%-"]),
        Keysym::XF86_AudioMute => ("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]),
        Keysym::XF86_AudioRaiseVolume => ("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "5%+"]),
        Keysym::XF86_AudioMicMute => ("wpctl", &["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]),
        _ => return None,
    })
}

struct LockWorkerState {
    cfg: LockWorkerConfig,
    design: DesignTokens,
    bg_color: Color,
    wallpaper_base: Option<RgbaImage>,
    wallpaper_cache: HashMap<(u32, u32), CachedWallpaper>,
    avatar_premul: Option<(u32, Arc<[u8]>)>,
    initials: String,
    registry_state: RegistryState,
    compositor_state: CompositorState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    session_lock_state: SessionLockState,
    session_lock: Option<SessionLock>,
    fractional_globals: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    locked_at: Option<Instant>,
    unlock_pending: bool,
    outputs: HashMap<ObjectId, wl_output::WlOutput>,
    lock_surfaces: HashMap<ObjectId, LockOutputSurface>,
    keyboards: HashMap<ObjectId, LockKeyboard>,
    shake_started: Option<Instant>,
    pointer: Option<wl_pointer::WlPointer>,
    pointer_pos: Option<(f64, f64)>,
    media_children: Vec<Child>,
    caps_lock: bool,
    layout_idx: u32,
    input: TextInputState,
    keybinds: InputKeybindsConfig,
    password_attempt: PasswordAttempt,
    error_message: Option<String>,
    clock: ClockTime,
    canvas_cache: ImageCache,
    canvas_state: AppState,
    renderer: Renderer,
    async_tx: CalloopSender<LockAsyncMsg>,
    cancel_fprintd: Arc<AtomicBool>,
    finished: bool,
}

impl LockWorkerState {
    fn in_grace(&self) -> bool {
        !self.finished
            && self
                .locked_at
                .is_some_and(|at| is_within_grace(at, Instant::now(), self.cfg.grace_secs))
    }

    fn ensure_surfaces(&mut self, qh: &QueueHandle<Self>) {
        let Some(ref lock) = self.session_lock else {
            return;
        };
        for (oid, wl_output) in &self.outputs {
            if self.lock_surfaces.contains_key(oid) {
                continue;
            }
            let Ok(pool) = SlotPool::new(4, &self.shm) else {
                eprintln!("kaze-lock: could not allocate a lock surface pool");
                continue;
            };
            let surface = self.compositor_state.create_surface(qh);
            let fractional = self
                .fractional_globals
                .as_ref()
                .map(|(manager, viewporter)| FractionalSurface {
                    scale: manager.get_fractional_scale(&surface, qh, oid.clone()),
                    viewport: viewporter.get_viewport(&surface, qh, ()),
                    preferred: None,
                });
            let lock_surface = lock.create_lock_surface(surface, wl_output, qh);
            let scale = self
                .output_state
                .info(wl_output)
                .map_or(1, |info| info.scale_factor.max(1));
            self.lock_surfaces.insert(
                oid.clone(),
                LockOutputSurface {
                    fractional,
                    lock_surface,
                    pool,
                    logical_w: 0,
                    logical_h: 0,
                    scale,
                    configured: false,
                    dirty: true,
                },
            );
        }
    }

    fn mark_all_dirty(&mut self) {
        for s in self.lock_surfaces.values_mut() {
            s.dirty = true;
        }
    }

    fn build_spec(
        &mut self,
        (logical_w, logical_h): (u32, u32),
        (px_w, px_h): (u32, u32),
        monitor_id: &str,
        output_name: &str,
        is_primary: bool,
        shake_dx: f32,
    ) -> SurfaceSpec {
        let lw = logical_w as f32;
        let lh = logical_h as f32;
        let mut commands = Vec::new();

        if let Some(base) = self
            .wallpaper_base
            .as_ref()
            .filter(|_| output_name != "kaze-share")
        {
            let key = (px_w, px_h);
            let cached = self
                .wallpaper_cache
                .entry(key)
                .or_insert_with(|| CachedWallpaper {
                    width: px_w,
                    height: px_h,
                    rgba_premul: cover_scale_premul(base, px_w, px_h),
                })
                .clone();
            commands.push(PaintCmd::Image {
                rect: Rect::new(0.0, 0.0, lw, lh),
                width: cached.width,
                height: cached.height,
                rgba_premul: cached.rgba_premul,
            });
            primitives::draw_frame(
                &mut commands,
                Rect::new(0.0, 0.0, lw, lh),
                CornerRadii::default(),
                self.design
                    .color(ColorRole::Background(BackgroundRole::Scrim)),
                Color::TRANSPARENT,
                0,
                Color::TRANSPARENT,
            );
        }

        if !self.cfg.canvas_widgets.is_empty() && output_name != "kaze-share" {
            self.canvas_state.clock = self.clock;
            let widget_cmds = render_lockscreen_widgets(
                &self.cfg.canvas_widgets,
                &self.canvas_state,
                monitor_id,
                output_name,
                is_primary,
                &mut self.canvas_cache,
            );
            commands.extend(widget_cmds);
        }

        let display_name = if self.cfg.real_name.trim().is_empty() {
            &self.cfg.username
        } else {
            &self.cfg.real_name
        };
        let placeholder = if self.password_attempt == PasswordAttempt::Authenticating {
            t(I18nKey::LockUnlocking)
        } else {
            t(I18nKey::LockPasswordPlaceholder)
        };
        let mut flags = self.error_message.iter().cloned().collect::<Vec<_>>();
        if self.layout_idx > 0 {
            flags.push(format!("Layout #{}", self.layout_idx + 1));
        }
        if self.cfg.fprintd && self.error_message.is_none() {
            flags.push("PAM / Fingerprint".to_string());
        }
        let status_text = flags.join(" | ");
        paint_auth(
            &mut commands,
            AuthView {
                width: lw,
                height: lh,
                top_reserve: 0.0,
                bottom_reserve: 0.0,
                dx: shake_dx,
                clock: self.clock,
                display_name,
                initials: &self.initials,
                avatar: self.avatar_premul.as_ref(),
                input: &self.input,
                placeholder,
                message: &status_text,
                error: self.error_message.is_some(),
                badge: self.caps_lock.then(|| t(I18nKey::PolkitCapsLock)),
                waiting: self.password_attempt == PasswordAttempt::Authenticating,
                design: &self.design,
            },
        );

        SurfaceSpec {
            id: "lock:screen".into(),
            namespace: "kaze-lock".into(),
            output: None,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardMode::Exclusive,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: -1,
            width: logical_w,
            height: logical_h,
            margin: EdgeInsets::default(),
            corner_radius: 0.0,
            background: self.bg_color,
            border_color: Color::TRANSPARENT,
            border_width: 0.0,
            commands,
            hit_targets: Vec::new(),
            animating: false,
            input_regions: None,
            ime_cursor_rect: None,
            track_pointer_motion: false,
        }
    }

    fn redraw_dirty(&mut self, conn: &Connection) {
        let primary = (!self.cfg.canvas_widgets.is_empty())
            .then(|| {
                let names = self
                    .outputs
                    .values()
                    .filter_map(|output| self.output_state.info(output)?.name)
                    .filter(|name| name != "kaze-share");
                self.cfg
                    .canvas_primary
                    .as_ref()
                    .filter(|name| names.clone().any(|output| &output == *name))
                    .cloned()
                    .or_else(|| names.min())
            })
            .flatten();
        let keys: Vec<(ObjectId, String, String, bool)> = self
            .outputs
            .iter()
            .enumerate()
            .filter_map(|(idx, (oid, wl_out))| {
                let s = self.lock_surfaces.get(oid)?;
                if !(s.configured && s.dirty) {
                    return None;
                }
                let info = self.output_state.info(wl_out);
                let out_name = info
                    .as_ref()
                    .and_then(|i| i.name.clone())
                    .unwrap_or_else(|| format!("out-{idx}"));
                let mid = self
                    .cfg
                    .canvas_monitor_ids
                    .get(&out_name)
                    .cloned()
                    .unwrap_or_else(|| out_name.clone());
                let is_primary = primary.as_ref() == Some(&out_name);
                Some((oid.clone(), mid, out_name, is_primary))
            })
            .collect();
        if keys.is_empty() {
            return;
        }
        for (oid, mid, out_name, is_primary) in keys {
            let Some(s) = self.lock_surfaces.get(&oid) else {
                continue;
            };
            let logical_size = (s.logical_w, s.logical_h);
            let Some(layout) = lock_buffer_layout(
                logical_size,
                s.scale,
                s.fractional.as_ref().map(|f| f.preferred),
            ) else {
                continue;
            };
            let (width, height) = (layout.pixels.0 as i32, layout.pixels.1 as i32);
            let now = Instant::now();
            let elapsed = self
                .shake_started
                .map(|start| now.saturating_duration_since(start));
            let dx = elapsed.map_or(0.0, |elapsed| compute_shake_offset(elapsed.as_secs_f32()));
            let spec =
                self.build_spec(logical_size, layout.pixels, &mid, &out_name, is_primary, dx);
            let Some(s) = self.lock_surfaces.get_mut(&oid) else {
                continue;
            };
            let Ok((buf, canvas)) =
                s.pool
                    .create_buffer(width, height, layout.stride, wl_shm::Format::Argb8888)
            else {
                eprintln!("kaze-lock: could not allocate buffer for {out_name} ({width}x{height})");
                continue;
            };
            self.renderer.render_spec_layout(&spec, layout, canvas);
            let wl_surf = s.lock_surface.wl_surface();
            if let Some((fractional, (w, h))) = s.fractional.as_ref().zip(layout.destination) {
                fractional.viewport.set_destination(w, h);
            }
            // Keep the buffer upright; the compositor applies its output transform.
            wl_surf.set_buffer_scale(layout.buffer_scale);
            if let Err(err) = buf.attach_to(wl_surf) {
                eprintln!("kaze-lock: could not attach buffer for {out_name}: {err}");
                continue;
            }
            wl_surf.damage_buffer(0, 0, width, height);
            wl_surf.commit();
            s.dirty = false;
        }
        let _ = conn.flush();
    }

    fn advance_shake(&mut self, started: Instant, now: Instant) -> TimeoutAction {
        if self.shake_started != Some(started) {
            return TimeoutAction::Drop;
        }
        self.mark_all_dirty();
        if now >= started + SHAKE_DURATION {
            self.shake_started = None;
            return TimeoutAction::Drop;
        }
        TimeoutAction::ToInstant((now + SHAKE_TICK).min(started + SHAKE_DURATION))
    }

    fn show_rejection(&mut self, msg: String, handle: &calloop::LoopHandle<'static, Self>) {
        self.input.clear();
        self.error_message = Some(msg);
        let started = Instant::now();
        self.shake_started = Some(started);
        self.mark_all_dirty();
        // Session-lock surfaces do not reliably receive frame callbacks.
        if handle
            .insert_source(Timer::from_duration(SHAKE_TICK), move |_, _, st| {
                st.advance_shake(started, Instant::now())
            })
            .is_err()
        {
            self.shake_started = None;
        }
    }

    fn submit_password(&mut self) {
        if self.unlock_pending || self.input.text.is_empty() {
            return;
        }
        match self.password_attempt {
            PasswordAttempt::Idle => self.password_attempt = PasswordAttempt::Authenticating,
            PasswordAttempt::Authenticating => return,
            PasswordAttempt::Rejected { .. } => {
                self.password_attempt = PasswordAttempt::Rejected { retry: true };
                return;
            }
        }
        self.error_message = None;
        let pw = Zeroizing::new(std::mem::take(&mut self.input.text));
        self.input.clear();
        self.mark_all_dirty();

        let service = self.cfg.pam_service.clone();
        let username = self.cfg.username.clone();
        let tx = self.async_tx.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("kaze-pam".to_string())
            .spawn(move || {
                let outcome = authenticate(&service, &username, pw, &|| {
                    let _ = tx.send(LockAsyncMsg::PamRejected);
                });
                let _ = tx.send(LockAsyncMsg::PamResult(outcome));
            })
        {
            self.password_attempt = PasswordAttempt::Idle;
            self.error_message = Some(format!("Unable to start PAM: {err}"));
        }
    }

    fn trigger_unlock(&mut self) {
        self.cancel_fprintd.store(true, Ordering::Relaxed);
        self.input.clear();
        self.unlock_pending = true;
        if self.locked_at.is_some() && !self.finished {
            if let Some(lock) = self.session_lock.take() {
                lock.unlock();
            }
            self.finished = true;
        }
    }
}

pub fn run_lock_worker(cfg: LockWorkerConfig) -> Result<(), String> {
    // SAFETY: ignoring SIGPIPE guarantees `kill -9 <daemon>` cannot terminate lock-worker on pipe write.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }

    let design = cfg
        .ipc
        .as_ref()
        .and_then(recv_auth_presentation)
        .and_then(|presentation| presentation.resolve())
        .unwrap_or_else(|| {
            DesignTokens::resolve(
                cfg.canvas_theme.mode,
                Default::default(),
                ThemeSeed::Default,
                cfg.high_contrast,
                &Default::default(),
            )
        });
    let conn =
        Connection::connect_to_env().map_err(|e| format!("failed to connect Wayland: {e}"))?;
    let (globals, mut event_queue): (_, EventQueue<LockWorkerState>) =
        registry_queue_init(&conn).map_err(|e| format!("failed registry init: {e}"))?;
    let qh = event_queue.handle();

    let (async_tx, async_rx) = channel::channel::<LockAsyncMsg>();
    let mut event_loop: EventLoop<'static, LockWorkerState> =
        EventLoop::try_new().map_err(|e| format!("failed creating event loop: {e}"))?;
    let loop_handle = event_loop.handle();

    let compositor_state =
        CompositorState::bind(&globals, &qh).map_err(|e| format!("no wl_compositor: {e}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("no wl_shm: {e}"))?;
    let output_state = OutputState::new(&globals, &qh);
    let seat_state = SeatState::new(&globals, &qh);
    let session_lock_state = SessionLockState::new(&globals, &qh);
    let fractional_globals = globals
        .bind(&qh, 1..=1, ())
        .ok()
        .zip(globals.bind(&qh, 1..=1, ()).ok());

    let bg_color = if cfg.background_color == LockscreenConfig::AUTO_BACKGROUND {
        design.color(ColorRole::Background(BackgroundRole::Base))
    } else {
        Color::from_hex_or(&cfg.background_color, Color::rgba(31, 31, 40, 255))
    };
    let display_name = if cfg.real_name.trim().is_empty() {
        cfg.username.as_str()
    } else {
        cfg.real_name.as_str()
    };
    let initials = kaze_core::state::compute_initials(display_name);
    let mut renderer = Renderer::with_fonts(&cfg.font, &cfg.sans_font, &cfg.clock_font);
    renderer.set_accessibility(cfg.font_scale, cfg.high_contrast);
    let (clock, first_min_wait) = ClockTime::now_and_duration_to_next_minute();
    let cancel_fprintd = Arc::new(AtomicBool::new(false));

    let mut canvas_state = AppState::new(Config {
        theme: cfg.canvas_theme.clone(),
        ..Config::default()
    });
    canvas_state.design = Arc::new(design.clone());
    let mut state = LockWorkerState {
        cfg,
        design,
        bg_color,
        wallpaper_base: None,
        wallpaper_cache: HashMap::new(),
        avatar_premul: None,
        initials,
        registry_state: RegistryState::new(&globals),
        compositor_state,
        output_state,
        seat_state,
        shm,
        session_lock_state,
        session_lock: None,
        fractional_globals,
        locked_at: None,
        unlock_pending: false,
        outputs: HashMap::new(),
        lock_surfaces: HashMap::new(),
        keyboards: HashMap::new(),
        shake_started: None,
        pointer: None,
        pointer_pos: None,
        media_children: Vec::new(),
        caps_lock: false,
        layout_idx: 0,
        input: TextInputState::new(true),
        keybinds: InputKeybindsConfig::default(),
        password_attempt: PasswordAttempt::Idle,
        error_message: None,
        clock,
        canvas_cache: ImageCache::default(),
        canvas_state,
        renderer,
        async_tx: async_tx.clone(),
        cancel_fprintd: Arc::clone(&cancel_fprintd),
        finished: false,
    };

    // Discover initial outputs and seats before locking.
    event_queue
        .roundtrip(&mut state)
        .map_err(|e| format!("initial Wayland roundtrip failed: {e}"))?;

    let signals = Signals::new(&[Signal::SIGCHLD]).map_err(|e| e.to_string())?;

    // Minute clock tick timer (0Hz idle polling between minute boundaries).
    loop_handle
        .insert_source(Timer::from_duration(first_min_wait), |_, _, st| {
            let (next_clock, next_wait) = ClockTime::now_and_duration_to_next_minute();
            st.clock = next_clock;
            st.mark_all_dirty();
            TimeoutAction::ToDuration(next_wait)
        })
        .map_err(|e| format!("failed clock timer: {e}"))?;

    loop_handle
        .insert_source(signals, |_, _, st| {
            st.media_children
                .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
        })
        .map_err(|e| format!("failed child reaper: {e}"))?;

    // PAM, fingerprint, and optional lock-screen artwork complete off the input loop.
    let shake_loop = loop_handle.clone();
    loop_handle
        .insert_source(async_rx, move |ev, _, st| match ev {
            channel::Event::Msg(LockAsyncMsg::PamResult(PamOutcome::Authenticated))
            | channel::Event::Msg(LockAsyncMsg::Fingerprint(FingerprintEvent::Matched)) => {
                st.password_attempt = PasswordAttempt::Idle;
                st.trigger_unlock();
            }
            channel::Event::Msg(LockAsyncMsg::PamRejected) => {
                st.password_attempt = PasswordAttempt::Rejected { retry: false };
                st.show_rejection(t(I18nKey::LockWrongPassword).into(), &shake_loop);
            }
            channel::Event::Msg(LockAsyncMsg::PamResult(PamOutcome::Failed(msg))) => {
                match std::mem::replace(&mut st.password_attempt, PasswordAttempt::Idle) {
                    PasswordAttempt::Rejected { retry: true } => st.submit_password(),
                    PasswordAttempt::Rejected { retry: false } => {}
                    _ => st.show_rejection(msg, &shake_loop),
                }
            }
            channel::Event::Msg(LockAsyncMsg::Assets(wallpaper, avatar)) => {
                st.wallpaper_base = wallpaper;
                st.avatar_premul = avatar;
                st.mark_all_dirty();
            }
            channel::Event::Msg(LockAsyncMsg::Fingerprint(FingerprintEvent::NoMatch)) => {
                st.error_message = Some("Fingerprint not recognized".to_string());
                st.mark_all_dirty();
            }
            channel::Event::Closed => {}
        })
        .map_err(|e| format!("failed async channel: {e}"))?;

    let wayland_source = WaylandSource::new(conn.clone(), event_queue);
    loop_handle
        .insert_source(wayland_source, |_, queue, st| {
            let dispatched = queue.dispatch_pending(st)?;
            Ok(dispatched)
        })
        .map_err(|e| format!("failed wayland source: {e}"))?;

    let lock = state
        .session_lock_state
        .lock(&qh)
        .map_err(|e| format!("ext-session-lock-v1 unavailable: {e}"))?;
    state.session_lock = Some(lock);
    // Do not wait for xdg-output metadata before covering the advertised outputs.
    state
        .outputs
        .extend(state.output_state.outputs().map(|out| (out.id(), out)));
    state.ensure_surfaces(&qh);
    let _ = conn.flush();

    let wallpaper = state.cfg.wallpaper_path.clone();
    let avatar = state.cfg.avatar_path.clone();
    let face = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".face"));
    let blur = state.cfg.blur;
    let assets_tx = async_tx.clone();
    if wallpaper.is_some() || avatar.is_some() || face.as_ref().is_some_and(|p| p.is_file()) {
        let _ = std::thread::Builder::new()
            .name("kaze-lock-art".into())
            .spawn(move || {
                let wallpaper = wallpaper
                    .as_deref()
                    .and_then(|p| prepare_blurred_base(p, blur));
                let avatar = avatar
                    .as_deref()
                    .and_then(|p| load_circular_avatar(p, 96))
                    .or_else(|| face.as_deref().and_then(|p| load_circular_avatar(p, 96)))
                    .map(|rgba| (96, rgba));
                let _ = assets_tx.send(LockAsyncMsg::Assets(wallpaper, avatar));
            });
    }

    if state.cfg.fprintd {
        spawn_fprintd_listener(
            state.cfg.username.clone(),
            Arc::clone(&cancel_fprintd),
            move |ev| {
                let _ = async_tx.send(LockAsyncMsg::Fingerprint(ev));
            },
        );
    }

    while !state.finished {
        event_loop
            .dispatch(None, &mut state)
            .map_err(|e| format!("event loop error: {e}"))?;
        if !state.finished {
            state.redraw_dirty(&conn);
        }
    }

    cancel_fprintd.store(true, Ordering::Relaxed);
    if state.unlock_pending {
        conn.roundtrip()
            .map_err(|e| format!("compositor did not confirm the unlock request: {e}"))?;
        // Signal the daemon before teardown even if a scope wrapper still owns an fd.
        if let Some(ipc) = &state.cfg.ipc {
            let _ = ipc.shutdown(std::net::Shutdown::Write);
        }
    }
    if state.locked_at.is_none() {
        return Err("compositor refused the session lock".into());
    }
    Ok(())
}

impl ProvidesRegistryState for LockWorkerState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    smithay_client_toolkit::registry_handlers!(OutputState, SeatState);
}

impl CompositorHandler for LockWorkerState {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        let factor = new_factor.max(1);
        for s in self.lock_surfaces.values_mut() {
            if s.lock_surface.wl_surface() == surface && s.scale != factor {
                s.scale = factor;
                if s.fractional.as_ref().and_then(|f| f.preferred).is_none() {
                    s.dirty = true;
                }
            }
        }
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for LockWorkerState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.outputs.insert(output.id(), output.clone());
        if self.session_lock.is_some() {
            self.update_output(conn, qh, output);
            self.ensure_surfaces(qh);
            let _ = conn.flush();
        }
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some((s, info)) = self
            .lock_surfaces
            .get_mut(&output.id())
            .zip(self.output_state.info(&output))
        {
            let scale = info.scale_factor.max(1);
            if s.scale != scale {
                s.scale = scale;
                s.dirty = true;
            }
        }
        if !self.cfg.canvas_widgets.is_empty() {
            self.mark_all_dirty();
        }
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let id = output.id();
        self.outputs.remove(&id);
        if self.lock_surfaces.remove(&id).is_some() {
            self.pointer_pos = None;
        }
        if !self.cfg.canvas_widgets.is_empty() {
            self.mark_all_dirty();
        }
    }
}

impl ShmHandler for LockWorkerState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl SeatHandler for LockWorkerState {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.keyboards.entry(seat.id())
            {
                if let Ok(proxy) = self.seat_state.get_keyboard(qh, &seat, None) {
                    entry.insert(LockKeyboard {
                        proxy,
                        modifiers: KeyModifiers::default(),
                    });
                }
            }
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(pt) = self.seat_state.get_pointer(qh, &seat) {
                self.pointer = Some(pt);
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboards.remove(&seat.id()) {
                if keyboard.proxy.version() >= 3 {
                    keyboard.proxy.release();
                }
            }
        }
        if capability == Capability::Pointer
            && self.pointer.as_ref().is_some_and(|pt| {
                pt.data::<smithay_client_toolkit::seat::pointer::PointerData>()
                    .is_some_and(|data| data.seat() == &seat)
            })
        {
            if let Some(pt) = self.pointer.take() {
                if pt.version() >= 3 {
                    pt.release();
                }
            }
            self.pointer_pos = None;
        }
    }

    fn remove_seat(&mut self, conn: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.remove_capability(conn, qh, seat.clone(), Capability::Keyboard);
        self.remove_capability(conn, qh, seat, Capability::Pointer);
    }
}

impl KeyboardHandler for LockWorkerState {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
        _raw: &[u32],
        _keysyms: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: SctkKeyEvent,
    ) {
        // The compositor routes key events to this lock-only client. An Enter/Leave
        // cache can be stale during the lock handoff or a switch between outputs.
        let Some(kb) = self.keyboards.values().find(|kb| kb.proxy == *keyboard) else {
            return;
        };
        if self.unlock_pending || self.finished {
            return;
        }
        if let Some((program, args)) = media_command(event.keysym) {
            if self.cfg.media_keys {
                if let Ok(child) = Command::new(program)
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    self.media_children.push(child);
                }
            }
            return;
        }
        if self.in_grace() {
            self.trigger_unlock();
            return;
        }
        if matches!(
            self.password_attempt,
            PasswordAttempt::Authenticating | PasswordAttempt::Rejected { retry: true }
        ) {
            return;
        }
        let key = KeyEvent {
            keysym: event.keysym.raw(),
            utf8: event.utf8,
            modifiers: kb.modifiers,
            pressed: true,
        };
        match self.input.handle_key(&key, &self.keybinds) {
            TextInputOutcome::Submit => self.submit_password(),
            TextInputOutcome::Cancel => {
                if !self.input.text.is_empty() {
                    self.input.clear();
                    self.error_message = None;
                    self.mark_all_dirty();
                }
            }
            TextInputOutcome::Changed => {
                self.error_message = None;
                self.mark_all_dirty();
            }
            _ => {}
        }
    }

    fn repeat_key(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        serial: u32,
        event: SctkKeyEvent,
    ) {
        self.press_key(conn, qh, keyboard, serial, event);
    }

    fn release_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        _event: SctkKeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        layout: u32,
    ) {
        let Some(kb) = self.keyboards.values_mut().find(|kb| kb.proxy == *keyboard) else {
            return;
        };
        kb.modifiers = KeyModifiers {
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
            logo: modifiers.logo,
        };
        if self.caps_lock != modifiers.caps_lock || self.layout_idx != layout {
            self.caps_lock = modifiers.caps_lock;
            self.layout_idx = layout;
            self.mark_all_dirty();
        }
    }
}

fn pointer_dismisses_grace(
    last: &mut Option<(f64, f64)>,
    kind: &PointerEventKind,
    pos: (f64, f64),
) -> bool {
    match kind {
        PointerEventKind::Enter { .. } => {
            *last = Some(pos);
            false
        }
        // A compositor may emit a synthetic motion at the current position when mapping.
        PointerEventKind::Motion { .. } => last.replace(pos).is_some_and(|old| old != pos),
        PointerEventKind::Press { .. } => true,
        _ => false,
    }
}

impl PointerHandler for LockWorkerState {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if pointer_dismisses_grace(&mut self.pointer_pos, &event.kind, event.position)
                && self.in_grace()
            {
                self.trigger_unlock();
                break;
            }
        }
    }
}

impl SessionLockHandler for LockWorkerState {
    fn locked(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _session_lock: SessionLock) {
        self.locked_at = Some(Instant::now());
        if let Some(ipc) = &mut self.cfg.ipc {
            // Keep the socket open until the worker exits; a commit is not a lifecycle event.
            let _ = ipc.write_all(LOCK_COMMITTED);
        }
        if self.unlock_pending {
            self.trigger_unlock();
        }
    }

    fn finished(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, session_lock: SessionLock) {
        if session_lock.is_locked() {
            session_lock.unlock();
        }
        self.session_lock = None;
        self.finished = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _serial: u32,
    ) {
        let (w, h) = configure.new_size;
        for s in self.lock_surfaces.values_mut() {
            if s.lock_surface.wl_surface() == surface.wl_surface() {
                s.logical_w = w;
                s.logical_h = h;
                s.configured = w > 0 && h > 0;
                s.dirty = true;
            }
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ObjectId> for LockWorkerState {
    fn event(
        state: &mut Self,
        _proxy: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        oid: &ObjectId,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if let Some(surface) = state.lock_surfaces.get_mut(oid) {
                if let Some(fractional) = &mut surface.fractional {
                    if scale > 0 && fractional.preferred != Some(scale) {
                        fractional.preferred = Some(scale);
                        surface.dirty = true;
                    }
                }
            }
        }
    }
}

delegate_noop!(LockWorkerState: ignore WpFractionalScaleManagerV1);
delegate_noop!(LockWorkerState: ignore WpViewporter);
delegate_noop!(LockWorkerState: ignore WpViewport);

delegate_compositor!(LockWorkerState);
delegate_output!(LockWorkerState);
delegate_shm!(LockWorkerState);
delegate_seat!(LockWorkerState);
delegate_keyboard!(LockWorkerState);
delegate_pointer!(LockWorkerState);
delegate_session_lock!(LockWorkerState);
delegate_registry!(LockWorkerState);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_bullets_match_grapheme_count() {
        assert_eq!(mask_password("abc"), "***");
        assert_eq!(mask_password("Ti\u{1ebf}ng"), "*****");
        assert_eq!(
            mask_password("a\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}b"),
            "***"
        );
    }

    #[test]
    fn lock_presentation_leaves_acknowledgement_direction_intact() {
        use std::io::Read;

        let (mut daemon, mut worker) = UnixStream::pair().expect("private socket");
        assert!(recv_auth_presentation(&worker).is_none());
        let presentation = AuthPresentation::from_legacy_bundle(&Default::default());
        send_auth_presentation(&daemon, &presentation);
        assert_eq!(recv_auth_presentation(&worker), Some(presentation));
        worker
            .write_all(LOCK_COMMITTED)
            .expect("worker acknowledgement");
        worker
            .shutdown(std::net::Shutdown::Write)
            .expect("worker finished");
        let mut bytes = Vec::new();
        daemon
            .read_to_end(&mut bytes)
            .expect("daemon reads through EOF");
        assert_eq!(bytes, LOCK_COMMITTED);
    }

    #[test]
    fn avatar_loader_accepts_extensionless_png_and_rejects_nonfiles() {
        let dir = std::env::temp_dir().join(format!("kaze-lock-avatar-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("private avatar directory");
        let face = dir.join(".face");
        RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
            .save_with_format(&face, image::ImageFormat::Png)
            .expect("write avatar");
        let pixels = load_circular_avatar(&face, 8).expect("decode avatar without extension");
        assert_eq!(&pixels[0..4], &[0, 0, 0, 0]);
        assert_eq!(&pixels[144..148], &[255, 0, 0, 255]);
        assert!(load_circular_avatar(&dir, 8).is_none());
        std::fs::remove_dir_all(dir).expect("remove fixture");
    }

    #[test]
    fn shake_has_multiple_visible_frames_then_stops_at_exact_rest() {
        let card_x = |ms: u64| {
            let mut commands = Vec::new();
            paint_auth(
                &mut commands,
                AuthView {
                    width: 1080.0,
                    height: 1920.0,
                    top_reserve: 0.0,
                    bottom_reserve: 0.0,
                    dx: compute_shake_offset(Duration::from_millis(ms).as_secs_f32()),
                    clock: ClockTime::now_and_duration_to_next_minute().0,
                    display_name: "test",
                    initials: "T",
                    avatar: None,
                    input: &TextInputState::new(true),
                    placeholder: "Password",
                    message: "Incorrect password",
                    error: true,
                    badge: None,
                    waiting: false,
                    design: &Default::default(),
                },
            )
            .x
        };
        let samples = [0, 40, 80, 120, 160, 200, 240, 280, 320, 360].map(card_x);
        assert!(
            samples
                .windows(2)
                .filter(|pair| (pair[1] - pair[0]).abs() >= 3.0)
                .count()
                >= 4
        );
        assert!((samples[0] - card_x(600)).abs() >= 16.0);
        assert_eq!(card_x(400), card_x(600));
    }

    #[test]
    fn fractional_pixels_use_upright_lock_configure_without_screen_offsets() {
        let portrait = lock_buffer_layout((1080, 1920), 1, None).expect("rotated output");
        assert_eq!(portrait.pixels, (1080, 1920));
        assert!(portrait.destination.is_none());
        let fractional =
            lock_buffer_layout((1536, 864), 2, Some(Some(150))).expect("fractional output");
        assert_eq!(fractional.pixels, (1920, 1080));
        assert_eq!(fractional.stride, 1920 * 4);
        assert_eq!(fractional.buffer_scale, 1);
        assert_eq!(fractional.destination, Some((1536, 864)));
        let fallback = lock_buffer_layout((865, 1537), 2, Some(None))
            .expect("initial viewport before preferred scale");
        assert_eq!(fallback.pixels, (1730, 3074));
        assert_eq!(fallback.destination, Some((865, 1537)));
        let odd = lock_buffer_layout((865, 1537), 2, Some(Some(150))).expect("odd viewport");
        assert_eq!(odd.pixels, (1081, 1921));
        assert!(lock_buffer_layout((0, 1920), 1, None).is_none());
        assert!(lock_buffer_layout((65_536, 65_536), 2, None).is_none());
    }

    #[test]
    fn portrait_wallpaper_scales_only_the_visible_center_crop() {
        let base = RgbaImage::from_fn(8, 4, |x, _| image::Rgba([x as u8, 0, 0, 255]));
        let pixels = cover_scale_premul(&base, 2, 4);
        assert_eq!(pixels.len(), 2 * 4 * 4);
        for row in pixels.as_chunks::<8>().0 {
            assert_eq!((row[0], row[4]), (3, 4));
        }
    }

    #[test]
    fn lock_media_keys_use_mpris_commands_without_typing_into_pam() {
        assert_eq!(
            media_command(Keysym::XF86_AudioPlay),
            Some(("playerctl", &["play-pause"][..]))
        );
        assert_eq!(
            media_command(Keysym::XF86_AudioPause),
            Some(("playerctl", &["pause"][..]))
        );
        assert!(media_command(Keysym::Return).is_none());
    }

    #[test]
    fn grace_period_respects_expiry() {
        let start = Instant::now();
        assert!(!is_within_grace(start, start, 0));
        let mut last = None;
        assert!(!pointer_dismisses_grace(
            &mut last,
            &PointerEventKind::Enter { serial: 1 },
            (5.0, 5.0)
        ));
        let motion = PointerEventKind::Motion { time: 2 };
        assert!(!pointer_dismisses_grace(&mut last, &motion, (5.0, 5.0)));
        assert!(
            pointer_dismisses_grace(&mut last, &motion, (6.0, 5.0))
                && is_within_grace(start, start + Duration::from_secs(2), 5)
        );
        assert!(
            !(pointer_dismisses_grace(&mut last, &motion, (7.0, 5.0))
                && is_within_grace(start, start + Duration::from_secs(5), 5))
        );
    }

    #[test]
    fn password_text_input_clears_and_never_exposes_plaintext_when_masked() {
        let mut st = TextInputState::new(true);
        st.set_text("super-secret");
        assert_eq!(mask_password(&st.text), "************");
        assert!(!mask_password(&st.text).contains("secret"));
        st.clear();
        assert!(st.text.is_empty());
    }

    #[test]
    fn lockscreen_canvas_renders_only_lockscreen_layer_widgets() {
        let widgets = vec![
            CanvasWidget {
                id: "desk-1".into(),
                layer: kaze_core::CanvasLayer::Desktop,
                kind: kaze_core::CanvasWidgetKind::TodoNote,
                text: "Desktop only".into(),
                ..Default::default()
            },
            CanvasWidget {
                id: "lock-1".into(),
                layer: kaze_core::CanvasLayer::Lockscreen,
                kind: kaze_core::CanvasWidgetKind::Sticker,
                text: "star".into(),
                monitor_id: Some("Vendor:Panel:1".into()),
                x: 128.0,
                y: 96.0,
                rotation_deg: 30.0,
                ..Default::default()
            },
        ];
        let state = AppState::new(Config::default());
        let mut cache = ImageCache::default();
        assert!(
            render_lockscreen_widgets(&widgets, &state, "eDP-1", "eDP-1", true, &mut cache)
                .is_empty()
        );
        let cmds = render_lockscreen_widgets(
            &widgets,
            &state,
            "Vendor:Panel:1",
            "DP-1",
            false,
            &mut cache,
        );
        assert_eq!(cmds.len(), 1);
        assert!(matches!(
            cmds[0],
            PaintCmd::TransformedGroup { rect, rotation_deg, .. }
                if rect.x == 128.0 && rect.y == 96.0 && (rotation_deg - 30.0).abs() < 0.01
        ));
    }
}
