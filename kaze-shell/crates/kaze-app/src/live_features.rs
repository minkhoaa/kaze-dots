#![deny(clippy::unwrap_used)]

use kaze_calendar::{
    caldav_discovery::CalDavCredentials,
    calendar_poll_source::CalendarPollSource,
    calendar_reminder_monitor::{CalendarReminderMonitor, ReminderEvent},
    calendar_reminder_poll_source::CalendarReminderPollSource,
    calendar_reminders::ReminderSettings,
    calendar_service::{
        CalendarAccount as ServiceCalendarAccount, CalendarBackend, CalendarService,
    },
};

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
use kaze_capture::screenshot_image::ScreenshotFormat as CaptureScreenshotFormat;
use kaze_capture::screenshot_service::{
    parse_screenshot_ipc_request, OutputOptions as ScreenshotOutputOptions, ScreenshotIpcRequest,
};
use kaze_config::{
    config_types::{
        CalendarCredentialSource, LauncherConfig, PaletteSource as ConfigPaletteSource,
        ShellThemeMode, TerminalColors as ConfigTerminalColors, ThemeMode,
    },
    Config as PublicConfig,
};
use kaze_core::core::poll_source::PollSource;
use kaze_core::time::time_format::format_local_unix_time;
use kaze_launcher::{
    dmenu_ipc::{DmenuIpc, DmenuRequest},
    dmenu_provider::DmenuProvider,
    dmenu_socket_path::resolve_dmenu_socket_path,
    dmenu_stdin_provider::DmenuStdinProvider,
    launcher_provider::{LauncherProvider, LauncherResult},
    panel_provider::PanelProvider,
    plugin_launcher_provider::PluginLauncherProvider,
    session_provider::{SessionAction as LauncherSessionAction, SessionEntry, SessionProvider},
    wallpaper_provider::WallpaperProvider,
    window_provider::{Window, WindowProvider},
};
use kaze_net::http_client::{HttpClient, HttpRequest};
use kaze_scripting::{plugin_manager::PluginManager, plugin_source_paths::PluginPaths};
use kaze_security::{
    fill_random as fill_random_bytes, SecureBuffer, StorageKeyProvider, StorageKeyPurpose,
};
use kaze_system::{
    location_service::{LocationConfig as SysLocationConfig, LocationService},
    screen_time_service::ScreenTimeService,
    weather_service::{WeatherConfig as SysWeatherConfig, WeatherService, WeatherSnapshot},
};
use kaze_theme::{
    builtin_palettes::find_builtin_palette,
    community_palettes::{
        community_palette_cache_path, community_palette_catalog_md5,
        community_palette_download_url, file_md5_hex,
    },
    custom_palettes::{
        allocate_custom_palette_name, custom_palette_path, save_custom_palette_from_generated,
    },
    fixed_palette::map_generated_palette_mode,
    fixed_palette_json::{parse_palette_file, parse_palette_json},
    palette::{GeneratedPalette, UiPalette},
    template_apply_service::{
        Application as TemplateApplication, ApplyConfig, TemplateApplyBackend, TemplateApplyHost,
        TemplateApplyPaths, TemplateApplyService, TemplatesConfig as ThemeTemplatesConfig,
    },
    template_engine::{create_context, RenderOptions},
    theme_service::{
        CommunityPalette, PaletteSource as ThemePaletteSource, ResolvedMode, Schedule,
        TerminalColors as ThemeTerminalColors, ThemeConfig as ServiceThemeConfig, ThemeHost,
        ThemeMode as ServiceThemeMode, ThemeService, WallpaperRequest,
    },
};
use kaze_ui::{Palette, ThemeStyle};
use std::{
    collections::HashMap,
    fs, io,
    os::fd::RawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardTextProbe {
    Text(String),
    NoTextSelection,
    Unavailable,
}

fn is_utf8_plain_text_mime(mime: &str) -> bool {
    let compact: String = mime
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace() && *ch != '"')
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    compact == "text/plain;charset=utf-8" || compact == "text/plain;charset=utf8"
}

fn select_clipboard_text_mime(list_types: &str) -> Option<String> {
    let offered: Vec<&str> = list_types
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if let Some(&mime) = offered.iter().find(|mime| is_utf8_plain_text_mime(mime)) {
        return Some(mime.to_owned());
    }
    for preferred in ["text/plain", "UTF8_STRING"] {
        if let Some(&mime) = offered
            .iter()
            .find(|mime| mime.eq_ignore_ascii_case(preferred))
        {
            return Some(mime.to_owned());
        }
    }
    if let Some(&mime) = offered
        .iter()
        .find(|mime| mime.to_ascii_lowercase().starts_with("text/plain;"))
    {
        return Some(mime.to_owned());
    }
    for legacy in ["TEXT", "STRING"] {
        if let Some(&mime) = offered.iter().find(|mime| **mime == legacy) {
            return Some(mime.to_owned());
        }
    }
    None
}

fn is_empty_clipboard_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("nothing is copied")
        || lower.contains("no selection")
        || lower.contains("no suitable type")
        || lower.contains("not available")
}

fn decode_clipboard_text_bytes(bytes: &[u8], truncated: bool) -> Option<String> {
    if bytes.contains(&0) || bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        Err(err) if truncated && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()])
                .ok()
                .map(str::to_owned)
        }
        Err(_) => None,
    }
}

fn set_nonblocking_fd(fd: RawFd) -> io::Result<()> {
    let flags = loop {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags >= 0 {
            break flags;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    };
    loop {
        if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } >= 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

fn read_child_pipes_bounded(
    child: &mut std::process::Child,
    max_stdout: usize,
    max_stderr: usize,
    deadline: Instant,
) -> Option<(Vec<u8>, Vec<u8>, bool, bool)> {
    use std::io::Read;
    use std::os::fd::AsRawFd;

    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take();
    if set_nonblocking_fd(stdout.as_raw_fd()).is_err()
        || stderr
            .as_ref()
            .is_some_and(|pipe| set_nonblocking_fd(pipe.as_raw_fd()).is_err())
    {
        drop(stdout);
        drop(stderr);
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }

    let mut out_bytes = Vec::new();
    let mut err_bytes = Vec::new();
    let mut out_open = max_stdout > 0;
    let mut err_open = stderr.is_some() && max_stderr > 0;
    let mut truncated = max_stdout == 0;
    let mut timed_out = false;
    let mut buf = [0u8; 4096];

    while out_open || err_open {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            timed_out = true;
            break;
        }
        let mut fds = Vec::with_capacity(2);
        let out_idx = if out_open {
            fds.push(libc::pollfd {
                fd: stdout.as_raw_fd(),
                events: libc::POLLIN | libc::POLLHUP,
                revents: 0,
            });
            Some(0usize)
        } else {
            None
        };
        let err_idx = if err_open {
            if let Some(ref err_pipe) = stderr {
                let idx = fds.len();
                fds.push(libc::pollfd {
                    fd: err_pipe.as_raw_fd(),
                    events: libc::POLLIN | libc::POLLHUP,
                    revents: 0,
                });
                Some(idx)
            } else {
                None
            }
        } else {
            None
        };
        let timeout = remaining.as_millis().max(1).min(i32::MAX as u128) as i32;
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            timed_out = true;
            break;
        }
        if ready == 0 {
            timed_out = true;
            break;
        }
        if let Some(idx) = out_idx {
            if fds[idx].revents != 0 {
                let cap = max_stdout.saturating_sub(out_bytes.len()).min(buf.len());
                if cap == 0 {
                    truncated = true;
                    out_open = false;
                } else {
                    match stdout.read(&mut buf[..cap]) {
                        Ok(0) => out_open = false,
                        Ok(n) => {
                            out_bytes.extend_from_slice(&buf[..n]);
                            if out_bytes.len() >= max_stdout {
                                truncated = true;
                                out_open = false;
                            }
                        }
                        Err(err)
                            if matches!(
                                err.kind(),
                                std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock
                            ) =>
                        {
                            if fds[idx].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                                out_open = false;
                            }
                        }
                        Err(_) => out_open = false,
                    }
                }
            }
        }
        if let Some(idx) = err_idx {
            if fds[idx].revents != 0 {
                if let Some(ref mut err_pipe) = stderr {
                    let cap = max_stderr.saturating_sub(err_bytes.len()).min(buf.len());
                    if cap == 0 {
                        err_open = false;
                    } else {
                        match err_pipe.read(&mut buf[..cap]) {
                            Ok(0) => err_open = false,
                            Ok(n) => {
                                err_bytes.extend_from_slice(&buf[..n]);
                                if err_bytes.len() >= max_stderr {
                                    err_open = false;
                                }
                            }
                            Err(err)
                                if matches!(
                                    err.kind(),
                                    std::io::ErrorKind::Interrupted
                                        | std::io::ErrorKind::WouldBlock
                                ) =>
                            {
                                if fds[idx].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                                    err_open = false;
                                }
                            }
                            Err(_) => err_open = false,
                        }
                    }
                }
            }
        }
        if truncated {
            break;
        }
    }
    drop(stdout);
    drop(stderr);

    if timed_out {
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        return None;
    }
    if truncated {
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        return Some((out_bytes, err_bytes, true, true));
    }
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let status = child.wait().ok()?;
    Some((out_bytes, err_bytes, false, status.success()))
}

fn probe_clipboard_text_with_binary(
    wl_paste: &Path,
    wayland_display: &std::ffi::OsStr,
    max_bytes: usize,
    timeout_ms: u64,
) -> ClipboardTextProbe {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let Ok(mut list_child) = Command::new(wl_paste)
        .env("WAYLAND_DISPLAY", wayland_display)
        .arg("--list-types")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return ClipboardTextProbe::Unavailable;
    };
    let Some((list_out, list_err, _, list_ok)) =
        read_child_pipes_bounded(&mut list_child, 64 * 1024, 4 * 1024, deadline)
    else {
        return ClipboardTextProbe::Unavailable;
    };
    if !list_ok {
        let err_text = String::from_utf8_lossy(&list_err);
        return if is_empty_clipboard_stderr(&err_text) {
            ClipboardTextProbe::NoTextSelection
        } else {
            ClipboardTextProbe::Unavailable
        };
    }
    let list_text = String::from_utf8_lossy(&list_out);
    let Some(mime) = select_clipboard_text_mime(&list_text) else {
        return ClipboardTextProbe::NoTextSelection;
    };
    let Ok(mut paste_child) = Command::new(wl_paste)
        .env("WAYLAND_DISPLAY", wayland_display)
        .args(["--no-newline", "--type", &mime])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return ClipboardTextProbe::Unavailable;
    };
    let Some((paste_out, paste_err, truncated, paste_ok)) =
        read_child_pipes_bounded(&mut paste_child, max_bytes, 4 * 1024, deadline)
    else {
        return ClipboardTextProbe::Unavailable;
    };
    if !paste_ok {
        let err_text = String::from_utf8_lossy(&paste_err);
        return if is_empty_clipboard_stderr(&err_text) {
            ClipboardTextProbe::NoTextSelection
        } else {
            ClipboardTextProbe::Unavailable
        };
    }
    match decode_clipboard_text_bytes(&paste_out, truncated) {
        Some(text) => ClipboardTextProbe::Text(text),
        None => ClipboardTextProbe::NoTextSelection,
    }
}

pub fn probe_clipboard_text_bounded(max_bytes: usize, timeout_ms: u64) -> ClipboardTextProbe {
    let Some(wayland_display) = std::env::var_os("WAYLAND_DISPLAY").filter(|v| !v.is_empty())
    else {
        return ClipboardTextProbe::Unavailable;
    };
    probe_clipboard_text_with_binary(
        Path::new("wl-paste"),
        &wayland_display,
        max_bytes,
        timeout_ms,
    )
}

pub fn read_clipboard_text_bounded(max_bytes: usize, timeout_ms: u64) -> Option<String> {
    match probe_clipboard_text_bounded(max_bytes, timeout_ms) {
        ClipboardTextProbe::Text(text) => Some(text),
        ClipboardTextProbe::NoTextSelection => Some(String::new()),
        ClipboardTextProbe::Unavailable => None,
    }
}

#[cfg(test)]
fn read_pipe_text_bounded(
    child: &mut std::process::Child,
    max_bytes: usize,
    timeout_ms: u64,
) -> Option<String> {
    use std::io::Read;
    use std::os::fd::AsRawFd;

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut truncated = false;
    let result = (|| {
        let mut stdout = child.stdout.take()?;
        if max_bytes == 0 {
            truncated = true;
            return Some(String::new());
        }
        let fd = stdout.as_raw_fd();
        set_nonblocking_fd(fd).ok()?;
        let mut descriptor = libc::pollfd {
            fd,
            events: libc::POLLIN | libc::POLLHUP,
            revents: 0,
        };
        let mut bytes = vec![0u8; max_bytes];
        let mut count = 0usize;
        loop {
            if count == max_bytes {
                truncated = true;
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            descriptor.revents = 0;
            let timeout = remaining.as_millis().max(1).min(i32::MAX as u128) as i32;
            let ready = unsafe { libc::poll(&mut descriptor, 1, timeout) };
            if ready < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return None;
            }
            if ready == 0 {
                return None;
            }
            match stdout.read(&mut bytes[count..]) {
                Ok(0) => break,
                Ok(n) => count += n,
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    if descriptor.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                        break;
                    }
                    continue;
                }
                Err(_) => return None,
            }
        }
        bytes.truncate(count);
        Some(String::from_utf8_lossy(&bytes).into_owned())
    })();
    if truncated {
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        return result;
    }
    if result.is_some() {
        while Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    child.wait().ok().filter(|status| status.success())?;
    result
}

fn parse_hyprctl_active_window_rect(
    bytes: &[u8],
) -> Result<kaze_capture::screenshot_geometry::LogicalRect, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("invalid active window response: {e}"))?;
    let pos = value
        .get("at")
        .and_then(|v| v.as_array())
        .filter(|v| v.len() == 2)
        .ok_or_else(|| "active window position unavailable".to_owned())?;
    let size = value
        .get("size")
        .and_then(|v| v.as_array())
        .filter(|v| v.len() == 2)
        .ok_or_else(|| "active window size unavailable".to_owned())?;
    let numbers: Option<Vec<i64>> = pos
        .iter()
        .chain(size)
        .map(serde_json::Value::as_i64)
        .collect();
    let n = numbers.ok_or_else(|| "invalid active window geometry".to_owned())?;
    if n[2] <= 0 || n[3] <= 0 {
        return Err("active window has empty geometry".to_owned());
    }
    Ok(kaze_capture::screenshot_geometry::LogicalRect {
        x: n[0] as i32,
        y: n[1] as i32,
        width: n[2] as i32,
        height: n[3] as i32,
    })
}

fn parse_geometry_rect(spec: &str) -> Option<kaze_capture::screenshot_geometry::LogicalRect> {
    let mut parts = spec.split_whitespace();
    let origin = parts.next()?;
    let dims = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let (xs, ys) = origin.split_once(',')?;
    let (ws, hs) = dims.split_once('x')?;
    let x = xs.parse::<i32>().ok()?;
    let y = ys.parse::<i32>().ok()?;
    let width = ws.parse::<i32>().ok()?;
    let height = hs.parse::<i32>().ok()?;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(kaze_capture::screenshot_geometry::LogicalRect {
        x,
        y,
        width,
        height,
    })
}

fn local_region_for_output(
    global: kaze_capture::screenshot_geometry::LogicalRect,
    ox: i32,
    oy: i32,
    ow: i32,
    oh: i32,
) -> Option<kaze_capture::screenshot_geometry::LogicalRect> {
    if ow <= 0 || oh <= 0 || global.width <= 0 || global.height <= 0 {
        return None;
    }
    let x0 = (global.x - ox).clamp(0, ow);
    let y0 = (global.y - oy).clamp(0, oh);
    let x1 = (global.x.saturating_add(global.width) - ox).clamp(0, ow);
    let y1 = (global.y.saturating_add(global.height) - oy).clamp(0, oh);
    let width = x1 - x0;
    let height = y1 - y0;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(kaze_capture::screenshot_geometry::LogicalRect {
        x: x0,
        y: y0,
        width,
        height,
    })
}

fn crop_screencopy_image(
    img: &kaze_capture::ScreencopyImage,
    local: kaze_capture::screenshot_geometry::LogicalRect,
    logical_w: i32,
    logical_h: i32,
) -> Option<kaze_capture::ScreencopyImage> {
    let sx = f64::from(img.width()) / f64::from(logical_w.max(1));
    let sy = f64::from(img.height()) / f64::from(logical_h.max(1));
    let x = ((f64::from(local.x.max(0)) * sx).floor() as u32).min(img.width().saturating_sub(1));
    let y = ((f64::from(local.y.max(0)) * sy).floor() as u32).min(img.height().saturating_sub(1));
    let w = ((f64::from(local.width.max(1)) * sx).round().max(1.0) as u32)
        .min(img.width().saturating_sub(x));
    let h = ((f64::from(local.height.max(1)) * sy).round().max(1.0) as u32)
        .min(img.height().saturating_sub(y));
    if w == 0 || h == 0 {
        return None;
    }
    let mut buf = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for row in y..y + h {
        for col in x..x + w {
            buf.extend_from_slice(&img.get_pixel(col, row).0);
        }
    }
    kaze_capture::ScreencopyImage::from_raw(w, h, buf)
}

pub(crate) fn capture_wayland_image(
    target_output: Option<&str>,
    region: Option<kaze_capture::screenshot_geometry::LogicalRect>,
    show_cursor: bool,
) -> Result<kaze_capture::ScreencopyImage, String> {
    capture_wayland_image_cancellable(target_output, region, show_cursor, None)
}

pub(crate) fn capture_wayland_image_cancellable(
    target_output: Option<&str>,
    region: Option<kaze_capture::screenshot_geometry::LogicalRect>,
    show_cursor: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<kaze_capture::ScreencopyImage, String> {
    use kaze_capture::screenshot_capture::{CaptureBackend, ProtocolBackend};
    use kaze_capture::wayland_capture::WaylandCaptureConnection;
    use kaze_wayland::core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection};
    use kaze_wayland::shell_wl::state::ShellWayland;
    use kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind;

    let is_cancelled =
        || cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
    if is_cancelled() {
        return Err("capture cancelled".to_owned());
    }
    let mut core = WaylandConnection::new(ConnectionPurpose::Primary);
    core.connect().map_err(|err| err.to_string())?;
    let _ = core.roundtrip();
    let detected_kind = match kaze_compositors::compositor_detect::detect().id() {
        "hyprland" => CompositorKind::Hyprland,
        "niri" => CompositorKind::Niri,
        "sway" => CompositorKind::Sway,
        "kde" => CompositorKind::Kde,
        "umbriel" => CompositorKind::Umbriel,
        "labwc" => CompositorKind::Labwc,
        "mango" => CompositorKind::Mango,
        "dwl" => CompositorKind::Dwl,
        _ => CompositorKind::Unknown,
    };
    let mut shell = ShellWayland::new(&core, detected_kind)
        .ok_or_else(|| "wayland shell globals unavailable".to_owned())?;
    shell.synchronize(&mut core);
    let _ = core.roundtrip();
    let _ = shell.dispatch_pending();
    if is_cancelled() {
        return Err("capture cancelled".to_owned());
    }
    let conn = WaylandCaptureConnection::new(&core, &shell.state).map_err(|err| err.to_string())?;
    let mut backend = ProtocolBackend { connection: conn };
    if !backend.available() {
        return Err("screencopy protocol unavailable".to_owned());
    }
    let outputs = core.outputs();
    let chosen = if let Some(selector) = target_output {
        outputs
            .iter()
            .find(|out| out.connector_name == selector || out.description == selector)
            .ok_or_else(|| format!("unknown output: {selector}"))?
    } else if let Some(rect) = region {
        let cx = rect.x.saturating_add(rect.width / 2);
        let cy = rect.y.saturating_add(rect.height / 2);
        outputs
            .iter()
            .find(|out| {
                let ow = if out.logical_width > 0 {
                    out.logical_width
                } else {
                    out.width
                };
                let oh = if out.logical_height > 0 {
                    out.logical_height
                } else {
                    out.height
                };
                cx >= out.logical_x
                    && cy >= out.logical_y
                    && cx < out.logical_x.saturating_add(ow)
                    && cy < out.logical_y.saturating_add(oh)
            })
            .or_else(|| outputs.first())
            .ok_or_else(|| "no Wayland outputs available".to_owned())?
    } else {
        outputs
            .first()
            .ok_or_else(|| "no Wayland outputs available".to_owned())?
    };
    let out_w = if chosen.logical_width > 0 {
        chosen.logical_width
    } else {
        chosen.width.max(1)
    };
    let out_h = if chosen.logical_height > 0 {
        chosen.logical_height
    } else {
        chosen.height.max(1)
    };
    let local_region = match region {
        Some(rect) => Some(
            local_region_for_output(rect, chosen.logical_x, chosen.logical_y, out_w, out_h)
                .ok_or_else(|| "capture region outside output bounds".to_owned())?,
        ),
        None => None,
    };
    let total_deadline = Instant::now() + Duration::from_secs(3);
    match backend.output_frame(chosen.id, local_region, show_cursor, total_deadline) {
        Ok(img) => Ok(img),
        Err(err) => {
            if is_cancelled() {
                return Err("capture cancelled".to_owned());
            }
            if let Some(local) = local_region {
                if Instant::now() >= total_deadline {
                    return Err(err.to_string());
                }
                let full = backend
                    .output_frame(chosen.id, None, show_cursor, total_deadline)
                    .map_err(|fallback_err| fallback_err.to_string())?;
                crop_screencopy_image(&full, local, out_w, out_h)
                    .ok_or_else(|| "failed to crop captured output frame".to_owned())
            } else {
                Err(err.to_string())
            }
        }
    }
}

fn temporary_screenshot_file(base: &Path, uid: u32) -> io::Result<fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

    if !base.is_absolute() {
        return Err(io::Error::other("runtime directory must be absolute"));
    }
    let base: PathBuf = base.components().collect();
    if let Err(err) = fs::DirBuilder::new().mode(0o700).create(&base) {
        if err.kind() != io::ErrorKind::AlreadyExists {
            return Err(err);
        }
    }
    let dir = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(&base)?;
    let metadata = dir.metadata()?;
    if metadata.uid() != uid || metadata.mode() & 0o7777 != 0o700 {
        return Err(io::Error::other("unsafe screenshot runtime directory"));
    }
    let nonce = generate_uuid_v4().ok_or_else(|| io::Error::other("randomness unavailable"))?;
    let path = format!("/proc/self/fd/{}/kaze-screenshot-{nonce}", dir.as_raw_fd());
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    fs::remove_file(path)?;
    if file.metadata()?.nlink() != 0 {
        return Err(io::Error::other("screenshot file has unexpected link"));
    }
    Ok(file)
}

enum ScreenshotDestination {
    Saved(PathBuf),
    Temporary(fs::File),
}

impl ScreenshotDestination {
    fn write_encoded(&mut self, encoded: &[u8]) -> io::Result<()> {
        use std::io::Write;

        match self {
            Self::Saved(path) => fs::write(path, encoded),
            Self::Temporary(file) => {
                file.write_all(encoded)?;
                file.flush()
            }
        }
    }

    fn run_grim(&mut self, command: &mut Command) -> io::Result<std::process::Output> {
        use std::io::Seek;

        let timeout = Duration::from_secs(30);
        match self {
            Self::Saved(path) => command_output_bounded(command.arg(path), timeout),
            Self::Temporary(file) => {
                file.set_len(0)?;
                file.rewind()?;
                command_output_with_stdout(
                    command.arg("-"),
                    timeout,
                    None,
                    file.try_clone()?.into(),
                )
            }
        }
    }

    fn read_bytes(&mut self) -> io::Result<Vec<u8>> {
        use std::io::{Read, Seek};

        match self {
            Self::Saved(path) => fs::read(path),
            Self::Temporary(file) => {
                file.rewind()?;
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                Ok(bytes)
            }
        }
    }
}

fn capture_wayland_output_to_file(
    target_output: Option<&str>,
    region: Option<kaze_capture::screenshot_geometry::LogicalRect>,
    show_cursor: bool,
    jpeg: bool,
    quality: u8,
    dest: &mut ScreenshotDestination,
) -> Result<(), String> {
    use kaze_capture::screenshot_image::{encode, ScreenshotFormat};

    let img = capture_wayland_image(target_output, region, show_cursor)?;
    let format = if jpeg {
        ScreenshotFormat::Jpeg
    } else {
        ScreenshotFormat::Png
    };
    let mut encoded = Vec::new();
    encode(&img, format, quality, &mut encoded).map_err(|err| err.to_string())?;
    dest.write_encoded(&encoded).map_err(|err| err.to_string())
}

fn finalize_captured_file(
    mut dest: ScreenshotDestination,
    options: &kaze_capture::screenshot_service::OutputOptions,
    jpeg: bool,
) -> Result<PathBuf, String> {
    let need_bytes = options.copy_to_clipboard
        || (options.pipe_to_command && !options.pipe_command.trim().is_empty());
    if need_bytes {
        let bytes = dest.read_bytes().map_err(|err| err.to_string())?;
        if options.copy_to_clipboard {
            let mime = if jpeg { "image/jpeg" } else { "image/png" };
            if let Ok(mut child) = Command::new("wl-copy")
                .args(["--type", mime])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(&bytes);
                }
                let _ = child.wait();
            }
        }
        if options.pipe_to_command && !options.pipe_command.trim().is_empty() {
            if let Ok(mut child) = Command::new("/bin/sh")
                .args(["-c", &options.pipe_command])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(&bytes);
                }
                let _ = child.wait();
            }
        }
    }
    Ok(match dest {
        ScreenshotDestination::Saved(path) => path,
        ScreenshotDestination::Temporary(_) => PathBuf::new(),
    })
}

pub(crate) fn command_output_bounded(
    command: &mut Command,
    timeout: Duration,
) -> std::io::Result<std::process::Output> {
    command_output_bounded_cancellable(command, timeout, None)
}

pub(crate) fn command_output_bounded_cancellable(
    command: &mut Command,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> std::io::Result<std::process::Output> {
    command_output_with_stdout(command, timeout, cancel, Stdio::piped())
}

fn command_output_with_stdout(
    command: &mut Command,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    stdout: Stdio,
) -> io::Result<std::process::Output> {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;

    let is_cancelled =
        || cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
    if is_cancelled() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "command cancelled",
        ));
    }
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = libc::pid_t::try_from(child.id()).unwrap_or(0);
    let kill_group = |child: &mut std::process::Child| {
        if pid > 0 {
            unsafe {
                let _ = libc::kill(-pid, libc::SIGKILL);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    };
    let deadline = Instant::now() + timeout;
    let check_running = || {
        if is_cancelled() {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "command cancelled",
            ))
        } else if Instant::now() >= deadline {
            Err(io::Error::new(io::ErrorKind::TimedOut, "command timed out"))
        } else {
            Ok(())
        }
    };
    let result = (|| {
        let mut out_pipe = child.stdout.take();
        let mut err_pipe = child.stderr.take();
        if let Some(pipe) = &out_pipe {
            set_nonblocking_fd(pipe.as_raw_fd())?;
        }
        if let Some(pipe) = &err_pipe {
            set_nonblocking_fd(pipe.as_raw_fd())?;
        }
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut buf = [0u8; 8192];
        const MAX_OUT: usize = 32 * 1024 * 1024;
        const MAX_ERR: usize = 1024 * 1024;
        let mut drain = |pipe: &mut dyn Read, bytes: &mut Vec<u8>, cap: usize| {
            for _ in 0..16 {
                check_running()?;
                match pipe.read(&mut buf) {
                    Ok(0) => return Ok(true),
                    Ok(n) => {
                        let room = cap.saturating_sub(bytes.len());
                        bytes.extend_from_slice(&buf[..n.min(room)]);
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => (),
                    Err(err) => return Err(err),
                }
            }
            Ok(false)
        };
        while out_pipe.is_some() || err_pipe.is_some() {
            check_running()?;
            let mut fds = [
                libc::pollfd {
                    fd: out_pipe.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                    events: libc::POLLIN | libc::POLLHUP,
                    revents: 0,
                },
                libc::pollfd {
                    fd: err_pipe.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                    events: libc::POLLIN | libc::POLLHUP,
                    revents: 0,
                },
            ];
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait_ms = remaining.as_millis().clamp(1, 50) as i32;
            let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, wait_ms) };
            if rc < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            if let Some(pipe) = out_pipe.as_mut().filter(|_| fds[0].revents != 0) {
                if drain(pipe, &mut stdout, MAX_OUT)? {
                    out_pipe = None;
                }
            }
            if let Some(pipe) = err_pipe.as_mut().filter(|_| fds[1].revents != 0) {
                if drain(pipe, &mut stderr, MAX_ERR)? {
                    err_pipe = None;
                }
            }
        }
        loop {
            check_running()?;
            if let Some(status) = child.try_wait()? {
                return Ok(std::process::Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            std::thread::sleep(remaining.min(Duration::from_millis(5)));
        }
    })();
    if result.is_err() {
        kill_group(&mut child);
    }
    result
}

pub struct DmenuPrompt {
    pub token: u64,
    pub prompt: String,
    pub items: Vec<LauncherResult>,
}

enum HttpFetchCompletion {
    Location(u64, io::Result<Vec<u8>>),
    Weather(u64, io::Result<Vec<u8>>),
    MediaArt(String, PathBuf, bool),
    CommunityPalette(String, PathBuf, io::Result<Vec<u8>>),
}

pub struct LiveThemeHost {
    config_root: PathBuf,
    cache_root: PathBuf,
    pub pending_community_downloads: Vec<String>,
    pub last_palette: Option<(UiPalette, ResolvedMode)>,
    pub last_generated: Option<(GeneratedPalette, ResolvedMode)>,
}

impl LiveThemeHost {
    fn new(config_root: PathBuf, cache_root: PathBuf) -> Self {
        Self {
            config_root,
            cache_root,
            pending_community_downloads: Vec::new(),
            last_palette: None,
            last_generated: None,
        }
    }
}

impl ThemeHost for LiveThemeHost {
    fn schedule(&self, latitude: Option<f64>, longitude: Option<f64>) -> Schedule {
        Schedule::solar(latitude, longitude, SystemTime::now())
    }

    fn set_mode(&mut self, _mode: ServiceThemeMode) -> Result<(), String> {
        Ok(())
    }

    fn set_color_scheme(&mut self, _source: ThemePaletteSource, _name: &str) -> Result<(), String> {
        Ok(())
    }

    fn load_custom(&self, name: &str) -> Result<GeneratedPalette, String> {
        let path = custom_palette_path(&self.config_root, name)
            .ok_or_else(|| "invalid custom palette name".to_owned())?;
        parse_palette_file(&path)
            .map(|parsed| parsed.expand())
            .ok_or_else(|| format!("missing or invalid custom palette: {name}"))
    }

