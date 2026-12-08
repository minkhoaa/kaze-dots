use super::*;

pub(super) enum CaptureJobResult {
    OcrDone(Result<String, (String, String)>),
    QrDone(Result<String, (String, String)>),
    PinPngCopied(Vec<u8>),
    PinSaved(Result<String, String>),
    AnnotationSaved(Result<String, String>),
    RegionSaved(Result<String, String>),
    KeybindsLoaded {
        generation: u64,
        items: Vec<(String, String, String)>,
    },
    VmHubLoaded {
        generation: u64,
        cli_available: bool,
        kvm_ready: bool,
        items: Vec<crate::live_features::VmLauncherEntry>,
    },
    VmSnapshotsLoaded {
        generation: u64,
        vm_name: String,
        result: Result<Vec<crate::live_features::VmSnapshotEntry>, String>,
    },
    VmSnapshotOpDone {
        generation: u64,
        vm_name: String,
        action: String,
        tag: String,
        result: Result<Vec<crate::live_features::VmSnapshotEntry>, String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PinButton {
    Copy,
    Save,
    Ocr,
    Close,
}

#[derive(Clone)]
pub(super) struct PinOverlayState {
    pub(super) texture: kaze_render::core::Texture,
    pub(super) orig_w: u32,
    pub(super) orig_h: u32,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) scale: f32,
    pub(super) opacity: f32,
    pub(super) show_border: bool,
    pub(super) hovered: bool,
    pub(super) hover_btn: Option<PinButton>,
    pub(super) drag_grab: Option<(f32, f32)>,
    pub(super) pending_drag_pos: Option<Point>,
}

impl ShellGuiState {
    pub(super) fn output_rect_for_name(
        &self,
        output_name: Option<&str>,
        fallback_w: u32,
        fallback_h: u32,
    ) -> (i32, i32, u32, u32) {
        if let Some(name) = output_name.filter(|n| !n.is_empty()) {
            if let Some((_, rect)) = self.all_output_rects.iter().find(|(n, _)| n == name) {
                return (rect.x, rect.y, rect.width.max(1), rect.height.max(1));
            }
        }
        if let Some((_, rect)) = self.all_output_rects.first() {
            return (rect.x, rect.y, rect.width.max(1), rect.height.max(1));
        }
        (0, 0, fallback_w.max(1), fallback_h.max(1))
    }

