use super::*;

impl ShellGuiState {
    pub(super) fn finish_region_outcome(
        &mut self,
        outcome: kaze_capture::RegionOutcome,
        frozen: Option<kaze_render::core::Texture>,
    ) {
        use kaze_capture::RegionOutcome;

        let (rect, confirm) = match outcome {
            RegionOutcome::Selected(rect, confirm) => {
                self.last_region_rect = Some(rect);
                (rect, confirm)
            }
            RegionOutcome::Fullscreen(_) | RegionOutcome::Cancelled(_) => {
                self.pending_region_geom_tx.take();
                return;
            }
        };
        if let Some(tx) = self.pending_region_geom_tx.take() {
            let output_name = self.single_output_containing_rect(rect);
            let reply = if let Some(out) = output_name {
                format!(
                    "{},{} {}x{}\n{}\n",
                    rect.x,
                    rect.y,
                    rect.width.max(1),
                    rect.height.max(1),
                    out
                )
            } else {
                "error: selection does not belong to a single output\n".to_owned()
            };
            let _ = tx.send(reply);
            return;
        }
        let cropped = if let Some(tex) = frozen {
            let (ox, oy, ow, oh) = self.output_rect_for_name(
                self.focused_output.as_deref(),
                self.monitor_w,
                self.monitor_h,
            );
            let sx = f64::from(tex.width) / f64::from(ow.max(1));
            let sy = f64::from(tex.height) / f64::from(oh.max(1));
            let rel_x = f64::from(rect.x - ox).max(0.0);
            let rel_y = f64::from(rect.y - oy).max(0.0);
            let x = ((rel_x * sx).floor() as u32).min(tex.width.saturating_sub(1));
            let y = ((rel_y * sy).floor() as u32).min(tex.height.saturating_sub(1));
            let w = ((f64::from(rect.width.max(1)) * sx).round().max(1.0) as u32)
                .min(tex.width.saturating_sub(x));
            let h = ((f64::from(rect.height.max(1)) * sy).round().max(1.0) as u32)
                .min(tex.height.saturating_sub(y));
            if w == 0 || h == 0 {
                return;
            }
            let stride = (tex.width as usize).saturating_mul(4);
            let row_bytes = (w as usize).saturating_mul(4);
            let mut cropped_buf = Vec::with_capacity(row_bytes.saturating_mul(h as usize));
            let pixels = tex.pixels.as_slice();
            for row in y..y + h {
                let start = (row as usize)
                    .saturating_mul(stride)
                    .saturating_add((x as usize).saturating_mul(4));
                let end = start.saturating_add(row_bytes);
                let Some(slice) = pixels.get(start..end) else {
                    return;
                };
                cropped_buf.extend_from_slice(slice);
            }
            let Some(cropped) = kaze_capture::ScreencopyImage::from_raw(w, h, cropped_buf) else {
                return;
            };
            cropped
        } else if self.live_mode && !cfg!(test) {
            self.pending_region_post_capture = Some(PendingRegionPostCapture {
                rect,
                confirm,
                focused_output: self.focused_output.clone(),
                show_cursor: self.settings.config.shell.screenshot.show_cursor,
            });
            return;
        } else {
            self.pending_screenshot = Some(format!(
                "region {},{} {}x{}",
                rect.x,
                rect.y,
                rect.width.max(1),
                rect.height.max(1)
            ));
            return;
        };
        self.finish_region_with_cropped(rect, confirm, cropped);
    }