    fn load_community(&self, name: &str) -> CommunityPalette {
        let path = community_palette_cache_path(&self.cache_root, name);
        if path.exists() {
            match parse_palette_file(&path) {
                Some(parsed) => {
                    let expected = community_palette_catalog_md5(&self.cache_root, name)
                        .trim()
                        .to_ascii_lowercase();
                    let stale = !expected.is_empty()
                        && file_md5_hex(&path).as_deref() != Some(expected.as_str());
                    return CommunityPalette {
                        generated: Some(parsed.expand()),
                        stale,
                    };
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        CommunityPalette {
            generated: None,
            stale: true,
        }
    }

    fn download_community(&mut self, name: &str) {
        if !name.is_empty() && !self.pending_community_downloads.iter().any(|n| n == name) {
            self.pending_community_downloads.push(name.to_owned());
        }
    }

    fn save_custom(
        &mut self,
        wallpaper: &Path,
        scheme: &str,
        palette: &GeneratedPalette,
    ) -> Result<String, String> {
        let wp = wallpaper.to_string_lossy();
        let name = allocate_custom_palette_name(&self.config_root, &wp, scheme)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "unable to allocate custom palette name".to_owned())?;
        save_custom_palette_from_generated(&self.config_root, &name, palette)
            .map_err(|e| e.to_string())?;
        Ok(name)
    }

    fn decode_wallpaper(&mut self, _request: WallpaperRequest) {}

    fn palette_changed(&mut self, palette: &UiPalette, shell_mode: ResolvedMode) {
        self.last_palette = Some((*palette, shell_mode));
    }

    fn theme_resolved(&mut self, palette: &GeneratedPalette, mode: ResolvedMode) {
        self.last_generated = Some((palette.clone(), mode));
    }
}

struct LiveTemplateApplyHost {
    config: Mutex<ApplyConfig>,
    state: Mutex<HashMap<(String, String), String>>,
    state_path: Option<PathBuf>,
}

impl LiveTemplateApplyHost {
    fn new(state_path: Option<PathBuf>) -> Self {
        let loaded = state_path
            .as_deref()
            .map(load_template_apply_state)
            .unwrap_or_default();
        Self {
            config: Mutex::new(ApplyConfig::default()),
            state: Mutex::new(loaded),
            state_path,
        }
    }

    fn set_config(&self, next: ApplyConfig) {
        if let Ok(mut cfg) = self.config.lock() {
            *cfg = next;
        }
    }
}

fn load_template_apply_state(path: &Path) -> HashMap<(String, String), String> {
    let mut map = HashMap::new();
    let Ok(raw) = fs::read_to_string(path) else {
        return map;
    };
    let Ok(table) = raw.parse::<toml::Table>() else {
        return map;
    };
    for (owner, section) in table {
        if let Some(entries) = section.as_table() {
            for (key, val) in entries {
                if let Some(s) = val.as_str() {
                    map.insert((owner.clone(), key.clone()), s.to_owned());
                }
            }
        }
    }
    map
}

fn save_template_apply_state(path: &Path, map: &HashMap<(String, String), String>) {
    let mut root = toml::Table::new();
    let mut sorted: Vec<_> = map.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    for ((owner, key), value) in sorted {
        let section = root
            .entry(owner.clone())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let Some(tbl) = section.as_table_mut() {
            tbl.insert(key.clone(), toml::Value::String(value.clone()));
        }
    }
    if let Ok(text) = toml::to_string_pretty(&root) {
        let _ = write_file_atomic(path, text.as_bytes());
    }
}

impl TemplateApplyHost for LiveTemplateApplyHost {
    fn snapshot(&self) -> ApplyConfig {
        self.config
            .lock()
            .map(|cfg| cfg.clone())
            .unwrap_or_default()
    }

    fn state_string(&self, owner: &str, key: &str) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|map| map.get(&(owner.to_owned(), key.to_owned())).cloned())
    }

    fn set_state_string(&self, owner: &str, key: &str, value: &str) {
        if let Ok(mut map) = self.state.lock() {
            map.insert((owner.to_owned(), key.to_owned()), value.to_owned());
            if let Some(path) = self.state_path.as_deref() {
                save_template_apply_state(path, &map);
            }
        }
    }
}

struct LiveTemplateApplyBackend;

impl TemplateApplyBackend for LiveTemplateApplyBackend {
    fn process_table(
        &self,
        root: &toml::Table,
        path: &Path,
        application: &TemplateApplication<'_>,
    ) -> bool {
        let options = RenderOptions {
            default_mode: application.default_mode.to_owned(),
            image_path: application.image_path.to_owned(),
            scheme_type: application.scheme_type.to_owned(),
            config_table: Some((**application.config_table).clone()),
            ..RenderOptions::default()
        };
        let context = create_context(application.palette, options);
        context.process_config_templates(root, path)
    }

    fn run_undo(
        &self,
        command: &str,
        cancel: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(), String> {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err("cancelled".to_owned());
        }
        let output = command_output_bounded(
            Command::new("/bin/sh").args(["-c", command]),
            Duration::from_secs(10),
        )
        .map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }
}

type ProcessCacheEntry = (u32, u64, String, u64, String);

#[derive(Default)]
struct LauncherSessionCache {
    vms: Option<Vec<VmLauncherEntry>>,
    projects: Option<Vec<String>>,
    keybinds: Option<Vec<(String, String, String)>>,
    ssh_hosts: Option<Vec<(String, String)>>,
    processes: Option<Vec<ProcessCacheEntry>>,
    services: Option<Vec<(String, String, String)>>,
}

pub struct LiveFeatures {
    dmenu: Option<DmenuIpc>,
    dmenu_fd: Option<RawFd>,
    pending_dmenu: Option<u64>,
    active_dmenu_provider: Option<DmenuStdinProvider>,
    calendar_events: Vec<kaze_calendar::CalendarEvent>,
    calendar_service: Option<CalendarService>,
    calendar_credentials: Option<std::sync::mpsc::Receiver<(String, SecureBuffer)>>,
    calendar_cache_path: Option<PathBuf>,
    calendar_cache_loaded: bool,
    calendar_reminders: CalendarReminderMonitor,
    storage_key_provider: Option<Arc<StorageKeyProvider>>,
    location_service: LocationService,
    weather_service: WeatherService,
    weather_active: bool,
    http_client: Option<HttpClient>,
    http_done: Arc<Mutex<Vec<HttpFetchCompletion>>>,
    http_in_flight: HashMap<String, String>,
    pub media_art_downloaded: Option<(String, PathBuf)>,
    pub screen_time: ScreenTimeService,
    screen_time_loaded: bool,
    theme_service: ThemeService<LiveThemeHost>,
    template_apply_host: Arc<LiveTemplateApplyHost>,
    template_apply_service: Option<TemplateApplyService>,
    community_palette_ready: bool,
    cache_root: PathBuf,
    plugin_manager: PluginManager,
    plugin_providers: Vec<PluginLauncherProvider>,
    dmenu_providers: Vec<(DmenuProvider, String, String, bool)>,
    ignored_panels: Vec<String>,
    launcher_cache: LauncherSessionCache,
}

pub fn resolve_kaze_bin(name: &str) -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let local = PathBuf::from(home).join(".local/bin").join(name);
        if local.is_file() {
            return Some(local);
        }
    }
    None
}

pub fn resolve_kaze_vm_bin() -> Option<PathBuf> {
    resolve_kaze_bin("kaze-vm")
}

pub fn spawn_detached_program(program: &Path, args: &[&str]) -> std::io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn spawn_detached_kaze_vm(args: &[&str]) -> std::io::Result<()> {
    let bin = resolve_kaze_vm_bin()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "kaze-vm not found"))?;
    let mut child = Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub struct VmLauncherEntry {
    pub name: String,
    pub distro: String,
    pub state: String,
    pub ssh_port: Option<u16>,
    pub cpus: u32,
    pub mem_mb: u32,
    pub disk_size: String,
    pub firmware: String,
    pub port_forwards: Vec<String>,
    pub share_dir: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmSnapshotEntry {
    pub tag: String,
    pub date: String,
    pub vm_size: String,
}

pub fn parse_kaze_vm_list_json(bytes: &[u8]) -> Vec<VmLauncherEntry> {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    if let Some(arr) = val.get("vms").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let port_forwards: Vec<String> = item
                .get("port_forwards")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|entry| {
                            if let Some(s) = entry.as_str() {
                                let t = s.trim();
                                (!t.is_empty()).then(|| t.to_owned())
                            } else if let (Some(h), Some(g)) = (
                                entry.get("host").and_then(|v| v.as_u64()),
                                entry.get("guest").and_then(|v| v.as_u64()),
                            ) {
                                Some(format!("{h}:{g}"))
                            } else {
                                None
                            }
                        })
                        .take(8)
                        .collect()
                })
                .unwrap_or_default();
            let share_dir = item
                .get("share_dir")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            entries.push(VmLauncherEntry {
                name: name.to_owned(),
                distro: item
                    .get("distro")
                    .and_then(|v| v.as_str())
                    .unwrap_or("custom")
                    .to_owned(),
                state: item
                    .get("state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("stopped")
                    .to_owned(),
                ssh_port: item
                    .get("ssh_port")
                    .and_then(|v| v.as_u64())
                    .and_then(|p| u16::try_from(p).ok()),
                cpus: item
                    .get("cpus")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(2),
                mem_mb: item
                    .get("mem_mb")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(1024),
                disk_size: item
                    .get("disk_size")
                    .and_then(|v| v.as_str())
                    .unwrap_or("-")
                    .to_owned(),
                firmware: item
                    .get("firmware")
                    .and_then(|v| v.as_str())
                    .unwrap_or("bios-fast")
                    .to_owned(),
                port_forwards,
                share_dir,
            });
        }
    }
    entries
}

pub fn query_kaze_vm_list() -> (bool, Vec<VmLauncherEntry>) {
    let Some(bin) = resolve_kaze_vm_bin() else {
        return (false, Vec::new());
    };
    let mut cmd = Command::new(bin);
    cmd.args(["list", "--json"]);
    let Ok(out) = command_output_bounded(&mut cmd, Duration::from_millis(600)) else {
        return (true, Vec::new());
    };
    if !out.status.success() {
        return (true, Vec::new());
    }
    (true, parse_kaze_vm_list_json(&out.stdout))
}

pub fn parse_kaze_vm_snapshots_json(bytes: &[u8]) -> Vec<VmSnapshotEntry> {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    val.get("snapshots")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let tag = item.get("tag").and_then(|v| v.as_str())?.trim();
                    if tag.is_empty() {
                        return None;
                    }
                    Some(VmSnapshotEntry {
                        tag: tag.to_owned(),
                        date: item
                            .get("date")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_owned(),
                        vm_size: item
                            .get("vm_size")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn query_kaze_vm_snapshots(vm_name: &str) -> Result<Vec<VmSnapshotEntry>, String> {
    let bin = resolve_kaze_vm_bin().ok_or_else(|| "kaze-vm CLI not found".to_owned())?;
    let mut cmd = Command::new(bin);
    cmd.args(["snapshot", "list", vm_name, "--json"]);
    let out = command_output_bounded(&mut cmd, Duration::from_secs(3))
        .map_err(|e| format!("Snapshot list failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            "Failed to list snapshots".to_owned()
        } else {
            err
        });
    }
    Ok(parse_kaze_vm_snapshots_json(&out.stdout))
}

pub fn run_kaze_vm_snapshot_op(action: &str, vm_name: &str, snap_name: &str) -> Result<(), String> {
    if !matches!(action, "save" | "restore" | "rm") {
        return Err(format!("Invalid snapshot action: {action}"));
    }
    let bin = resolve_kaze_vm_bin().ok_or_else(|| "kaze-vm CLI not found".to_owned())?;
    let mut cmd = Command::new(bin);
    cmd.args(["snapshot", action, vm_name, snap_name, "--json"]);
    let out = command_output_bounded(&mut cmd, Duration::from_secs(15))
        .map_err(|e| format!("Snapshot {action} failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            format!("Snapshot {action} failed")
        } else {
            err
        });
    }
    Ok(())
}

pub fn spawn_detached_shell_command(cmd: &str) -> std::io::Result<()> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn resolved_caldav_endpoint(account: &kaze_config::config_types::CalendarAccount) -> &str {
    if account.provider.eq_ignore_ascii_case("icloud") && account.server_url.is_empty() {
        "https://caldav.icloud.com/"
    } else {
        account.server_url.as_str()
    }
}

fn caldav_endpoint_allowed(account: &kaze_config::config_types::CalendarAccount) -> bool {
    if account.username.is_empty()
        && account.password_file.is_empty()
        && account.credential_source != CalendarCredentialSource::SecretService
    {
        return true;
    }
    let endpoint = resolved_caldav_endpoint(account);
    if endpoint.starts_with("https://") {
        return true;
    }
    let Some(rest) = endpoint.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        _ => authority,
    };
    host.eq_ignore_ascii_case("localhost")
        || host == "[::1]"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
}