    pub(super) fn render_eyedropper_scene(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Scene {
        let mut scene = Scene::new(monitor_w, monitor_h);
        if let Some((ref overlay, ref map, _)) = self.eyedropper_overlay {
            let entry = output_name
                .filter(|n| !n.is_empty())
                .and_then(|n| map.iter().find(|(out, _, _, _)| out == n))
                .or_else(|| map.first());
            if let Some((_, raw_id, w, h)) = entry {
                let oid = kaze_wayland::core_wl::wayland_connection::OutputId(*raw_id);
                if let Some(img) = overlay.paint_output(oid, (*w as i32, *h as i32), 1.0) {
                    if let Some(tex) =
                        kaze_render::core::Texture::new(img.width(), img.height(), img.into_raw())
                    {
                        scene.push(kaze_render::RenderCommand::Image {
                            rect: kaze_render::Rect::new(
                                0.0,
                                0.0,
                                monitor_w as f32,
                                monitor_h as f32,
                            ),
                            texture: tex,
                        });
                    }
                }
            }
        }
        scene
    }

    pub(super) fn render_region_capture_scene(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Scene {
        let mut scene = Scene::new(monitor_w, monitor_h);
        let (ox, oy, ow, oh) = self.output_rect_for_name(output_name, monitor_w, monitor_h);
        if let Some((ref overlay, ref frozen, _)) = self.region_overlay {
            let out_rect = kaze_capture::screenshot_geometry::LogicalRect {
                x: ox,
                y: oy,
                width: ow as i32,
                height: oh as i32,
            };
            if let Ok((img, _)) = overlay.paint_output(out_rect, 1.0, frozen.as_ref(), true, None) {
                if let Some(tex) =
                    kaze_render::core::Texture::new(img.width(), img.height(), img.into_raw())
                {
                    scene.push(kaze_render::RenderCommand::Image {
                        rect: kaze_render::Rect::new(0.0, 0.0, monitor_w as f32, monitor_h as f32),
                        texture: tex,
                    });
                }
            }
        }
        scene
    }

    pub(super) fn open_pin_overlay(
        &mut self,
        cropped: kaze_capture::ScreencopyImage,
        rect: kaze_capture::screenshot_geometry::LogicalRect,
    ) {
        let (orig_w, orig_h) = cropped.dimensions();
        let Some(texture) = kaze_render::core::Texture::new(orig_w, orig_h, cropped.into_raw())
        else {
            return;
        };
        let (ox, oy, ow, oh) = self.output_rect_for_name(
            self.focused_output.as_deref(),
            self.monitor_w,
            self.monitor_h,
        );
        let init_w = (rect.width.max(48) as u32).min(ow.saturating_sub(32).max(48));
        let scale = (init_w as f32 / orig_w.max(1) as f32).clamp(0.25, 2.0);
        let draw_w = ((orig_w as f32 * scale).round() as i32).max(48);
        let draw_h = ((orig_h as f32 * scale).round() as i32).max(48);
        let x = (rect.x - ox).clamp(8, (ow as i32 - draw_w - 8).max(8));
        let y = (rect.y - oy).clamp(8, (oh as i32 - draw_h - 8).max(8));
        self.pin_overlay = Some(PinOverlayState {
            texture,
            orig_w,
            orig_h,
            x,
            y,
            scale,
            opacity: 1.0,
            show_border: true,
            hovered: false,
            hover_btn: None,
            drag_grab: None,
            pending_drag_pos: None,
        });
        self.mark_dirty("kaze-pin");
    }

    pub(super) fn close_pin_overlay(&mut self) {
        if self.pin_overlay.take().is_some() {
            self.pin_trim_pending = true;
            self.mark_dirty("kaze-pin");
        }
    }

    pub(super) fn pin_surface_size(
        pin: &PinOverlayState,
        monitor_w: u32,
        monitor_h: u32,
    ) -> (u32, u32) {
        let max_w = monitor_w.saturating_sub(32).max(80);
        let max_h = monitor_h.saturating_sub(32).max(80);
        let w = ((pin.orig_w as f32 * pin.scale).round() as u32).clamp(64, max_w);
        let h = ((pin.orig_h as f32 * pin.scale).round() as u32).clamp(48, max_h);
        (w, h)
    }

    pub(super) fn pin_toolbar_buttons(w: u32) -> Vec<(PinButton, kaze_render::Rect, &'static str)> {
        let btn_h = 24.0;
        let pad = 8.0;
        let gap = 6.0;
        let wf = w as f32;
        let mut out = Vec::with_capacity(4);
        let close_w = 24.0;
        let close_x = (wf - pad - close_w).max(4.0);
        out.push((
            PinButton::Close,
            kaze_render::Rect::new(close_x, pad, close_w, btn_h),
            "X",
        ));
        let mut cursor_x = close_x;
        for (kind, label, bw) in [
            (PinButton::Copy, "COPY", 46.0),
            (PinButton::Save, "SAVE", 46.0),
            (PinButton::Ocr, "OCR", 38.0),
        ] {
            let next_x = cursor_x - gap - bw;
            if next_x >= pad {
                out.push((kind, kaze_render::Rect::new(next_x, pad, bw, btn_h), label));
                cursor_x = next_x;
            } else {
                break;
            }
        }
        out
    }

    pub(super) fn render_pin_surface(
        &self,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Option<(SurfaceSpec, Scene)> {
        let pin = self.pin_overlay.as_ref()?;
        let (w, h) = Self::pin_surface_size(pin, monitor_w, monitor_h);
        let border_c = ColorF::rgba(
            self.style.primary.r,
            self.style.primary.g,
            self.style.primary.b,
            0.9 * pin.opacity,
        );
        let radius = if pin.show_border { 10.0 } else { 0.0 };
        let mut ops = Vec::with_capacity(14);
        ops.push(kaze_render::PaintOp::Image {
            rect: kaze_render::Rect::new(0.0, 0.0, w as f32, h as f32),
            texture: pin.texture.clone(),
            style: kaze_render::core::styles::ImageStyle {
                fit_mode: kaze_render::core::styles::ImageFitMode::Stretch,
                opacity: pin.opacity.clamp(0.2, 1.0),
                radius,
                ..kaze_render::core::styles::ImageStyle::default()
            },
            transform: kaze_render::core::styles::Mat3::identity(),
        });
        if pin.show_border {
            ops.push(kaze_render::PaintOp::Rect {
                rect: kaze_render::Rect::new(0.0, 0.0, w as f32, h as f32),
                style: kaze_render::core::styles::RectStyle {
                    fill: kaze_render::core::styles::FillStyle::Solid(ColorF::transparent()),
                    border_color: border_c,
                    border_width: 1.5,
                    radii: kaze_render::core::styles::Radii::uniform(10.0),
                    ..kaze_render::core::styles::RectStyle::default()
                },
                transform: kaze_render::core::styles::Mat3::identity(),
            });
        }
        if pin.hovered {
            let buttons = Self::pin_toolbar_buttons(w);
            let bg_idle = ColorF::rgba(
                self.style.surface_variant.r,
                self.style.surface_variant.g,
                self.style.surface_variant.b,
                0.92,
            );
            let bg_hot = ColorF::rgba(
                self.style.primary.r,
                self.style.primary.g,
                self.style.primary.b,
                0.95,
            );
            let fg_idle =
                ColorF::rgba(self.style.text.r, self.style.text.g, self.style.text.b, 1.0);
            let fg_hot = ColorF::rgba(
                self.style.on_primary.r,
                self.style.on_primary.g,
                self.style.on_primary.b,
                1.0,
            );
            for (btn_kind, btn_rect, label) in buttons {
                let hot = pin.hover_btn == Some(btn_kind);
                ops.push(kaze_render::PaintOp::Rect {
                    rect: btn_rect,
                    style: kaze_render::core::styles::RectStyle {
                        fill: kaze_render::core::styles::FillStyle::Solid(if hot {
                            bg_hot
                        } else {
                            bg_idle
                        }),
                        border_color: border_c,
                        border_width: 1.0,
                        radii: kaze_render::core::styles::Radii::uniform(6.0),
                        ..kaze_render::core::styles::RectStyle::default()
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
                ops.push(kaze_render::PaintOp::Text {
                    rect: btn_rect,
                    payload: kaze_render::scene::graph::TextPayload {
                        text: label.to_owned(),
                        font_family: String::new(),
                        font_size: 11.0,
                        font_weight: 700,
                        italic: false,
                        color: if hot { fg_hot } else { fg_idle },
                        align: kaze_render::scene::graph::TextAlign::Center,
                        wrap: kaze_render::scene::graph::TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: kaze_render::scene::graph::TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
            }
            if w >= 110 && h >= 72 {
                let scale_pct = (pin.scale * 100.0).round() as u32;
                let badge_text = if pin.opacity >= 0.995 {
                    format!("{scale_pct}%")
                } else {
                    let op_pct = (pin.opacity * 100.0).round() as u32;
                    format!("{scale_pct}% | {op_pct}%")
                };
                let badge_w = ((badge_text.len() as f32 * 7.0) + 14.0)
                    .clamp(44.0, (w as f32 - 16.0).max(44.0));
                let badge_h = 20.0;
                let badge_rect = kaze_render::Rect::new(
                    8.0,
                    (h as f32 - 8.0 - badge_h).max(4.0),
                    badge_w,
                    badge_h,
                );
                ops.push(kaze_render::PaintOp::Rect {
                    rect: badge_rect,
                    style: kaze_render::core::styles::RectStyle {
                        fill: kaze_render::core::styles::FillStyle::Solid(bg_idle),
                        border_color: border_c,
                        border_width: 1.0,
                        radii: kaze_render::core::styles::Radii::uniform(6.0),
                        ..kaze_render::core::styles::RectStyle::default()
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
                ops.push(kaze_render::PaintOp::Text {
                    rect: badge_rect,
                    payload: kaze_render::scene::graph::TextPayload {
                        text: badge_text,
                        font_family: String::new(),
                        font_size: 10.5,
                        font_weight: 600,
                        italic: false,
                        color: fg_idle,
                        align: kaze_render::scene::graph::TextAlign::Center,
                        wrap: kaze_render::scene::graph::TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: kaze_render::scene::graph::TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
            }
        }
        let paint = kaze_render::scene::graph::PaintScene {
            width: w,
            height: h,
            scale: 1.0,
            ops,
        };
        Some((
            SurfaceSpec {
                id: "kaze-pin".to_owned(),
                namespace: "kaze-pin".to_owned(),
                role: LayerRole::Top,
                anchor: Anchor::TOP | Anchor::LEFT,
                width: w,
                height: h,
                exclusive_zone: -1,
                margins: (pin.y, 0, 0, pin.x),
                keyboard_mode: KeyboardMode::OnDemand,
                input_rect: None,
            },
            Scene::from_paint_scene(paint),
        ))
    }

    pub(super) fn pin_screenshot_dir(&self) -> PathBuf {
        let configured = self.settings.config.shell.screenshot.directory.trim();
        if !configured.is_empty() {
            if let Some(rest) = configured.strip_prefix("~/") {
                if let Some(home) = std::env::var_os("HOME") {
                    return PathBuf::from(home).join(rest);
                }
            }
            return PathBuf::from(configured);
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Pictures/Screenshots");
        }
        PathBuf::from("/tmp")
    }

    pub(super) fn spawn_pin_copy_job(&self, pin: &PinOverlayState) {
        if cfg!(test) {
            return;
        }
        let w = pin.texture.width;
        let h = pin.texture.height;
        let pixels = Arc::clone(&pin.texture.pixels);
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-pin-copy".to_owned())
            .spawn(move || {
                if let Some(img) = kaze_capture::ScreencopyImage::from_raw(w, h, (*pixels).clone())
                {
                    let mut png = Vec::new();
                    if kaze_capture::screenshot_image::encode(
                        &img,
                        kaze_capture::screenshot_image::ScreenshotFormat::Png,
                        90,
                        &mut png,
                    )
                    .is_ok()
                    {
                        let _ = tx.send(CaptureJobResult::PinPngCopied(png));
                        if let Some(wake) = wakeup {
                            wake();
                        }
                    }
                }
            });
    }

    pub(super) fn spawn_pin_save_job(&self, pin: &PinOverlayState) {
        if cfg!(test) {
            return;
        }
        let w = pin.texture.width;
        let h = pin.texture.height;
        let pixels = Arc::clone(&pin.texture.pixels);
        let dir = self.pin_screenshot_dir();
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-pin-save".to_owned())
            .spawn(move || {
                let res = encode_and_save_pin_png(w, h, &pixels, &dir);
                let _ = tx.send(CaptureJobResult::PinSaved(res));
                if let Some(wake) = wakeup {
                    wake();
                }
            });
    }

    pub(super) fn spawn_pin_ocr_job(&self, pin: &PinOverlayState) {
        if let Some(img) = kaze_capture::ScreencopyImage::from_raw(
            pin.texture.width,
            pin.texture.height,
            (*pin.texture.pixels).clone(),
        ) {
            self.spawn_capture_extract_job(img, true);
        }
    }

    pub(super) fn spawn_capture_extract_job(
        &self,
        cropped: kaze_capture::ScreencopyImage,
        is_ocr: bool,
    ) {
        if cfg!(test) {
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let thread_name = if is_ocr {
            "kaze-capture-ocr"
        } else {
            "kaze-capture-qr"
        };
        let _ = std::thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let mut png = Vec::new();
                if kaze_capture::screenshot_image::encode(
                    &cropped,
                    kaze_capture::screenshot_image::ScreenshotFormat::Png,
                    90,
                    &mut png,
                )
                .is_err()
                {
                    let err = (
                        "Capture failed".to_owned(),
                        "Could not encode selected region as PNG.".to_owned(),
                    );
                    let _ = tx.send(if is_ocr {
                        CaptureJobResult::OcrDone(Err(err))
                    } else {
                        CaptureJobResult::QrDone(Err(err))
                    });
                    if let Some(wake) = wakeup {
                        wake();
                    }
                    return;
                }
                let result = run_capture_tool_with_png(is_ocr, &png);
                let _ = tx.send(if is_ocr {
                    CaptureJobResult::OcrDone(result)
                } else {
                    CaptureJobResult::QrDone(result)
                });
                if let Some(wake) = wakeup {
                    wake();
                }
            });
    }

    pub(super) fn apply_pending_pin_drag(&mut self, monitor_w: u32, monitor_h: u32) {
        let Some(pin) = self.pin_overlay.as_mut() else {
            return;
        };
        let Some(pos) = pin.pending_drag_pos.take() else {
            return;
        };
        let Some((gx, gy)) = pin.drag_grab else {
            return;
        };
        let dx = (pos.x - gx).round() as i32;
        let dy = (pos.y - gy).round() as i32;
        if dx == 0 && dy == 0 {
            return;
        }
        let (w, h) = Self::pin_surface_size(pin, monitor_w, monitor_h);
        let min_x = -(w as i32) + 48;
        let max_x = (monitor_w as i32 - 48).max(0);
        let min_y = -(h as i32) + 48;
        let max_y = (monitor_h as i32 - 48).max(0);
        pin.x = (pin.x + dx).clamp(min_x, max_x);
        pin.y = (pin.y + dy).clamp(min_y, max_y);
        self.mark_dirty("kaze-pin");
    }

    pub(super) fn handle_pin_input(&mut self, event: &InputEvent) -> bool {
        let Some(pin_snapshot) = self.pin_overlay.as_ref() else {
            return false;
        };
        let (w, _) = Self::pin_surface_size(pin_snapshot, self.monitor_w, self.monitor_h);
        let buttons = Self::pin_toolbar_buttons(w);
        let hit_button = |p: Point| -> Option<PinButton> {
            buttons.iter().find_map(|(kind, r, _)| {
                (p.x >= r.x && p.x <= r.x + r.width && p.y >= r.y && p.y <= r.y + r.height)
                    .then_some(*kind)
            })
        };
        match event {
            InputEvent::Move(pos) => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    let prev_hover = pin.hovered;
                    let prev_btn = pin.hover_btn;
                    pin.hovered = true;
                    pin.hover_btn = hit_button(*pos);
                    if pin.drag_grab.is_some() {
                        pin.pending_drag_pos = Some(*pos);
                    }
                    return prev_hover != pin.hovered
                        || prev_btn != pin.hover_btn
                        || pin.drag_grab.is_some();
                }
                false
            }
            InputEvent::Leave => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    let changed = pin.hovered || pin.drag_grab.is_some() || pin.hover_btn.is_some();
                    pin.hovered = false;
                    pin.hover_btn = None;
                    pin.drag_grab = None;
                    pin.pending_drag_pos = None;
                    return changed;
                }
                false
            }
            InputEvent::Press { position, button } => {
                if *button == 3 || *button == 0x111 {
                    self.close_pin_overlay();
                    return true;
                }
                if *button == 1 || *button == 0x110 {
                    if let Some(clicked) = hit_button(*position) {
                        match clicked {
                            PinButton::Close => self.close_pin_overlay(),
                            PinButton::Copy => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_copy_job(pin);
                                }
                            }
                            PinButton::Save => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_save_job(pin);
                                }
                            }
                            PinButton::Ocr => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_ocr_job(pin);
                                }
                            }
                        }
                        return true;
                    }
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.drag_grab = Some((position.x, position.y));
                        pin.pending_drag_pos = None;
                        return true;
                    }
                }
                false
            }
            InputEvent::Release { button, .. } => {
                if *button == 1 || *button == 0x110 {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        let was = pin.drag_grab.is_some();
                        pin.drag_grab = None;
                        pin.pending_drag_pos = None;
                        return was;
                    }
                }
                false
            }
            InputEvent::Scroll { dy, .. } => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    if self.current_modifiers.shift {
                        let step = if *dy < 0.0 { 0.08 } else { -0.08 };
                        pin.opacity = (pin.opacity + step).clamp(0.20, 1.0);
                    } else {
                        let factor = if *dy < 0.0 { 1.1 } else { 1.0 / 1.1 };
                        pin.scale = (pin.scale * factor).clamp(0.25, 4.0);
                    }
                    return true;
                }
                false
            }
            InputEvent::KeyPress { key, .. } => match key.as_str() {
                "Escape" | "q" | "Q" => {
                    self.close_pin_overlay();
                    true
                }
                "c" | "C" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_copy_job(pin);
                    }
                    true
                }
                "s" | "S" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_save_job(pin);
                    }
                    true
                }
                "o" | "O" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_ocr_job(pin);
                    }
                    true
                }
                "b" | "B" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.show_border = !pin.show_border;
                        return true;
                    }
                    false
                }
                "0" | "1" | "KP_0" | "KP_1" => {
                    let mw = self.monitor_w;
                    let mh = self.monitor_h;
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = 1.0;
                        pin.opacity = 1.0;
                        let (rw, rh) = Self::pin_surface_size(pin, mw, mh);
                        let min_x = -(rw as i32) + 48;
                        let max_x = (mw as i32 - 48).max(0);
                        let min_y = -(rh as i32) + 48;
                        let max_y = (mh as i32 - 48).max(0);
                        pin.x = pin.x.clamp(min_x, max_x);
                        pin.y = pin.y.clamp(min_y, max_y);
                        return true;
                    }
                    false
                }
                "plus" | "equal" | "KP_Add" | "+" | "=" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = (pin.scale * 1.1).clamp(0.25, 4.0);
                        return true;
                    }
                    false
                }
                "minus" | "KP_Subtract" | "-" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = (pin.scale / 1.1).clamp(0.25, 4.0);
                        return true;
                    }
                    false
                }
                "bracketleft" | "[" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.opacity = (pin.opacity - 0.1).clamp(0.20, 1.0);
                        return true;
                    }
                    false
                }
                "bracketright" | "]" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.opacity = (pin.opacity + 0.1).clamp(0.20, 1.0);
                        return true;
                    }
                    false
                }
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn handle_eyedropper_input(
        &mut self,
        output_name: Option<&str>,
        event: &InputEvent,
    ) -> bool {
        use kaze_capture::annotation_document::AnnotationPoint;
        use kaze_capture::ColorPickerOutcome as ScreenOutcome;

        let out_info = self.eyedropper_overlay.as_ref().and_then(|(_, map, _)| {
            output_name
                .filter(|n| !n.is_empty())
                .and_then(|n| map.iter().find(|(out, _, _, _)| out == n).cloned())
                .or_else(|| map.first().cloned())
        });
        if let (Some((ref mut overlay, _, reopen)), Some((_, raw_id, w, h))) =
            (self.eyedropper_overlay.as_mut(), out_info)
        {
            let oid = kaze_wayland::core_wl::wayland_connection::OutputId(raw_id);
            let logical = (w as i32, h as i32);
            let outcome = match event {
                InputEvent::Move(pos) => {
                    if overlay.handle_pointer_motion(
                        oid,
                        AnnotationPoint::new(f64::from(pos.x), f64::from(pos.y)),
                        logical,
                    ) {
                        self.mark_panel_dirty();
                        return true;
                    }
                    None
                }
                InputEvent::Scroll { dy, .. } => {
                    if overlay.handle_scroll(*dy) {
                        self.mark_panel_dirty();
                        return true;
                    }
                    None
                }
                InputEvent::Press { position, button } => overlay.handle_pointer_press(
                    oid,
                    AnnotationPoint::new(f64::from(position.x), f64::from(position.y)),
                    logical,
                    *button == 3 || *button == 0x111,
                ),
                InputEvent::KeyPress { key, modifiers } => {
                    let res = overlay.handle_key(key, modifiers.shift);
                    if res.is_none() {
                        self.mark_panel_dirty();
                        return true;
                    }
                    res
                }
                _ => None,
            };
            if let Some(outcome) = outcome {
                let active_format = overlay.format();
                let should_reopen = *reopen;
                self.eyedropper_overlay = None;
                match outcome {
                    ScreenOutcome::Picked(picked) => {
                        let copied = picked.format(active_format);
                        let col = ColorF::rgba(
                            f32::from(picked.r) / 255.0,
                            f32::from(picked.g) / 255.0,
                            f32::from(picked.b) / 255.0,
                            1.0,
                        );
                        self.color_picker_state.apply_eyedropper_sample(col, true);
                        self.pending_clipboard_ops
                            .push(PendingClipboardOp::CopyText(copied.clone()));
                        spawn_detached_wl_copy_text(copied.clone());
                        if !self.clipboard_paused {
                            self.push_clipboard_text_entry(copied.clone());
                        }
                        self.push_transient_notification(
                            9965,
                            "Color Picker".to_owned(),
                            "Color copied".to_owned(),
                            copied,
                            Duration::from_secs(3),
                        );
                        if should_reopen {
                            self.panel_manager
                                .open(PanelId::Custom("color-picker".into()));
                        } else {
                            self.panel_manager.close();
                        }
                    }
                    ScreenOutcome::Cancelled => {
                        if should_reopen {
                            self.panel_manager
                                .open(PanelId::Custom("color-picker".into()));
                        } else {
                            self.panel_manager.close();
                        }
                    }
                }
                self.mark_panel_dirty();
                return true;
            }
        }
        false
    }

    pub(super) fn handle_region_capture_input(
        &mut self,
        output_name: Option<&str>,
        event: &InputEvent,
    ) -> bool {
        use kaze_capture::annotation_document::AnnotationPoint as CapPoint;
        use kaze_capture::screenshot_geometry::LogicalRect as CapRect;

        let (ox, oy, ow, oh) =
            self.output_rect_for_name(output_name, self.monitor_w, self.monitor_h);
        let (handled_outcome, key_changed) =
            if let Some((ref mut overlay, _, _)) = self.region_overlay {
                let out_rect = CapRect {
                    x: ox,
                    y: oy,
                    width: ow as i32,
                    height: oh as i32,
                };
                let oid = kaze_wayland::core_wl::wayland_connection::OutputId(1);
                match event {
                    InputEvent::Press { position, button } => (
                        overlay.press_in_output(
                            oid,
                            out_rect,
                            CapPoint::new(f64::from(position.x), f64::from(position.y)),
                            *button == 3 || *button == 0x111,
                            false,
                            false,
                        ),
                        false,
                    ),
                    InputEvent::Move(position) => {
                        overlay.motion_in_output(
                            out_rect,
                            CapPoint::new(f64::from(position.x), f64::from(position.y)),
                        );
                        self.mark_panel_dirty();
                        return true;
                    }
                    InputEvent::Release { .. } => (overlay.release(), false),
                    InputEvent::KeyPress { key, modifiers } => overlay.handle_key_with_modifiers(
                        key,
                        modifiers.control,
                        modifiers.shift,
                        false,
                    ),
                    _ => (None, false),
                }
            } else {
                (None, false)
            };
        if let Some(outcome) = handled_outcome {
            let frozen = self.region_overlay.take().and_then(|(_, img, _)| img);
            self.panel_manager.close();
            self.finish_region_outcome(outcome, frozen);
            self.mark_panel_dirty();
            return true;
        }
        if key_changed || matches!(event, InputEvent::Press { .. } | InputEvent::Release { .. }) {
            self.dirty = true;
            self.mark_panel_dirty();
            return true;
        }
        false
    }
}