    pub(super) fn finish_region_with_cropped(
        &mut self,
        rect: kaze_capture::screenshot_geometry::LogicalRect,
        confirm: kaze_capture::ConfirmAction,
        cropped: kaze_capture::ScreencopyImage,
    ) {
        use kaze_capture::screenshot_image::{encode, ScreenshotFormat};
        use kaze_capture::ConfirmAction;

        match confirm {
            ConfirmAction::Annotate => {
                self.open_annotation_overlay(Some(cropped));
                return;
            }
            ConfirmAction::Pin => {
                self.open_pin_overlay(cropped, rect);
                return;
            }
            ConfirmAction::Ocr => {
                self.spawn_capture_extract_job(cropped, true);
                return;
            }
            ConfirmAction::Qr => {
                self.spawn_capture_extract_job(cropped, false);
                return;
            }
            _ => {}
        }
        let sc = &self.settings.config.shell.screenshot;
        if sc.annotate && confirm == ConfirmAction::Default {
            self.open_annotation_overlay(Some(cropped));
            return;
        }
        let copy = match confirm {
            ConfirmAction::ForceClipboard => true,
            ConfirmAction::ForceSave => false,
            ConfirmAction::Default => sc.copy_to_clipboard,
            ConfirmAction::Annotate
            | ConfirmAction::Pin
            | ConfirmAction::Ocr
            | ConfirmAction::Qr => false,
        };
        let save = match confirm {
            ConfirmAction::ForceSave => true,
            ConfirmAction::ForceClipboard => false,
            ConfirmAction::Default => sc.save_to_file,
            ConfirmAction::Annotate
            | ConfirmAction::Pin
            | ConfirmAction::Ocr
            | ConfirmAction::Qr => false,
        };
        let format = match sc.format {
            kaze_config::config_types::ScreenshotFormat::Jpeg => ScreenshotFormat::Jpeg,
            _ => ScreenshotFormat::Png,
        };
        let mut encoded = Vec::new();
        let quality = sc.quality.clamp(1, 100) as u8;
        if encode(&cropped, format, quality, &mut encoded).is_err() {
            return;
        }
        if copy {
            let mime = match format {
                ScreenshotFormat::Jpeg => "image/jpeg",
                ScreenshotFormat::Png => "image/png",
            };
            if matches!(format, ScreenshotFormat::Png) {
                if self.live_mode {
                    self.owned_clipboard_selection = Some(None);
                }
                self.pending_clipboard_ops
                    .push(PendingClipboardOp::CopyImagePng(encoded.clone()));
            }
            if self.live_mode {
                spawn_detached_wl_copy_bytes(mime, encoded.clone());
            }
            self.push_transient_notification(
                9962,
                "Kaze Shell".to_owned(),
                "Screenshot copied".to_owned(),
                "Copied region to clipboard.".to_owned(),
                Duration::from_secs(3),
            );
        }
        if save && self.live_mode && !cfg!(test) {
            let dir = self.pin_screenshot_dir();
            let ext = match format {
                ScreenshotFormat::Jpeg => "jpg",
                ScreenshotFormat::Png => "png",
            };
            let suffix = format!("-region.{ext}");
            let bytes = encoded;
            let tx = self.capture_job_tx.clone();
            let wakeup = self.wallpaper_scan_wakeup.clone();
            let _ = std::thread::Builder::new()
                .name("kaze-region-save".to_owned())
                .spawn(move || {
                    let res = save_png_atomic_unique(&bytes, &dir, "screenshot", &suffix);
                    let _ = tx.send(CaptureJobResult::RegionSaved(res));
                    if let Some(wake) = wakeup {
                        wake();
                    }
                });
        }
    }

    pub(super) fn open_annotation_overlay(
        &mut self,
        captured: Option<kaze_capture::ScreencopyImage>,
    ) {
        use kaze_capture::annotation_document::AnnotationRect;
        use kaze_capture::annotation_overlay::{AnnotationMode, AnnotationOverlay};
        use kaze_capture::screenshot_image::{CursorToggleStatus, ScreenshotImage};

        let (w, h) = captured
            .as_ref()
            .map(|img| img.dimensions())
            .filter(|&(w, h)| w > 0 && h > 0)
            .unwrap_or((self.monitor_w.max(640), self.monitor_h.max(480)));
        let background = captured.map(|image| ScreenshotImage {
            image,
            alternative: None,
            cursor_visible: false,
            cursor_status: CursorToggleStatus::NotCaptured,
        });
        let mode = if background.is_some() {
            AnnotationMode::Frozen
        } else {
            AnnotationMode::Image
        };
        let overlay = AnnotationOverlay::new(
            mode,
            (f64::from(w), f64::from(h)),
            background,
            AnnotationRect {
                x: 0.0,
                y: 0.0,
                width: f64::from(self.monitor_w.max(640)),
                height: f64::from(self.monitor_h.max(480)),
            },
        );
        self.annotation_overlay = Some(overlay);
        self.annotation_touch_capture = false;
        self.annotation_preview = None;
        self.annotation_preview_dirty = true;
        self.open_panel_and_sync(PanelId::Custom("annotate".to_owned()));
        self.dirty = true;
        self.mark_panel_dirty();
    }

    const ANNOTATION_TOOLBAR_HIT: &str = "annotate:toolbar";
    const ANNOTATION_TOOLBAR_RADIUS: f32 = 13.0;

    fn annotation_toolbar_contains(rect: Rect, position: Point) -> bool {
        let radius = Self::ANNOTATION_TOOLBAR_RADIUS;
        let dx = position.x
            - position
                .x
                .clamp(rect.x + radius, rect.x + rect.width - radius);
        let dy = position.y
            - position
                .y
                .clamp(rect.y + radius, rect.y + rect.height - radius);
        dx * dx + dy * dy <= radius * radius
    }