impl LiveFeatures {
    pub fn new_headless() -> Self {
        let state_dir = std::env::var_os("XDG_STATE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".local/state"))
            })
            .map(|p| p.join("kaze-shell"))
            .unwrap_or_default();
        let weather_cache =
            (!state_dir.as_os_str().is_empty()).then(|| state_dir.join("weather-cache.json"));
        let loc_cache =
            (!state_dir.as_os_str().is_empty()).then(|| state_dir.join("location-cache.json"));
        let st_path = if state_dir.as_os_str().is_empty() {
            PathBuf::from("screen-time.json")
        } else {
            state_dir.join("screen-time.json")
        };
        let template_state_path = (!state_dir.as_os_str().is_empty())
            .then(|| state_dir.join("theme-templates-state.toml"));
        let calendar_cache_path =
            (!state_dir.as_os_str().is_empty()).then(|| state_dir.join("calendar-cache.enc"));
        let cache_root = std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".cache"))
            })
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join("kaze-shell");
        let config_root = kaze_config::config_service::ConfigPaths::from_environment().config_dir;
        let theme_host = LiveThemeHost::new(config_root, cache_root.clone());
        let now = SystemTime::now();
        Self {
            dmenu: None,
            dmenu_fd: None,
            pending_dmenu: None,
            active_dmenu_provider: None,
            calendar_events: Vec::new(),
            calendar_service: None,
            calendar_credentials: None,
            calendar_cache_path,
            calendar_cache_loaded: false,
            calendar_reminders: CalendarReminderMonitor::default(),
            storage_key_provider: None,
            location_service: LocationService::with_cache(
                SysLocationConfig::default(),
                loc_cache,
                now,
            ),
            weather_service: WeatherService::with_cache(
                SysWeatherConfig::default(),
                weather_cache,
                now,
            ),
            weather_active: false,
            http_client: None,
            http_done: Arc::new(Mutex::new(Vec::new())),
            http_in_flight: HashMap::new(),
            media_art_downloaded: None,
            screen_time: ScreenTimeService::new(st_path),
            screen_time_loaded: false,
            theme_service: ThemeService::new(
                theme_host,
                ServiceThemeConfig::default(),
                PathBuf::new(),
            ),
            template_apply_host: Arc::new(LiveTemplateApplyHost::new(template_state_path)),
            template_apply_service: None,
            community_palette_ready: false,
            cache_root,
            plugin_manager: PluginManager::new(
                PluginPaths {
                    state: PathBuf::new(),
                    local: PathBuf::new(),
                },
                Default::default(),
            ),
            plugin_providers: Vec::new(),
            dmenu_providers: Vec::new(),
            ignored_panels: Vec::new(),
            launcher_cache: LauncherSessionCache::default(),
        }
    }

    pub fn clear_launcher_session_cache(&mut self) {
        self.launcher_cache = LauncherSessionCache::default();
    }

    pub fn start_dmenu(&mut self) -> std::io::Result<()> {
        use kaze_core::core::poll_source::{PollFd, PollSource};
        let path = resolve_dmenu_socket_path()?;
        let mut listener = DmenuIpc::bind(&path)?;
        let mut fds = Vec::<PollFd>::new();
        listener.append_poll_fds(&mut fds);
        self.dmenu_fd = fds.first().map(|fd| fd.fd);
        self.dmenu = Some(listener);
        Ok(())
    }

    pub fn append_dmenu_poll_fds(&mut self, out: &mut Vec<libc::pollfd>) -> (usize, i32) {
        use kaze_core::core::poll_source::PollSource;
        let Some(ipc) = self.dmenu.as_mut() else {
            return (0, -1);
        };
        let mut fds = Vec::new();
        ipc.append_poll_fds(&mut fds);
        let timeout = ipc.poll_timeout_ms();
        let count = fds.len();
        for fd in fds {
            out.push(libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            });
        }
        (count, timeout)
    }

    pub fn dispatch_dmenu_poll(
        &mut self,
        fds: &[libc::pollfd],
        start: usize,
    ) -> Option<DmenuPrompt> {
        use kaze_core::core::poll_source::{PollFd, PollSource};
        let ipc = self.dmenu.as_mut()?;
        let converted: Vec<PollFd> = fds
            .iter()
            .map(|fd| PollFd {
                fd: fd.fd,
                events: fd.events,
                revents: fd.revents,
            })
            .collect();
        ipc.dispatch(&converted, start);
        let mut requests = ipc.take_requests();
        let request = requests.pop()?;
        for old in requests {
            ipc.complete(old.token, None);
        }
        if let Some(prev_token) = self.pending_dmenu.replace(request.token) {
            if prev_token != request.token {
                ipc.complete(prev_token, None);
            }
        }
        let prompt = dmenu_prompt(&request);
        self.active_dmenu_provider = Some(request.provider);
        Some(prompt)
    }

    pub fn dmenu_fd(&self) -> Option<RawFd> {
        self.dmenu_fd
    }

    pub fn poll_dmenu(&mut self) -> Option<DmenuPrompt> {
        use kaze_core::core::poll_source::PollSource;
        let ipc = self.dmenu.as_mut()?;
        let mut fds = Vec::new();
        ipc.append_poll_fds(&mut fds);
        let mut raw: Vec<_> = fds
            .iter()
            .map(|fd| libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            })
            .collect();
        let result = unsafe { libc::poll(raw.as_mut_ptr(), raw.len() as libc::nfds_t, 0) };
        if result > 0 {
            for (fd, ready) in fds.iter_mut().zip(raw.iter()) {
                fd.revents = ready.revents;
            }
            ipc.dispatch(&fds, 0);
        }
        let mut requests = ipc.take_requests();
        let request = requests.pop()?;
        for old in requests {
            ipc.complete(old.token, None);
        }
        if let Some(prev_token) = self.pending_dmenu.replace(request.token) {
            if prev_token != request.token {
                ipc.complete(prev_token, None);
            }
        }
        let prompt = dmenu_prompt(&request);
        self.active_dmenu_provider = Some(request.provider);
        Some(prompt)
    }

    pub fn query_dmenu(&self, query: &str) -> Vec<LauncherResult> {
        let Some(provider) = &self.active_dmenu_provider else {
            return Vec::new();
        };
        let mut results = provider.query(query);
        let trimmed = query.trim();
        if results.is_empty() && !trimmed.is_empty() {
            results.push(LauncherResult {
                id: trimmed.to_owned(),
                provider_id: "dmenu".into(),
                title: trimmed.to_owned(),
                subtitle: "Use custom input".into(),
                score: 1.0,
                ..LauncherResult::default()
            });
        }
        results
    }

    pub fn finish_dmenu(&mut self, selection: Option<&str>) {
        self.active_dmenu_provider = None;
        if let (Some(ipc), Some(token)) = (&mut self.dmenu, self.pending_dmenu.take()) {
            ipc.complete(token, selection);
        }
    }

    pub(crate) fn dmenu_provider(
        entry: &kaze_config::config_types::DmenuEntryConfig,
    ) -> DmenuProvider {
        let mut provider = DmenuProvider::new(
            &entry.id,
            entry.prefix.clone().unwrap_or_default(),
            entry.command.clone(),
        );
        provider.execute = entry.exec.clone();
        provider.freeform = entry.freeform;
        provider.global_search = entry.global;
        provider
    }

    pub fn reload_launcher_providers(&mut self, config: &PublicConfig) {
        self.ignored_panels = config.shell.launcher.panels.ignored.clone();
        self.dmenu_providers = config
            .shell
            .launcher
            .dmenu
            .entries
            .iter()
            .map(|entry| {
                let provider = Self::dmenu_provider(entry);
                let label = entry
                    .label
                    .clone()
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| entry.id.clone());
                let glyph = entry
                    .glyph
                    .clone()
                    .filter(|g| !g.trim().is_empty())
                    .unwrap_or_else(|| "terminal".to_owned());
                (provider, label, glyph, false)
            })
            .collect();
    }

    pub fn dmenu_provider_overview(&self) -> Vec<(String, String, String, String, String)> {
        self.dmenu_providers
            .iter()
            .map(|(provider, label, glyph, _)| {
                (
                    provider.id().to_owned(),
                    label.clone(),
                    provider.prefix.clone(),
                    provider.command.clone(),
                    glyph.clone(),
                )
            })
            .collect()
    }

    pub fn activate_dmenu_result(&self, provider_id: &str, id: &str) -> bool {
        let Some((provider, _, _, _)) = self
            .dmenu_providers
            .iter()
            .find(|(p, _, _, _)| p.id() == provider_id)
        else {
            return false;
        };
        if let Some(template) = &provider.execute {
            let cmd = template.replace("{selection}", id).replace("{}", id);
            return !cmd.trim().is_empty() && spawn_detached_shell_command(&cmd).is_ok();
        }
        false
    }

    pub fn search_providers(
        &mut self,
        query: &str,
        windows: &[(String, String)],
        wallpapers: &[PathBuf],
        clipboard_entries: &[(usize, String, bool)],
    ) -> Vec<LauncherResult> {
        self.search_providers_with_config(
            query,
            windows,
            wallpapers,
            clipboard_entries,
            &LauncherConfig::default(),
        )
    }

    pub fn search_providers_with_config(
        &mut self,
        query: &str,
        windows: &[(String, String)],
        wallpapers: &[PathBuf],
        clipboard_entries: &[(usize, String, bool)],
        config: &LauncherConfig,
    ) -> Vec<LauncherResult> {
        let trimmed = query.trim();
        let common_prefix = launcher_common_prefix(config);
        if trimmed == common_prefix {
            return Vec::new();
        }
        if let Some(dev_results) = search_dev_utils(trimmed) {
            return dev_results;
        }
        let calc_prefix = launcher_provider_prefix_for(config, "calc");
        if strip_launcher_prefix(trimmed, &calc_prefix).is_some() || trimmed.starts_with('=') {
            return Vec::new();
        }
        let emoji_prefix = launcher_provider_prefix_for(config, "emoji");
        if let Some(sub) = strip_launcher_prefix(trimmed, &emoji_prefix) {
            return search_emoji(sub);
        }
        if let Some(cmd) = trimmed.strip_prefix('>') {
            let cmd = cmd.trim();
            if cmd.is_empty() {
                return Vec::new();
            }
            return vec![LauncherResult {
                id: format!("cmd:{cmd}"),
                provider_id: "Commands".into(),
                title: format!("Run: {cmd}"),
                subtitle: "Execute shell command".into(),
                icon_name: "terminal".into(),
                score: 100.0,
                ..LauncherResult::default()
            }];
        }
        let window_provider = WindowProvider {
            windows: windows
                .iter()
                .map(|(id, title)| Window {
                    id: id.clone(),
                    title: title.clone(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let wallpaper_provider = WallpaperProvider {
            candidates: wallpapers.to_vec(),
        };
        let normalize_window = |mut r: LauncherResult| {
            if !r.id.starts_with("window:") {
                r.id = format!("window:{}", r.id);
            }
            r
        };
        let normalize_wallpaper = |mut r: LauncherResult| {
            if !r.id.starts_with("wallpaper:") {
                r.id = format!("wallpaper:{}", r.id);
            }
            r
        };
        let win_prefix = launcher_provider_prefix_for(config, "window");
        if let Some(sub) =
            strip_launcher_prefix(trimmed, &win_prefix).or_else(|| trimmed.strip_prefix('@'))
        {
            return window_provider
                .query(sub.trim())
                .into_iter()
                .map(normalize_window)
                .collect();
        }
        let wall_prefix = launcher_provider_prefix_for(config, "wallpaper");
        if let Some(sub) =
            strip_launcher_prefix(trimmed, &wall_prefix).or_else(|| trimmed.strip_prefix('#'))
        {
            return wallpaper_provider
                .query(sub.trim())
                .into_iter()
                .map(normalize_wallpaper)
                .collect();
        }
        let panel_provider = PanelProvider {
            available: [
                "control-center",
                "settings",
                "clipboard",
                "calendar",
                "color-picker",
                "keybinds",
                "notifications",
                "theme-hub",
                "wallpaper",
                "vm",
                "session",
                "switcher",
                "overview",
            ]
            .into_iter()
            .filter(|name| !self.ignored_panels.iter().any(|ig| ig == name))
            .map(str::to_owned)
            .collect(),
            ..PanelProvider::default()
        };
        let panel_prefix = launcher_provider_prefix_for(config, "panel");
        if let Some(sub) = strip_launcher_prefix(trimmed, &panel_prefix) {
            return panel_provider
                .query(sub)
                .into_iter()
                .map(|mut r| {
                    if !r.id.starts_with("panel:") {
                        r.id = format!("panel:{}", r.id);
                    }
                    r
                })
                .collect();
        }
        let session_provider = SessionProvider {
            actions: [
                LauncherSessionAction::Lock,
                LauncherSessionAction::Logout,
                LauncherSessionAction::Suspend,
                LauncherSessionAction::Reboot,
                LauncherSessionAction::Shutdown,
            ]
            .into_iter()
            .map(|action| SessionEntry {
                action,
                enabled: true,
                label: None,
                glyph: None,
                command_override: None,
            })
            .collect(),
            lock_enabled: true,
        };
        let vm_prefix = launcher_provider_prefix_for(config, "vm");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &vm_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let vms = self
                .launcher_cache
                .vms
                .get_or_insert_with(|| query_kaze_vm_list().1)
                .clone();
            let mut out = Vec::new();
            let mut push_vm_item = |id: String,
                                    title: String,
                                    subtitle: String,
                                    icon: &str,
                                    badge: &str,
                                    base_score: f64| {
                let hay = format!("{} {} {}", title, subtitle, id).to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    let score = if sub.is_empty() {
                        base_score
                    } else if title.to_ascii_lowercase().starts_with(&sub) {
                        base_score + 100.0
                    } else {
                        base_score
                    };
                    out.push(LauncherResult {
                        id,
                        provider_id: "vm".to_owned(),
                        title,
                        subtitle,
                        glyph_name: icon.to_owned(),
                        badge: badge.to_owned(),
                        score,
                        ..LauncherResult::default()
                    });
                }
            };
            push_vm_item(
                "vm:hub".to_owned(),
                "Open Virtual Machines Hub".to_owned(),
                "Manage and launch KVM virtual machines".to_owned(),
                "cpu",
                "Hub",
                900.0,
            );
            for vm in &vms {
                if vm.state == "running" {
                    let port_txt = vm
                        .ssh_port
                        .map_or_else(|| "-".to_owned(), |p| p.to_string());
                    push_vm_item(
                        format!("vm:ssh:{}", vm.name),
                        format!("SSH: {}", vm.name),
                        format!("{} - running on port {}", vm.distro, port_txt),
                        "terminal",
                        "Running",
                        850.0,
                    );
                    push_vm_item(
                        format!("vm:stop:{}", vm.name),
                        format!("Stop: {}", vm.name),
                        format!("Graceful shutdown ({})", vm.distro),
                        "player-stop",
                        "Stop",
                        800.0,
                    );
                } else {
                    push_vm_item(
                        format!("vm:start:{}", vm.name),
                        format!("Start: {}", vm.name),
                        format!("{} - boot KVM instance", vm.distro),
                        "play",
                        "Start",
                        820.0,
                    );
                    push_vm_item(
                        format!("vm:ssh:{}", vm.name),
                        format!("Start + SSH: {}", vm.name),
                        format!("{} - boot and open Foot terminal", vm.distro),
                        "terminal",
                        "SSH",
                        810.0,
                    );
                }
            }
            for (distro_id, label, desc) in [
                ("alpine", "Alpine Linux", "Fastest minimal cloud image"),
                ("debian", "Debian 12", "Bookworm cloud image"),
                ("arch", "Arch Linux", "Rolling cloud-init image"),
                ("ubuntu", "Ubuntu 24.04", "Noble LTS cloud image"),
                ("fedora", "Fedora Cloud", "Fedora cloud base image"),
            ] {
                push_vm_item(
                    format!("vm:new:{distro_id}"),
                    format!("New {label} VM"),
                    format!("{desc} - boot + SSH in Foot"),
                    "plus",
                    "New",
                    700.0,
                );
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            return out;
        }
        let projects_prefix = launcher_provider_prefix_for(config, "projects");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &projects_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let projects = self
                .launcher_cache
                .projects
                .get_or_insert_with(query_kaze_projects)
                .clone();
            let mut out = Vec::new();
            for path in projects {
                let name = Path::new(&path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&path)
                    .to_owned();
                let hay = format!("{} {}", name, path).to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    let score = if sub.is_empty() {
                        700.0
                    } else if name.to_ascii_lowercase().starts_with(&sub) {
                        900.0
                    } else {
                        750.0
                    };
                    out.push(LauncherResult {
                        id: format!("proj:{path}"),
                        provider_id: "projects".to_owned(),
                        title: name,
                        subtitle: path,
                        glyph_name: "folder".to_owned(),
                        badge: "Project".to_owned(),
                        score,
                        ..LauncherResult::default()
                    });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            return out;
        }
        let clip_prefix = launcher_provider_prefix_for(config, "clipboard");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &clip_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let mut out = Vec::new();
            for (rank, (idx, text, pinned)) in clipboard_entries.iter().enumerate() {
                let single: String = text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(120)
                    .collect();
                if single.is_empty() {
                    continue;
                }
                if sub.is_empty()
                    || text.to_ascii_lowercase().contains(&sub)
                    || single.to_ascii_lowercase().contains(&sub)
                {
                    let base = (900.0 - rank as f64).max(100.0) + if *pinned { 50.0 } else { 0.0 };
                    out.push(LauncherResult {
                        id: format!("clip:{idx}"),
                        provider_id: "clipboard".to_owned(),
                        title: single,
                        subtitle: if *pinned {
                            "Pinned clipboard entry".to_owned()
                        } else {
                            "Clipboard history - Enter to copy".to_owned()
                        },
                        glyph_name: "clipboard".to_owned(),
                        badge: if *pinned {
                            "Pinned".to_owned()
                        } else {
                            String::new()
                        },
                        score: base,
                        ..LauncherResult::default()
                    });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            out.truncate(40);
            return out;
        }
        let keybinds_prefix = launcher_provider_prefix_for(config, "keybinds");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &keybinds_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let binds = self
                .launcher_cache
                .keybinds
                .get_or_insert_with(query_kaze_keybinds)
                .clone();
            let mut out = Vec::new();
            for (group, chord, desc) in binds {
                let hay = format!("{group} {chord} {desc}").to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    let score = if sub.is_empty() {
                        700.0
                    } else if desc.to_ascii_lowercase().starts_with(&sub) {
                        900.0
                    } else {
                        750.0
                    };
                    out.push(LauncherResult {
                        id: format!("copy:{chord}"),
                        provider_id: "keybinds".to_owned(),
                        title: desc,
                        subtitle: format!("[{group}] {chord}"),
                        glyph_name: "key".to_owned(),
                        badge: chord,
                        score,
                        ..LauncherResult::default()
                    });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            out.truncate(50);
            return out;
        }
        let theme_prefix = launcher_provider_prefix_for(config, "theme");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &theme_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let mut out = Vec::new();
            for (id, title, subtitle, badge, base) in [
                (
                    "theme:mode:dark",
                    "Dark Mode",
                    "Switch shell and templates to dark mode",
                    "Mode",
                    920.0,
                ),
                (
                    "theme:mode:light",
                    "Light Mode",
                    "Switch shell and templates to light mode",
                    "Mode",
                    910.0,
                ),
            ] {
                let hay = format!("{title} {subtitle}").to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    out.push(LauncherResult {
                        id: id.to_owned(),
                        provider_id: "theme".to_owned(),
                        title: title.to_owned(),
                        subtitle: subtitle.to_owned(),
                        glyph_name: "palette".to_owned(),
                        badge: badge.to_owned(),
                        score: base,
                        ..LauncherResult::default()
                    });
                }
            }
            for pal in kaze_theme::builtin_palettes::builtin_palettes() {
                let name = pal.name;
                if sub.is_empty() || name.to_ascii_lowercase().contains(&sub) {
                    let score = if name.to_ascii_lowercase().starts_with(&sub) && !sub.is_empty() {
                        950.0
                    } else {
                        800.0
                    };
                    out.push(LauncherResult {
                        id: format!("theme:builtin:{name}"),
                        provider_id: "theme".to_owned(),
                        title: name.to_owned(),
                        subtitle: "Apply built-in color scheme".to_owned(),
                        glyph_name: "palette".to_owned(),
                        badge: "Palette".to_owned(),
                        score,
                        ..LauncherResult::default()
                    });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            return out;
        }
        let ssh_prefix = launcher_provider_prefix_for(config, "ssh");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &ssh_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let hosts = self
                .launcher_cache
                .ssh_hosts
                .get_or_insert_with(query_ssh_hosts)
                .clone();
            let mut out = Vec::new();
            for (alias, detail) in hosts {
                let hay = format!("{alias} {detail}").to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    let score = if alias.to_ascii_lowercase().starts_with(&sub) && !sub.is_empty() {
                        900.0
                    } else {
                        750.0
                    };
                    out.push(LauncherResult {
                        id: format!("ssh:{alias}"),
                        provider_id: "ssh".to_owned(),
                        title: alias,
                        subtitle: if detail.is_empty() {
                            "Open SSH session in terminal".to_owned()
                        } else {
                            detail
                        },
                        glyph_name: "terminal".to_owned(),
                        badge: "SSH".to_owned(),
                        score,
                        ..LauncherResult::default()
                    });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            return out;
        }
        let kill_prefix = launcher_provider_prefix_for(config, "kill");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &kill_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let procs = self
                .launcher_cache
                .processes
                .get_or_insert_with(query_user_processes)
                .clone();
            let mut out = Vec::new();
            for (pid, starttime, comm, rss_kib, cmdline) in procs {
                let hay = format!("{comm} {pid} {cmdline}").to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    let rss_mib = rss_kib as f64 / 1024.0;
                    let score = if comm.to_ascii_lowercase().starts_with(&sub) && !sub.is_empty() {
                        900.0 + rss_mib.min(500.0)
                    } else {
                        500.0 + rss_mib.min(500.0)
                    };
                    let preview: String = cmdline.chars().take(90).collect();
                    out.push(LauncherResult {
                        id: format!("kill:{pid}:{starttime}"),
                        provider_id: "kill".to_owned(),
                        title: format!("{comm} (PID {pid})"),
                        subtitle: if preview.is_empty() {
                            format!("{rss_mib:.1} MiB - send SIGTERM")
                        } else {
                            format!("{rss_mib:.1} MiB - {preview}")
                        },
                        glyph_name: "x".to_owned(),
                        badge: "SIGTERM".to_owned(),
                        score,
                        ..LauncherResult::default()
                    });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            out.truncate(40);
            return out;
        }
        let svc_prefix = launcher_provider_prefix_for(config, "services");
        if let Some(raw_sub) = strip_launcher_prefix(trimmed, &svc_prefix) {
            let sub = raw_sub.to_ascii_lowercase();
            let svcs = self
                .launcher_cache
                .services
                .get_or_insert_with(query_user_services)
                .clone();
            let mut out = Vec::new();
            for (unit, state, desc) in svcs {
                let hay = format!("{unit} {state} {desc}").to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    let score = if unit.to_ascii_lowercase().starts_with(&sub) && !sub.is_empty() {
                        900.0
                    } else if state == "active" {
                        750.0
                    } else {
                        650.0
                    };
                    out.push(LauncherResult {
                        id: format!("svc:restart:{unit}"),
                        provider_id: "services".to_owned(),
                        title: unit,
                        subtitle: if desc.is_empty() {
                            format!("{state} - press Enter to restart")
                        } else {
                            format!("{state} - {desc}")
                        },
                        glyph_name: "server".to_owned(),
                        badge: state,
                        score,
                        ..LauncherResult::default()
                    });
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            out.truncate(40);
            return out;
        }
        let session_prefix = launcher_provider_prefix_for(config, "session");
        if let Some(sub) = strip_launcher_prefix(trimmed, &session_prefix) {
            return session_provider
                .query(sub)
                .into_iter()
                .map(|mut r| {
                    if !r.id.starts_with("session:") {
                        r.id = format!("session:{}", r.id);
                    }
                    r
                })
                .collect();
        }
        for (provider, _, _, loaded) in &mut self.dmenu_providers {
            if !provider.prefix.is_empty()
                && (trimmed == provider.prefix
                    || trimmed.starts_with(&format!("{} ", provider.prefix)))
            {
                if !*loaded {
                    if let Ok(out) = provider.load_candidates(None) {
                        provider.replace_candidates(&out);
                    }
                    *loaded = true;
                }
                let sub = trimmed.strip_prefix(&provider.prefix).unwrap_or("").trim();
                return provider.query(sub);
            }
        }
        if !common_prefix.is_empty() && trimmed.starts_with(common_prefix) {
            return Vec::new();
        }
        let mut results = Vec::new();
        if launcher_provider_global_for(config, "window") {
            results.extend(
                window_provider
                    .query(trimmed)
                    .into_iter()
                    .map(normalize_window),
            );
        }
        if launcher_provider_global_for(config, "wallpaper") {
            results.extend(
                wallpaper_provider
                    .query(trimmed)
                    .into_iter()
                    .map(normalize_wallpaper),
            );
        }
        if launcher_provider_global_for(config, "panel") {
            results.extend(panel_provider.query(trimmed).into_iter().map(|mut r| {
                if !r.id.starts_with("panel:") {
                    r.id = format!("panel:{}", r.id);
                }
                r
            }));
        }
        if launcher_provider_global_for(config, "session") {
            results.extend(session_provider.query(trimmed).into_iter().map(|mut r| {
                if !r.id.starts_with("session:") {
                    r.id = format!("session:{}", r.id);
                }
                r
            }));
        }
        if launcher_provider_global_for(config, "emoji") && !trimmed.is_empty() {
            results.extend(search_emoji(trimmed).into_iter().take(12));
        }
        for (provider, _, _, loaded) in &mut self.dmenu_providers {
            if provider.include_in_global_search() {
                if !*loaded {
                    if let Ok(out) = provider.load_candidates(None) {
                        provider.replace_candidates(&out);
                    }
                    *loaded = true;
                }
                results.extend(provider.query(trimmed));
            }
        }
        for provider in &self.plugin_providers {
            results.extend(provider.query(trimmed));
        }
        results.sort_by(|a, b| b.score.total_cmp(&a.score));
        results
    }

    pub fn set_storage_key_provider(&mut self, provider: Arc<StorageKeyProvider>) {
        self.storage_key_provider = Some(provider);
    }

    pub fn set_calendar_cache_path(&mut self, path: PathBuf) {
        self.calendar_cache_path = Some(path);
    }

    pub fn sync_calendar_cache(&mut self) -> bool {
        if self.calendar_cache_loaded {
            return false;
        }
        let (Some(service), Some(path), Some(key)) = (
            self.calendar_service.as_mut(),
            self.calendar_cache_path.as_ref(),
            self.storage_key_provider
                .as_ref()
                .and_then(|provider| provider.derive_key(StorageKeyPurpose::CalendarEvents)),
        ) else {
            return false;
        };
        if service.load_cache(path, &key).unwrap_or(false) {
            self.calendar_cache_loaded = true;
            self.calendar_events = service.snapshot().events.clone();
            self.calendar_reminders
                .set_snapshot(service.snapshot().clone(), unix_now());
            return true;
        }
        false
    }

    pub fn request_calendar_credentials(
        &mut self,
        config: &PublicConfig,
        store: Option<kaze_calendar::calendar_credential_store::CalendarCredentialStore>,
    ) {
        use kaze_calendar::calendar_credential_store::CredentialKind;
        self.calendar_credentials = None;
        let Some(store) = store.filter(|_| config.calendar.enabled) else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let mut requested = false;
        for account in &config.calendar.accounts {
            if account.credential_source != CalendarCredentialSource::SecretService
                || account.id.is_empty()
            {
                continue;
            }
            let kind = match account.r#type.to_ascii_lowercase().as_str() {
                "google" => CredentialKind::RefreshToken,
                "caldav" => CredentialKind::Password,
                _ => continue,
            };
            let tx = tx.clone();
            let id = account.id.clone();
            store.lookup(kind, &account.id, move |result| {
                if let Ok(secret) = result {
                    let _ = tx.send((id, secret));
                }
            });
            requested = true;
        }
        self.calendar_credentials = requested.then_some(rx);
    }

    pub fn apply_calendar_credentials(&mut self) {
        if let (Some(service), Some(credentials)) =
            (&mut self.calendar_service, &self.calendar_credentials)
        {
            for (id, secret) in credentials.try_iter() {
                service.update_credential(&id, secret);
            }
        }
    }

    pub fn reload_calendar(&mut self, config: &PublicConfig) {
        self.calendar_events.clear();
        self.calendar_cache_loaded = false;
        self.calendar_reminders.settings = ReminderSettings {
            enabled: config.calendar.reminders.enabled,
            default_lead_minutes: config.calendar.reminders.default_lead_minutes,
            use_event_reminders: config.calendar.reminders.use_event_reminders,
            all_day_digest_time: config.calendar.reminders.all_day_digest_time.clone(),
        };
        if !config.calendar.enabled || config.calendar.accounts.is_empty() {
            self.calendar_service = None;
            if config.calendar.accounts.is_empty() {
                let path = kaze_calendar::vdir_reader::default_vdir_path();
                if let Ok(collections) = kaze_calendar::vdir_reader::discover(&path, 4) {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |v| v.as_secs() as i64);
                    let window = kaze_calendar::TimeWindow {
                        start: now.saturating_sub(366 * 86400),
                        end: now.saturating_add(366 * 86400),
                    };
                    let mut remaining = 20_000;
                    for collection in collections {
                        if let Ok(mut events) = kaze_calendar::vdir_reader::load_events(
                            &collection,
                            window,
                            &mut remaining,
                            None,
                        ) {
                            self.calendar_events.append(&mut events);
                        }
                    }
                }
            }
            return;
        }
        let ca_bundle = PathBuf::from("/etc/ssl/certs/ca-certificates.crt");
        let mut service = match self.calendar_service.take() {
            Some(existing) => existing,
            None => match CalendarService::new(ca_bundle) {
                Ok(created) => created,
                Err(_) => return,
            },
        };
        let mut accounts = Vec::new();
        for acct in &config.calendar.accounts {
            let password = if acct.credential_source == CalendarCredentialSource::File
                && !acct.password_file.is_empty()
            {
                kaze_calendar::calendar_credential_store::read_credential_file(Path::new(
                    &acct.password_file,
                ))
                .ok()
                .map(Arc::new)
            } else {
                None
            };
            let backend = match acct.r#type.to_ascii_lowercase().as_str() {
                "vdir" => CalendarBackend::Vdir(PathBuf::from(&acct.path)),
                "google" => {
                    let tok = password
                        .as_deref()
                        .map(|b| SecureBuffer::from_bytes(b.bytes()))
                        .unwrap_or_default();
                    CalendarBackend::Google {
                        refresh_token: tok,
                        access: None,
                    }
                }
                _ if !caldav_endpoint_allowed(acct) => {
                    kaze_core::core::log::log_warn(format_args!(
                        "Skipping CalDAV account: credentials require HTTPS or explicit loopback"
                    ));
                    continue;
                }
                _ => CalendarBackend::CalDav {
                    credentials: CalDavCredentials {
                        endpoint: resolved_caldav_endpoint(acct).to_owned(),
                        username: acct.username.clone(),
                        password,
                        allow_redirect_auth: false,
                        tls: None,
                    },
                    direct: None,
                },
            };
            accounts.push(ServiceCalendarAccount {
                id: acct.id.clone(),
                selected: acct.calendars.clone(),
                backend,
            });
        }
        let interval = (config.calendar.refresh_minutes > 0)
            .then(|| Duration::from_secs((config.calendar.refresh_minutes as u64) * 60));
        service.set_accounts(accounts);
        service.set_interval(interval);
        if let (Some(path), Some(key)) = (
            self.calendar_cache_path.as_ref(),
            self.storage_key_provider
                .as_ref()
                .and_then(|provider| provider.derive_key(StorageKeyPurpose::CalendarEvents)),
        ) {
            if service.load_cache(path, &key).unwrap_or(false) {
                self.calendar_cache_loaded = true;
            }
        }
        service.refresh();
        self.calendar_events = service.snapshot().events.clone();
        self.calendar_reminders
            .set_snapshot(service.snapshot().clone(), unix_now());
        self.calendar_service = Some(service);
    }

    pub fn reload_weather(&mut self, config: &PublicConfig, active: bool) {
        self.weather_active = active && config.weather.enabled;
        let now = SystemTime::now();
        self.location_service.reload(
            SysLocationConfig {
                auto_locate: config.location.auto_locate,
                address: config.location.address.clone(),
                latitude: config.location.latitude,
                longitude: config.location.longitude,
            },
            now,
        );
        self.weather_service.reload(
            SysWeatherConfig {
                enabled: config.weather.enabled,
                effects: config.weather.effects,
                refresh_minutes: config.weather.refresh_minutes.max(5) as u32,
                imperial: config.weather.unit.eq_ignore_ascii_case("imperial"),
            },
            now,
        );
        self.weather_service
            .set_location(self.location_service.resolved_location(), now);
    }

    pub fn request_weather_refresh(&mut self) {
        self.weather_active = true;
        let now = SystemTime::now();
        self.weather_service.request_refresh(now);
    }

    pub fn weather_snapshot(&self) -> Option<&WeatherSnapshot> {
        self.weather_service.snapshot()
    }

    pub fn weather_imperial(&self) -> bool {
        self.weather_service.use_imperial()
    }

    pub fn ensure_screen_time_loaded(
        &mut self,
        desktop_entries: Vec<kaze_system::desktop_entry::DesktopEntry>,
    ) {
        self.screen_time.set_desktop_entries(desktop_entries);
        if !self.screen_time_loaded {
            self.screen_time_loaded = true;
            self.screen_time.load();
        }
    }

    pub fn request_media_art_download(&mut self, url: &str) {
        if url.is_empty()
            || url.len() > 2048
            || url.bytes().any(|b| b <= 0x20 || b == 0x7f)
            || !(url.starts_with("http://") || url.starts_with("https://"))
            || self.http_in_flight.contains_key(url)
            || self.http_in_flight.len() >= 16
        {
            return;
        }
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(|base| PathBuf::from(base).join("kaze-shell"))
            .unwrap_or_else(|| {
                let uid = unsafe { libc::geteuid() };
                PathBuf::from(format!("/tmp/kaze-shell-{uid}"))
            });
        if !ensure_private_art_dir(&dir) {
            return;
        }
        let mut hash = 5381u64;
        for b in url.as_bytes() {
            hash = hash.wrapping_mul(33).wrapping_add(u64::from(*b));
        }
        let dest = dir.join(format!("mpris-art-{hash:x}"));
        match fs::symlink_metadata(&dest) {
            Ok(meta) if meta.file_type().is_file() => {
                self.media_art_downloaded = Some((url.to_owned(), dest));
                return;
            }
            Ok(_) => return,
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return,
            Err(_) => {}
        }
        let client = self
            .http_client
            .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
        let done = Arc::clone(&self.http_done);
        let url_owned = url.to_owned();
        let dest_clone = dest.clone();
        self.http_in_flight
            .insert(url.to_owned(), dest.to_string_lossy().into_owned());
        client.download(url.to_owned(), dest, move |ok| {
            if let Ok(mut list) = done.lock() {
                list.push(HttpFetchCompletion::MediaArt(url_owned, dest_clone, ok));
            }
        });
    }

    pub fn append_network_poll_fds(&mut self, out: &mut Vec<libc::pollfd>) -> (usize, usize, i32) {
        let now = SystemTime::now();
        let mut timeout = -1i32;
        let merge = |cur: i32, next: i32| -> i32 {
            if next < 0 {
                cur
            } else if cur < 0 {
                next
            } else {
                cur.min(next)
            }
        };
        if self.weather_active && self.weather_service.enabled() {
            if let Some(req) = self.location_service.tick(now) {
                let client = self
                    .http_client
                    .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
                let done = Arc::clone(&self.http_done);
                let serial = req.serial;
                client.request(HttpRequest::get(req.url), move |resp| {
                    let res = if resp.transport_ok && (200..300).contains(&resp.status) {
                        Ok(resp.body)
                    } else {
                        Err(io::Error::other("http error"))
                    };
                    if let Ok(mut list) = done.lock() {
                        list.push(HttpFetchCompletion::Location(serial, res));
                    }
                });
            }
            if let Some(req) = self.weather_service.tick(now) {
                let client = self
                    .http_client
                    .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
                let done = Arc::clone(&self.http_done);
                let serial = req.serial;
                client.request(HttpRequest::get(req.url), move |resp| {
                    let res = if resp.transport_ok && (200..300).contains(&resp.status) {
                        Ok(resp.body)
                    } else {
                        Err(io::Error::other("http error"))
                    };
                    if let Ok(mut list) = done.lock() {
                        list.push(HttpFetchCompletion::Weather(serial, res));
                    }
                });
            }
            timeout = merge(timeout, self.location_service.poll_timeout_ms(now));
            timeout = merge(timeout, self.weather_service.poll_timeout_ms(now));
        }
        let mut cal_fds = Vec::new();
        if let Some(cal) = self.calendar_service.as_mut() {
            let mut src = CalendarPollSource(cal);
            src.append_poll_fds(&mut cal_fds);
            timeout = merge(timeout, src.poll_timeout_ms());
        }
        let rem_t = CalendarReminderPollSource(&mut self.calendar_reminders).poll_timeout_ms();
        timeout = merge(timeout, rem_t);
        let cal_count = cal_fds.len();
        for fd in cal_fds {
            out.push(libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            });
        }
        let mut http_fds = Vec::new();
        if let Some(http) = self.http_client.as_mut() {
            http.add_poll_fds(&mut http_fds);
            timeout = merge(timeout, http.timeout_ms());
        }
        let http_count = http_fds.len();
        for fd in http_fds {
            out.push(libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            });
        }
        (cal_count, http_count, timeout)
    }

    pub fn dispatch_network_poll(
        &mut self,
        cal_ready: &[libc::pollfd],
        http_ready: &[libc::pollfd],
    ) -> (bool, bool, Vec<ReminderEvent>) {
        let mut calendar_changed = false;
        let mut weather_changed = false;
        let now_sys = SystemTime::now();
        let now_unix = unix_now();
        if let Some(cal) = self.calendar_service.as_mut() {
            let fds: Vec<kaze_core::core::poll_source::PollFd> = cal_ready
                .iter()
                .map(|p| kaze_core::core::poll_source::PollFd {
                    fd: p.fd,
                    events: p.events,
                    revents: p.revents,
                })
                .collect();
            CalendarPollSource(cal).dispatch(&fds, 0);
            if !cal.take_changes().is_empty() {
                self.calendar_events = cal.snapshot().events.clone();
                self.calendar_reminders
                    .set_snapshot(cal.snapshot().clone(), now_unix);
                if let (Some(path), Some(key)) = (
                    self.calendar_cache_path.as_ref(),
                    self.storage_key_provider.as_ref().and_then(|provider| {
                        provider.derive_key(StorageKeyPurpose::CalendarEvents)
                    }),
                ) {
                    if cal.save_cache(path, &key).is_ok() {
                        self.calendar_cache_loaded = true;
                        if let Some(provider) = &self.storage_key_provider {
                            provider.note_encrypted_data_exists();
                        }
                    }
                }
                calendar_changed = true;
            }
        }
        CalendarReminderPollSource(&mut self.calendar_reminders).dispatch(&[], 0);
        let reminders = self.calendar_reminders.take_events();
        if let Some(http) = self.http_client.as_mut() {
            let fds: Vec<kaze_core::core::poll_source::PollFd> = http_ready
                .iter()
                .map(|p| kaze_core::core::poll_source::PollFd {
                    fd: p.fd,
                    events: p.events,
                    revents: p.revents,
                })
                .collect();
            http.dispatch(&fds, 0);
        }
        let items = self
            .http_done
            .lock()
            .map(|mut list| std::mem::take(&mut *list))
            .unwrap_or_default();
        for item in items {
            match item {
                HttpFetchCompletion::Location(serial, res) => {
                    if self.location_service.complete(
                        serial,
                        res.as_deref().map_err(|_| io::Error::other("err")),
                        now_sys,
                    ) {
                        self.weather_service
                            .set_location(self.location_service.resolved_location(), now_sys);
                        weather_changed = true;
                    }
                }
                HttpFetchCompletion::Weather(serial, res) => {
                    if self.weather_service.complete(
                        serial,
                        res.as_deref().map_err(|_| io::Error::other("err")),
                        now_sys,
                    ) {
                        weather_changed = true;
                    }
                }
                HttpFetchCompletion::MediaArt(url, dest, ok) => {
                    self.http_in_flight.remove(&url);
                    if ok && dest.is_file() {
                        self.media_art_downloaded = Some((url, dest));
                    }
                }
                HttpFetchCompletion::CommunityPalette(name, dest, res) => {
                    let key = format!("community-palette:{name}");
                    self.http_in_flight.remove(&key);
                    let ok = match res {
                        Ok(bytes) if parse_palette_json(&bytes).is_some() => {
                            write_file_atomic(&dest, &bytes).is_ok()
                        }
                        _ => false,
                    };
                    self.theme_service
                        .on_community_downloaded(&name, ok, Instant::now());
                    if ok {
                        self.community_palette_ready = true;
                    }
                }
            }
        }
        (calendar_changed, weather_changed, reminders)
    }

    pub fn calendar_events(&self) -> &[kaze_calendar::CalendarEvent] {
        &self.calendar_events
    }

    pub fn month_events(&self, year: i32, month: u32) -> Vec<(u32, String)> {
        self.calendar_events
            .iter()
            .filter_map(|event| {
                let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
                let seconds = event.start as libc::time_t;
                if unsafe { libc::localtime_r(&seconds, &mut tm) }.is_null()
                    || tm.tm_year + 1900 != year
                    || (tm.tm_mon + 1) as u32 != month
                {
                    return None;
                }
                Some((tm.tm_mday as u32, event.title.clone()))
            })
            .collect()
    }

    pub fn screenshot_output_options_from_config(config: &PublicConfig) -> ScreenshotOutputOptions {
        let sc = &config.shell.screenshot;
        ScreenshotOutputOptions {
            save_to_file: sc.save_to_file,
            copy_to_clipboard: sc.copy_to_clipboard,
            pipe_to_command: sc.pipe_to_command,
            freeze_screen: sc.freeze_screen,
            confirm_region: sc.confirm_region,
            remember_last_region: sc.remember_last_region,
            show_cursor: sc.show_cursor,
            annotate: sc.annotate,
            skip_annotate_on_copy_save: sc.skip_annotate_on_copy_save,
            close_on_copy: sc.close_on_copy,
            close_on_save: sc.close_on_save,
            copy_on_close: sc.copy_on_close,
            pipe_command: sc.pipe_command.clone(),
            directory: if sc.directory.trim().is_empty() {
                PathBuf::new()
            } else {
                PathBuf::from(&sc.directory)
            },
            filename_pattern: sc.filename_pattern.clone(),
            append_mode_suffix: sc.append_mode_suffix,
            format: match sc.format {
                kaze_config::config_types::ScreenshotFormat::Jpeg => CaptureScreenshotFormat::Jpeg,
                _ => CaptureScreenshotFormat::Png,
            },
            quality: sc.quality.clamp(1, 100) as u8,
            backdrop: None,
            geom_only: false,
            save_only_path: None,
        }
    }

    pub fn take_screenshot_with_config(
        config: &PublicConfig,
        mode: &str,
    ) -> Result<PathBuf, String> {
        let mut parts = mode.trim().splitn(2, char::is_whitespace);
        let base_mode = parts.next().unwrap_or("");
        let args = parts.next().unwrap_or("");
        let defaults = Self::screenshot_output_options_from_config(config);
        let request =
            parse_screenshot_ipc_request(args, defaults, None).map_err(|e| e.to_string())?;
        Self::new_headless().take_screenshot(base_mode, &request)
    }

    pub fn take_screenshot(
        &mut self,
        mode: &str,
        request: &ScreenshotIpcRequest,
    ) -> Result<PathBuf, String> {
        if mode == "annotate" {
            return Err("annotation requires the interactive screenshot UI".into());
        }
        if !matches!(mode, "fullscreen" | "region" | "window") {
            return Err(format!("unsupported screenshot mode: {mode}"));
        }
        let options = &request.options;
        let dir = if !options.directory.as_os_str().is_empty() {
            options.directory.clone()
        } else {
            std::env::var_os("XDG_PICTURES_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .filter(|v| !v.is_empty())
                        .map(|path| PathBuf::from(path).join("Pictures/Screenshots"))
                })
                .unwrap_or_else(std::env::temp_dir)
        };
        if options.save_to_file && options.save_only_path.is_none() {
            fs::create_dir_all(&dir)
                .map_err(|e| format!("cannot create screenshot directory: {e}"))?;
        }
        let now_dur = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("system clock is invalid: {e}"))?;
        let unix_secs = now_dur.as_secs() as i64;
        let stamp = format!("{}-{}", now_dur.as_secs(), now_dur.subsec_nanos());
        let jpeg = options.format == CaptureScreenshotFormat::Jpeg;
        let quality = options.quality.clamp(1, 100);
        let ext = if jpeg { "jpg" } else { "png" };
        let pattern = options.filename_pattern.trim();
        let fname = if pattern.is_empty() {
            if options.append_mode_suffix {
                format!("Screenshot-{stamp}-{mode}.{ext}")
            } else {
                format!("Screenshot-{stamp}.{ext}")
            }
        } else {
            let formatted =
                format_local_unix_time(unix_secs, pattern).replace("%Y%m%d-%H%M%S", &stamp);
            let sanitized: String = formatted
                .chars()
                .map(|c| {
                    if c == '/' || c == '\\' || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            let base = if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
                format!("Screenshot-{stamp}")
            } else {
                sanitized
            };
            let with_mode = if options.append_mode_suffix
                && !base.ends_with(&format!("-{mode}"))
                && !base.ends_with(".png")
                && !base.ends_with(".jpg")
                && !base.ends_with(".jpeg")
            {
                format!("{base}-{mode}")
            } else {
                base
            };
            if with_mode.ends_with(".png")
                || with_mode.ends_with(".jpg")
                || with_mode.ends_with(".jpeg")
            {
                with_mode
            } else {
                format!("{with_mode}.{ext}")
            }
        };
        let mut dest = if let Some(explicit) = &options.save_only_path {
            if let Some(parent) = explicit.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create screenshot directory: {e}"))?;
            }
            ScreenshotDestination::Saved(explicit.clone())
        } else if options.save_to_file {
            ScreenshotDestination::Saved(dir.join(&fname))
        } else {
            let uid = unsafe { libc::geteuid() };
            let base = std::env::var_os("XDG_RUNTIME_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(format!("/tmp/kaze-runtime-{uid}")));
            ScreenshotDestination::Temporary(
                temporary_screenshot_file(&base, uid)
                    .map_err(|err| format!("cannot create private screenshot: {err}"))?,
            )
        };
        let mut grim_geometry: Option<String> = None;
        let mut grim_output: Option<String> = None;
        let mut wayland_error: Option<String> = None;
        let target_arg = request.target.trim();
        if mode == "fullscreen" && target_arg != "pick" && target_arg != "all" {
            match capture_wayland_output_to_file(
                (!target_arg.is_empty()).then_some(target_arg),
                None,
                options.show_cursor,
                jpeg,
                quality,
                &mut dest,
            ) {
                Ok(()) => return finalize_captured_file(dest, options, jpeg),
                Err(err) => wayland_error = Some(err),
            }
        }
        match mode {
            "fullscreen" => {
                if target_arg == "pick" {
                    let geometry =
                        command_output_bounded(&mut Command::new("slurp"), Duration::from_secs(30))
                            .map_err(|e| format!("slurp unavailable or timed out: {e}"))?;
                    if !geometry.status.success() {
                        return Err("slurp did not select an output".into());
                    }
                    grim_geometry =
                        Some(String::from_utf8_lossy(&geometry.stdout).trim().to_owned());
                } else if !target_arg.is_empty() && target_arg != "all" {
                    grim_output = Some(target_arg.to_owned());
                }
            }
            "region" => {
                if let Some(rect) = parse_geometry_rect(target_arg) {
                    match capture_wayland_output_to_file(
                        None,
                        Some(rect),
                        options.show_cursor,
                        jpeg,
                        quality,
                        &mut dest,
                    ) {
                        Ok(()) => return finalize_captured_file(dest, options, jpeg),
                        Err(err) => {
                            wayland_error = Some(err);
                            grim_geometry = Some(format!(
                                "{},{} {}x{}",
                                rect.x, rect.y, rect.width, rect.height
                            ));
                        }
                    }
                } else if !target_arg.is_empty() {
                    return Err("screenshot-region does not accept a positional target".into());
                } else {
                    let geometry =
                        command_output_bounded(&mut Command::new("slurp"), Duration::from_secs(30))
                            .map_err(|e| format!("slurp unavailable or timed out: {e}"))?;
                    if !geometry.status.success() {
                        return Err("slurp did not select a region".into());
                    }
                    let geom_str = String::from_utf8_lossy(&geometry.stdout).trim().to_owned();
                    if let Some(rect) = parse_geometry_rect(&geom_str) {
                        match capture_wayland_output_to_file(
                            None,
                            Some(rect),
                            options.show_cursor,
                            jpeg,
                            quality,
                            &mut dest,
                        ) {
                            Ok(()) => return finalize_captured_file(dest, options, jpeg),
                            Err(err) => wayland_error = Some(err),
                        }
                    }
                    grim_geometry = Some(geom_str);
                }
            }
            "window" => {
                if !target_arg.is_empty() {
                    return Err("screenshot-window does not accept a positional target".into());
                }
                let active = command_output_bounded(
                    Command::new("hyprctl").args(["activewindow", "-j"]),
                    Duration::from_secs(5),
                )
                .map_err(|e| format!("hyprctl unavailable or timed out: {e}"))?;
                if !active.status.success() {
                    return Err("hyprctl could not query the active window".into());
                }
                let win_rect = parse_hyprctl_active_window_rect(&active.stdout)?;
                match capture_wayland_output_to_file(
                    None,
                    Some(win_rect),
                    options.show_cursor,
                    jpeg,
                    quality,
                    &mut dest,
                ) {
                    Ok(()) => return finalize_captured_file(dest, options, jpeg),
                    Err(err) => wayland_error = Some(err),
                }
                grim_geometry = Some(format!(
                    "{},{} {}x{}",
                    win_rect.x, win_rect.y, win_rect.width, win_rect.height
                ));
            }
            _ => return Err("unsupported screenshot request".into()),
        }
        let mut command = Command::new("grim");
        if options.show_cursor {
            command.arg("-c");
        }
        if jpeg {
            command.args(["-t", "jpeg", "-q", &quality.to_string()]);
        }
        if let Some(out) = &grim_output {
            command.args(["-o", out]);
        }
        if let Some(geom) = &grim_geometry {
            command.args(["-g", geom]);
        }
        let output = dest.run_grim(&mut command).map_err(|e| {
            if let Some(wl) = wayland_error.as_deref() {
                format!("wayland screencopy failed ({wl}); grim fallback unavailable: {e}")
            } else {
                format!("grim unavailable or timed out: {e}")
            }
        })?;
        if !output.status.success() {
            return Err(format!(
                "grim failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let written = match &dest {
            ScreenshotDestination::Saved(path) => path.is_file(),
            ScreenshotDestination::Temporary(file) => {
                file.metadata().map_err(|e| e.to_string())?.len() > 0
            }
        };
        if !written {
            return Err("grim reported success but did not write a screenshot".into());
        }
        finalize_captured_file(dest, options, jpeg)
    }

    pub fn resolve_theme_style(config: &PublicConfig) -> ThemeStyle {
        Self::resolve_theme_style_with_wallpaper(config, None).0
    }

    pub fn resolve_app_theme_dark(config: &PublicConfig) -> bool {
        match config.theme.mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::Auto => {
                kaze_theme::theme_service::Schedule::solar(
                    config.location.latitude,
                    config.location.longitude,
                    SystemTime::now(),
                )
                .night
            }
        }
    }

    pub fn resolve_theme_style_with_wallpaper(
        config: &PublicConfig,
        wallpaper_path: Option<&str>,
    ) -> (
        ThemeStyle,
        Option<kaze_theme::palette::GeneratedPalette>,
        bool,
    ) {
        let solar_night = matches!(config.theme.mode, ThemeMode::Auto)
            || matches!(
                config.theme.shell_mode,
                kaze_config::config_types::ShellThemeMode::Auto
            );
        let solar_night = if solar_night {
            kaze_theme::theme_service::Schedule::solar(
                config.location.latitude,
                config.location.longitude,
                SystemTime::now(),
            )
            .night
        } else {
            false
        };
        let mode_dark = match config.theme.mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::Auto => solar_night,
        };
        let dark = match config.theme.shell_mode {
            kaze_config::config_types::ShellThemeMode::Follow => mode_dark,
            kaze_config::config_types::ShellThemeMode::Dark => true,
            kaze_config::config_types::ShellThemeMode::Light => false,
            kaze_config::config_types::ShellThemeMode::Auto => solar_night,
        };
        let fallback = if dark {
            ThemeStyle::dark_default()
        } else {
            ThemeStyle::light_default()
        };
        let mut generated = match config.theme.source {
            kaze_config::config_types::PaletteSource::Wallpaper => wallpaper_path
                .filter(|p| Path::new(p).is_file())
                .and_then(|path| {
                    let scheme =
                        kaze_theme::scheme::scheme_from_str(&config.theme.wallpaper_scheme)
                            .unwrap_or(kaze_theme::scheme::Scheme::Content);
                    let loaded = kaze_theme::image_loader::load_and_resize(path, scheme).ok()?;
                    kaze_theme::palette_generator::generate(&loaded.rgb, scheme).ok()
                }),
            kaze_config::config_types::PaletteSource::Custom => {
                let config_root =
                    kaze_config::config_service::ConfigPaths::from_environment().config_dir;
                kaze_theme::custom_palettes::custom_palette_path(
                    &config_root,
                    &config.theme.custom_palette,
                )
                .and_then(|p| kaze_theme::fixed_palette_json::parse_palette_file(&p))
                .map(|parsed| parsed.expand())
            }
            kaze_config::config_types::PaletteSource::Community => {
                let cache_root = std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
                    .unwrap_or_else(|| PathBuf::from("/tmp"))
                    .join("kaze-shell");
                let path = kaze_theme::community_palettes::community_palette_cache_path(
                    &cache_root,
                    &config.theme.community_palette,
                );
                kaze_theme::fixed_palette_json::parse_palette_file(&path)
                    .map(|parsed| parsed.expand())
            }
            kaze_config::config_types::PaletteSource::Builtin => None,
        };
        if generated.is_none() {
            if let Some(palette) = find_builtin_palette(&config.theme.builtin_palette) {
                generated = Some(GeneratedPalette {
                    dark: palette.dark.expand(true),
                    light: palette.light.expand(false),
                });
            }
        }
        let typography_scale = if config.accessibility.font_scale.is_finite()
            && config.accessibility.font_scale > 0.0
        {
            config.accessibility.font_scale.clamp(0.5, 2.5)
        } else {
            1.0
        };
        let Some(mut gen) = generated else {
            let mut fallback = fallback;
            fallback.typography_scale = typography_scale;
            return (fallback, None, dark);
        };
        if config.theme.pure_black_dark {
            kaze_theme::palette_transform::apply_pure_black_dark(&mut gen);
        }
        if config.accessibility.high_contrast {
            kaze_theme::palette_transform::apply_high_contrast(&mut gen);
        }
        let expanded = map_generated_palette_mode(if dark { &gen.dark } else { &gen.light });
        let ui_palette = Palette::from_theme_palette(&expanded);
        let style = ThemeStyle {
            surface_variant: ui_palette.surface_container,
            resolved_palette: Some(ui_palette),
            typography_scale,
            ..ThemeStyle::from_palette(&ui_palette)
        };
        (style, Some(gen), dark)
    }

    pub fn sync_color_scheme_async(config: &PublicConfig, dark: bool) {
        if cfg!(test) || !config.theme.sync_color_scheme {
            return;
        }
        let scheme = if dark { "prefer-dark" } else { "prefer-light" };
        let _ = spawn_detached_shell_command(&format!(
            "gsettings set org.gnome.desktop.interface color-scheme {scheme} >/dev/null 2>&1"
        ));
    }

    fn resolve_user_config_home() -> PathBuf {
        if let Some(config_home) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(config_home);
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join(".config");
        }
        PathBuf::new()
    }

    fn apply_builtin_rust_templates_in(
        config: &PublicConfig,
        enriched: &GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<&str>,
        config_home: &Path,
    ) -> usize {
        if !config.theme.templates.enable_builtin_templates || config_home.as_os_str().is_empty() {
            return 0;
        }
        let options = RenderOptions {
            default_mode: if dark { "dark" } else { "light" }.to_owned(),
            image_path: wallpaper_path.unwrap_or("").to_owned(),
            scheme_type: config.theme.wallpaper_scheme.clone(),
            ..RenderOptions::default()
        };
        let mut context = create_context(enriched, options);
        let user_root = build_user_template_root_from_config(&config.theme.templates);
        if !config.theme.templates.custom_colors.is_empty() {
            let _ = context.apply_custom_colors(&user_root);
        }
        let mut applied = 0usize;
        for id in &config.theme.templates.builtin_ids {
            if id == "imv" {
                let output = config_home.join("imv/kaze-theme");
                let bg = context.render("{{ colors.surface.default.hex_stripped }}");
                let fg = context.render("{{ colors.on_surface.default.hex_stripped }}");
                let ov_bg =
                    context.render("{{ colors.surface_container_high.default.hex_stripped }}");
                if bg.error_count == 0 && fg.error_count == 0 && ov_bg.error_count == 0 {
                    let base_cfg = fs::read_to_string(config_home.join("imv/config"))
                        .unwrap_or_else(|_| BUILTIN_IMV_TEMPLATE.to_owned());
                    let merged = merge_imv_theme_colors(
                        &base_cfg,
                        bg.text.trim(),
                        fg.text.trim(),
                        ov_bg.text.trim(),
                    );
                    if fs::read(&output).is_ok_and(|prev| prev == merged.as_bytes())
                        || write_file_atomic(&output, merged.as_bytes()).is_ok()
                    {
                        applied += 1;
                    }
                }
                continue;
            }
            if id == "firefox" {
                let paths = kaze_theme::firefox_theme::FirefoxThemePaths::from_env();
                let rendered = context.render(BUILTIN_FIREFOX_COLORS_JSON);
                if rendered.error_count == 0
                    && write_file_atomic(&paths.colors_json, rendered.text.as_bytes()).is_ok()
                {
                    let exe =
                        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kaze-shell"));
                    let mode = if dark { "dark" } else { "light" };
                    let _ = kaze_theme::firefox_theme::apply_firefox_theme(
                        &paths,
                        &paths.colors_json,
                        &exe,
                        mode,
                    );
                    applied += 1;
                }
                continue;
            }
            let Some((output, source)) = builtin_template_spec(id, config_home) else {
                continue;
            };
            let rendered = context.render(source);
            if rendered.error_count != 0 {
                continue;
            }
            if fs::read(&output).is_ok_and(|prev| prev == rendered.text.as_bytes()) {
                applied += 1;
                continue;
            }
            if write_file_atomic(&output, rendered.text.as_bytes()).is_ok() {
                applied += 1;
            }
        }
        applied
    }

    pub fn apply_theme_templates_in(
        config: &PublicConfig,
        palette: &GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<&str>,
        config_home: &Path,
        home: &Path,
    ) -> usize {
        let mut enriched = palette.clone();
        ensure_terminal_tokens(&mut enriched);
        let options = RenderOptions {
            default_mode: if dark { "dark" } else { "light" }.to_owned(),
            image_path: wallpaper_path.unwrap_or("").to_owned(),
            scheme_type: config.theme.wallpaper_scheme.clone(),
            ..RenderOptions::default()
        };
        let mut context = create_context(&enriched, options);
        let user_root = build_user_template_root_from_config(&config.theme.templates);
        if !config.theme.templates.custom_colors.is_empty() {
            let _ = context.apply_custom_colors(&user_root);
        }
        let mut applied = 0usize;
        let gtk3_dir = config_home.join("gtk-3.0");
        let gtk4_dir = config_home.join("gtk-4.0");
        let mut gtk3_files = Vec::new();
        let mut gtk4_files = Vec::new();
        let toolkits = kaze_theme::gtk_extensions::GtkToolkits {
            gtk3: gtk3_dir.exists(),
            gtk4: gtk4_dir.exists(),
        };
        if config.theme.templates.enable_builtin_templates {
            let builtin_toml =
                kaze_core::core::resource_paths::asset_path("templates/builtin.toml");
            if builtin_toml.is_file() {
                if let Ok(raw) = fs::read_to_string(&builtin_toml) {
                    if let Ok(root) = raw.parse::<toml::Table>() {
                        if context.process_config_templates(&root, &builtin_toml) {
                            applied += 1;
                        }
                    }
                }
            }
            applied += Self::apply_builtin_rust_templates_in(
                config,
                &enriched,
                dark,
                wallpaper_path,
                config_home,
            );
        }
        if config.theme.templates.enable_community_templates {
            let community_dir = kaze_theme::community_templates::community_templates_cache_dir();
            for id in &config.theme.templates.community_ids {
                if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
                    continue;
                }
                let cfg_path = community_dir.join(id).join("template.toml");
                if !cfg_path.is_file() {
                    continue;
                }
                if let Ok(raw) = fs::read_to_string(&cfg_path) {
                    if let Ok(mut root) = raw.parse::<toml::Table>() {
                        for ext in kaze_theme::gtk_extensions::prepare_gtk_extensions(
                            &mut root, id, &toolkits, &gtk3_dir, &gtk4_dir,
                        ) {
                            match ext.toolkit {
                                kaze_theme::gtk_extensions::GtkToolkit::Gtk3 => {
                                    gtk3_files.push(ext.file_name);
                                }
                                kaze_theme::gtk_extensions::GtkToolkit::Gtk4 => {
                                    gtk4_files.push(ext.file_name);
                                }
                            }
                        }
                        if context.process_config_templates(&root, &cfg_path) {
                            applied += 1;
                        }
                    }
                }
            }
        }
        if toolkits.gtk3 {
            kaze_theme::gtk_extensions::sync_gtk_extensions(&gtk3_dir, gtk3_files);
        }
        if toolkits.gtk4 {
            kaze_theme::gtk_extensions::sync_gtk_extensions(&gtk4_dir, gtk4_files);
        }
        if !config.theme.templates.user_templates.is_empty() {
            let user_cfg = config_home.join("kaze-shell/config.toml");
            if context.process_config_templates(&user_root, &user_cfg) {
                applied += 1;
            }
        }
        let _ = home;
        applied
    }

    pub fn theme_service(&self) -> &ThemeService<LiveThemeHost> {
        &self.theme_service
    }

    pub fn theme_service_mut(&mut self) -> &mut ThemeService<LiveThemeHost> {
        &mut self.theme_service
    }

    pub fn sync_theme(&mut self, config: &PublicConfig, wallpaper_path: Option<&str>) {
        let map_mode = |m: ThemeMode| match m {
            ThemeMode::Dark => ServiceThemeMode::Dark,
            ThemeMode::Light => ServiceThemeMode::Light,
            ThemeMode::Auto => ServiceThemeMode::Auto,
        };
        let shell_mode = match config.theme.shell_mode {
            ShellThemeMode::Follow => None,
            ShellThemeMode::Dark => Some(ServiceThemeMode::Dark),
            ShellThemeMode::Light => Some(ServiceThemeMode::Light),
            ShellThemeMode::Auto => Some(ServiceThemeMode::Auto),
        };
        let source = match config.theme.source {
            ConfigPaletteSource::Builtin => ThemePaletteSource::Builtin,
            ConfigPaletteSource::Wallpaper => ThemePaletteSource::Wallpaper,
            ConfigPaletteSource::Community => ThemePaletteSource::Community,
            ConfigPaletteSource::Custom => ThemePaletteSource::Custom,
        };
        let terminal_colors = match config.theme.terminal_colors {
            ConfigTerminalColors::Palette => ThemeTerminalColors::Palette,
            ConfigTerminalColors::Standard => ThemeTerminalColors::Standard,
        };
        let theme_cfg = ServiceThemeConfig {
            mode: map_mode(config.theme.mode),
            shell_mode,
            source,
            builtin_palette: config.theme.builtin_palette.clone(),
            wallpaper_scheme: config.theme.wallpaper_scheme.clone(),
            community_palette: config.theme.community_palette.clone(),
            custom_palette: config.theme.custom_palette.clone(),
            terminal_colors,
            pure_black_dark: config.theme.pure_black_dark,
            high_contrast: config.accessibility.high_contrast,
        };
        let wp = wallpaper_path.map(PathBuf::from).unwrap_or_default();
        self.theme_service.set_auto_coordinates(
            config.location.latitude,
            config.location.longitude,
            Instant::now(),
        );
        self.theme_service
            .on_config_reload(theme_cfg, wp, Instant::now());
        let pending =
            std::mem::take(&mut self.theme_service.host_mut().pending_community_downloads);
        for name in pending {
            self.request_community_palette_fetch(&name);
        }
    }

    pub fn request_community_palette_fetch(&mut self, name: &str) {
        if name.trim().is_empty() {
            return;
        }
        let dest = community_palette_cache_path(&self.cache_root, name);
        if dest.is_file() {
            if parse_palette_file(&dest).is_some() {
                let expected = community_palette_catalog_md5(&self.cache_root, name)
                    .trim()
                    .to_ascii_lowercase();
                if expected.is_empty() || file_md5_hex(&dest).as_deref() == Some(expected.as_str())
                {
                    return;
                }
            } else {
                let _ = fs::remove_file(&dest);
            }
        }
        let key = format!("community-palette:{name}");
        if self.http_in_flight.contains_key(&key) {
            return;
        }
        let url = community_palette_download_url(name);
        self.http_in_flight
            .insert(key, dest.to_string_lossy().into_owned());
        let client = self
            .http_client
            .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
        let done = Arc::clone(&self.http_done);
        let name_owned = name.to_owned();
        client.request(HttpRequest::get(url), move |resp| {
            let res = if resp.transport_ok && (200..300).contains(&resp.status) {
                Ok(resp.body)
            } else {
                Err(io::Error::other(format!("http status {}", resp.status)))
            };
            if let Ok(mut list) = done.lock() {
                list.push(HttpFetchCompletion::CommunityPalette(name_owned, dest, res));
            }
        });
    }

    pub fn take_community_palette_ready(&mut self) -> bool {
        std::mem::take(&mut self.community_palette_ready)
    }

    pub fn apply_theme_templates_service(
        &mut self,
        config: &PublicConfig,
        palette: &GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<&str>,
    ) {
        let mut enriched = palette.clone();
        ensure_terminal_tokens(&mut enriched);
        let templates_cfg = ThemeTemplatesConfig {
            enable_builtin_templates: config.theme.templates.enable_builtin_templates,
            builtin_ids: config.theme.templates.builtin_ids.clone(),
            enable_community_templates: config.theme.templates.enable_community_templates,
            community_ids: config.theme.templates.community_ids.clone(),
            custom_colors: config
                .theme
                .templates
                .custom_colors
                .iter()
                .map(
                    |c| kaze_theme::template_apply_service::TemplateColorConfig {
                        name: c.name.clone(),
                        color: c.color.clone(),
                        color_dark: c.color_dark.clone(),
                        color_light: c.color_light.clone(),
                        blend: c.blend,
                    },
                )
                .collect(),
            user_templates: config
                .theme
                .templates
                .user_templates
                .iter()
                .map(|u| kaze_theme::template_apply_service::UserTemplateConfig {
                    id: u.id.clone(),
                    enabled: u.enabled,
                    input_path: u.input_path.clone(),
                    input_path_modes: u.input_path_modes.as_ref().map(|m| {
                        kaze_theme::template_apply_service::TemplateInputPathModesConfig {
                            dark: m.dark.clone(),
                            light: m.light.clone(),
                        }
                    }),
                    output_paths: u.output_paths.clone(),
                    output_path_dynamic: u.output_path_dynamic.clone(),
                    requires_path: u.requires_path.clone(),
                    compare_to: u.compare_to.clone(),
                    colors_to_compare: u
                        .colors_to_compare
                        .iter()
                        .map(
                            |c| kaze_theme::template_apply_service::TemplateCompareColorConfig {
                                name: c.name.clone(),
                                color: c.color.clone(),
                            },
                        )
                        .collect(),
                    pre_hook: u.pre_hook.clone(),
                    post_hook: u.post_hook.clone(),
                    post_action: u.post_action.clone(),
                    index: u.index,
                    hook_async: u.hook_async,
                })
                .collect(),
        };
        let config_table = toml::Value::try_from(config)
            .ok()
            .and_then(|v| v.as_table().cloned())
            .unwrap_or_default();
        self.template_apply_host.set_config(ApplyConfig {
            templates: templates_cfg,
            config_table: Arc::new(config_table),
            image_path: wallpaper_path.unwrap_or("").to_owned(),
            wallpaper_scheme: config.theme.wallpaper_scheme.clone(),
        });
        if self.template_apply_service.is_none() {
            let paths = TemplateApplyPaths::new(kaze_core::core::resource_paths::asset_path(
                "templates/builtin.toml",
            ));
            if let Ok(service) = TemplateApplyService::new(
                Arc::clone(&self.template_apply_host) as Arc<dyn TemplateApplyHost>,
                paths,
                Arc::new(LiveTemplateApplyBackend),
            ) {
                self.template_apply_service = Some(service);
            }
        }
        let config_home = Self::resolve_user_config_home();
        let _ = Self::apply_builtin_rust_templates_in(
            config,
            &enriched,
            dark,
            wallpaper_path,
            &config_home,
        );
        if let Some(service) = &self.template_apply_service {
            let mode = if dark { "dark" } else { "light" };
            service.apply(&enriched, mode, true, true);
        }
        Self::sync_color_scheme_async(config, dark);
    }

    pub fn apply_theme_templates_async(
        config: PublicConfig,
        palette: GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<String>,
    ) {
        std::thread::spawn(move || {
            let home = std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_default();
            let config_home = Self::resolve_user_config_home();
            if !config_home.as_os_str().is_empty() {
                let _ = Self::apply_theme_templates_in(
                    &config,
                    &palette,
                    dark,
                    wallpaper_path.as_deref(),
                    &config_home,
                    &home,
                );
            }
            Self::sync_color_scheme_async(&config, dark);
        });
    }

    pub fn reload_plugins(&mut self, config: &PublicConfig) -> usize {
        self.plugin_manager = PluginManager::new(PluginPaths::default(), config.plugins.clone());
        let ids = self.plugin_manager.refresh();
        self.plugin_providers = config
            .plugins
            .enabled
            .iter()
            .map(|id| PluginLauncherProvider::new(id.clone(), String::new()))
            .collect();
        ids.len()
    }

    pub fn plugin_count(&self) -> usize {
        self.plugin_providers.len()
    }

    pub(crate) fn configurable_plugins(&self) -> impl Iterator<Item = &str> {
        self.plugin_manager
            .registry()
            .plugins()
            .filter(|plugin| !plugin.manifest.settings.is_empty())
            .map(|plugin| plugin.manifest.id.as_str())
    }

    pub(crate) fn installed_plugin_ids(&self, config: &PublicConfig) -> Vec<String> {
        let paths = PluginPaths::default();
        let mut ids: Vec<String> = config.plugins.enabled.clone();
        let roots = config
            .plugins
            .sources
            .iter()
            .filter(|s| s.enabled)
            .filter_map(|s| paths.registry_root(s))
            .chain(std::iter::once(paths.local.clone()));
        for root in roots {
            for loaded in kaze_scripting::plugin_registry::scan_root(&root).flatten() {
                if !ids.contains(&loaded.manifest.id) {
                    ids.push(loaded.manifest.id);
                }
            }
        }
        for loaded in self.plugin_manager.registry().plugins() {
            if !ids.contains(&loaded.manifest.id) {
                ids.push(loaded.manifest.id.clone());
            }
        }
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn plugin_widget_specs(
        &self,
        config: &PublicConfig,
    ) -> std::collections::BTreeMap<String, kaze_shell_bar::widget_factory::PluginWidgetSpec> {
        use kaze_scripting::plugin_manifest::PluginEntryKind;
        use kaze_shell_bar::widget_factory::PluginWidgetSpec;
        let mut specs = std::collections::BTreeMap::new();
        let mut short_counts: HashMap<String, usize> = HashMap::new();
        let entries = self
            .plugin_manager
            .registry()
            .entries_of_kind(PluginEntryKind::Widget)
            .collect::<Vec<_>>();
        for entry in &entries {
            *short_counts.entry(entry.entry.id.clone()).or_default() += 1;
        }
        let empty = Default::default();
        for entry in entries {
            let plugin = config
                .plugins
                .plugin_settings
                .get(&entry.manifest.id)
                .unwrap_or(&empty);
            let spec = PluginWidgetSpec {
                full_id: entry.full_id(),
                short_id: entry.entry.id.clone(),
                hover_highlight: entry.entry.widget_hover_highlight,
                default_actions: entry.entry.widget_actions.clone(),
                seeded_settings: entry.manifest.seed_settings(entry.entry, plugin, &empty),
            };
            if short_counts[&spec.short_id] == 1 {
                specs.insert(spec.short_id.clone(), spec.clone());
            }
            specs.insert(spec.full_id.clone(), spec);
        }
        specs
    }

    pub fn plugin_widget_outputs(
        &self,
        config: &PublicConfig,
        bar: &kaze_config::config_types::BarConfig,
        output: &str,
        specs: &std::collections::BTreeMap<
            String,
            kaze_shell_bar::widget_factory::PluginWidgetSpec,
        >,
    ) -> std::collections::BTreeMap<String, kaze_shell_bar::widget::PluginWidgetSnapshot> {
        use kaze_scripting::{
            luau_host::{LuauHost, LuauLimits, MAX_SOURCE_BYTES},
            plugin_runtime_context::PluginRuntimeContext,
            plugin_source_paths::read_bounded_text,
            script_runtime_types::ScriptSnapshot,
        };
        use kaze_shell_bar::{widget::PluginWidgetSnapshot, widget_factory::expand_lane_tokens};
        let mut outputs = std::collections::BTreeMap::new();
        let names = [&bar.start_widgets, &bar.center_widgets, &bar.end_widgets]
            .into_iter()
            .flat_map(|lane| expand_lane_tokens(lane, bar));
        let empty = Default::default();
        for name in names {
            let cfg = config.widgets.get(&name);
            if outputs.contains_key(&name) || cfg.is_some_and(|c| !c.get_bool("enabled", true)) {
                continue;
            }
            let kind = cfg
                .map(|c| c.r#type.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&name);
            let Some(spec) = specs.get(kind) else {
                continue;
            };
            let Some(entry) = self.plugin_manager.registry().resolve(&spec.full_id) else {
                continue;
            };
            let mut instance = cfg.map(|c| c.settings.clone()).unwrap_or_default();
            if let Some(cfg) = cfg {
                for (key, table) in &cfg.tables {
                    instance.insert(
                        key.clone(),
                        kaze_config::widget_setting_value::WidgetSettingValue::StringMap(
                            table.clone(),
                        ),
                    );
                }
            }
            let plugin = config
                .plugins
                .plugin_settings
                .get(&entry.manifest.id)
                .unwrap_or(&empty);
            let settings = entry.manifest.seed_settings(entry.entry, plugin, &instance);
            let (context, _) = PluginRuntimeContext::from_entry(
                &entry,
                &PluginPaths::default(),
                Default::default(),
                "",
            );
            let Ok(source) = read_bounded_text(&entry.source_path, MAX_SOURCE_BYTES) else {
                continue;
            };
            let Ok(host) = LuauHost::new(context, settings, LuauLimits::default(), None) else {
                continue;
            };
            let snapshot = ScriptSnapshot {
                is_vertical: matches!(bar.position.as_str(), "left" | "right"),
                output_name: output.to_owned(),
                bar_name: bar.name.clone(),
                ..Default::default()
            };
            let load = host.load(
                &source,
                &spec.full_id,
                snapshot.clone(),
                Duration::from_millis(100),
            );
            if !load.is_ok() {
                continue;
            }
            let update = host.call("update", &Vec::new(), snapshot, Duration::from_millis(25));
            if !update.is_ok() {
                continue;
            }
            let mut patch = load.patch;
            patch.merge(update.patch);
            let result = PluginWidgetSnapshot {
                label: patch.text.or(patch.label).unwrap_or_default(),
                icon: patch.glyph.unwrap_or_default(),
                tooltip: patch
                    .tooltip
                    .filter(|t| !t.clear)
                    .map(|t| t.text)
                    .unwrap_or_default(),
                active: patch.active.unwrap_or(false),
                visible: patch.visible.unwrap_or(true),
            };
            outputs.insert(name, result);
        }
        outputs
    }
}

fn write_file_atomic(output: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = output
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("kaze");
    let pid = std::process::id();
    let mut last_err = None;
    for _ in 0..16 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{stem}.kaze-tmp-{pid}-{seq}"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err);
                }
                drop(file);
                if let Err(err) = fs::rename(&tmp, output) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err);
                }
                return Ok(());
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::AlreadyExists, "tmp")))
}