pub(super) fn wait_child_bounded(child: &mut std::process::Child, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

pub(super) fn spawn_detached_wl_copy_text(text: String) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-copy".to_owned())
        .spawn(move || {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

pub(super) fn spawn_detached_wl_copy_bytes(mime: &'static str, bytes: Vec<u8>) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-copy-bytes".to_owned())
        .spawn(move || {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .args(["--type", mime])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&bytes);
                }
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

pub(super) fn spawn_detached_wl_copy_png(png: Vec<u8>) {
    spawn_detached_wl_copy_bytes("image/png", png);
}

pub(super) fn spawn_detached_wl_copy_clear() {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-clear".to_owned())
        .spawn(|| {
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .arg("--clear")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

pub(super) fn save_png_atomic_unique(
    png: &[u8],
    dir: &Path,
    prefix: &str,
    suffix: &str,
) -> Result<String, String> {
    static SAVE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    fs::create_dir_all(dir).map_err(|e| format!("Could not create directory: {e}"))?;
    let stamp = format_local_time("%Y%m%d-%H%M%S");
    let pid = std::process::id();
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut candidate = dir.join(format!("{prefix}-{stamp}{suffix}"));
    if candidate.exists() {
        candidate = dir.join(format!("{prefix}-{stamp}-{seq}{suffix}"));
        let mut extra = 1u32;
        while candidate.exists() {
            candidate = dir.join(format!("{prefix}-{stamp}-{seq}-{extra}{suffix}"));
            extra = extra.saturating_add(1);
        }
    }
    let tmp = dir.join(format!(".{prefix}-{stamp}-{pid}-{seq}.tmp"));
    fs::write(&tmp, png).map_err(|e| format!("Write failed: {e}"))?;
    if let Err(err) = fs::rename(&tmp, &candidate) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Rename failed: {err}"));
    }
    Ok(candidate.to_string_lossy().into_owned())
}

pub(super) fn encode_and_save_pin_png(
    w: u32,
    h: u32,
    pixels: &[u8],
    dir: &Path,
) -> Result<String, String> {
    let img = kaze_capture::ScreencopyImage::from_raw(w, h, pixels.to_vec())
        .ok_or_else(|| "Invalid pinned image buffer".to_owned())?;
    let mut png = Vec::new();
    kaze_capture::screenshot_image::encode(
        &img,
        kaze_capture::screenshot_image::ScreenshotFormat::Png,
        90,
        &mut png,
    )
    .map_err(|e| format!("PNG encode failed: {e}"))?;
    save_png_atomic_unique(&png, dir, "pin", ".png")
}

pub(super) fn run_capture_tool_with_png(
    is_ocr: bool,
    png: &[u8],
) -> Result<String, (String, String)> {
    use std::io::{Read, Write};

    let (bin, args): (&str, &[&str]) = if is_ocr {
        ("tesseract", &["stdin", "stdout"])
    } else {
        ("zbarimg", &["--quiet", "--raw", "-"])
    };
    let mut child = match std::process::Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(if is_ocr {
                (
                    "OCR unavailable".to_owned(),
                    "Install tesseract and language data to extract text.".to_owned(),
                )
            } else {
                (
                    "QR decoder unavailable".to_owned(),
                    "Install zbar (zbarimg) to decode QR codes.".to_owned(),
                )
            });
        }
        Err(err) => {
            return Err(("Capture tool failed".to_owned(), err.to_string()));
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(png);
    }
    let stdout_handle = child.stdout.take().map(|stdout| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = stdout.take(1024 * 1024).read_to_end(&mut out);
            out
        })
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };
    let bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let Some(status) = status else {
        return Err((
            "Capture tool timed out".to_owned(),
            format!("{bin} did not finish within 15s."),
        ));
    };
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    if !status.success() || text.is_empty() {
        return Err(if is_ocr {
            (
                "No text detected".to_owned(),
                "Tesseract could not extract text from selection.".to_owned(),
            )
        } else {
            (
                "No QR code found".to_owned(),
                "No readable QR or barcode in selected region.".to_owned(),
            )
        });
    }
    Ok(text)
}