    const ANNOTATION_SWATCHES: [[u8; 4]; 6] = [
        [245, 51, 71, 255],
        [255, 232, 51, 255],
        [34, 197, 94, 255],
        [56, 189, 248, 255],
        [168, 85, 247, 255],
        [248, 250, 252, 255],
    ];

    fn annotation_width_presets(
        tool: kaze_capture::annotation_document::AnnotationTool,
    ) -> [f64; 3] {
        use kaze_capture::annotation_document::AnnotationTool;
        match tool {
            AnnotationTool::Highlighter
            | AnnotationTool::Text
            | AnnotationTool::Blur
            | AnnotationTool::Eraser
            | AnnotationTool::Numbering => [14.0, 24.0, 40.0],
            _ => [3.0, 6.0, 14.0],
        }
    }

    fn pin_annotation(&mut self) {
        use kaze_capture::annotation_raster::BitmapText;
        use kaze_capture::screenshot_geometry::LogicalRect;

        let Some(overlay) = self.annotation_overlay.as_mut() else {
            return;
        };
        let Ok(exported) = overlay.export(&BitmapText) else {
            return;
        };
        let (ew, eh) = exported.dimensions();
        let (ox, oy, _, _) = self.output_rect_for_name(
            self.focused_output.as_deref(),
            self.monitor_w,
            self.monitor_h,
        );
        self.annotation_overlay = None;
        self.annotation_preview = None;
        self.annotation_preview_dirty = false;
        self.close_panel_and_sync();
        self.open_pin_overlay(
            exported,
            LogicalRect {
                x: ox + 32,
                y: oy + 32,
                width: ew as i32,
                height: eh as i32,
            },
        );
        self.dirty = true;
        self.mark_panel_dirty();
    }

    fn export_annotation(&mut self, save_file: bool, copy_clip: bool) {
        use kaze_capture::annotation_raster::BitmapText;
        use kaze_capture::screenshot_image::{encode, ScreenshotFormat};

        let Some(overlay) = self.annotation_overlay.as_mut() else {
            return;
        };
        let Ok(exported) = overlay.export(&BitmapText) else {
            return;
        };
        let mut png_bytes = Vec::new();
        if encode(&exported, ScreenshotFormat::Png, 90, &mut png_bytes).is_err() {
            return;
        }
        if copy_clip {
            if self.live_mode {
                self.owned_clipboard_selection = Some(None);
            }
            self.pending_clipboard_ops
                .push(PendingClipboardOp::CopyImagePng(png_bytes.clone()));
            if self.live_mode {
                spawn_detached_wl_copy_png(png_bytes.clone());
            }
            self.push_transient_notification(
                9961,
                "Kaze Capture".to_owned(),
                "Annotated screenshot copied".to_owned(),
                "Copied PNG to clipboard.".to_owned(),
                Duration::from_secs(3),
            );
        }
        if save_file {
            if !self.live_mode || cfg!(test) {
                return;
            }
            let dir = self.pin_screenshot_dir();
            let tx = self.capture_job_tx.clone();
            let wakeup = self.wallpaper_scan_wakeup.clone();
            let _ = std::thread::Builder::new()
                .name("kaze-annot-save".to_owned())
                .spawn(move || {
                    let res =
                        save_png_atomic_unique(&png_bytes, &dir, "screenshot", "-annotated.png");
                    let _ = tx.send(CaptureJobResult::AnnotationSaved(res));
                    if let Some(cb) = wakeup {
                        cb();
                    }
                });
        }
    }

    pub(super) fn cancel_annotation_touch_gesture(&mut self) -> bool {
        if !std::mem::take(&mut self.annotation_touch_capture) {
            return false;
        }
        let Some(overlay) = self
            .annotation_overlay
            .as_mut()
            .filter(|overlay| overlay.has_active_gesture())
        else {
            return false;
        };
        overlay.cancel_gesture();
        self.annotation_preview_dirty = true;
        self.panel_hover = None;
        self.motion.notify_panel_press(false);
        self.mark_panel_dirty();
        true
    }