fn ensure_terminal_tokens(palette: &mut GeneratedPalette) {
    for (tokens, dark) in [(&mut palette.dark, true), (&mut palette.light, false)] {
        let surface =
            tokens
                .get("surface")
                .copied()
                .unwrap_or(if dark { 0xff16_161e } else { 0xfff4_f5f8 });
        let on_surface = tokens.get("on_surface").copied().unwrap_or(if dark {
            0xffe4_e4ea
        } else {
            0xff1a_1b26
        });
        let surface_hi = tokens
            .get("surface_container_high")
            .copied()
            .unwrap_or(surface);
        let variant = tokens
            .get("on_surface_variant")
            .copied()
            .unwrap_or(on_surface);
        let primary = tokens.get("primary").copied().unwrap_or(0xff7a_a2f7);
        let secondary = tokens.get("secondary").copied().unwrap_or(0xff9e_ce6a);
        let tertiary = tokens.get("tertiary").copied().unwrap_or(0xffbb_9af7);
        let error = tokens.get("error").copied().unwrap_or(0xfff7_768e);
        let primary_c = tokens.get("primary_container").copied().unwrap_or(primary);
        let on_primary_c = tokens
            .get("on_primary_container")
            .copied()
            .unwrap_or(on_surface);
        let defaults = [
            ("terminal_background", surface),
            ("terminal_foreground", on_surface),
            ("terminal_cursor", primary),
            ("terminal_cursor_text", surface),
            ("terminal_selection_bg", primary_c),
            ("terminal_selection_fg", on_primary_c),
            ("terminal_normal_black", surface),
            ("terminal_normal_red", error),
            ("terminal_normal_green", secondary),
            ("terminal_normal_yellow", tertiary),
            ("terminal_normal_blue", primary),
            ("terminal_normal_magenta", tertiary),
            ("terminal_normal_cyan", secondary),
            ("terminal_normal_white", on_surface),
            ("terminal_bright_black", surface_hi),
            ("terminal_bright_red", error),
            ("terminal_bright_green", secondary),
            ("terminal_bright_yellow", tertiary),
            ("terminal_bright_blue", primary),
            ("terminal_bright_magenta", tertiary),
            ("terminal_bright_cyan", primary),
            ("terminal_bright_white", variant),
        ];
        for (key, value) in defaults {
            tokens.entry(key.to_owned()).or_insert(value);
        }
    }
}

const BUILTIN_HYPRLAND_TEMPLATE: &str = r#"local colors = {
    primary = "rgba({{ colors.primary.default.hex_stripped }}ee)",
    secondary = "rgba({{ colors.secondary.default.hex_stripped }}cc)",
    tertiary = "rgba({{ colors.tertiary.default.hex_stripped }}cc)",
    error = "rgba({{ colors.error.default.hex_stripped }}dd)",
    surface = "rgba({{ colors.surface.default.hex_stripped }}ff)",
    outline = "rgba({{ colors.outline_variant.default.hex_stripped }}aa)",
}
local function apply_theme()
    if hl and hl.config then
        hl.config({
            general = {
                ["col.active_border"] = colors.primary,
                ["col.inactive_border"] = colors.outline,
            },
        })
    end
end
return {
    colors = colors,
    apply_theme = apply_theme,
}
"#;

const BUILTIN_FOOT_TEMPLATE: &str = r#"[colors-dark]
background={{ colors.terminal_background.dark.hex_stripped }}
foreground={{ colors.terminal_foreground.dark.hex_stripped }}
cursor={{ colors.terminal_cursor_text.dark.hex_stripped }} {{ colors.terminal_cursor.dark.hex_stripped }}
selection-background={{ colors.terminal_selection_bg.dark.hex_stripped }}
selection-foreground={{ colors.terminal_selection_fg.dark.hex_stripped }}
urls={{ colors.primary.dark.hex_stripped }}
jump-labels={{ colors.terminal_background.dark.hex_stripped }} {{ colors.secondary.dark.hex_stripped }}
scrollback-indicator={{ colors.terminal_background.dark.hex_stripped }} {{ colors.primary.dark.hex_stripped }}
search-box-no-match={{ colors.terminal_background.dark.hex_stripped }} {{ colors.error.dark.hex_stripped }}
search-box-match={{ colors.terminal_background.dark.hex_stripped }} {{ colors.primary.dark.hex_stripped }}
regular0={{ colors.terminal_normal_black.dark.hex_stripped }}
regular1={{ colors.terminal_normal_red.dark.hex_stripped }}
regular2={{ colors.terminal_normal_green.dark.hex_stripped }}
regular3={{ colors.terminal_normal_yellow.dark.hex_stripped }}
regular4={{ colors.terminal_normal_blue.dark.hex_stripped }}
regular5={{ colors.terminal_normal_magenta.dark.hex_stripped }}
regular6={{ colors.terminal_normal_cyan.dark.hex_stripped }}
regular7={{ colors.terminal_normal_white.dark.hex_stripped }}
bright0={{ colors.terminal_bright_black.dark.hex_stripped }}
bright1={{ colors.terminal_bright_red.dark.hex_stripped }}
bright2={{ colors.terminal_bright_green.dark.hex_stripped }}
bright3={{ colors.terminal_bright_yellow.dark.hex_stripped }}
bright4={{ colors.terminal_bright_blue.dark.hex_stripped }}
bright5={{ colors.terminal_bright_magenta.dark.hex_stripped }}
bright6={{ colors.terminal_bright_cyan.dark.hex_stripped }}
bright7={{ colors.terminal_bright_white.dark.hex_stripped }}

[colors-light]
background={{ colors.terminal_background.light.hex_stripped }}
foreground={{ colors.terminal_foreground.light.hex_stripped }}
cursor={{ colors.terminal_cursor_text.light.hex_stripped }} {{ colors.terminal_cursor.light.hex_stripped }}
selection-background={{ colors.terminal_selection_bg.light.hex_stripped }}
selection-foreground={{ colors.terminal_selection_fg.light.hex_stripped }}
urls={{ colors.primary.light.hex_stripped }}
jump-labels={{ colors.terminal_background.light.hex_stripped }} {{ colors.secondary.light.hex_stripped }}
scrollback-indicator={{ colors.terminal_background.light.hex_stripped }} {{ colors.primary.light.hex_stripped }}
search-box-no-match={{ colors.terminal_background.light.hex_stripped }} {{ colors.error.light.hex_stripped }}
search-box-match={{ colors.terminal_background.light.hex_stripped }} {{ colors.primary.light.hex_stripped }}
regular0={{ colors.terminal_normal_black.light.hex_stripped }}
regular1={{ colors.terminal_normal_red.light.hex_stripped }}
regular2={{ colors.terminal_normal_green.light.hex_stripped }}
regular3={{ colors.terminal_normal_yellow.light.hex_stripped }}
regular4={{ colors.terminal_normal_blue.light.hex_stripped }}
regular5={{ colors.terminal_normal_magenta.light.hex_stripped }}
regular6={{ colors.terminal_normal_cyan.light.hex_stripped }}
regular7={{ colors.terminal_normal_white.light.hex_stripped }}
bright0={{ colors.terminal_bright_black.light.hex_stripped }}
bright1={{ colors.terminal_bright_red.light.hex_stripped }}
bright2={{ colors.terminal_bright_green.light.hex_stripped }}
bright3={{ colors.terminal_bright_yellow.light.hex_stripped }}
bright4={{ colors.terminal_bright_blue.light.hex_stripped }}
bright5={{ colors.terminal_bright_magenta.light.hex_stripped }}
bright6={{ colors.terminal_bright_cyan.light.hex_stripped }}
bright7={{ colors.terminal_bright_white.light.hex_stripped }}
"#;

const BUILTIN_GTK_TEMPLATE: &str = r#"@define-color accent_color {{ colors.primary.default.hex }};
@define-color accent_bg_color {{ colors.primary.default.hex }};
@define-color accent_fg_color {{ colors.on_primary.default.hex }};
@define-color destructive_color {{ colors.error.default.hex }};
@define-color destructive_bg_color {{ colors.error.default.hex }};
@define-color destructive_fg_color {{ colors.on_error.default.hex }};
@define-color error_color {{ colors.error.default.hex }};
@define-color window_bg_color {{ colors.surface.default.hex }};
@define-color window_fg_color {{ colors.on_surface.default.hex }};
@define-color view_bg_color {{ colors.surface_container_low.default.hex }};
@define-color view_fg_color {{ colors.on_surface.default.hex }};
@define-color headerbar_bg_color {{ colors.surface_container.default.hex }};
@define-color headerbar_fg_color {{ colors.on_surface.default.hex }};
@define-color sidebar_bg_color {{ colors.surface_container_low.default.hex }};
@define-color sidebar_fg_color {{ colors.on_surface.default.hex }};
@define-color card_bg_color {{ colors.surface_container.default.hex }};
@define-color card_fg_color {{ colors.on_surface.default.hex }};
@define-color dialog_bg_color {{ colors.surface_container_high.default.hex }};
@define-color dialog_fg_color {{ colors.on_surface.default.hex }};
@define-color popover_bg_color {{ colors.surface_container_high.default.hex }};
@define-color popover_fg_color {{ colors.on_surface.default.hex }};
@define-color borders {{ colors.outline_variant.default.hex }};
"#;

const BUILTIN_BTOP_TEMPLATE: &str = r#"theme[main_bg]="{{ colors.surface.default.hex }}"
theme[main_fg]="{{ colors.on_surface.default.hex }}"
theme[title]="{{ colors.primary.default.hex }}"
theme[hi_fg]="{{ colors.primary.default.hex }}"
theme[selected_bg]="{{ colors.primary_container.default.hex }}"
theme[selected_fg]="{{ colors.on_primary_container.default.hex }}"
theme[inactive_fg]="{{ colors.on_surface_variant.default.hex }}"
theme[graph_text]="{{ colors.on_surface_variant.default.hex }}"
theme[meter_bg]="{{ colors.surface_container_high.default.hex }}"
theme[proc_misc]="{{ colors.tertiary.default.hex }}"
theme[cpu_box]="{{ colors.outline_variant.default.hex }}"
theme[mem_box]="{{ colors.outline_variant.default.hex }}"
theme[net_box]="{{ colors.outline_variant.default.hex }}"
theme[proc_box]="{{ colors.outline_variant.default.hex }}"
theme[div_line]="{{ colors.outline_variant.default.hex }}"
theme[temp_start]="{{ colors.secondary.default.hex }}"
theme[temp_mid]="{{ colors.tertiary.default.hex }}"
theme[temp_end]="{{ colors.error.default.hex }}"
theme[cpu_start]="{{ colors.secondary.default.hex }}"
theme[cpu_mid]="{{ colors.primary.default.hex }}"
theme[cpu_end]="{{ colors.error.default.hex }}"
theme[free_start]="{{ colors.secondary.default.hex }}"
theme[free_mid]="{{ colors.primary.default.hex }}"
theme[free_end]="{{ colors.tertiary.default.hex }}"
theme[cached_start]="{{ colors.tertiary.default.hex }}"
theme[cached_mid]="{{ colors.primary.default.hex }}"
theme[cached_end]="{{ colors.secondary.default.hex }}"
theme[available_start]="{{ colors.secondary.default.hex }}"
theme[available_mid]="{{ colors.primary.default.hex }}"
theme[available_end]="{{ colors.tertiary.default.hex }}"
theme[used_start]="{{ colors.primary.default.hex }}"
theme[used_mid]="{{ colors.tertiary.default.hex }}"
theme[used_end]="{{ colors.error.default.hex }}"
theme[download_start]="{{ colors.secondary.default.hex }}"
theme[download_mid]="{{ colors.primary.default.hex }}"
theme[download_end]="{{ colors.tertiary.default.hex }}"
theme[upload_start]="{{ colors.tertiary.default.hex }}"
theme[upload_mid]="{{ colors.primary.default.hex }}"
theme[upload_end]="{{ colors.error.default.hex }}"
"#;

const BUILTIN_ZATHURA_TEMPLATE: &str = r#"set default-bg "{{ colors.surface.default.hex }}"
set default-fg "{{ colors.on_surface.default.hex }}"
set statusbar-bg "{{ colors.surface_container_high.default.hex }}"
set statusbar-fg "{{ colors.on_surface.default.hex }}"
set inputbar-bg "{{ colors.surface.default.hex }}"
set inputbar-fg "{{ colors.on_surface.default.hex }}"
set completion-bg "{{ colors.surface_container_high.default.hex }}"
set completion-fg "{{ colors.on_surface.default.hex }}"
set completion-highlight-bg "{{ colors.primary.default.hex }}"
set completion-highlight-fg "{{ colors.on_primary.default.hex }}"
set completion-group-bg "{{ colors.surface.default.hex }}"
set completion-group-fg "{{ colors.secondary.default.hex }}"
set index-bg "{{ colors.surface.default.hex }}"
set index-fg "{{ colors.on_surface.default.hex }}"
set index-active-bg "{{ colors.surface_container_high.default.hex }}"
set index-active-fg "{{ colors.primary.default.hex }}"
set notification-bg "{{ colors.surface_container_high.default.hex }}"
set notification-fg "{{ colors.on_surface.default.hex }}"
set notification-error-bg "{{ colors.error.default.hex }}"
set notification-error-fg "{{ colors.on_error.default.hex }}"
set notification-warning-bg "{{ colors.tertiary.default.hex }}"
set notification-warning-fg "{{ colors.on_tertiary.default.hex }}"
set recolor-lightcolor "{{ colors.surface.default.hex }}"
set recolor-darkcolor "{{ colors.on_surface.default.hex }}"
"#;

const BUILTIN_IMV_TEMPLATE: &str = r#"[options]
background = 1f1f28
overlay = false
overlay_font = monospace:10
overlay_text_color = c8c093
overlay_background_color = 2a2a37
overlay_background_alpha = e8
"#;

const BUILTIN_FIREFOX_COLORS_JSON: &str = r#"{
  "wallpaper": "{{ image }}",
  "colors": {
    "color0": "{{ colors.surface.default.hex }}",
    "color1": "{{ colors.term1.default.hex }}",
    "color2": "{{ colors.term2.default.hex }}",
    "color3": "{{ colors.term3.default.hex }}",
    "color4": "{{ colors.term4.default.hex }}",
    "color5": "{{ colors.term5.default.hex }}",
    "color6": "{{ colors.term6.default.hex }}",
    "color7": "{{ colors.on_surface.default.hex }}",
    "color8": "{{ colors.surface_container_high.default.hex }}",
    "color9": "{{ colors.term9.default.hex }}",
    "color10": "{{ colors.term10.default.hex }}",
    "color11": "{{ colors.term11.default.hex }}",
    "color12": "{{ colors.term12.default.hex }}",
    "color13": "{{ colors.term13.default.hex }}",
    "color14": "{{ colors.term14.default.hex }}",
    "color15": "{{ colors.on_surface.default.hex }}"
  }
}
"#;

fn merge_imv_theme_colors(base: &str, bg: &str, fg: &str, overlay_bg: &str) -> String {
    let mut out = String::with_capacity(base.len() + 64);
    let mut in_options = false;
    let mut saw_bg = false;
    let mut saw_fg = false;
    let mut saw_ov_bg = false;
    for line in base.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_options {
                if !saw_bg {
                    out.push_str(&format!("background = {bg}\n"));
                    saw_bg = true;
                }
                if !saw_fg {
                    out.push_str(&format!("overlay_text_color = {fg}\n"));
                    saw_fg = true;
                }
                if !saw_ov_bg {
                    out.push_str(&format!("overlay_background_color = {overlay_bg}\n"));
                    saw_ov_bg = true;
                }
            }
            in_options = trimmed.eq_ignore_ascii_case("[options]");
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if in_options {
            if let Some((key, _)) = trimmed.split_once('=') {
                match key.trim() {
                    "background" => {
                        out.push_str(&format!("background = {bg}\n"));
                        saw_bg = true;
                        continue;
                    }
                    "overlay_text_color" => {
                        out.push_str(&format!("overlay_text_color = {fg}\n"));
                        saw_fg = true;
                        continue;
                    }
                    "overlay_background_color" => {
                        out.push_str(&format!("overlay_background_color = {overlay_bg}\n"));
                        saw_ov_bg = true;
                        continue;
                    }
                    _ => {}
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    if !saw_bg || !saw_fg || !saw_ov_bg {
        if !in_options {
            out.push_str("[options]\n");
        }
        if !saw_bg {
            out.push_str(&format!("background = {bg}\n"));
        }
        if !saw_fg {
            out.push_str(&format!("overlay_text_color = {fg}\n"));
        }
        if !saw_ov_bg {
            out.push_str(&format!("overlay_background_color = {overlay_bg}\n"));
        }
    }
    out
}

fn builtin_template_spec(id: &str, config_home: &Path) -> Option<(PathBuf, &'static str)> {
    match id {
        "hyprland" => Some((
            config_home.join("hypr/kaze-theme.lua"),
            BUILTIN_HYPRLAND_TEMPLATE,
        )),
        "foot" => Some((
            config_home.join("foot/themes/kaze-shell"),
            BUILTIN_FOOT_TEMPLATE,
        )),
        "gtk3" => Some((
            config_home.join("gtk-3.0/kaze-shell.css"),
            BUILTIN_GTK_TEMPLATE,
        )),
        "gtk4" => Some((
            config_home.join("gtk-4.0/kaze-shell.css"),
            BUILTIN_GTK_TEMPLATE,
        )),
        "btop" => Some((
            config_home.join("btop/themes/kaze-shell.theme"),
            BUILTIN_BTOP_TEMPLATE,
        )),
        "zathura" => Some((
            config_home.join("zathura/kaze-theme"),
            BUILTIN_ZATHURA_TEMPLATE,
        )),
        _ => None,
    }
}

fn dmenu_prompt(request: &DmenuRequest) -> DmenuPrompt {
    let items = request.provider.query("");
    DmenuPrompt {
        token: request.token,
        prompt: request.prompt.clone(),
        items,
    }
}

fn build_user_template_root_from_config(
    templates_cfg: &kaze_config::config_types::TemplatesConfig,
) -> toml::Table {
    let mut root = toml::Table::new();
    if !templates_cfg.custom_colors.is_empty() {
        let custom_colors: toml::Table = templates_cfg
            .custom_colors
            .iter()
            .map(|c| {
                let mut t = toml::Table::new();
                t.insert("color".into(), toml::Value::String(c.color.clone()));
                t.insert("blend".into(), toml::Value::Boolean(c.blend));
                if !c.color_dark.is_empty() {
                    t.insert(
                        "color_dark".into(),
                        toml::Value::String(c.color_dark.clone()),
                    );
                }
                if !c.color_light.is_empty() {
                    t.insert(
                        "color_light".into(),
                        toml::Value::String(c.color_light.clone()),
                    );
                }
                (c.name.clone(), toml::Value::Table(t))
            })
            .collect();
        root.insert(
            "config".into(),
            toml::Value::Table(toml::Table::from_iter([(
                "custom_colors".into(),
                toml::Value::Table(custom_colors),
            )])),
        );
    }
    let user_table: toml::Table = templates_cfg
        .user_templates
        .iter()
        .filter(|entry| entry.enabled)
        .map(|entry| {
            let mut table = toml::Table::new();
            if let Some(modes) = &entry.input_path_modes {
                table.insert(
                    "input_path_modes".into(),
                    toml::Value::Table(toml::Table::from_iter([
                        ("dark".into(), toml::Value::String(modes.dark.clone())),
                        ("light".into(), toml::Value::String(modes.light.clone())),
                    ])),
                );
            }
            if !entry.input_path.is_empty() {
                table.insert(
                    "input_path".into(),
                    toml::Value::String(entry.input_path.clone()),
                );
            }
            if entry.output_paths.len() == 1 {
                table.insert(
                    "output_path".into(),
                    toml::Value::String(entry.output_paths[0].clone()),
                );
            } else if !entry.output_paths.is_empty() {
                table.insert(
                    "output_path".into(),
                    toml::Value::Array(
                        entry
                            .output_paths
                            .iter()
                            .cloned()
                            .map(toml::Value::String)
                            .collect(),
                    ),
                );
            }
            for (k, v) in [
                ("output_path_dynamic", &entry.output_path_dynamic),
                ("requires_path", &entry.requires_path),
                ("compare_to", &entry.compare_to),
                ("pre_hook", &entry.pre_hook),
                ("post_hook", &entry.post_hook),
                ("post_action", &entry.post_action),
            ] {
                if !v.is_empty() {
                    table.insert(k.into(), toml::Value::String(v.clone()));
                }
            }
            if !entry.colors_to_compare.is_empty() {
                table.insert(
                    "colors_to_compare".into(),
                    toml::Value::Array(
                        entry
                            .colors_to_compare
                            .iter()
                            .map(|c| {
                                toml::Value::Table(toml::Table::from_iter([
                                    ("name".into(), toml::Value::String(c.name.clone())),
                                    ("color".into(), toml::Value::String(c.color.clone())),
                                ]))
                            })
                            .collect(),
                    ),
                );
            }
            if entry.index != 0 {
                table.insert("index".into(), toml::Value::Integer(i64::from(entry.index)));
            }
            table.insert("hook_async".into(), toml::Value::Boolean(entry.hook_async));
            (entry.id.clone(), toml::Value::Table(table))
        })
        .collect();
    root.insert("templates".into(), toml::Value::Table(user_table));
    root
}

pub fn is_valid_ssh_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias.len() <= 128
        && !alias.starts_with('-')
        && alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'@' | b':'))
}

pub fn is_valid_systemd_unit(unit: &str) -> bool {
    !unit.is_empty()
        && unit.len() <= 256
        && !unit.starts_with('-')
        && unit.ends_with(".service")
        && unit
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'@' | b':'))
}

pub(crate) fn proc_stat_starttime(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

pub(crate) fn read_proc_starttime_and_uid(pid: u32) -> Option<(u64, u32)> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let starttime = proc_stat_starttime(&stat)?;
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|tok| tok.parse::<u32>().ok())?;
    Some((starttime, uid))
}

pub fn verify_and_kill_pid(pid: u32, expected_starttime: u64) -> Result<(), String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    if pid <= 1 || pid == std::process::id() || pid > libc::pid_t::MAX as u32 {
        return Err("refusing to terminate protected PID".to_owned());
    }
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0usize) };
    if fd < 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    let pidfd = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
    let my_uid = unsafe { libc::getuid() };
    let (actual_start, owner_uid) =
        read_proc_starttime_and_uid(pid).ok_or_else(|| "process no longer exists".to_owned())?;
    if owner_uid != my_uid {
        return Err("process is owned by another user".to_owned());
    }
    if actual_start != expected_starttime {
        return Err("PID was reused before termination".to_owned());
    }
    let rc = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            pidfd.as_raw_fd(),
            libc::SIGTERM,
            std::ptr::null::<libc::siginfo_t>(),
            0usize,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error().to_string())
    }
}

fn query_kaze_projects() -> Vec<String> {
    let Some(bin) = resolve_kaze_bin("kaze-project") else {
        return Vec::new();
    };
    let mut cmd = Command::new(bin);
    cmd.arg("--list");
    let Ok(out) = command_output_bounded(&mut cmd, Duration::from_millis(500)) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

fn query_kaze_keybinds() -> Vec<(String, String, String)> {
    let Some(bin) = resolve_kaze_bin("kaze-keys") else {
        return Vec::new();
    };
    let mut cmd = Command::new(bin);
    cmd.arg("--list");
    let Ok(out) = command_output_bounded(&mut cmd, Duration::from_millis(500)) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut out_rows = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            if let Some((group, after_bracket)) = rest.split_once(']') {
                let after = after_bracket.trim();
                let mut parts = after.split("  ").map(str::trim).filter(|s| !s.is_empty());
                let chord = parts.next().unwrap_or("").to_owned();
                let desc = parts.collect::<Vec<_>>().join(" ");
                if !chord.is_empty() {
                    out_rows.push((
                        group.trim().to_owned(),
                        chord,
                        if desc.is_empty() {
                            trimmed.to_owned()
                        } else {
                            desc
                        },
                    ));
                }
            }
        }
    }
    out_rows
}

fn parse_ssh_config_file(
    path: &Path,
    depth: usize,
    out: &mut Vec<(String, String)>,
    seen: &mut std::collections::HashSet<String>,
) {
    if depth > 2 {
        return;
    }
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    let base_dir = path.parent().unwrap_or_else(|| Path::new("/"));
    let mut current_aliases: Vec<String> = Vec::new();
    let mut current_host = String::new();
    let mut current_user = String::new();
    let flush = |aliases: &mut Vec<String>,
                 host: &mut String,
                 user: &mut String,
                 out: &mut Vec<(String, String)>,
                 seen: &mut std::collections::HashSet<String>| {
        let detail = match (user.is_empty(), host.is_empty()) {
            (false, false) => format!("{user}@{host}"),
            (true, false) => host.clone(),
            (false, true) => user.clone(),
            (true, true) => String::new(),
        };
        for alias in aliases.drain(..) {
            if seen.insert(alias.clone()) {
                out.push((alias, detail.clone()));
            }
        }
        host.clear();
        user.clear();
    };
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let key_lower = key.to_ascii_lowercase();
        if key_lower == "include" && depth < 2 {
            for pat in parts {
                let expanded = if let Some(rest) = pat.strip_prefix("~/") {
                    if let Some(home) = std::env::var_os("HOME") {
                        PathBuf::from(home).join(rest)
                    } else {
                        PathBuf::from(pat)
                    }
                } else if Path::new(pat).is_absolute() {
                    PathBuf::from(pat)
                } else {
                    base_dir.join(pat)
                };
                if expanded.is_file() {
                    parse_ssh_config_file(&expanded, depth + 1, out, seen);
                } else if let Some(parent) = expanded.parent() {
                    if let Some(fname) = expanded.file_name().and_then(|s| s.to_str()) {
                        if let Ok(rd) = fs::read_dir(parent) {
                            let mut files: Vec<PathBuf> = rd
                                .flatten()
                                .map(|e| e.path())
                                .filter(|p| {
                                    p.is_file()
                                        && p.file_name()
                                            .and_then(|s| s.to_str())
                                            .is_some_and(|n| simple_glob_match(fname, n))
                                })
                                .collect();
                            files.sort();
                            for f in files.into_iter().take(16) {
                                parse_ssh_config_file(&f, depth + 1, out, seen);
                            }
                        }
                    }
                }
            }
        } else if key_lower == "host" {
            flush(
                &mut current_aliases,
                &mut current_host,
                &mut current_user,
                out,
                seen,
            );
            for tok in parts {
                if tok.contains('*') || tok.contains('?') || tok.starts_with('!') {
                    continue;
                }
                if is_valid_ssh_alias(tok) {
                    current_aliases.push(tok.to_owned());
                }
            }
        } else if key_lower == "hostname" {
            if let Some(val) = parts.next() {
                current_host = val.to_owned();
            }
        } else if key_lower == "user" {
            if let Some(val) = parts.next() {
                current_user = val.to_owned();
            }
        }
    }
    flush(
        &mut current_aliases,
        &mut current_host,
        &mut current_user,
        out,
        seen,
    );
}

fn simple_glob_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some((prefix, suffix)) = pattern.split_once('*') {
        text.starts_with(prefix)
            && text.ends_with(suffix)
            && text.len() >= prefix.len() + suffix.len()
    } else {
        pattern == text
    }
}

fn query_ssh_hosts() -> Vec<(String, String)> {
    let Some(home) = std::env::var_os("HOME") else {
        return Vec::new();
    };
    let path = PathBuf::from(home).join(".ssh/config");
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    parse_ssh_config_file(&path, 0, &mut out, &mut seen);
    out
}

fn query_user_processes() -> Vec<(u32, u64, String, u64, String)> {
    let my_uid = unsafe { libc::getuid() };
    let self_pid = std::process::id();
    let page_kib = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64) / 1024;
    let Ok(rd) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid <= 1 || pid == self_pid {
            continue;
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        let Some(lparen) = stat.find('(') else {
            continue;
        };
        let Some(rparen) = stat.rfind(')') else {
            continue;
        };
        if rparen <= lparen {
            continue;
        }
        let comm = stat[lparen + 1..rparen].to_owned();
        let Some(after) = stat.get(rparen + 2..) else {
            continue;
        };
        let fields: Vec<&str> = after.split_whitespace().collect();
        let Some(starttime) = fields.get(19).and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        let rss_pages = fields
            .get(21)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) else {
            continue;
        };
        let uid = status
            .lines()
            .find_map(|line| line.strip_prefix("Uid:"))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|tok| tok.parse::<u32>().ok());
        if uid != Some(my_uid) {
            continue;
        }
        let cmdline = fs::read(format!("/proc/{pid}/cmdline"))
            .ok()
            .map(|bytes| {
                bytes
                    .split(|&b| b == 0)
                    .filter(|s| !s.is_empty())
                    .map(|s| String::from_utf8_lossy(s).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        out.push((
            pid,
            starttime,
            comm,
            rss_pages.saturating_mul(page_kib),
            cmdline,
        ));
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.3));
    out
}

fn query_user_services() -> Vec<(String, String, String)> {
    let mut cmd = Command::new("systemctl");
    cmd.args([
        "--user",
        "list-units",
        "--type=service",
        "--all",
        "--no-legend",
        "--no-pager",
    ]);
    let Ok(out) = command_output_bounded(&mut cmd, Duration::from_millis(500)) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let first = match parts.next() {
            Some(tok) if tok.ends_with(".service") => tok,
            Some(_) => match parts.next() {
                Some(tok) if tok.ends_with(".service") => tok,
                _ => continue,
            },
            None => continue,
        };
        if !is_valid_systemd_unit(first) {
            continue;
        }
        let _load = parts.next();
        let active = parts.next().unwrap_or("unknown").to_owned();
        let _sub = parts.next();
        let desc = parts.collect::<Vec<_>>().join(" ");
        rows.push((first.to_owned(), active, desc));
    }
    rows
}