    pub(super) fn handle_annotation_input(&mut self, event: &InputEvent, from_touch: bool) -> bool {
        use kaze_capture::annotation_document::{AnnotationColor, AnnotationPoint, AnnotationTool};

        match event {
            InputEvent::KeyPress { key, modifiers } => {
                if modifiers.control {
                    match key.to_ascii_lowercase().as_str() {
                        "z" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                if modifiers.shift {
                                    overlay.document.redo();
                                } else {
                                    overlay.document.undo();
                                }
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "y" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.document.redo();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "c" => {
                            self.export_annotation(false, true);
                            if self.settings.config.shell.screenshot.close_on_copy {
                                self.close_panel_and_sync();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "s" => {
                            self.export_annotation(true, false);
                            if self.settings.config.shell.screenshot.close_on_save {
                                self.close_panel_and_sync();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "p" => {
                            self.pin_annotation();
                            return true;
                        }
                        _ => {}
                    }
                }
                match key.as_str() {
                    "Escape" => {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            if overlay.has_active_gesture() {
                                overlay.cancel_gesture();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                        self.close_panel_and_sync();
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                    "BackSpace" | "Backspace" => {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            if overlay.backspace() {
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                    }
                    "Return" | "Enter" | "KP_Enter" => {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            overlay.finish();
                            self.annotation_preview_dirty = true;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    _ => {}
                }
                let editing_text = self
                    .annotation_overlay
                    .as_ref()
                    .is_some_and(|o| o.is_editing_text());
                if !modifiers.control && !modifiers.alt && !editing_text {
                    let tool_shortcut = match key.as_str() {
                        "1" | "KP_1" => Some(AnnotationTool::Brush),
                        "2" | "KP_2" => Some(AnnotationTool::Arrow),
                        "3" | "KP_3" => Some(AnnotationTool::Rectangle),
                        "4" | "KP_4" => Some(AnnotationTool::Circle),
                        "5" | "KP_5" => Some(AnnotationTool::Line),
                        "6" | "KP_6" => Some(AnnotationTool::Highlighter),
                        "7" | "KP_7" => Some(AnnotationTool::Text),
                        "8" | "KP_8" => Some(AnnotationTool::Blur),
                        "9" | "KP_9" => Some(AnnotationTool::Eraser),
                        _ => None,
                    };
                    if let Some(tool) = tool_shortcut {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            overlay.tools.tool = tool;
                            self.dirty = true;
                            self.mark_panel_dirty();
                        }
                        return true;
                    }
                    match key.as_str() {
                        "[" | "bracketleft" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                let w = overlay.tools.width();
                                let step = if w > 16.0 { 4.0 } else { 2.0 };
                                overlay.tools.set_width(w - step);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "]" | "bracketright" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                let w = overlay.tools.width();
                                let step = if w >= 16.0 { 4.0 } else { 2.0 };
                                overlay.tools.set_width(w + step);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "f" | "F" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.tools.fill = overlay.tools.fill.cycle(true);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "p" | "P" => {
                            self.pin_annotation();
                            return true;
                        }
                        _ => {}
                    }
                }
                false
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    if overlay.insert_text(text) {
                        self.annotation_preview_dirty = true;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                false
            }
            InputEvent::Press {
                position,
                button: 0x110 | 1,
            } => {
                if let Some(hit) = self.panel_hit(*position).cloned() {
                    if let Some(tool_name) = hit.id.strip_prefix("annotate:tool:") {
                        if let Some(tool) = AnnotationTool::from_name(tool_name) {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.tools.tool = tool;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                    }
                    if let Some(idx_s) = hit.id.strip_prefix("annotate:color:") {
                        if let Some(rgba) = idx_s
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| Self::ANNOTATION_SWATCHES.get(i))
                            .copied()
                        {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                let tool = overlay.tools.tool;
                                overlay.tools.colors.insert(tool, AnnotationColor(rgba));
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                    }
                    if let Some(preset) = hit.id.strip_prefix("annotate:width:") {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            let presets = Self::annotation_width_presets(overlay.tools.tool);
                            let next = match preset {
                                "s" => Some(presets[0]),
                                "m" => Some(presets[1]),
                                "l" => Some(presets[2]),
                                _ => None,
                            };
                            if let Some(w) = next {
                                overlay.tools.set_width(w);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                        }
                        return true;
                    }
                    match hit.id.as_str() {
                        Self::ANNOTATION_TOOLBAR_HIT
                            if Self::annotation_toolbar_contains(hit.rect, *position) =>
                        {
                            return true;
                        }
                        "annotate:fill" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.tools.fill = overlay.tools.fill.cycle(true);
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:clear" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.finish();
                                overlay.document.clear();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:undo" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.document.undo();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:redo" => {
                            if let Some(overlay) = self.annotation_overlay.as_mut() {
                                overlay.document.redo();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                            return true;
                        }
                        "annotate:pin" => {
                            self.pin_annotation();
                            return true;
                        }
                        "annotate:copy" => {
                            self.export_annotation(false, true);
                            if self.settings.config.shell.screenshot.close_on_copy {
                                self.close_panel_and_sync();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "annotate:save" => {
                            self.export_annotation(true, false);
                            if self.settings.config.shell.screenshot.close_on_save {
                                self.close_panel_and_sync();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        "annotate:close" => {
                            self.close_panel_and_sync();
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        _ => {}
                    }
                }
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    overlay.press(
                        AnnotationPoint::new(f64::from(position.x), f64::from(position.y)),
                        false,
                    );
                    self.annotation_touch_capture = from_touch && overlay.has_active_gesture();
                    self.annotation_preview_dirty = true;
                    self.dirty = true;
                    self.mark_panel_dirty();
                    return true;
                }
                false
            }
            InputEvent::Move(position) => {
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    if overlay.has_active_gesture() {
                        overlay.motion(
                            AnnotationPoint::new(f64::from(position.x), f64::from(position.y)),
                            self.current_modifiers.shift,
                        );
                        self.annotation_preview_dirty = true;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                false
            }
            InputEvent::Release { .. } => {
                if from_touch {
                    self.annotation_touch_capture = false;
                }
                if let Some(overlay) = self.annotation_overlay.as_mut() {
                    if overlay.has_active_gesture() {
                        overlay.release();
                        self.annotation_preview_dirty = true;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn render_annotation_panel(
        &mut self,
        monitor_w: u32,
        monitor_h: u32,
    ) -> RenderedPanel {
        use kaze_capture::annotation_document::{AnnotationColor, AnnotationRect, AnnotationTool};
        use kaze_capture::annotation_overlay::AnnotationFillMode;
        use kaze_capture::annotation_raster::{compose_export, BitmapText};
        use kaze_render::core::styles::{FillStyle, ImageStyle, Mat3, Radii, RectStyle};
        use kaze_render::core::Rect as RenderRect;
        use kaze_render::scene::graph::{TextAlign, TextBaselineMode, TextPayload, TextWrap};
        use kaze_render::{PaintOp, PaintScene};
        use kaze_ui::kit_layout::{ColorRole, Palette};

        let w = monitor_w.max(640);
        let h = monitor_h.max(480);
        if let Some(overlay) = self.annotation_overlay.as_mut() {
            overlay.resize(AnnotationRect {
                x: 0.0,
                y: 0.0,
                width: f64::from(w),
                height: f64::from(h),
            });
            if self.annotation_preview_dirty || self.annotation_preview.is_none() {
                if let Ok(img) = compose_export(
                    overlay.background(),
                    (f64::from(w), f64::from(h)),
                    &overlay.document,
                    &BitmapText,
                ) {
                    self.annotation_preview =
                        kaze_render::core::Texture::new(img.width(), img.height(), img.into_raw());
                }
                self.annotation_preview_dirty = false;
            }
        }
        let palette = Palette::from_theme_style(&self.style);
        let surface = palette.color(ColorRole::SurfaceContainer);
        let border = palette.color(ColorRole::OutlineVariant);
        let primary = palette.color(ColorRole::Primary);
        let on_primary = palette.color(ColorRole::OnPrimary);
        let fg = palette.color(ColorRole::OnSurface);
        let (active_tool, active_color, active_width, fill_mode, can_undo, can_redo, has_items) =
            self.annotation_overlay.as_ref().map_or(
                (
                    AnnotationTool::Brush,
                    AnnotationColor(Self::ANNOTATION_SWATCHES[0]),
                    6.0,
                    AnnotationFillMode::Off,
                    false,
                    false,
                    false,
                ),
                |o| {
                    let tool = o.tools.tool;
                    let color = o
                        .tools
                        .colors
                        .get(&tool)
                        .copied()
                        .unwrap_or(AnnotationColor(Self::ANNOTATION_SWATCHES[0]));
                    (
                        tool,
                        color,
                        o.tools.width(),
                        o.tools.fill,
                        o.document.can_undo(),
                        o.document.can_redo(),
                        !o.document.annotations().is_empty(),
                    )
                },
            );

        let mut paint = PaintScene {
            width: w,
            height: h,
            scale: 1.0,
            ops: Vec::new(),
        };
        paint.ops.push(PaintOp::Rect {
            rect: RenderRect::new(0.0, 0.0, w as f32, h as f32),
            style: RectStyle {
                fill: FillStyle::Solid(ColorF::rgba(0.06, 0.07, 0.09, 0.92)),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        if let Some(tex) = self.annotation_preview.clone() {
            paint.ops.push(PaintOp::Image {
                rect: RenderRect::new(0.0, 0.0, w as f32, h as f32),
                texture: tex,
                style: ImageStyle::default(),
                transform: Mat3::identity(),
            });
        }

        let buttons: [(&str, &str, Option<AnnotationTool>, bool); 15] = [
            (
                "annotate:tool:brush",
                "Brush",
                Some(AnnotationTool::Brush),
                true,
            ),
            (
                "annotate:tool:arrow",
                "Arrow",
                Some(AnnotationTool::Arrow),
                true,
            ),
            (
                "annotate:tool:rectangle",
                "Rect",
                Some(AnnotationTool::Rectangle),
                true,
            ),
            (
                "annotate:tool:circle",
                "Circle",
                Some(AnnotationTool::Circle),
                true,
            ),
            (
                "annotate:tool:line",
                "Line",
                Some(AnnotationTool::Line),
                true,
            ),
            (
                "annotate:tool:highlighter",
                "Mark",
                Some(AnnotationTool::Highlighter),
                true,
            ),
            (
                "annotate:tool:text",
                "Text",
                Some(AnnotationTool::Text),
                true,
            ),
            (
                "annotate:tool:blur",
                "Blur",
                Some(AnnotationTool::Blur),
                true,
            ),
            (
                "annotate:tool:eraser",
                "Erase",
                Some(AnnotationTool::Eraser),
                true,
            ),
            ("annotate:undo", "Undo", None, can_undo),
            ("annotate:redo", "Redo", None, can_redo),
            ("annotate:pin", "Pin", None, true),
            ("annotate:copy", "Copy", None, true),
            ("annotate:save", "Save", None, true),
            ("annotate:close", "Close", None, true),
        ];

        let gap = 4.0_f32;
        let pad = 8.0_f32;
        let avail_w = (w as f32 - 32.0).max(580.0);
        let btn_w = ((avail_w - pad * 2.0 - (buttons.len() - 1) as f32 * gap)
            / buttons.len() as f32)
            .clamp(34.0, 50.0);
        let btn_h = 30.0_f32;
        let bot_bar_w = buttons.len() as f32 * btn_w + (buttons.len() - 1) as f32 * gap + pad * 2.0;
        let bot_bar_h = btn_h + 14.0;
        let bot_bar_x = ((w as f32 - bot_bar_w) * 0.5).max(8.0);
        let bot_bar_y = (h as f32 - bot_bar_h - 18.0).max(8.0);

        let swatch_s = 22.0_f32;
        let swatch_gap = 6.0_f32;
        let group_gap = 10.0_f32;
        let wbtn_w = 28.0_f32;
        let ctrl_h = 26.0_f32;
        let readout_w = 38.0_f32;
        let fill_w = 78.0_f32;
        let clear_w = 52.0_f32;
        let top_inner_w = Self::ANNOTATION_SWATCHES.len() as f32 * swatch_s
            + (Self::ANNOTATION_SWATCHES.len() - 1) as f32 * swatch_gap
            + group_gap
            + 3.0 * wbtn_w
            + 2.0 * gap
            + swatch_gap
            + readout_w
            + group_gap
            + fill_w
            + swatch_gap
            + clear_w;
        let top_bar_w = top_inner_w + pad * 2.0;
        let top_bar_h = ctrl_h + 12.0;
        let top_bar_x = ((w as f32 - top_bar_w) * 0.5).max(8.0);
        let top_bar_y = (bot_bar_y - 6.0 - top_bar_h).max(8.0);

        let mut hits = Vec::with_capacity(buttons.len() + 13);
        for (rx, ry, rw, rh) in [
            (top_bar_x, top_bar_y, top_bar_w, top_bar_h),
            (bot_bar_x, bot_bar_y, bot_bar_w, bot_bar_h),
        ] {
            hits.push(HitRegion {
                id: Self::ANNOTATION_TOOLBAR_HIT.to_owned(),
                rect: Rect {
                    x: rx,
                    y: ry,
                    width: rw,
                    height: rh,
                },
            });
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(rx, ry, rw, rh),
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(surface.r, surface.g, surface.b, 0.95)),
                    border_color: ColorF::rgba(border.r, border.g, border.b, border.a),
                    border_width: 1.0,
                    radii: Radii::uniform(Self::ANNOTATION_TOOLBAR_RADIUS),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }

        let mut cx = top_bar_x + pad;
        let swatch_y = top_bar_y + (top_bar_h - swatch_s) * 0.5;
        let ctrl_y = top_bar_y + (top_bar_h - ctrl_h) * 0.5;

        for (idx, rgba) in Self::ANNOTATION_SWATCHES.iter().enumerate() {
            let id = format!("annotate:color:{idx}");
            let is_active = active_color.0[0] == rgba[0]
                && active_color.0[1] == rgba[1]
                && active_color.0[2] == rgba[2];
            let hovered = self.panel_hover.as_deref() == Some(id.as_str());
            let fill_c = ColorF::rgba(
                f32::from(rgba[0]) / 255.0,
                f32::from(rgba[1]) / 255.0,
                f32::from(rgba[2]) / 255.0,
                1.0,
            );
            let ring_c = if is_active {
                ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
            } else if hovered {
                ColorF::rgba(fg.r, fg.g, fg.b, 0.85)
            } else {
                ColorF::rgba(border.r, border.g, border.b, 0.9)
            };
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(cx, swatch_y, swatch_s, swatch_s),
                style: RectStyle {
                    fill: FillStyle::Solid(fill_c),
                    border_color: ring_c,
                    border_width: if is_active { 2.5 } else { 1.0 },
                    radii: Radii::uniform(swatch_s * 0.5),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
            hits.push(HitRegion {
                id,
                rect: Rect {
                    x: cx,
                    y: swatch_y,
                    width: swatch_s,
                    height: swatch_s,
                },
            });
            cx += swatch_s
                + if idx + 1 < Self::ANNOTATION_SWATCHES.len() {
                    swatch_gap
                } else {
                    group_gap
                };
        }

        let presets = Self::annotation_width_presets(active_tool);
        let width_buttons = [
            ("annotate:width:s", "S", presets[0]),
            ("annotate:width:m", "M", presets[1]),
            ("annotate:width:l", "L", presets[2]),
        ];
        for (idx, (id, label, target_w)) in width_buttons.iter().enumerate() {
            let selected = (active_width - *target_w).abs() < 0.6;
            let hovered = self.panel_hover.as_deref() == Some(*id);
            if selected || hovered {
                let fill = if selected {
                    ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
                } else {
                    ColorF::rgba(fg.r, fg.g, fg.b, 0.12)
                };
                paint.ops.push(PaintOp::Rect {
                    rect: RenderRect::new(cx, ctrl_y, wbtn_w, ctrl_h),
                    style: RectStyle {
                        fill: FillStyle::Solid(fill),
                        radii: Radii::uniform(7.0),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            paint.ops.push(PaintOp::Text {
                rect: RenderRect::new(cx, ctrl_y, wbtn_w, ctrl_h),
                payload: TextPayload {
                    text: (*label).to_owned(),
                    font_family: String::new(),
                    font_size: 11.5,
                    font_weight: if selected { 800 } else { 700 },
                    italic: false,
                    color: if selected {
                        ColorF::rgba(on_primary.r, on_primary.g, on_primary.b, 1.0)
                    } else {
                        ColorF::rgba(fg.r, fg.g, fg.b, 1.0)
                    },
                    align: TextAlign::Center,
                    wrap: TextWrap::None,
                    max_lines: 1,
                    ellipsis: false,
                    baseline_mode: TextBaselineMode::CapCentered,
                    single_pua_ink_center: false,
                },
                transform: Mat3::identity(),
            });
            hits.push(HitRegion {
                id: (*id).to_owned(),
                rect: Rect {
                    x: cx,
                    y: ctrl_y,
                    width: wbtn_w,
                    height: ctrl_h,
                },
            });
            cx += wbtn_w
                + if idx + 1 < width_buttons.len() {
                    gap
                } else {
                    swatch_gap
                };
        }

        paint.ops.push(PaintOp::Text {
            rect: RenderRect::new(cx, ctrl_y, readout_w, ctrl_h),
            payload: TextPayload {
                text: format!("{active_width:.0}px"),
                font_family: String::new(),
                font_size: 11.0,
                font_weight: 700,
                italic: false,
                color: ColorF::rgba(fg.r, fg.g, fg.b, 0.78),
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        cx += readout_w + group_gap;

        let fill_label = match fill_mode {
            AnnotationFillMode::Off => "Fill: Off",
            AnnotationFillMode::Semi => "Fill: Semi",
            AnnotationFillMode::Opaque => "Fill: Solid",
        };
        let fill_active = fill_mode != AnnotationFillMode::Off;
        let fill_hovered = self.panel_hover.as_deref() == Some("annotate:fill");
        if fill_active || fill_hovered {
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(cx, ctrl_y, fill_w, ctrl_h),
                style: RectStyle {
                    fill: FillStyle::Solid(if fill_active {
                        ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
                    } else {
                        ColorF::rgba(fg.r, fg.g, fg.b, 0.12)
                    }),
                    radii: Radii::uniform(7.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }
        paint.ops.push(PaintOp::Text {
            rect: RenderRect::new(cx, ctrl_y, fill_w, ctrl_h),
            payload: TextPayload {
                text: fill_label.to_owned(),
                font_family: String::new(),
                font_size: 11.5,
                font_weight: if fill_active { 800 } else { 700 },
                italic: false,
                color: if fill_active {
                    ColorF::rgba(on_primary.r, on_primary.g, on_primary.b, 1.0)
                } else {
                    ColorF::rgba(fg.r, fg.g, fg.b, 1.0)
                },
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        hits.push(HitRegion {
            id: "annotate:fill".to_owned(),
            rect: Rect {
                x: cx,
                y: ctrl_y,
                width: fill_w,
                height: ctrl_h,
            },
        });
        cx += fill_w + swatch_gap;

        let clear_hovered = self.panel_hover.as_deref() == Some("annotate:clear");
        if clear_hovered && has_items {
            paint.ops.push(PaintOp::Rect {
                rect: RenderRect::new(cx, ctrl_y, clear_w, ctrl_h),
                style: RectStyle {
                    fill: FillStyle::Solid(ColorF::rgba(fg.r, fg.g, fg.b, 0.12)),
                    radii: Radii::uniform(7.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }
        paint.ops.push(PaintOp::Text {
            rect: RenderRect::new(cx, ctrl_y, clear_w, ctrl_h),
            payload: TextPayload {
                text: "Clear".to_owned(),
                font_family: String::new(),
                font_size: 11.5,
                font_weight: 700,
                italic: false,
                color: ColorF::rgba(fg.r, fg.g, fg.b, if has_items { 1.0 } else { 0.42 }),
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        hits.push(HitRegion {
            id: "annotate:clear".to_owned(),
            rect: Rect {
                x: cx,
                y: ctrl_y,
                width: clear_w,
                height: ctrl_h,
            },
        });

        let bot_y = bot_bar_y + (bot_bar_h - btn_h) * 0.5;
        for (i, (id, label, tool, enabled)) in buttons.iter().enumerate() {
            let x = bot_bar_x + pad + i as f32 * (btn_w + gap);
            let selected = tool.is_some_and(|t| t == active_tool);
            let hovered = self.panel_hover.as_deref() == Some(*id);
            if selected || (hovered && *enabled) {
                let fill = if selected {
                    ColorF::rgba(primary.r, primary.g, primary.b, 1.0)
                } else {
                    ColorF::rgba(fg.r, fg.g, fg.b, 0.12)
                };
                paint.ops.push(PaintOp::Rect {
                    rect: RenderRect::new(x, bot_y, btn_w, btn_h),
                    style: RectStyle {
                        fill: FillStyle::Solid(fill),
                        radii: Radii::uniform(8.0),
                        ..RectStyle::default()
                    },
                    transform: Mat3::identity(),
                });
            }
            let color = if selected {
                ColorF::rgba(on_primary.r, on_primary.g, on_primary.b, 1.0)
            } else {
                ColorF::rgba(fg.r, fg.g, fg.b, if *enabled { 1.0 } else { 0.42 })
            };
            paint.ops.push(PaintOp::Text {
                rect: RenderRect::new(x, bot_y, btn_w, btn_h),
                payload: TextPayload {
                    text: (*label).to_owned(),
                    font_family: String::new(),
                    font_size: 11.5,
                    font_weight: if selected { 800 } else { 700 },
                    italic: false,
                    color,
                    align: TextAlign::Center,
                    wrap: TextWrap::None,
                    max_lines: 1,
                    ellipsis: false,
                    baseline_mode: TextBaselineMode::CapCentered,
                    single_pua_ink_center: false,
                },
                transform: Mat3::identity(),
            });
            hits.push(HitRegion {
                id: (*id).to_owned(),
                rect: Rect {
                    x,
                    y: bot_y,
                    width: btn_w,
                    height: btn_h,
                },
            });
        }
        RenderedPanel {
            width: w,
            height: h,
            anchor: Anchor::TOP | Anchor::LEFT,
            margins: (0, 0, 0, 0),
            input_rect: None,
            scene: Scene::from_paint_scene(paint),
            hits,
        }
    }
}