fn generate_uuid_v4() -> Option<String> {
    let mut b = [0u8; 16];
    if !fill_random_bytes(&mut b) {
        return None;
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    Some(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15]
    ))
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        vals.push(v);
    }
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        let a = chunk[0];
        let b = chunk[1];
        out.push((a << 2) | (b >> 4));
        if chunk.len() > 2 {
            let c = chunk[2];
            out.push((b << 4) | (c >> 2));
            if chunk.len() > 3 {
                let d = chunk[3];
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn format_utc_iso(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let h = rem / 3600;
    let min = (rem % 3600) / 60;
    let s = rem % 60;
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}Z")
}

fn parse_utc_iso(input: &str) -> Option<i64> {
    let trimmed = input.trim().trim_end_matches('Z').trim_end_matches('z');
    let (date_part, time_part) = if let Some((d, t)) = trimmed.split_once('T') {
        (d, Some(t))
    } else if let Some((d, t)) = trimmed.split_once(' ') {
        (d, Some(t))
    } else {
        (trimmed, None)
    };
    let mut dp = date_part.split('-');
    let year = dp.next()?.parse::<i64>().ok()?;
    let month = dp.next()?.parse::<u32>().ok()?;
    let day = dp.next()?.parse::<u32>().ok()?;
    if dp.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (h, min, s) = if let Some(tp) = time_part {
        let mut t = tp.split(':');
        let h = t.next()?.parse::<i64>().ok()?;
        let min = t.next()?.parse::<i64>().ok()?;
        let s = t.next().map_or(Ok(0i64), str::parse::<i64>).ok()?;
        if t.next().is_some()
            || !(0..24).contains(&h)
            || !(0..60).contains(&min)
            || !(0..60).contains(&s)
        {
            return None;
        }
        (h, min, s)
    } else {
        (0, 0, 0)
    };
    Some(days_from_civil(year, month, day) * 86_400 + h * 3600 + min * 60 + s)
}

pub fn parse_css_color(input: &str) -> Option<[u8; 4]> {
    let trimmed = input.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        let bytes = hex.as_bytes();
        let nibble = |b: u8| -> Option<u8> {
            match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            }
        };
        let pair = |a: u8, b: u8| -> Option<u8> { Some((nibble(a)? << 4) | nibble(b)?) };
        return match bytes.len() {
            3 => Some([
                nibble(bytes[0])? * 17,
                nibble(bytes[1])? * 17,
                nibble(bytes[2])? * 17,
                255,
            ]),
            4 => Some([
                nibble(bytes[0])? * 17,
                nibble(bytes[1])? * 17,
                nibble(bytes[2])? * 17,
                nibble(bytes[3])? * 17,
            ]),
            6 => Some([
                pair(bytes[0], bytes[1])?,
                pair(bytes[2], bytes[3])?,
                pair(bytes[4], bytes[5])?,
                255,
            ]),
            8 => Some([
                pair(bytes[0], bytes[1])?,
                pair(bytes[2], bytes[3])?,
                pair(bytes[4], bytes[5])?,
                pair(bytes[6], bytes[7])?,
            ]),
            _ => None,
        };
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let r = parts[0].parse::<u8>().ok()?;
        let g = parts[1].parse::<u8>().ok()?;
        let b = parts[2].parse::<u8>().ok()?;
        let a = if let Some(ap) = parts.get(3) {
            let af = ap.parse::<f32>().ok()?;
            if af <= 1.0 {
                (af.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                af.clamp(0.0, 255.0).round() as u8
            }
        } else {
            255
        };
        return Some([r, g, b, a]);
    }
    if let Some(inner) = lower
        .strip_prefix("hsl(")
        .or_else(|| lower.strip_prefix("hsla("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let h = parts[0].trim_end_matches("deg").parse::<f32>().ok()?;
        let s = parts[1].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        let l = parts[2].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&l) {
            return None;
        }
        let h = h.rem_euclid(360.0);
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = l - c / 2.0;
        let (rp, gp, bp) = match h {
            v if v < 60.0 => (c, x, 0.0),
            v if v < 120.0 => (x, c, 0.0),
            v if v < 180.0 => (0.0, c, x),
            v if v < 240.0 => (0.0, x, c),
            v if v < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let a = if let Some(ap) = parts.get(3) {
            let af = ap.parse::<f32>().ok()?;
            if af <= 1.0 {
                (af.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                af.clamp(0.0, 255.0).round() as u8
            }
        } else {
            255
        };
        return Some([
            ((rp + m).clamp(0.0, 1.0) * 255.0).round() as u8,
            ((gp + m).clamp(0.0, 1.0) * 255.0).round() as u8,
            ((bp + m).clamp(0.0, 1.0) * 255.0).round() as u8,
            a,
        ]);
    }
    None
}

fn rgb_to_hsl_and_oklch(r: u8, g: u8, b: u8) -> (String, String) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) * 0.5;
    let s = if delta == 0.0 {
        0.0
    } else {
        delta / (1.0 - (2.0 * l - 1.0).abs())
    };
    let h = if delta == 0.0 {
        0.0
    } else if (max - rf).abs() < f32::EPSILON {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if (max - gf).abs() < f32::EPSILON {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    }
    .rem_euclid(360.0);
    let hsl = format!(
        "hsl({}, {}%, {}%)",
        h.round() as u16,
        (s * 100.0).round() as u8,
        (l * 100.0).round() as u8
    );

    let to_lin = |c: f64| -> f64 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let rl = to_lin(f64::from(r) / 255.0);
    let gl = to_lin(f64::from(g) / 255.0);
    let bl = to_lin(f64::from(b) / 255.0);
    let l_c = (0.412_221_470_8 * rl + 0.536_332_536_3 * gl + 0.051_445_992_9 * bl).cbrt();
    let m_c = (0.211_903_498_2 * rl + 0.680_699_545_1 * gl + 0.107_396_956_6 * bl).cbrt();
    let s_c = (0.088_302_461_9 * rl + 0.281_718_837_6 * gl + 0.629_978_700_5 * bl).cbrt();
    let ok_l =
        (0.210_454_255_3 * l_c + 0.793_617_785_0 * m_c - 0.004_072_046_8 * s_c).clamp(0.0, 1.0);
    let ok_a = 1.977_998_495_1 * l_c - 2.428_592_205_0 * m_c + 0.450_593_709_9 * s_c;
    let ok_b = 0.025_904_037_1 * l_c + 0.782_771_766_2 * m_c - 0.808_675_766_0 * s_c;
    let ok_c = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let ok_h = if ok_c < 1e-6 {
        0.0
    } else {
        ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0)
    };
    let oklch = format!("oklch({ok_l:.3} {ok_c:.3} {ok_h:.1})");
    (hsl, oklch)
}

fn parse_int_literal(raw: &str) -> Option<i128> {
    let cleaned: String = raw.trim().chars().filter(|&c| c != '_').collect();
    if cleaned.is_empty() {
        return None;
    }
    let (neg, rest) = if let Some(s) = cleaned.strip_prefix('-') {
        (true, s)
    } else if let Some(s) = cleaned.strip_prefix('+') {
        (false, s)
    } else {
        (false, cleaned.as_str())
    };
    let (radix, digits) =
        if let Some(h) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
            (16, h)
        } else if let Some(b) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
            (2, b)
        } else if let Some(o) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
            (8, o)
        } else {
            (10, rest)
        };
    if digits.is_empty() {
        return None;
    }
    let mag = u128::from_str_radix(digits, radix).ok()?;
    if neg {
        let max_neg = (i128::MAX as u128) + 1;
        if mag > max_neg {
            return None;
        }
        if mag == max_neg {
            Some(i128::MIN)
        } else {
            Some(-(mag as i128))
        }
    } else {
        i128::try_from(mag).ok()
    }
}

fn format_radix_value(val: i128, radix: u32) -> String {
    let neg = val < 0;
    let mag = val.unsigned_abs();
    let body = match radix {
        16 => format!("0x{mag:X}"),
        2 => format!("0b{mag:b}"),
        _ => mag.to_string(),
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

fn url_percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn url_percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

const PASSWORD_CHARSET: &[u8] =
    b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*-_+=";

fn password_char(byte: u8) -> Option<char> {
    let limit = (256 / PASSWORD_CHARSET.len()) * PASSWORD_CHARSET.len();
    let index = usize::from(byte);
    (index < limit).then(|| char::from(PASSWORD_CHARSET[index % PASSWORD_CHARSET.len()]))
}

fn generate_password(len: usize) -> Option<String> {
    let mut password = String::with_capacity(len);
    let mut raw = [0u8; 64];
    while password.len() < len {
        if !fill_random_bytes(&mut raw) {
            return None;
        }
        password.extend(
            raw.into_iter()
                .filter_map(password_char)
                .take(len - password.len()),
        );
    }
    Some(password)
}

fn search_dev_utils(trimmed: &str) -> Option<Vec<LauncherResult>> {
    let body = trimmed.strip_prefix('=')?.trim();
    let lower = body.to_ascii_lowercase();
    let copy_item = |val: String, subtitle: &str, badge: &str, score: f64| LauncherResult {
        id: format!("copy:{val}"),
        provider_id: "Dev".to_owned(),
        title: val,
        subtitle: subtitle.to_owned(),
        glyph_name: "key".to_owned(),
        badge: badge.to_owned(),
        score,
        ..LauncherResult::default()
    };
    if body.is_empty() || lower == "help" {
        let hints = [
            (
                "=now",
                "Current Unix epoch, UTC and local time",
                "Time",
                1000.0,
            ),
            (
                "=epoch <secs|iso>",
                "Convert Unix epoch or ISO-8601 UTC",
                "Time",
                990.0,
            ),
            (
                "=hex / =dec / =bin <n>",
                "Convert integers across hex, dec and bin",
                "Base",
                980.0,
            ),
            (
                "=b64 / =b64d <text>",
                "Encode or decode Base64",
                "B64",
                970.0,
            ),
            (
                "=url / =urld <text>",
                "Percent-encode or decode URL text",
                "URL",
                960.0,
            ),
            (
                "=len <text>",
                "Count chars, UTF-8 bytes and words",
                "Len",
                950.0,
            ),
            ("=uuid", "Generate a random UUID v4", "UUID", 940.0),
            (
                "=pw [8..64]",
                "Generate a random ASCII password",
                "PW",
                930.0,
            ),
            (
                "=#ff8800",
                "Convert HEX, rgb() or hsl() colors",
                "Color",
                920.0,
            ),
        ];
        return Some(
            hints
                .into_iter()
                .map(|(title, sub, badge, score)| LauncherResult {
                    id: format!("copy:{title}"),
                    provider_id: "Dev".to_owned(),
                    title: title.to_owned(),
                    subtitle: sub.to_owned(),
                    glyph_name: "key".to_owned(),
                    badge: badge.to_owned(),
                    score,
                    ..LauncherResult::default()
                })
                .collect(),
        );
    }
    if lower == "uuid" {
        let Some(uuid) = generate_uuid_v4() else {
            return Some(Vec::new());
        };
        return Some(vec![copy_item(
            uuid,
            "UUID v4 - press Enter to copy",
            "UUID",
            1000.0,
        )]);
    }
    if lower == "pw" || lower.starts_with("pw ") {
        let arg = body.get(2..).map(str::trim).unwrap_or("");
        let len = if arg.is_empty() {
            20
        } else {
            match arg.parse::<usize>() {
                Ok(n) => n.clamp(8, 64),
                Err(_) => return Some(Vec::new()),
            }
        };
        let Some(pw) = generate_password(len) else {
            return Some(Vec::new());
        };
        return Some(vec![copy_item(
            pw,
            &format!("Random {len}-char password - press Enter to copy"),
            "PW",
            1000.0,
        )]);
    }
    if lower == "now" || lower == "epoch" || lower.starts_with("epoch ") {
        let arg = if lower == "now" {
            ""
        } else {
            body.get(5..).map(str::trim).unwrap_or("")
        };
        if arg.is_empty() {
            let now = unix_now();
            let iso = format_utc_iso(now);
            let local = format_local_unix_time(now, "%Y-%m-%d %H:%M:%S");
            return Some(vec![
                copy_item(
                    now.to_string(),
                    "Current Unix epoch (seconds)",
                    "Epoch",
                    1000.0,
                ),
                copy_item(iso, "Current UTC ISO-8601 timestamp", "UTC", 990.0),
                copy_item(local, "Current local timestamp", "Local", 980.0),
            ]);
        }
        if let Ok(raw_num) = arg.parse::<i64>() {
            let secs = if raw_num.abs() >= 100_000_000_000 {
                raw_num / 1000
            } else {
                raw_num
            };
            let iso = format_utc_iso(secs);
            let local = format_local_unix_time(secs, "%Y-%m-%d %H:%M:%S");
            let diff = secs.saturating_sub(unix_now());
            let rel = if diff == 0 {
                "now".to_owned()
            } else {
                let abs = diff.unsigned_abs();
                let unit = if abs >= 86400 {
                    format!("{}d", abs / 86400)
                } else if abs >= 3600 {
                    format!("{}h", abs / 3600)
                } else if abs >= 60 {
                    format!("{}m", abs / 60)
                } else {
                    format!("{abs}s")
                };
                if diff > 0 {
                    format!("in {unit}")
                } else {
                    format!("{unit} ago")
                }
            };
            return Some(vec![
                copy_item(iso, &format!("UTC ISO-8601 ({rel})"), "UTC", 1000.0),
                copy_item(local, "Local timestamp", "Local", 990.0),
            ]);
        }
        if let Some(secs) = parse_utc_iso(arg) {
            return Some(vec![
                copy_item(
                    secs.to_string(),
                    "Unix epoch seconds (UTC)",
                    "Epoch",
                    1000.0,
                ),
                copy_item(
                    (secs.saturating_mul(1000)).to_string(),
                    "Unix epoch milliseconds (UTC)",
                    "ms",
                    990.0,
                ),
            ]);
        }
        return Some(Vec::new());
    }
    if lower.starts_with("hex ") || lower.starts_with("dec ") || lower.starts_with("bin ") {
        let prefix = &lower[..3];
        let arg = body.get(3..).map(str::trim).unwrap_or("");
        let Some(val) = parse_int_literal(arg) else {
            return Some(Vec::new());
        };
        let hex_str = format_radix_value(val, 16);
        let dec_str = format_radix_value(val, 10);
        let bin_str = format_radix_value(val, 2);
        let ordered = match prefix {
            "hex" => [
                (hex_str, "Hexadecimal - press Enter to copy", "HEX"),
                (dec_str, "Decimal - press Enter to copy", "DEC"),
                (bin_str, "Binary - press Enter to copy", "BIN"),
            ],
            "bin" => [
                (bin_str, "Binary - press Enter to copy", "BIN"),
                (dec_str, "Decimal - press Enter to copy", "DEC"),
                (hex_str, "Hexadecimal - press Enter to copy", "HEX"),
            ],
            _ => [
                (dec_str, "Decimal - press Enter to copy", "DEC"),
                (hex_str, "Hexadecimal - press Enter to copy", "HEX"),
                (bin_str, "Binary - press Enter to copy", "BIN"),
            ],
        };
        return Some(
            ordered
                .into_iter()
                .enumerate()
                .map(|(i, (val, sub, badge))| {
                    copy_item(val, sub, badge, 1000.0 - (i as f64) * 10.0)
                })
                .collect(),
        );
    }
    if lower == "url" || lower.starts_with("url ") {
        let payload = body.get(3..).map(str::trim_start).unwrap_or("");
        if payload.is_empty() {
            return Some(Vec::new());
        }
        return Some(vec![copy_item(
            url_percent_encode(payload),
            "URL percent-encoded - press Enter to copy",
            "URL",
            1000.0,
        )]);
    }
    if lower == "urld" || lower.starts_with("urld ") {
        let payload = body.get(4..).map(str::trim).unwrap_or("");
        if payload.is_empty() {
            return Some(Vec::new());
        }
        return match url_percent_decode(payload) {
            Some(decoded) => Some(vec![copy_item(
                decoded,
                "URL decoded - press Enter to copy",
                "URLD",
                1000.0,
            )]),
            None => Some(Vec::new()),
        };
    }
    if lower == "len" || lower.starts_with("len ") {
        let payload = body.get(3..).map(str::trim_start).unwrap_or("");
        if payload.is_empty() {
            return Some(Vec::new());
        }
        let chars = payload.chars().count();
        let bytes = payload.len();
        let words = payload.split_whitespace().count();
        let summary = format!("{chars} chars, {bytes} bytes, {words} words");
        return Some(vec![
            copy_item(summary, "Text metrics - press Enter to copy", "LEN", 1000.0),
            copy_item(chars.to_string(), "Character count", "Chars", 990.0),
            copy_item(bytes.to_string(), "UTF-8 byte count", "Bytes", 980.0),
        ]);
    }
    if lower == "b64" || lower.starts_with("b64 ") {
        let payload = body.get(3..).map(str::trim_start).unwrap_or("");
        if payload.is_empty() {
            return Some(Vec::new());
        }
        let encoded = base64_encode(payload.as_bytes());
        return Some(vec![copy_item(
            encoded,
            "Base64 encoded - press Enter to copy",
            "B64",
            1000.0,
        )]);
    }
    if lower == "b64d" || lower.starts_with("b64d ") {
        let payload = body.get(4..).map(str::trim).unwrap_or("");
        if payload.is_empty() {
            return Some(Vec::new());
        }
        return match base64_decode(payload) {
            Some(bytes) => {
                let decoded = String::from_utf8_lossy(&bytes).into_owned();
                Some(vec![copy_item(
                    decoded,
                    "Base64 decoded - press Enter to copy",
                    "B64D",
                    1000.0,
                )])
            }
            None => Some(Vec::new()),
        };
    }
    if lower.starts_with('#') || lower.starts_with("rgb(") || lower.starts_with("hsl(") {
        if let Some([r, g, b, a]) = parse_css_color(body) {
            let hex = if a == 255 {
                format!("#{r:02X}{g:02X}{b:02X}")
            } else {
                format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
            };
            let rgb = if a == 255 {
                format!("rgb({r}, {g}, {b})")
            } else {
                format!("rgba({r}, {g}, {b}, {:.2})", f32::from(a) / 255.0)
            };
            let (hsl, oklch) = rgb_to_hsl_and_oklch(r, g, b);
            return Some(vec![
                copy_item(hex, "HEX color - press Enter to copy", "HEX", 1000.0),
                copy_item(rgb, "RGB color - press Enter to copy", "RGB", 990.0),
                copy_item(hsl, "HSL color - press Enter to copy", "HSL", 980.0),
                copy_item(oklch, "OKLCH color - press Enter to copy", "OKLCH", 970.0),
            ]);
        }
        return Some(Vec::new());
    }
    None
}

fn ensure_private_art_dir(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    match fs::symlink_metadata(dir) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if kaze_core::util::file_utils::create_private_directories(dir).is_err() {
                return false;
            }
        }
        Err(_) => return false,
    }
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return false;
    };
    let euid = unsafe { libc::geteuid() };
    meta.file_type().is_dir()
        && !meta.file_type().is_symlink()
        && meta.uid() == euid
        && (meta.mode() & 0o077) == 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinLauncherProvider {
    pub id: &'static str,
    pub aliases: &'static [&'static str],
    pub title: &'static str,
    pub default_trigger: &'static str,
    pub description: &'static str,
    pub glyph: &'static str,
    pub default_global: bool,
    pub supports_auto_paste: bool,
}

const BUILTIN_LAUNCHER_PROVIDERS: &[BuiltinLauncherProvider] = &[
    BuiltinLauncherProvider {
        id: "window",
        aliases: &["windows", "win"],
        title: "Windows",
        default_trigger: "win",
        description: "Switch open windows",
        glyph: "layout-grid",
        default_global: true,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "calc",
        aliases: &["calculator", "math"],
        title: "Calculator",
        default_trigger: "calc",
        description: "Evaluate math expressions",
        glyph: "calculator",
        default_global: true,
        supports_auto_paste: true,
    },
    BuiltinLauncherProvider {
        id: "emoji",
        aliases: &["emojis", "unicode"],
        title: "Emoji",
        default_trigger: "emoji",
        description: "Search emoji and Unicode symbols",
        glyph: "smile",
        default_global: false,
        supports_auto_paste: true,
    },
    BuiltinLauncherProvider {
        id: "wallpaper",
        aliases: &["wallpapers", "wall"],
        title: "Wallpapers",
        default_trigger: "wall",
        description: "Browse and apply wallpapers",
        glyph: "photo",
        default_global: true,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "panel",
        aliases: &["panels", "pan"],
        title: "Panels",
        default_trigger: "pan",
        description: "Open shell panels",
        glyph: "layout-dashboard",
        default_global: true,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "session",
        aliases: &["power"],
        title: "Session",
        default_trigger: "session",
        description: "Lock, suspend, reboot, or shut down",
        glyph: "power",
        default_global: true,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "vm",
        aliases: &["vms"],
        title: "Virtual Machines",
        default_trigger: "vm",
        description: "Launch, SSH, and manage KVM virtual machines",
        glyph: "cpu",
        default_global: false,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "projects",
        aliases: &["project", "p"],
        title: "Projects",
        default_trigger: "p",
        description: "Jump to recent projects and workspaces",
        glyph: "folder",
        default_global: false,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "clipboard",
        aliases: &["clip"],
        title: "Clipboard",
        default_trigger: "clip",
        description: "Search and copy clipboard history",
        glyph: "clipboard",
        default_global: false,
        supports_auto_paste: true,
    },
    BuiltinLauncherProvider {
        id: "keybinds",
        aliases: &["keys", "k"],
        title: "Keybinds",
        default_trigger: "k",
        description: "Search compositor keybindings",
        glyph: "key",
        default_global: false,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "theme",
        aliases: &["themes"],
        title: "Themes",
        default_trigger: "theme",
        description: "Switch color scheme or light/dark mode",
        glyph: "palette",
        default_global: false,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "ssh",
        aliases: &[],
        title: "SSH Hosts",
        default_trigger: "ssh",
        description: "Open SSH host from ~/.ssh/config",
        glyph: "terminal",
        default_global: false,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "kill",
        aliases: &["processes"],
        title: "Kill Process",
        default_trigger: "kill",
        description: "Send SIGTERM to a user process",
        glyph: "x",
        default_global: false,
        supports_auto_paste: false,
    },
    BuiltinLauncherProvider {
        id: "services",
        aliases: &["svc"],
        title: "User Services",
        default_trigger: "svc",
        description: "Restart systemd user services",
        glyph: "server",
        default_global: false,
        supports_auto_paste: false,
    },
];

pub fn launcher_common_prefix(config: &LauncherConfig) -> &str {
    let trimmed = config.provider_prefix.trim();
    if trimmed.is_empty() {
        "/"
    } else {
        trimmed
    }
}

fn find_builtin_launcher_provider(id: &str) -> Option<&'static BuiltinLauncherProvider> {
    let key = id.trim().to_ascii_lowercase();
    BUILTIN_LAUNCHER_PROVIDERS
        .iter()
        .find(|spec| spec.id == key || spec.aliases.contains(&key.as_str()))
}

fn find_provider_override<'a>(
    config: &'a LauncherConfig,
    spec: &BuiltinLauncherProvider,
) -> Option<&'a kaze_config::config_types::LauncherProviderConfig> {
    config.providers.iter().find(|entry| {
        let key = entry.name.trim().to_ascii_lowercase();
        key == spec.id || spec.aliases.contains(&key.as_str())
    })
}

pub fn launcher_provider_prefix_for(config: &LauncherConfig, id: &str) -> String {
    let common = launcher_common_prefix(config);
    let Some(spec) = find_builtin_launcher_provider(id) else {
        let trimmed = id.trim();
        return if trimmed.is_empty() {
            common.to_owned()
        } else {
            format!("{common}{trimmed}")
        };
    };
    let trigger = find_provider_override(config, spec)
        .map(|entry| entry.prefix.trim())
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or(spec.default_trigger);
    if trigger.is_empty() {
        String::new()
    } else if trigger.starts_with(common) {
        trigger.to_owned()
    } else {
        format!("{common}{trigger}")
    }
}

pub fn launcher_provider_global_for(config: &LauncherConfig, id: &str) -> bool {
    let Some(spec) = find_builtin_launcher_provider(id) else {
        return false;
    };
    find_provider_override(config, spec)
        .and_then(|entry| entry.global)
        .unwrap_or(spec.default_global)
}

pub fn launcher_provider_supports_auto_paste(provider_id: &str) -> bool {
    let lower = provider_id.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "calc" | "calculator" | "math" | "emoji" | "dev" | "clipboard"
    ) {
        return true;
    }
    find_builtin_launcher_provider(&lower).is_some_and(|spec| spec.supports_auto_paste)
}

pub fn strip_launcher_prefix<'a>(trimmed: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return None;
    }
    if trimmed == prefix {
        return Some("");
    }
    trimmed
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix(' '))
        .map(str::trim)
}

pub fn builtin_launcher_provider_overview(
    config: &LauncherConfig,
) -> Vec<(String, String, String, String, String)> {
    BUILTIN_LAUNCHER_PROVIDERS
        .iter()
        .map(|spec| {
            (
                spec.id.to_owned(),
                spec.title.to_owned(),
                launcher_provider_prefix_for(config, spec.id),
                spec.description.to_owned(),
                spec.glyph.to_owned(),
            )
        })
        .collect()
}

struct EmojiEntry {
    glyph: &'static str,
    name: &'static str,
    category: &'static str,
    keywords: &'static str,
    codepoint: u32,
}

const EMOJI_DATA: &[EmojiEntry] = &[
    EmojiEntry {
        glyph: "\u{1F600}",
        name: "Grinning Face",
        category: "Smileys",
        keywords: "smile happy grin face",
        codepoint: 0x1F600,
    },
    EmojiEntry {
        glyph: "\u{1F603}",
        name: "Grinning Face with Big Eyes",
        category: "Smileys",
        keywords: "smile happy joy",
        codepoint: 0x1F603,
    },
    EmojiEntry {
        glyph: "\u{1F604}",
        name: "Grinning Face with Smiling Eyes",
        category: "Smileys",
        keywords: "smile happy laugh",
        codepoint: 0x1F604,
    },
    EmojiEntry {
        glyph: "\u{1F601}",
        name: "Beaming Face with Smiling Eyes",
        category: "Smileys",
        keywords: "grin beam smile",
        codepoint: 0x1F601,
    },
    EmojiEntry {
        glyph: "\u{1F606}",
        name: "Grinning Squinting Face",
        category: "Smileys",
        keywords: "laugh xd haha",
        codepoint: 0x1F606,
    },
    EmojiEntry {
        glyph: "\u{1F605}",
        name: "Grinning Face with Sweat",
        category: "Smileys",
        keywords: "phew relief nervous sweat",
        codepoint: 0x1F605,
    },
    EmojiEntry {
        glyph: "\u{1F602}",
        name: "Face with Tears of Joy",
        category: "Smileys",
        keywords: "laugh cry lol joy",
        codepoint: 0x1F602,
    },
    EmojiEntry {
        glyph: "\u{1F923}",
        name: "Rolling on the Floor Laughing",
        category: "Smileys",
        keywords: "rofl lmao laugh",
        codepoint: 0x1F923,
    },
    EmojiEntry {
        glyph: "\u{1F642}",
        name: "Slightly Smiling Face",
        category: "Smileys",
        keywords: "smile ok polite",
        codepoint: 0x1F642,
    },
    EmojiEntry {
        glyph: "\u{1F609}",
        name: "Winking Face",
        category: "Smileys",
        keywords: "wink flirt",
        codepoint: 0x1F609,
    },
    EmojiEntry {
        glyph: "\u{1F60A}",
        name: "Smiling Face with Smiling Eyes",
        category: "Smileys",
        keywords: "blush warm smile",
        codepoint: 0x1F60A,
    },
    EmojiEntry {
        glyph: "\u{1F60D}",
        name: "Smiling Face with Heart-Eyes",
        category: "Smileys",
        keywords: "love crush heart",
        codepoint: 0x1F60D,
    },
    EmojiEntry {
        glyph: "\u{1F970}",
        name: "Smiling Face with Hearts",
        category: "Smileys",
        keywords: "love adore cute",
        codepoint: 0x1F970,
    },
    EmojiEntry {
        glyph: "\u{1F60E}",
        name: "Smiling Face with Sunglasses",
        category: "Smileys",
        keywords: "cool shades sunglasses",
        codepoint: 0x1F60E,
    },
    EmojiEntry {
        glyph: "\u{1F914}",
        name: "Thinking Face",
        category: "Smileys",
        keywords: "think hmm wonder",
        codepoint: 0x1F914,
    },
    EmojiEntry {
        glyph: "\u{1F928}",
        name: "Face with Raised Eyebrow",
        category: "Smileys",
        keywords: "skeptical doubt suspect",
        codepoint: 0x1F928,
    },
    EmojiEntry {
        glyph: "\u{1F610}",
        name: "Neutral Face",
        category: "Smileys",
        keywords: "meh blank neutral",
        codepoint: 0x1F610,
    },
    EmojiEntry {
        glyph: "\u{1F644}",
        name: "Face with Rolling Eyes",
        category: "Smileys",
        keywords: "eyeroll annoyed",
        codepoint: 0x1F644,
    },
    EmojiEntry {
        glyph: "\u{1F60F}",
        name: "Smirking Face",
        category: "Smileys",
        keywords: "smirk smug",
        codepoint: 0x1F60F,
    },
    EmojiEntry {
        glyph: "\u{1F622}",
        name: "Crying Face",
        category: "Smileys",
        keywords: "sad tear cry",
        codepoint: 0x1F622,
    },
    EmojiEntry {
        glyph: "\u{1F62D}",
        name: "Loudly Crying Face",
        category: "Smileys",
        keywords: "sob sad cry",
        codepoint: 0x1F62D,
    },
    EmojiEntry {
        glyph: "\u{1F621}",
        name: "Enraged Face",
        category: "Smileys",
        keywords: "angry mad rage",
        codepoint: 0x1F621,
    },
    EmojiEntry {
        glyph: "\u{1F631}",
        name: "Face Screaming in Fear",
        category: "Smileys",
        keywords: "shock omg fear scream",
        codepoint: 0x1F631,
    },
    EmojiEntry {
        glyph: "\u{1F92F}",
        name: "Exploding Head",
        category: "Smileys",
        keywords: "mindblown shocked boom",
        codepoint: 0x1F92F,
    },
    EmojiEntry {
        glyph: "\u{1F973}",
        name: "Partying Face",
        category: "Smileys",
        keywords: "party celebrate birthday",
        codepoint: 0x1F973,
    },
    EmojiEntry {
        glyph: "\u{1F634}",
        name: "Sleeping Face",
        category: "Smileys",
        keywords: "sleep zzz tired",
        codepoint: 0x1F634,
    },
    EmojiEntry {
        glyph: "\u{1F913}",
        name: "Nerd Face",
        category: "Smileys",
        keywords: "nerd glasses geek",
        codepoint: 0x1F913,
    },
    EmojiEntry {
        glyph: "\u{1F47B}",
        name: "Ghost",
        category: "Smileys",
        keywords: "spooky halloween ghost",
        codepoint: 0x1F47B,
    },
    EmojiEntry {
        glyph: "\u{1F480}",
        name: "Skull",
        category: "Smileys",
        keywords: "dead skull rip",
        codepoint: 0x1F480,
    },
    EmojiEntry {
        glyph: "\u{1F916}",
        name: "Robot",
        category: "Smileys",
        keywords: "bot ai robot",
        codepoint: 0x1F916,
    },
    EmojiEntry {
        glyph: "\u{1F44D}",
        name: "Thumbs Up",
        category: "Gestures",
        keywords: "yes ok approve like +1",
        codepoint: 0x1F44D,
    },
    EmojiEntry {
        glyph: "\u{1F44E}",
        name: "Thumbs Down",
        category: "Gestures",
        keywords: "no dislike reject -1",
        codepoint: 0x1F44E,
    },
    EmojiEntry {
        glyph: "\u{1F44B}",
        name: "Waving Hand",
        category: "Gestures",
        keywords: "hello hi bye wave",
        codepoint: 0x1F44B,
    },
    EmojiEntry {
        glyph: "\u{1F44F}",
        name: "Clapping Hands",
        category: "Gestures",
        keywords: "clap applause bravo",
        codepoint: 0x1F44F,
    },
    EmojiEntry {
        glyph: "\u{1F64F}",
        name: "Folded Hands",
        category: "Gestures",
        keywords: "please thanks pray namaste",
        codepoint: 0x1F64F,
    },
    EmojiEntry {
        glyph: "\u{1F64C}",
        name: "Raising Hands",
        category: "Gestures",
        keywords: "hooray celebrate yay",
        codepoint: 0x1F64C,
    },
    EmojiEntry {
        glyph: "\u{1F91D}",
        name: "Handshake",
        category: "Gestures",
        keywords: "deal agree partner",
        codepoint: 0x1F91D,
    },
    EmojiEntry {
        glyph: "\u{270C}\u{FE0F}",
        name: "Victory Hand",
        category: "Gestures",
        keywords: "peace victory two",
        codepoint: 0x270C,
    },
    EmojiEntry {
        glyph: "\u{1F44C}",
        name: "OK Hand",
        category: "Gestures",
        keywords: "ok perfect nice",
        codepoint: 0x1F44C,
    },
    EmojiEntry {
        glyph: "\u{1F4AA}",
        name: "Flexed Biceps",
        category: "Gestures",
        keywords: "strong muscle gym power",
        codepoint: 0x1F4AA,
    },
    EmojiEntry {
        glyph: "\u{1F440}",
        name: "Eyes",
        category: "Gestures",
        keywords: "look see watch review",
        codepoint: 0x1F440,
    },
    EmojiEntry {
        glyph: "\u{2764}\u{FE0F}",
        name: "Red Heart",
        category: "Hearts",
        keywords: "love heart red",
        codepoint: 0x2764,
    },
    EmojiEntry {
        glyph: "\u{1F9E1}",
        name: "Orange Heart",
        category: "Hearts",
        keywords: "love heart orange",
        codepoint: 0x1F9E1,
    },
    EmojiEntry {
        glyph: "\u{1F49B}",
        name: "Yellow Heart",
        category: "Hearts",
        keywords: "love heart yellow",
        codepoint: 0x1F49B,
    },
    EmojiEntry {
        glyph: "\u{1F49A}",
        name: "Green Heart",
        category: "Hearts",
        keywords: "love heart green",
        codepoint: 0x1F49A,
    },
    EmojiEntry {
        glyph: "\u{1F499}",
        name: "Blue Heart",
        category: "Hearts",
        keywords: "love heart blue",
        codepoint: 0x1F499,
    },
    EmojiEntry {
        glyph: "\u{1F49C}",
        name: "Purple Heart",
        category: "Hearts",
        keywords: "love heart purple",
        codepoint: 0x1F49C,
    },
    EmojiEntry {
        glyph: "\u{1F5A4}",
        name: "Black Heart",
        category: "Hearts",
        keywords: "love heart black dark",
        codepoint: 0x1F5A4,
    },
    EmojiEntry {
        glyph: "\u{1F494}",
        name: "Broken Heart",
        category: "Hearts",
        keywords: "heartbreak sad",
        codepoint: 0x1F494,
    },
    EmojiEntry {
        glyph: "\u{1F525}",
        name: "Fire",
        category: "Nature",
        keywords: "hot lit flame burn",
        codepoint: 0x1F525,
    },
    EmojiEntry {
        glyph: "\u{2728}",
        name: "Sparkles",
        category: "Nature",
        keywords: "shine magic clean star",
        codepoint: 0x2728,
    },
    EmojiEntry {
        glyph: "\u{2B50}",
        name: "Star",
        category: "Nature",
        keywords: "star favorite rating",
        codepoint: 0x2B50,
    },
    EmojiEntry {
        glyph: "\u{1F31F}",
        name: "Glowing Star",
        category: "Nature",
        keywords: "star glow bright",
        codepoint: 0x1F31F,
    },
    EmojiEntry {
        glyph: "\u{26A1}",
        name: "High Voltage",
        category: "Nature",
        keywords: "lightning fast zap electric",
        codepoint: 0x26A1,
    },
    EmojiEntry {
        glyph: "\u{2600}\u{FE0F}",
        name: "Sun",
        category: "Nature",
        keywords: "sun bright light weather",
        codepoint: 0x2600,
    },
    EmojiEntry {
        glyph: "\u{1F319}",
        name: "Crescent Moon",
        category: "Nature",
        keywords: "moon night dark sleep",
        codepoint: 0x1F319,
    },
    EmojiEntry {
        glyph: "\u{1F308}",
        name: "Rainbow",
        category: "Nature",
        keywords: "rainbow colors pride",
        codepoint: 0x1F308,
    },
    EmojiEntry {
        glyph: "\u{2601}\u{FE0F}",
        name: "Cloud",
        category: "Nature",
        keywords: "cloud weather sky",
        codepoint: 0x2601,
    },
    EmojiEntry {
        glyph: "\u{1F327}\u{FE0F}",
        name: "Cloud with Rain",
        category: "Nature",
        keywords: "rain weather storm",
        codepoint: 0x1F327,
    },
    EmojiEntry {
        glyph: "\u{2744}\u{FE0F}",
        name: "Snowflake",
        category: "Nature",
        keywords: "snow cold winter freeze",
        codepoint: 0x2744,
    },
    EmojiEntry {
        glyph: "\u{1F331}",
        name: "Seedling",
        category: "Nature",
        keywords: "plant grow sprout green",
        codepoint: 0x1F331,
    },
    EmojiEntry {
        glyph: "\u{1F389}",
        name: "Party Popper",
        category: "Objects",
        keywords: "tada celebrate launch release",
        codepoint: 0x1F389,
    },
    EmojiEntry {
        glyph: "\u{1F680}",
        name: "Rocket",
        category: "Objects",
        keywords: "ship deploy launch fast space",
        codepoint: 0x1F680,
    },
    EmojiEntry {
        glyph: "\u{1F4BB}",
        name: "Laptop",
        category: "Objects",
        keywords: "computer code dev work",
        codepoint: 0x1F4BB,
    },
    EmojiEntry {
        glyph: "\u{1F5A5}\u{FE0F}",
        name: "Desktop Computer",
        category: "Objects",
        keywords: "monitor pc screen",
        codepoint: 0x1F5A5,
    },
    EmojiEntry {
        glyph: "\u{2328}\u{FE0F}",
        name: "Keyboard",
        category: "Objects",
        keywords: "type input keyboard",
        codepoint: 0x2328,
    },
    EmojiEntry {
        glyph: "\u{1F41B}",
        name: "Bug",
        category: "Objects",
        keywords: "bug issue defect insect",
        codepoint: 0x1F41B,
    },
    EmojiEntry {
        glyph: "\u{1F527}",
        name: "Wrench",
        category: "Objects",
        keywords: "fix tool config settings",
        codepoint: 0x1F527,
    },
    EmojiEntry {
        glyph: "\u{2699}\u{FE0F}",
        name: "Gear",
        category: "Objects",
        keywords: "settings config cog",
        codepoint: 0x2699,
    },
    EmojiEntry {
        glyph: "\u{1F512}",
        name: "Locked",
        category: "Objects",
        keywords: "lock security private",
        codepoint: 0x1F512,
    },
    EmojiEntry {
        glyph: "\u{1F513}",
        name: "Unlocked",
        category: "Objects",
        keywords: "unlock open security",
        codepoint: 0x1F513,
    },
    EmojiEntry {
        glyph: "\u{1F511}",
        name: "Key",
        category: "Objects",
        keywords: "key password auth secret",
        codepoint: 0x1F511,
    },
    EmojiEntry {
        glyph: "\u{1F4E6}",
        name: "Package",
        category: "Objects",
        keywords: "box release build crate",
        codepoint: 0x1F4E6,
    },
    EmojiEntry {
        glyph: "\u{1F4C1}",
        name: "File Folder",
        category: "Objects",
        keywords: "dir folder directory",
        codepoint: 0x1F4C1,
    },
    EmojiEntry {
        glyph: "\u{1F4C4}",
        name: "Page Facing Up",
        category: "Objects",
        keywords: "file document doc",
        codepoint: 0x1F4C4,
    },
    EmojiEntry {
        glyph: "\u{1F4DD}",
        name: "Memo",
        category: "Objects",
        keywords: "note write edit docs",
        codepoint: 0x1F4DD,
    },
    EmojiEntry {
        glyph: "\u{1F4CB}",
        name: "Clipboard",
        category: "Objects",
        keywords: "copy paste clipboard",
        codepoint: 0x1F4CB,
    },
    EmojiEntry {
        glyph: "\u{1F4CC}",
        name: "Pushpin",
        category: "Objects",
        keywords: "pin attach",
        codepoint: 0x1F4CC,
    },
    EmojiEntry {
        glyph: "\u{1F50D}",
        name: "Magnifying Glass Tilted Left",
        category: "Objects",
        keywords: "search find zoom",
        codepoint: 0x1F50D,
    },
    EmojiEntry {
        glyph: "\u{1F514}",
        name: "Bell",
        category: "Objects",
        keywords: "notification alert bell",
        codepoint: 0x1F514,
    },
    EmojiEntry {
        glyph: "\u{1F4A1}",
        name: "Light Bulb",
        category: "Objects",
        keywords: "idea tip insight",
        codepoint: 0x1F4A1,
    },
    EmojiEntry {
        glyph: "\u{1F3AF}",
        name: "Bullseye",
        category: "Objects",
        keywords: "target goal focus",
        codepoint: 0x1F3AF,
    },
    EmojiEntry {
        glyph: "\u{1F3C6}",
        name: "Trophy",
        category: "Objects",
        keywords: "win award prize",
        codepoint: 0x1F3C6,
    },
    EmojiEntry {
        glyph: "\u{2615}",
        name: "Hot Beverage",
        category: "Food",
        keywords: "coffee tea cafe break",
        codepoint: 0x2615,
    },
    EmojiEntry {
        glyph: "\u{1F355}",
        name: "Pizza",
        category: "Food",
        keywords: "pizza food slice",
        codepoint: 0x1F355,
    },
    EmojiEntry {
        glyph: "\u{1F37A}",
        name: "Beer Mug",
        category: "Food",
        keywords: "beer drink cheers",
        codepoint: 0x1F37A,
    },
    EmojiEntry {
        glyph: "\u{2705}",
        name: "Check Mark Button",
        category: "Symbols",
        keywords: "done pass ok yes check",
        codepoint: 0x2705,
    },
    EmojiEntry {
        glyph: "\u{274C}",
        name: "Cross Mark",
        category: "Symbols",
        keywords: "no fail wrong error x",
        codepoint: 0x274C,
    },
    EmojiEntry {
        glyph: "\u{26A0}\u{FE0F}",
        name: "Warning",
        category: "Symbols",
        keywords: "warn caution alert",
        codepoint: 0x26A0,
    },
    EmojiEntry {
        glyph: "\u{2139}\u{FE0F}",
        name: "Information",
        category: "Symbols",
        keywords: "info help details",
        codepoint: 0x2139,
    },
    EmojiEntry {
        glyph: "\u{2753}",
        name: "Red Question Mark",
        category: "Symbols",
        keywords: "question help what",
        codepoint: 0x2753,
    },
    EmojiEntry {
        glyph: "\u{2757}",
        name: "Red Exclamation Mark",
        category: "Symbols",
        keywords: "important alert bang",
        codepoint: 0x2757,
    },
    EmojiEntry {
        glyph: "\u{2714}\u{FE0F}",
        name: "Check Mark",
        category: "Symbols",
        keywords: "check tick yes",
        codepoint: 0x2714,
    },
    EmojiEntry {
        glyph: "\u{2716}\u{FE0F}",
        name: "Multiply",
        category: "Symbols",
        keywords: "times cross multiply",
        codepoint: 0x2716,
    },
    EmojiEntry {
        glyph: "\u{2014}",
        name: "Em Dash",
        category: "Unicode",
        keywords: "dash emdash punctuation",
        codepoint: 0x2014,
    },
    EmojiEntry {
        glyph: "\u{2013}",
        name: "En Dash",
        category: "Unicode",
        keywords: "dash endash range",
        codepoint: 0x2013,
    },
    EmojiEntry {
        glyph: "\u{2026}",
        name: "Horizontal Ellipsis",
        category: "Unicode",
        keywords: "dots ellipsis",
        codepoint: 0x2026,
    },
    EmojiEntry {
        glyph: "\u{2022}",
        name: "Bullet",
        category: "Unicode",
        keywords: "bullet dot list",
        codepoint: 0x2022,
    },
    EmojiEntry {
        glyph: "\u{2192}",
        name: "Rightwards Arrow",
        category: "Unicode",
        keywords: "arrow right ->",
        codepoint: 0x2192,
    },
    EmojiEntry {
        glyph: "\u{2190}",
        name: "Leftwards Arrow",
        category: "Unicode",
        keywords: "arrow left <-",
        codepoint: 0x2190,
    },
    EmojiEntry {
        glyph: "\u{2191}",
        name: "Upwards Arrow",
        category: "Unicode",
        keywords: "arrow up",
        codepoint: 0x2191,
    },
    EmojiEntry {
        glyph: "\u{2193}",
        name: "Downwards Arrow",
        category: "Unicode",
        keywords: "arrow down",
        codepoint: 0x2193,
    },
    EmojiEntry {
        glyph: "\u{2194}",
        name: "Left Right Arrow",
        category: "Unicode",
        keywords: "arrow both <->",
        codepoint: 0x2194,
    },
    EmojiEntry {
        glyph: "\u{00D7}",
        name: "Multiplication Sign",
        category: "Unicode",
        keywords: "multiply times math",
        codepoint: 0x00D7,
    },
    EmojiEntry {
        glyph: "\u{00F7}",
        name: "Division Sign",
        category: "Unicode",
        keywords: "divide math",
        codepoint: 0x00F7,
    },
    EmojiEntry {
        glyph: "\u{00B1}",
        name: "Plus-Minus Sign",
        category: "Unicode",
        keywords: "plus minus approx math",
        codepoint: 0x00B1,
    },
    EmojiEntry {
        glyph: "\u{2260}",
        name: "Not Equal To",
        category: "Unicode",
        keywords: "neq not equal math",
        codepoint: 0x2260,
    },
    EmojiEntry {
        glyph: "\u{2264}",
        name: "Less-Than or Equal To",
        category: "Unicode",
        keywords: "lte math",
        codepoint: 0x2264,
    },
    EmojiEntry {
        glyph: "\u{2265}",
        name: "Greater-Than or Equal To",
        category: "Unicode",
        keywords: "gte math",
        codepoint: 0x2265,
    },
    EmojiEntry {
        glyph: "\u{221E}",
        name: "Infinity",
        category: "Unicode",
        keywords: "infinity forever math",
        codepoint: 0x221E,
    },
    EmojiEntry {
        glyph: "\u{00B0}",
        name: "Degree Sign",
        category: "Unicode",
        keywords: "degree temp celsius angle",
        codepoint: 0x00B0,
    },
    EmojiEntry {
        glyph: "\u{00A9}",
        name: "Copyright Sign",
        category: "Unicode",
        keywords: "copyright legal",
        codepoint: 0x00A9,
    },
    EmojiEntry {
        glyph: "\u{2122}",
        name: "Trade Mark Sign",
        category: "Unicode",
        keywords: "trademark tm",
        codepoint: 0x2122,
    },
    EmojiEntry {
        glyph: "\u{20AC}",
        name: "Euro Sign",
        category: "Unicode",
        keywords: "euro currency money",
        codepoint: 0x20AC,
    },
    EmojiEntry {
        glyph: "\u{00A3}",
        name: "Pound Sign",
        category: "Unicode",
        keywords: "gbp pound currency money",
        codepoint: 0x00A3,
    },
    EmojiEntry {
        glyph: "\u{00A5}",
        name: "Yen Sign",
        category: "Unicode",
        keywords: "jpy yen currency money",
        codepoint: 0x00A5,
    },
    EmojiEntry {
        glyph: "\u{20AB}",
        name: "Dong Sign",
        category: "Unicode",
        keywords: "vnd dong vietnam currency money",
        codepoint: 0x20AB,
    },
];

fn parse_unicode_codepoint_query(lower: &str) -> Option<u32> {
    let (prefixed, hex) = if let Some(rest) = lower.strip_prefix("u+") {
        (true, rest)
    } else {
        (false, lower)
    };
    let min_digits = if prefixed { 1 } else { 4 };
    if hex.len() < min_digits || hex.len() > 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().filter(|&cp| cp > 0)
}

pub fn search_emoji(query: &str) -> Vec<LauncherResult> {
    let lower = query.trim().to_ascii_lowercase();
    let make_result = |entry: &EmojiEntry, score: f64| LauncherResult {
        id: format!("emoji-{}", entry.glyph),
        provider_id: "Emoji".to_owned(),
        title: entry.name.to_owned(),
        subtitle: format!("U+{:04X} - {}", entry.codepoint, entry.category),
        badge: entry.glyph.to_owned(),
        score,
        ..LauncherResult::default()
    };
    if lower.is_empty() {
        return EMOJI_DATA
            .iter()
            .enumerate()
            .map(|(idx, entry)| make_result(entry, 500.0 - idx as f64 * 0.1))
            .collect();
    }
    let codepoint_query = parse_unicode_codepoint_query(&lower);
    let mut scored: Vec<(f64, usize)> = Vec::new();
    for (idx, entry) in EMOJI_DATA.iter().enumerate() {
        let name_lower = entry.name.to_ascii_lowercase();
        let cat_lower = entry.category.to_ascii_lowercase();
        let score = if codepoint_query == Some(entry.codepoint) {
            1000.0
        } else if entry.glyph == query.trim() || name_lower == lower {
            980.0
        } else if name_lower.starts_with(&lower) {
            920.0
        } else if entry.keywords.split_whitespace().any(|kw| kw == lower) {
            900.0
        } else if entry
            .keywords
            .split_whitespace()
            .any(|kw| kw.starts_with(&lower))
        {
            840.0
        } else if name_lower.contains(&lower) {
            800.0
        } else if entry.keywords.contains(&lower) || cat_lower.contains(&lower) {
            720.0
        } else {
            0.0
        };
        if score > 0.0 {
            scored.push((score, idx));
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut results: Vec<LauncherResult> = scored
        .into_iter()
        .take(100)
        .map(|(score, idx)| make_result(&EMOJI_DATA[idx], score))
        .collect();
    if let Some(cp) = codepoint_query {
        if let Some(ch) = char::from_u32(cp) {
            if !ch.is_control()
                && !results
                    .iter()
                    .any(|r| r.id.strip_prefix("emoji-") == Some(ch.to_string().as_str()))
            {
                let s = ch.to_string();
                results.insert(
                    0,
                    LauncherResult {
                        id: format!("emoji-{s}"),
                        provider_id: "Emoji".to_owned(),
                        title: format!("Unicode U+{cp:04X}"),
                        subtitle: "Unicode codepoint".to_owned(),
                        badge: s,
                        score: 990.0,
                        ..LauncherResult::default()
                    },
                );
            }
        }
    }
    results
}

fn shell_quote_posix(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

pub fn build_clipboard_image_action_command(command: &str, image_path: &Path) -> String {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let has_path = trimmed.contains("{path}");
    let has_stdin = trimmed.contains("{stdin}");
    let quoted_path = shell_quote_posix(&image_path.to_string_lossy());
    let mut rendered = trimmed.to_owned();
    if has_path {
        rendered = rendered.replace("{path}", &quoted_path);
    }
    if has_stdin {
        rendered = rendered.replace("{stdin}", "-");
    }
    if !has_path || has_stdin {
        format!("cat -- {quoted_path} | {rendered}")
    } else {
        rendered
    }
}

pub fn export_clipboard_image_temp(mime: &str, data: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    if !mime.starts_with("image/") || data.is_empty() {
        return Err("Clipboard entry does not contain image data".to_owned());
    }
    let ext = match mime.split(';').next().unwrap_or(mime).trim() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        "image/avif" => "avif",
        _ => "img",
    };
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("kaze-shell-{}", unsafe { libc::geteuid() }))
        })
        .join("kaze-shell-clipboard");
    if !ensure_private_art_dir(&dir) {
        return Err("Could not create private clipboard export directory".to_owned());
    }
    let stamp = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0_u128, |d| d.as_nanos());
    let pid = std::process::id();
    for attempt in 0_u32..32 {
        let candidate = dir.join(format!("clip-{pid}-{stamp}-{attempt}.{ext}"));
        let opened = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&candidate);
        match opened {
            Ok(mut file) => {
                if let Err(err) = file.write_all(data) {
                    let _ = fs::remove_file(&candidate);
                    return Err(format!("Failed to write clipboard image: {err}"));
                }
                return Ok(candidate);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("Failed to create clipboard export file: {err}")),
        }
    }
    Err("Failed to allocate clipboard export file".to_owned())
}

pub fn prepare_avatar_for_accounts(
    source: &Path,
    cache_dir_override: Option<&Path>,
) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let meta =
        fs::metadata(source).map_err(|_| format!("Avatar file not found: {}", source.display()))?;
    if !meta.is_file() {
        return Err("Selected avatar path is not a regular file".to_owned());
    }
    let path_str = source.to_string_lossy();
    let texture = kaze_render::load_scaled_image_texture_sync(&path_str, 512, 512)
        .ok_or_else(|| "Selected file is not a valid or supported image".to_owned())?;
    let image = kaze_capture::ScreencopyImage::from_raw(
        texture.width,
        texture.height,
        (*texture.pixels).clone(),
    )
    .ok_or_else(|| "Failed to convert avatar image pixels".to_owned())?;
    let mut png = Vec::new();
    kaze_capture::screenshot_image::encode(&image, CaptureScreenshotFormat::Png, 90, &mut png)
        .map_err(|err| format!("Failed to encode avatar image: {err}"))?;
    let cache_dir = if let Some(dir) = cache_dir_override {
        dir.to_path_buf()
    } else if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(xdg).join("kaze-shell")
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(home).join(".cache").join("kaze-shell")
    } else {
        return Err("Avatar cache directory is unavailable".to_owned());
    };
    kaze_core::util::file_utils::create_private_directories(&cache_dir)
        .map_err(|err| format!("Failed to create avatar cache directory: {err}"))?;
    let destination = cache_dir.join("avatar.png");
    let temp = cache_dir.join(format!("avatar.{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&temp)
        .map_err(|err| format!("Failed to create cached avatar file: {err}"))?;
    if let Err(err) = file.write_all(&png) {
        let _ = fs::remove_file(&temp);
        return Err(format!("Failed to write cached avatar file: {err}"));
    }
    drop(file);
    fs::rename(&temp, &destination).map_err(|err| {
        let _ = fs::remove_file(&temp);
        format!("Failed to finalize cached avatar file: {err}")
    })?;
    Ok(destination)
}

pub fn wallpaper_browser_state_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("kaze-shell").join("ui-state.toml"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("kaze-shell")
                .join("ui-state.toml")
        })
}

pub fn load_wallpaper_browser_state(path: &Path) -> (usize, bool) {
    let Ok(text) = fs::read_to_string(path) else {
        return (0, false);
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return (0, false);
    };
    let Some(wp) = table.get("wallpaper_panel").and_then(toml::Value::as_table) else {
        return (0, false);
    };
    let sort = match wp.get("sort").and_then(toml::Value::as_str) {
        Some("name_desc") => 1,
        Some("date_desc") => 2,
        Some("date_asc") => 3,
        Some("random") => 4,
        _ => 0,
    };
    let flatten = wp
        .get("flatten")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    (sort, flatten)
}

pub fn save_wallpaper_browser_state(path: &Path, sort_mode: usize, flatten: bool) {
    let mut root = fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .unwrap_or_default();
    let mut wp = root
        .get("wallpaper_panel")
        .and_then(toml::Value::as_table)
        .cloned()
        .unwrap_or_default();
    let sort_str = match sort_mode % 5 {
        1 => "name_desc",
        2 => "date_desc",
        3 => "date_asc",
        4 => "random",
        _ => "name_asc",
    };
    wp.insert("sort".to_owned(), toml::Value::String(sort_str.to_owned()));
    wp.insert("flatten".to_owned(), toml::Value::Boolean(flatten));
    root.insert("wallpaper_panel".to_owned(), toml::Value::Table(wp));
    if let Some(parent) = path.parent() {
        let _ = kaze_core::util::file_utils::create_private_directories(parent);
    }
    if let Ok(text) = toml::to_string_pretty(&root) {
        let _ = write_file_atomic(path, text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::LiveFeatures;
    use kaze_capture::screenshot_service::{OutputOptions, ScreenshotIpcRequest};
    use kaze_config::{config_types::ThemeMode, Config};
    use kaze_theme::color::RgbaColor;
    use kaze_ui::Palette;
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        time::Duration,
    };

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct EnvVarGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    impl EnvVarGuard {
        fn set(vars: &[(&'static str, Option<&std::ffi::OsStr>)]) -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut saved = Vec::with_capacity(vars.len());
            for (key, value) in vars {
                saved.push((*key, std::env::var_os(key)));
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            Self { _lock: lock, saved }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            for (key, prev) in self.saved.iter().rev() {
                match prev {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    #[test]
    fn dmenu_listener_displays_items_and_returns_selection() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let socket = directory.path().join("dmenu.sock");
        let mut features = LiveFeatures::new_headless();
        features.dmenu = Some(kaze_launcher::dmenu_ipc::DmenuIpc::bind(&socket)?);
        features.dmenu_fd = {
            use kaze_core::core::poll_source::{PollFd, PollSource};
            let mut fds = Vec::<PollFd>::new();
            if let Some(ipc) = features.dmenu.as_mut() {
                ipc.append_poll_fds(&mut fds);
            }
            fds.first().map(|fd| fd.fd)
        };
        let mut client = UnixStream::connect(&socket)?;
        client.write_all(b"Pick one\nalpha\nbeta\n")?;
        client.shutdown(std::net::Shutdown::Write)?;
        let mut prompt = None;
        for _ in 0..10 {
            prompt = features.poll_dmenu();
            if prompt.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let prompt = prompt.ok_or_else(|| std::io::Error::other("dmenu prompt not delivered"))?;
        assert_eq!(prompt.prompt, "Pick one");
        assert!(prompt.items.iter().any(|item| item.id == "alpha"));
        features.finish_dmenu(Some("beta"));
        let _ = features.poll_dmenu();
        let mut response = String::new();
        client.read_to_string(&mut response)?;
        assert_eq!(response, "beta\n");
        Ok(())
    }

    #[test]
    fn extra_providers_return_matching_window_and_wallpaper() -> std::io::Result<()> {
        kaze_core::core::application_identity::set_application_identity(
            kaze_core::core::application_identity::ApplicationIdentity {
                name: "kaze-shell".into(),
                env_prefix: "KAZE_SHELL".into(),
            },
        );
        let directory = tempfile::tempdir()?;
        let wallpaper = directory.path().join("blue-mountain.png");
        std::fs::write(&wallpaper, b"")?;
        let mut features = LiveFeatures::new_headless();
        let results = features.search_providers(
            "mountain",
            &[("window-1".into(), "Mountain photo editor".into())],
            &[wallpaper],
            &[],
        );
        assert!(results.iter().any(|result| result.provider_id == "Windows"));
        assert!(results
            .iter()
            .any(|result| result.provider_id == "Wallpaper"));
        Ok(())
    }

    #[test]
    fn theme_resolves_modes_and_builtin_palette() {
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        let dark = LiveFeatures::resolve_theme_style(&config);
        config.theme.mode = ThemeMode::Light;
        let light = LiveFeatures::resolve_theme_style(&config);
        assert_ne!(dark.surface, light.surface);
        config.theme.mode = ThemeMode::Auto;
        let auto = LiveFeatures::resolve_theme_style(&config);
        assert!(auto == dark || auto == light);
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        let kanagawa = LiveFeatures::resolve_theme_style(&config);
        assert_ne!(kanagawa, dark);
    }

    #[test]
    fn kanagawa_dark_matches_cpp_palette() {
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        let style = LiveFeatures::resolve_theme_style(&config);
        let palette = Palette::from_theme_style(&style);
        assert_eq!(style.resolved_palette, Some(palette));
        let rgb = RgbaColor::rgb_hex;
        assert_eq!(
            palette,
            Palette {
                primary: rgb(0x76946a),
                on_primary: rgb(0x1f1f28),
                primary_container: rgb(0x39423b),
                on_primary_container: rgb(0x94b488),
                secondary: rgb(0xc0a36e),
                on_secondary: rgb(0x1f1f28),
                secondary_container: rgb(0x4f463d),
                on_secondary_container: rgb(0xcfb27c),
                tertiary: rgb(0x7e9cd8),
                on_tertiary: rgb(0x1f1f28),
                tertiary_container: rgb(0x3b445c),
                on_tertiary_container: rgb(0x92b1ef),
                error: rgb(0xc34043),
                on_error: rgb(0x1f1f28),
                error_container: rgb(0x502830),
                on_error_container: rgb(0xf9716f),
                surface: rgb(0x1f1f28),
                on_surface: rgb(0xc8c093),
                on_surface_variant: rgb(0x717c7c),
                surface_container_low: rgb(0x24242f),
                surface_container: rgb(0x2a2a37),
                surface_container_high: rgb(0x333343),
                surface_container_highest: rgb(0x3c3c4e),
                outline_variant: rgb(0x363646),
                shadow: rgb(0x1f1f28),
                scrim: rgb(0x000000),
                hover: rgb(0x7e9cd8),
                on_hover: rgb(0x1f1f28),
            }
        );
    }

    #[test]
    fn pidfd_termination_requires_matching_unprotected_process() -> std::io::Result<()> {
        use std::os::unix::process::ExitStatusExt;

        for pid in [0, 1, std::process::id(), u32::MAX] {
            assert!(super::verify_and_kill_pid(pid, 0).is_err());
        }
        let mut child = std::process::Command::new("/bin/sleep").arg("5").spawn()?;
        let pid = child.id();
        let (start, uid) = super::read_proc_starttime_and_uid(pid).expect("live child");
        assert_eq!(uid, unsafe { libc::getuid() });
        assert!(super::verify_and_kill_pid(pid, start + 1).is_err());
        assert!(child.try_wait()?.is_none());
        super::verify_and_kill_pid(pid, start).expect("signal child through pidfd");
        assert_eq!(child.wait()?.signal(), Some(libc::SIGTERM));
        Ok(())
    }

    #[test]
    fn password_sampling_rejects_the_incomplete_range() {
        let charset = super::PASSWORD_CHARSET;
        let accepted: Vec<_> = (0..=u8::MAX).filter_map(super::password_char).collect();
        assert_eq!(accepted.len(), (256 / charset.len()) * charset.len());
        assert!(super::password_char(accepted.len() as u8).is_none());
        for &byte in charset {
            let count = accepted.iter().filter(|&&c| c == char::from(byte)).count();
            assert_eq!(count, 256 / charset.len());
        }
        for len in [8, 20, 64, 129] {
            let password = super::generate_password(len).expect("secure password");
            assert_eq!(password.len(), len);
            assert!(password.bytes().all(|b| charset.contains(&b)));
        }
    }

    #[test]
    fn temporary_screenshots_reject_unsafe_directories() -> std::io::Result<()> {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let root = tempfile::tempdir()?;
        let dir = root.path().join("runtime");
        let link = root.path().join("link");
        let uid = unsafe { libc::geteuid() };
        std::fs::create_dir(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        symlink(&dir, &link)?;
        assert!(super::temporary_screenshot_file(&link, uid).is_err());
        assert!(super::temporary_screenshot_file(&link.join(""), uid).is_err());
        assert!(super::temporary_screenshot_file(&dir, uid.wrapping_add(1)).is_err());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))?;
        assert!(super::temporary_screenshot_file(&dir, uid).is_err());
        assert!(super::temporary_screenshot_file(&dir.join("missing/subdir"), uid).is_err());
        assert!(std::fs::read_dir(&dir)?.next().is_none());
        Ok(())
    }

    #[test]
    fn temporary_screenshots_use_one_unlinked_file_for_native_and_grim() -> std::io::Result<()> {
        use std::os::unix::fs::MetadataExt;

        let root = tempfile::tempdir()?;
        let dir = root.path().join("runtime");
        let file = super::temporary_screenshot_file(&dir, unsafe { libc::geteuid() })?;
        assert_eq!(std::fs::metadata(&dir)?.mode() & 0o7777, 0o700);
        assert_eq!(file.metadata()?.mode() & 0o7777, 0o600);
        assert_eq!(file.metadata()?.nlink(), 0);
        let mut dest = super::ScreenshotDestination::Temporary(file);
        dest.write_encoded(b"native bytes")?;
        assert_eq!(dest.read_bytes()?, b"native bytes");
        let mut grim = std::process::Command::new("/bin/sh");
        grim.args(["-c", r#"test "$1" = - && printf grim"#, "grim"]);
        assert!(dest.run_grim(&mut grim)?.status.success());
        assert_eq!(dest.read_bytes()?, b"grim");
        assert!(std::fs::read_dir(&dir)?.next().is_none());
        let read_only = std::fs::File::open(&dir)?;
        let mut invalid = super::ScreenshotDestination::Temporary(read_only);
        assert!(invalid.write_encoded(b"must fail").is_err());
        Ok(())
    }

    #[test]
    fn caldav_credentials_require_https_or_explicit_loopback() {
        use kaze_config::config_types::{CalendarAccount, CalendarCredentialSource};

        let mut account = CalendarAccount {
            username: "user".into(),
            credential_source: CalendarCredentialSource::File,
            ..Default::default()
        };
        for url in [
            "https://calendar.example/dav",
            "http://localhost:8080/",
            "http://127.0.0.1/dav",
            "http://[::1]:8080/dav",
        ] {
            account.server_url = url.into();
            assert!(super::caldav_endpoint_allowed(&account), "{url}");
        }
        for url in [
            "http://localhost.example/",
            "http://localhost:8080@remote.example/",
            "http://127.0.0.1.example/",
            "http://[::1]@remote.example/",
            "http://remote.example/dav",
        ] {
            account.server_url = url.into();
            assert!(!super::caldav_endpoint_allowed(&account), "{url}");
        }
        account.username.clear();
        assert!(super::caldav_endpoint_allowed(&account));
        account.password_file = "password".into();
        assert!(!super::caldav_endpoint_allowed(&account));
        account.password_file.clear();
        account.credential_source = CalendarCredentialSource::SecretService;
        assert!(!super::caldav_endpoint_allowed(&account));
    }

    #[test]
    fn screenshot_failure_reports_missing_grim_and_creates_output_dir() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let output = directory.path().join("screenshots");
        let _env = EnvVarGuard::set(&[
            ("PATH", Some(directory.path().as_os_str())),
            ("WAYLAND_DISPLAY", None),
        ]);
        let request = ScreenshotIpcRequest {
            options: OutputOptions {
                directory: output.clone(),
                ..OutputOptions::default()
            },
            target: String::new(),
        };
        let result = LiveFeatures::new_headless().take_screenshot("fullscreen", &request);
        assert!(result.is_err());
        assert!(output.is_dir());
        assert!(std::fs::read_dir(&output)?.next().is_none());
        Ok(())
    }

    #[test]
    fn secret_calendar_credentials_reload_on_unlock_without_file_accounts() -> std::io::Result<()> {
        use kaze_calendar::calendar_credential_store::{CalendarCredentialStore, CredentialKind};
        use kaze_config::config_types::{CalendarAccount, CalendarCredentialSource};
        let dir = tempfile::tempdir()?;
        let key = kaze_security::SecureKey::from_bytes(&[42; 32]).expect("key");
        let store = CalendarCredentialStore::encrypted(dir.path().join("credentials"), key);
        let mut config = Config::default();
        config.calendar.enabled = true;
        let mut features = LiveFeatures::new_headless();
        features.request_calendar_credentials(&config, Some(store.clone()));
        assert!(features.calendar_credentials.is_none());
        for (name, kind) in [
            ("caldav", CredentialKind::Password),
            ("google", CredentialKind::RefreshToken),
        ] {
            config.calendar.accounts.push(CalendarAccount {
                id: name.into(),
                r#type: name.into(),
                credential_source: CalendarCredentialSource::SecretService,
                ..Default::default()
            });
            store.store(
                kind,
                name,
                kaze_security::SecureBuffer::from_bytes(name.as_bytes()),
                |_| {},
            );
        }
        for _ in 0..2 {
            features.request_calendar_credentials(&config, Some(store.clone()));
            let rx = features.calendar_credentials.as_ref().expect("lookup");
            for name in ["caldav", "google"] {
                let mut fd = libc::pollfd {
                    fd: store.secret_store().poll_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let (id, secret) = loop {
                    if let Ok(result) = rx.try_recv() {
                        break result;
                    }
                    assert_eq!(unsafe { libc::poll(&mut fd, 1, 2000) }, 1);
                    store.secret_store().dispatch_ready(
                        &[kaze_core::core::poll_source::PollFd {
                            fd: fd.fd,
                            events: fd.events,
                            revents: fd.revents,
                        }],
                        0,
                    );
                };
                assert_eq!(id, name);
                assert_eq!(secret.bytes(), name.as_bytes());
            }
        }
        Ok(())
    }

    #[test]
    fn empty_plugin_config_is_headless_safe() {
        kaze_core::core::application_identity::set_application_identity(
            kaze_core::core::application_identity::ApplicationIdentity {
                name: "kaze-shell".into(),
                env_prefix: "KAZE_SHELL".into(),
            },
        );
        let mut features = LiveFeatures::new_headless();
        assert_eq!(features.reload_plugins(&Config::default()), 0);
        assert_eq!(features.plugin_count(), 0);
    }

    #[test]
    fn screenshot_mode_rejects_unknown_value() {
        let request = ScreenshotIpcRequest {
            options: OutputOptions::default(),
            target: String::new(),
        };
        let result = LiveFeatures::new_headless().take_screenshot("not-a-mode", &request);
        assert!(result.is_err());
    }

    #[test]
    fn theme_templates_render_builtins_and_user_template() -> std::io::Result<()> {
        crate::shell_identity::shell_application_identity();
        let dir = tempfile::tempdir()?;
        let cfg_home = dir.path().join("config");
        let user_in = dir.path().join("custom.tpl");
        let user_out = cfg_home.join("custom/colors.txt");
        std::fs::write(&user_in, "accent={{ colors.primary.default.hex }}\n")?;
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        config.theme.templates.enable_builtin_templates = true;
        config.theme.templates.builtin_ids = vec![
            "hyprland".into(),
            "foot".into(),
            "gtk3".into(),
            "gtk4".into(),
            "btop".into(),
        ];
        config.theme.templates.user_templates =
            vec![kaze_config::config_types::UserTemplateConfig {
                id: "custom".into(),
                enabled: true,
                input_path: user_in.to_string_lossy().into_owned(),
                output_paths: vec![user_out.to_string_lossy().into_owned()],
                ..Default::default()
            }];
        let (_, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(&config, None);
        let palette = generated.expect("kanagawa palette");
        let written = LiveFeatures::apply_theme_templates_in(
            &config,
            &palette,
            dark,
            None,
            &cfg_home,
            dir.path(),
        );
        assert_eq!(written, 6);
        for rel in [
            "hypr/kaze-theme.lua",
            "foot/themes/kaze-shell",
            "gtk-3.0/kaze-shell.css",
            "gtk-4.0/kaze-shell.css",
            "btop/themes/kaze-shell.theme",
            "custom/colors.txt",
        ] {
            let text = std::fs::read_to_string(cfg_home.join(rel))?;
            assert!(!text.is_empty(), "{rel} should not be empty");
            assert!(
                !text.contains("{{"),
                "{rel} has unresolved template: {text}"
            );
        }
        assert!(std::fs::read_to_string(&user_out)?.contains("#76946a"));
        let foot_text = std::fs::read_to_string(cfg_home.join("foot/themes/kaze-shell"))?;
        assert!(foot_text.contains("cursor="));
        assert!(foot_text.contains("urls="));
        assert!(foot_text.contains("search-box-match="));
        let btop_text = std::fs::read_to_string(cfg_home.join("btop/themes/kaze-shell.theme"))?;
        assert!(btop_text.contains("theme[meter_bg]="));
        assert!(btop_text.contains("theme[graph_text]="));
        Ok(())
    }

    #[test]
    fn resolve_user_config_home_returns_empty_without_xdg_or_home() {
        {
            let _env = EnvVarGuard::set(&[("XDG_CONFIG_HOME", None), ("HOME", None)]);
            assert!(LiveFeatures::resolve_user_config_home()
                .as_os_str()
                .is_empty());
        }
        {
            let empty = std::ffi::OsStr::new("");
            let _env = EnvVarGuard::set(&[("XDG_CONFIG_HOME", Some(empty)), ("HOME", Some(empty))]);
            assert!(LiveFeatures::resolve_user_config_home()
                .as_os_str()
                .is_empty());
        }
        {
            let _env = EnvVarGuard::set(&[
                ("XDG_CONFIG_HOME", None),
                ("HOME", Some(std::ffi::OsStr::new("/tmp/test-home"))),
            ]);
            assert_eq!(
                LiveFeatures::resolve_user_config_home(),
                std::path::PathBuf::from("/tmp/test-home/.config")
            );
        }
    }

    #[test]
    fn apply_theme_templates_service_writes_builtin_theme_files() -> std::io::Result<()> {
        crate::shell_identity::shell_application_identity();
        let dir = tempfile::tempdir()?;
        let cfg_home = dir.path().join("config");
        std::fs::create_dir_all(&cfg_home)?;
        let _env = EnvVarGuard::set(&[("XDG_CONFIG_HOME", Some(cfg_home.as_os_str()))]);
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        config.theme.sync_color_scheme = false;
        config.theme.templates.enable_builtin_templates = true;
        config.theme.templates.enable_community_templates = false;
        config.theme.templates.builtin_ids = vec![
            "hyprland".into(),
            "foot".into(),
            "gtk3".into(),
            "gtk4".into(),
            "btop".into(),
        ];
        let (_, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(&config, None);
        let palette = generated.expect("kanagawa palette");
        let mut features = LiveFeatures::new_headless();
        features.apply_theme_templates_service(&config, &palette, dark, None);
        drop(features);
        for rel in [
            "hypr/kaze-theme.lua",
            "foot/themes/kaze-shell",
            "gtk-3.0/kaze-shell.css",
            "gtk-4.0/kaze-shell.css",
            "btop/themes/kaze-shell.theme",
        ] {
            let text = std::fs::read_to_string(cfg_home.join(rel))?;
            assert!(!text.is_empty(), "{rel} should not be empty");
            assert!(
                !text.contains("{{"),
                "{rel} has unresolved template: {text}"
            );
        }
        Ok(())
    }

    #[test]
    fn dev_utils_uuid_epoch_base64_and_color() {
        let mut features = LiveFeatures::new_headless();
        let uuid_res = features.search_providers("=uuid", &[], &[], &[]);
        assert_eq!(uuid_res.len(), 1);
        assert_eq!(uuid_res[0].title.len(), 36);
        assert!(uuid_res[0].id.starts_with("copy:"));
        assert_eq!(uuid_res[0].title.as_bytes()[14], b'4');

        let epoch_res = features.search_providers("=epoch 0", &[], &[], &[]);
        assert!(epoch_res.iter().any(|r| r.title == "1970-01-01T00:00:00Z"));
        let iso_res = features.search_providers("=epoch 2026-01-01T00:00:00Z", &[], &[], &[]);
        assert!(iso_res.iter().any(|r| r.title == "1767225600"));

        let b64_res = features.search_providers("=b64 hello", &[], &[], &[]);
        assert_eq!(b64_res.len(), 1);
        assert_eq!(b64_res[0].title, "aGVsbG8=");
        let b64d_res = features.search_providers("=b64d aGVsbG8=", &[], &[], &[]);
        assert_eq!(b64d_res.len(), 1);
        assert_eq!(b64d_res[0].title, "hello");

        let color_res = features.search_providers("=#ff8800", &[], &[], &[]);
        assert_eq!(color_res.len(), 4);
        assert_eq!(color_res[0].title, "#FF8800");
        assert_eq!(color_res[1].title, "rgb(255, 136, 0)");
        assert!(color_res[3].title.starts_with("oklch("));

        let help_res = features.search_providers("=", &[], &[], &[]);
        assert!(help_res.len() >= 8);
        assert!(help_res.iter().any(|r| r.title == "=now"));
        let help_cmd = features.search_providers("=help", &[], &[], &[]);
        assert_eq!(help_cmd.len(), help_res.len());

        let now_res = features.search_providers("=now", &[], &[], &[]);
        assert_eq!(now_res.len(), 3);
        assert!(now_res[0].title.parse::<i64>().is_ok());

        let hex_res = features.search_providers("=hex 255", &[], &[], &[]);
        assert_eq!(hex_res[0].title, "0xFF");
        assert_eq!(hex_res[1].title, "255");
        assert_eq!(hex_res[2].title, "0b11111111");

        let dec_res = features.search_providers("=dec 0x10", &[], &[], &[]);
        assert_eq!(dec_res[0].title, "16");
        let bin_res = features.search_providers("=bin 0o10", &[], &[], &[]);
        assert_eq!(bin_res[0].title, "0b1000");
        assert!(features
            .search_providers("=hex not-a-number", &[], &[], &[])
            .is_empty());

        let url_res = features.search_providers("=url hello world&a=1", &[], &[], &[]);
        assert_eq!(url_res[0].title, "hello%20world%26a%3D1");
        let urld_res = features.search_providers("=urld hello%20world%26a%3D1", &[], &[], &[]);
        assert_eq!(urld_res[0].title, "hello world&a=1");
        assert!(features
            .search_providers("=urld %ZZ", &[], &[], &[])
            .is_empty());

        let len_res = features.search_providers("=len hello kaze", &[], &[], &[]);
        assert_eq!(len_res[0].title, "10 chars, 10 bytes, 2 words");
        assert_eq!(len_res[1].title, "10");
        assert_eq!(len_res[2].title, "10");

        let pw_def = features.search_providers("=pw", &[], &[], &[]);
        assert_eq!(pw_def.len(), 1);
        assert_eq!(pw_def[0].title.len(), 20);
        assert!(pw_def[0].title.is_ascii());
        let pw_32 = features.search_providers("=pw 32", &[], &[], &[]);
        assert_eq!(pw_32[0].title.len(), 32);
        let pw_clamp = features.search_providers("=pw 2", &[], &[], &[]);
        assert_eq!(pw_clamp[0].title.len(), 8);
        assert!(features
            .search_providers("=pw nope", &[], &[], &[])
            .is_empty());

        let pan_res = features.search_providers("/pan theme", &[], &[], &[]);
        assert!(pan_res.iter().any(|r| r.id == "panel:theme-hub"));
        let pan_kb = features.search_providers("/pan keybinds", &[], &[], &[]);
        assert!(pan_kb.iter().any(|r| r.id == "panel:keybinds"));
    }

    #[test]
    fn launcher_clip_and_theme_providers_work_offline() {
        let mut features = LiveFeatures::new_headless();
        let clips = vec![
            (0usize, "https://example.com".to_owned(), true),
            (1usize, "plain note".to_owned(), false),
        ];
        let res = features.search_providers("/clip example", &[], &[], &clips);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].id, "clip:0");

        let themes = features.search_providers("/theme kanagawa", &[], &[], &[]);
        assert!(themes.iter().any(|r| r.id == "theme:builtin:Kanagawa"));
    }

    #[test]
    fn parse_kaze_vm_list_json_extracts_port_forwards_and_share_dir() {
        let raw = br#"{"vms":[{"name":"dev","distro":"alpine","state":"stopped","ssh_port":22300,"cpus":2,"mem_mb":1024,"disk_size":"12G","firmware":"bios-fast","port_forwards":["8080:80",{"host":3000,"guest":3000}],"share_dir":"/tmp/work"}]}"#;
        let items = super::parse_kaze_vm_list_json(raw);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].port_forwards, vec!["8080:80", "3000:3000"]);
        assert_eq!(items[0].share_dir.as_deref(), Some("/tmp/work"));
    }

    #[test]
    fn parse_kaze_vm_snapshots_json_extracts_entries() {
        let raw = br#"{"vm":"dev","snapshots":[{"id":"1","tag":"clean1","vm_size":"0 B","date":"2026-01-01 00:00:00"}]}"#;
        let snaps = super::parse_kaze_vm_snapshots_json(raw);
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].tag, "clean1");
        assert_eq!(snaps[0].date, "2026-01-01 00:00:00");
        assert_eq!(snaps[0].vm_size, "0 B");
    }

    #[test]
    fn set_nonblocking_fd_rejects_invalid_fd() {
        let err = super::set_nonblocking_fd(-1).expect_err("invalid descriptor");
        assert_eq!(err.raw_os_error(), Some(libc::EBADF));
    }

    #[test]
    fn command_output_bounded_times_out_on_flooding_stdout() {
        let timeout = Duration::from_millis(100);
        let started = std::time::Instant::now();
        let err = super::command_output_bounded(
            std::process::Command::new("/bin/cat").arg("/dev/zero"),
            timeout,
        )
        .expect_err("flooding command should time out");
        let elapsed = started.elapsed();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(
            elapsed >= timeout && elapsed < Duration::from_secs(1),
            "{elapsed:?}"
        );
    }

    #[test]
    fn command_output_bounded_cancels_on_flooding_stderr() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let cancel = AtomicBool::new(false);
        let started = std::time::Instant::now();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                cancel.store(true, Ordering::Release);
            });
            super::command_output_bounded_cancellable(
                std::process::Command::new("/bin/sh").args(["-c", "exec /bin/cat /dev/zero >&2"]),
                Duration::from_secs(2),
                Some(&cancel),
            )
        });
        let err = result.expect_err("flooding command should be cancelled");
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn command_output_bounded_times_out_after_pipes_close() {
        let started = std::time::Instant::now();
        let err = super::command_output_bounded(
            std::process::Command::new("/bin/sh").args(["-c", "exec /bin/sleep 5 1>&- 2>&-"]),
            Duration::from_millis(100),
        )
        .expect_err("command should time out after closing both pipes");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn read_pipe_text_bounded_handles_small_oversized_failing_and_slow_pipes() {
        let _env = EnvVarGuard::set(&[]);
        let spawn = |script: &str| {
            std::process::Command::new("/bin/sh")
                .args(["-c", script])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn /bin/sh")
        };

        let mut small = spawn("printf 'hello-kaze'");
        assert_eq!(
            super::read_pipe_text_bounded(&mut small, 64, 500).as_deref(),
            Some("hello-kaze")
        );

        let mut oversized = spawn("dd if=/dev/zero bs=4096 count=64 2>/dev/null | tr '\\0' 'A'");
        let out = super::read_pipe_text_bounded(&mut oversized, 16, 1000);
        assert_eq!(out.as_deref(), Some("AAAAAAAAAAAAAAAA"));

        let mut failing = spawn("printf 'partial'; exit 1");
        assert_eq!(super::read_pipe_text_bounded(&mut failing, 64, 500), None);

        let started = std::time::Instant::now();
        let mut slow = spawn("sleep 5");
        assert_eq!(super::read_pipe_text_bounded(&mut slow, 64, 80), None);
        assert!(started.elapsed() < std::time::Duration::from_millis(1500));
    }

    #[test]
    fn parse_active_window_and_local_region_geometry() {
        let raw = br#"{"at":[1950,40],"size":[800,600]}"#;
        let rect = super::parse_hyprctl_active_window_rect(raw).expect("valid activewindow json");
        assert_eq!(rect.x, 1950);
        assert_eq!(rect.y, 40);
        assert_eq!(rect.width, 800);
        assert_eq!(rect.height, 600);

        let local = super::local_region_for_output(rect, 1920, 0, 1920, 1080)
            .expect("region inside second monitor");
        assert_eq!(local.x, 30);
        assert_eq!(local.y, 40);
        assert_eq!(local.width, 800);
        assert_eq!(local.height, 600);

        let parsed = super::parse_geometry_rect("10,20 300x200").expect("valid geometry");
        assert_eq!(parsed.x, 10);
        assert_eq!(parsed.y, 20);
        assert_eq!(parsed.width, 300);
        assert_eq!(parsed.height, 200);
        assert!(super::parse_geometry_rect("10,20 0x200").is_none());
        assert!(super::parse_geometry_rect("invalid").is_none());
    }

    #[test]
    fn clipboard_text_probe_returns_empty_for_png_selection_and_reads_utf8_text() {
        use std::os::unix::fs::PermissionsExt;

        assert_eq!(super::select_clipboard_text_mime("image/png\n"), None);
        assert_eq!(
            super::select_clipboard_text_mime("image/png\ntext/plain;charset=utf-8\ntext/plain\n"),
            Some("text/plain;charset=utf-8".to_owned())
        );
        assert_eq!(
            super::select_clipboard_text_mime(
                "text/plain; charset=iso-8859-1\ntext/plain; charset=utf-8\n"
            ),
            Some("text/plain; charset=utf-8".to_owned())
        );
        assert_eq!(
            super::select_clipboard_text_mime("UTF8_STRING\nSTRING\n"),
            Some("UTF8_STRING".to_owned())
        );
        assert_eq!(
            super::decode_clipboard_text_bytes(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR", false),
            None
        );
        assert_eq!(
            super::decode_clipboard_text_bytes("T\u{1ead}p trung".as_bytes(), false),
            Some("T\u{1ead}p trung".to_owned())
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let make_script = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, body).expect("write script");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod script");
            path
        };

        let png_paste = make_script(
            "wl-paste-png",
            "#!/bin/sh\nif [ \"$1\" = \"--list-types\" ]; then\n  printf 'image/png\\n'\n  exit 0\nfi\nprintf '\\211PNG\\r\\n\\032\\n'\n",
        );
        assert_eq!(
            super::probe_clipboard_text_with_binary(
                &png_paste,
                std::ffi::OsStr::new("wayland-test"),
                64 * 1024,
                500
            ),
            super::ClipboardTextProbe::NoTextSelection
        );

        let empty_paste = make_script(
            "wl-paste-empty",
            "#!/bin/sh\nprintf 'Nothing is copied\\n' >&2\nexit 1\n",
        );
        assert_eq!(
            super::probe_clipboard_text_with_binary(
                &empty_paste,
                std::ffi::OsStr::new("wayland-test"),
                64 * 1024,
                500
            ),
            super::ClipboardTextProbe::NoTextSelection
        );

        let text_paste = make_script(
            "wl-paste-text",
            "#!/bin/sh\nif [ \"$1\" = \"--list-types\" ]; then\n  printf 'text/html\\ntext/plain;charset=utf-8\\n'\n  exit 0\nfi\nif [ \"$2\" = \"--type\" ] && [ \"$3\" = \"text/plain;charset=utf-8\" ]; then\n  printf 'hello clipboard'\n  exit 0\nfi\nexit 1\n",
        );
        assert_eq!(
            super::probe_clipboard_text_with_binary(
                &text_paste,
                std::ffi::OsStr::new("wayland-test"),
                64 * 1024,
                500
            ),
            super::ClipboardTextProbe::Text("hello clipboard".to_owned())
        );

        let lying_binary_paste = make_script(
            "wl-paste-lying",
            "#!/bin/sh\nif [ \"$1\" = \"--list-types\" ]; then\n  printf 'text/plain\\n'\n  exit 0\nfi\nprintf '\\211PNG\\r\\n\\032\\n\\000\\000IHDR'\n",
        );
        assert_eq!(
            super::probe_clipboard_text_with_binary(
                &lying_binary_paste,
                std::ffi::OsStr::new("wayland-test"),
                64 * 1024,
                500
            ),
            super::ClipboardTextProbe::NoTextSelection
        );

        let broken_paste = make_script(
            "wl-paste-broken",
            "#!/bin/sh\nprintf 'Failed to connect to a display\\n' >&2\nexit 1\n",
        );
        assert_eq!(
            super::probe_clipboard_text_with_binary(
                &broken_paste,
                std::ffi::OsStr::new("wayland-test"),
                64 * 1024,
                500
            ),
            super::ClipboardTextProbe::Unavailable
        );

        let stalled_paste = make_script(
            "wl-paste-stalled",
            "#!/bin/sh\nif [ \"$1\" = \"--list-types\" ]; then\n  printf 'text/plain;charset=utf-8\\n'\n  exit 0\nfi\nsleep 2\n",
        );
        assert_eq!(
            super::probe_clipboard_text_with_binary(
                &stalled_paste,
                std::ffi::OsStr::new("wayland-test"),
                64 * 1024,
                120
            ),
            super::ClipboardTextProbe::Unavailable
        );

        let raced_empty_paste = make_script(
            "wl-paste-raced-empty",
            "#!/bin/sh\nif [ \"$1\" = \"--list-types\" ]; then\n  printf 'text/plain\\n'\n  exit 0\nfi\nprintf 'Nothing is copied\\n' >&2\nexit 1\n",
        );
        assert_eq!(
            super::probe_clipboard_text_with_binary(
                &raced_empty_paste,
                std::ffi::OsStr::new("wayland-test"),
                64 * 1024,
                500
            ),
            super::ClipboardTextProbe::NoTextSelection
        );
    }

    #[test]
    fn request_media_art_download_rejects_non_http_and_oversized_urls() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let mut features = super::LiveFeatures::new_headless();
        features.request_media_art_download("");
        features.request_media_art_download("file:///etc/passwd");
        features.request_media_art_download("javascript:alert(1)");
        features.request_media_art_download("https://example.com/a\r\nb");
        features.request_media_art_download("https://example.com/with space.png");
        let huge = format!("https://example.com/{}", "a".repeat(2050));
        features.request_media_art_download(&huge);
        assert!(features.http_in_flight.is_empty());
        assert!(features.media_art_downloaded.is_none());

        let tmp = tempfile::tempdir().expect("tempdir");
        let good = tmp.path().join("owned");
        assert!(super::ensure_private_art_dir(&good));

        let target = tmp.path().join("real");
        std::fs::create_dir(&target).expect("create target");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700))
            .expect("chmod 700");
        let link = tmp.path().join("link");
        symlink(&target, &link).expect("symlink");
        assert!(!super::ensure_private_art_dir(&link));

        let wide = tmp.path().join("wide");
        std::fs::create_dir(&wide).expect("create wide");
        std::fs::set_permissions(&wide, std::fs::Permissions::from_mode(0o755)).expect("chmod 755");
        assert!(!super::ensure_private_art_dir(&wide));
    }
}

#[cfg(test)]
mod wave2b {
    use super::*;
    #[test]
    fn community_cache_detects_stale_and_removes_corrupt_files() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let host = LiveThemeHost::new(tmp.path().into(), tmp.path().into());
        let path = community_palette_cache_path(tmp.path(), "Ocean");
        let catalog = kaze_theme::community_palettes::community_palette_catalog_path(tmp.path());
        fs::create_dir_all(catalog.parent().expect("catalog directory"))?;
        fs::create_dir_all(path.parent().expect("directory"))?;
        fs::write(
            &path,
            br##"{"version":2,"dark":{"primary":"#aabbcc","terminal":{}}}"##,
        )?;
        assert!(!host.load_community("Ocean").stale);
        for (md5, stale) in [
            ("other".into(), true),
            (
                file_md5_hex(&path).expect("md5").to_ascii_uppercase(),
                false,
            ),
        ] {
            fs::write(
                &catalog,
                serde_json::json!({"palettes":[{"name":"Ocean","md5":md5}]}).to_string(),
            )?;
            let cached = host.load_community("Ocean");
            assert!(cached.generated.is_some());
            assert_eq!(cached.stale, stale);
        }
        fs::write(&path, b"broken")?;
        let cached = host.load_community("Ocean");
        assert!(cached.stale && cached.generated.is_none() && !path.exists());
        Ok(())
    }
    #[test]
    fn template_state_preserves_unresolved_ids_across_restarts() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("state/theme-templates-state.toml");
        let host = || LiveTemplateApplyHost::new(Some(path.clone()));
        let owner = "theme_templates";
        host().set_state_string(owner, "builtin", "foot shell");
        host().set_state_string(owner, "community", "editor");
        assert_eq!(
            host().state_string(owner, "builtin").as_deref(),
            Some("foot shell")
        );
        host().set_state_string(owner, "builtin", "shell");
        assert_eq!(
            host().state_string(owner, "builtin").as_deref(),
            Some("shell")
        );
        assert_eq!(
            host().state_string(owner, "community").as_deref(),
            Some("editor")
        );
        assert_eq!(fs::read_dir(path.parent().expect("dir"))?.count(), 1);
        Ok(())
    }
}

#[test]
fn wave2b_registered_widget_seeds_script_and_manifest_actions() -> io::Result<()> {
    crate::shell_identity::shell_application_identity();
    let tmp = tempfile::tempdir()?;
    let plugin = tmp.path().join("demo");
    fs::create_dir_all(&plugin)?;
    fs::write(plugin.join("plugin.toml"),"id = 'test/demo'\nname = 'Demo'\nversion = '1.0.0'\nplugin_api = 60\n[[setting]]\nkey = 'speed'\nlabel_key = 'speed'\ntype = 'int'\ndefault = 2\n[[widget]]\nid = 'meter'\nentry = 'main.luau'\nhover_highlight = false\n[widget.actions]\nleft = 'panel-open settings'\n")?;
    fs::write(plugin.join("main.luau"),"function update() widget.setText(widget.outputName() .. tostring(kaze.getConfig('speed'))) end")?;
    let mut cfg = PublicConfig::default();
    cfg.plugins.enabled = vec!["test/demo".into()];
    cfg.plugins
        .plugin_settings
        .entry("test/demo".into())
        .or_default()
        .insert(
            "speed".into(),
            kaze_config::widget_setting_value::WidgetSettingValue::Integer(7),
        );
    let mut features = LiveFeatures::new_headless();
    features.plugin_manager = PluginManager::new(
        PluginPaths {
            local: tmp.path().into(),
            state: tmp.path().join("state"),
        },
        cfg.plugins.clone(),
    );
    let errors = features.plugin_manager.refresh();
    assert!(errors.is_empty(), "{errors:?}");
    let specs = features.plugin_widget_specs(&cfg);
    assert_eq!(specs["meter"], specs["test/demo:meter"]);
    assert!(!specs["meter"].hover_highlight);
    assert_eq!(specs["meter"].default_actions[0].1, "panel-open settings");
    let bar = kaze_config::config_types::BarConfig {
        start_widgets: vec!["meter".into()],
        ..Default::default()
    };
    let output = features.plugin_widget_outputs(&cfg, &bar, "HDMI", &specs);
    assert_eq!(output["meter"].label, "HDMI7");
    Ok(())
}
