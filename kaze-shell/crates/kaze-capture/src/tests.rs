use crate::{
    annotation_document::{
        Annotation, AnnotationColor, AnnotationDocument, AnnotationPoint as Point,
        AnnotationRect as Rect, AnnotationTool as Tool,
    },
    annotation_overlay::{AnnotationMode, AnnotationOverlay},
    annotation_raster::{compose_export, BitmapText},
    annotation_view::ViewTransform,
    color_picker_overlay::{ColorFormat, ColorPickerOutcome, ColorPickerOverlay, PickedColor},
    pointer_cursor_capture::{CapturedCursor, ImageCopySession, SessionEvent, SessionTransport},
    screencopy_capture::{BufferSpec, FrameEvent, FrameTransport, ScreencopyCapture, ShmBuffer},
    screencopy_util::Transform,
    screenshot_backdrop::{apply_screenshot_backdrop, ScreenshotBackdrop},
    screenshot_geometry::LogicalRect,
    screenshot_image::{
        compose_captured_cursor, crop_screenshot_image, encode, FrozenScreenshot, ScreenshotFormat,
        ScreenshotImage,
    },
    screenshot_region_badge::place_region_badge,
    screenshot_region_gesture::OverlayCursorHint,
    screenshot_region_overlay::{
        ConfirmAction, RegionOutcome, RegionOverlayAction, ScreenshotRegionOverlay,
    },
    screenshot_service::{
        compose_global_region, deliver, parse_screenshot_ipc_request, CapturePiece, DeliveryHost,
        OutputOptions,
    },
    toplevel_thumbnail_capture::make_toplevel_thumbnail,
    CaptureError, Result, ScreencopyImage,
};
use image::Rgba;
use kaze_wayland::core_wl::wayland_connection::OutputId;
use std::{
    fs::File,
    io::Write,
    os::unix::fs::FileExt,
    path::Path,
    time::{Duration, Instant},
};

fn solid(w: u32, h: u32, c: [u8; 4]) -> ScreencopyImage {
    ScreencopyImage::from_pixel(w, h, Rgba(c))
}
fn rect(x: i32, y: i32, width: i32, height: i32) -> LogicalRect {
    LogicalRect {
        x,
        y,
        width,
        height,
    }
}
fn spec(width: u32, height: u32, stride: u32, format: u32) -> BufferSpec {
    BufferSpec {
        width,
        height,
        stride,
        format,
    }
}
fn raw(format: [u8; 4]) -> u32 {
    u32::from_le_bytes(format)
}

#[test]
fn formats_stride_y_invert_and_premultiplication() -> Result<()> {
    let cases = [
        (0, [3, 2, 1, 128]),
        (1, [3, 2, 1, 255]),
        (raw(*b"AB24"), [1, 2, 3, 128]),
        (raw(*b"XB24"), [1, 2, 3, 255]),
        (raw(*b"BG24"), [1, 2, 3, 255]),
        (raw(*b"RG24"), [3, 2, 1, 255]),
    ];
    for (format, expected) in cases {
        let frame = spec(1, 2, 8, format).decode(
            &[9, 9, 9, 9, 0, 0, 0, 0, 1, 2, 3, 128, 0, 0, 0, 0],
            true,
            false,
        )?;
        assert_eq!(frame.get_pixel(0, 0).0, expected);
    }
    let premultiplied = spec(1, 1, 4, 0).decode(&[0, 64, 128, 128], false, true)?;
    assert_eq!(premultiplied.get_pixel(0, 0).0, [255, 128, 0, 128]);
    assert!(spec(2, 1, 7, 0).decode(&[0; 7], false, false).is_err());
    assert!(spec(1, 1, 4, 42).decode(&[0; 4], false, false).is_err());
    assert!(spec(1, 2, 4, 0).decode(&[0; 4], false, false).is_err());
    Ok(())
}

#[test]
fn packed_ten_bit_formats() -> Result<()> {
    let rg = (1023_u32 << 20) | (512 << 10);
    for (tag, word, expected) in [
        (*b"AR30", rg | (2 << 30), [255, 128, 0, 170]),
        (*b"XB30", rg, [0, 128, 255, 255]),
        (*b"RA30", (rg << 2) | 1, [255, 128, 0, 85]),
        (*b"BX30", rg << 2, [0, 128, 255, 255]),
    ] {
        let image = spec(1, 1, 4, raw(tag)).decode(&word.to_le_bytes(), false, false)?;
        assert_eq!(image.get_pixel(0, 0).0, expected);
    }
    Ok(())
}

#[test]
fn all_transforms_map_pixels() {
    let source = ScreencopyImage::from_fn(3, 2, |x, y| Rgba([(1 + x + y * 3) as u8, 0, 0, 255]));
    let expected = [
        [1, 2, 3, 4, 5, 6],
        [4, 1, 5, 2, 6, 3],
        [6, 5, 4, 3, 2, 1],
        [3, 6, 2, 5, 1, 4],
        [3, 2, 1, 6, 5, 4],
        [6, 3, 5, 2, 4, 1],
        [4, 5, 6, 1, 2, 3],
        [1, 4, 2, 5, 3, 6],
    ];
    for (i, expected) in expected.into_iter().enumerate() {
        let transform = Transform::from(i as i32);
        let image = transform.apply(source.clone(), false);
        assert_eq!(image.dimensions(), if i % 2 == 0 { (3, 2) } else { (2, 3) });
        assert!(image.pixels().map(|p| p[0]).eq(expected));
    }
    assert_eq!(Transform::Rot90.apply(source, true).get_pixel(0, 0)[0], 1);
}

#[derive(Default)]
struct FbTransport {
    copies: usize,
    format: Option<u32>,
}
impl FrameTransport for FbTransport {
    fn copy(&mut self, buffer: &ShmBuffer) -> Result<()> {
        self.copies += 1;
        self.format = Some(buffer.spec().format);
        let file = File::from(buffer.fd().try_clone_to_owned()?);
        file.write_all_at(&[1, 2, 3, 255], 0)?;
        Ok(())
    }
}
impl SessionTransport for FbTransport {
    fn capture_frame(&mut self, buffer: &ShmBuffer) -> Result<()> {
        self.copy(buffer)
    }
}

#[test]
fn shm_decode_reads_from_offset_zero_and_owns_each_frame() -> Result<()> {
    let buffer = ShmBuffer::allocate(spec(1, 1, 4, 0))?;
    let mut writer = File::from(buffer.fd().try_clone_to_owned()?);
    writer.write_all(&[1, 2, 3, 255])?;
    let first = buffer.decode(false, false)?;
    writer.write_all_at(&[4, 5, 6, 255], 0)?;
    let second = buffer.decode(false, false)?;
    assert_eq!(first.get_pixel(0, 0).0, [3, 2, 1, 255]);
    assert_eq!(second.get_pixel(0, 0).0, [6, 5, 4, 255]);
    assert!(writer.set_len(0).is_err());
    Ok(())
}

#[test]
fn screencopy_negotiation_ready_timeout() -> Result<()> {
    let now = Instant::now();
    let later = now + Duration::from_secs(1);
    for version in [1, 3] {
        let mut transport = FbTransport::default();
        let mut capture = ScreencopyCapture::new(version, later);
        assert!(capture
            .event(FrameEvent::Buffer(spec(1, 1, 4, 0)), &mut transport, now)?
            .is_none());
        assert_eq!(transport.copies, usize::from(version < 3));
        capture.event(FrameEvent::BufferDone, &mut transport, now)?;
        assert_eq!(transport.copies, 1);
        let pixels = capture
            .event(FrameEvent::Ready, &mut transport, now)?
            .expect("captured pixels");
        assert_eq!(pixels.get_pixel(0, 0).0, [3, 2, 1, 255]);
        assert!(capture
            .event(FrameEvent::Failed, &mut transport, now)?
            .is_none());
    }
    let mut capture = ScreencopyCapture::new(3, later);
    assert!(matches!(capture.expire(later), Err(CaptureError::Timeout)));
    assert!(capture
        .event(FrameEvent::Ready, &mut FbTransport::default(), later)?
        .is_none());
    Ok(())
}

#[test]
fn cursor_negotiates_formats_and_tracks_metadata() -> Result<()> {
    let now = Instant::now();
    let mut state = ImageCopySession::new(now + Duration::from_secs(1), true);
    let mut transport = FbTransport::default();
    for event in [
        SessionEvent::Enter,
        SessionEvent::ShmFormat(1),
        SessionEvent::BufferSize(1, 1),
        SessionEvent::ShmFormat(0),
        SessionEvent::Done,
        SessionEvent::Position(-2, 6),
        SessionEvent::Hotspot(1, 0),
        SessionEvent::Transform(Transform::Rot270),
    ] {
        assert!(state.event(event, &mut transport, now)?.is_none());
    }
    assert_eq!(transport.format, Some(0));
    let cursor = state
        .event(SessionEvent::Ready, &mut transport, now)?
        .expect("cursor");
    assert_eq!(cursor.position, (-2, 6));
    assert_eq!(cursor.hotspot, (1, 0));
    assert_eq!(cursor.transform, Transform::Rot270);
    assert!(cursor.visible);
    Ok(())
}

#[test]
fn cursor_composition_and_fractional_crop() -> Result<()> {
    let cursor = CapturedCursor {
        visible: true,
        image: solid(3, 1, [255, 0, 0, 128]),
        position: (0, 2),
        hotspot: (1, 0),
        transform: Transform::Normal,
    };
    let frame = compose_captured_cursor(solid(8, 6, [0, 0, 255, 255]), cursor);
    let cropped = crop_screenshot_image(&frame, (5, 4), rect(1, 1, 2, 2))?;
    assert_eq!(cropped.image.dimensions(), (4, 4));
    assert_eq!(
        cropped.with_cursor(true).get_pixel(0, 1).0,
        [128, 0, 127, 255]
    );
    assert_eq!(
        cropped.with_cursor(false).get_pixel(0, 1).0,
        [0, 0, 255, 255]
    );
    Ok(())
}

#[test]
fn rotated_thumbnail_uses_visual_bounds() -> Result<()> {
    let thumbnail = make_toplevel_thumbnail(
        solid(12, 6, [20, 30, 40, 255]),
        Transform::Rot90,
        Some((3, 8)),
    )?;
    assert_eq!(thumbnail.dimensions(), (3, 6));
    Ok(())
}

#[test]
fn gesture_history_crop_and_numbering() {
    let mut doc = AnnotationDocument::default();
    doc.begin_interaction();
    let id = doc.push(Annotation::new(Tool::Numbering, Point::new(5., 5.)));
    doc.edit(id, |a| a.width = 8.0);
    doc.push(Annotation::new(Tool::Numbering, Point::new(15., 5.)));
    doc.end_interaction();
    doc.set_crop(Some(rect(0, 0, 12, 12).as_rect()));
    assert!(doc.undo());
    assert!(doc.crop().is_none());
    assert!(doc.undo());
    assert!(doc.annotations().is_empty());
    assert!(doc.redo());
    assert_eq!(doc.annotations()[1].text, "2");
    doc.begin_interaction();
    doc.erase(0);
    doc.discard_interaction();
    assert_eq!(doc.annotations()[1].text, "2");
    assert!(doc.redo());
    assert!(doc.crop().is_some());
    doc.erase(0);
    assert_eq!(doc.annotations()[0].text, "1");
}

#[test]
fn raster_stroke_effect_and_crop() -> Result<()> {
    let mut doc = AnnotationDocument::default();
    let mut rectangle = Annotation::new(Tool::Rectangle, Point::new(1., 1.));
    rectangle.points.push(Point::new(10., 10.));
    rectangle.width = 1.0;
    rectangle.fill = AnnotationColor([255, 0, 0, 255]);
    doc.push(rectangle);
    let mut redact = Annotation::new(Tool::Redact, Point::new(4., 4.));
    redact.points.push(Point::new(7., 7.));
    doc.push(redact);
    doc.set_crop(Some(rect(1, 1, 10, 10).as_rect()));
    let image = compose_export(
        Some(&solid(24, 24, [255; 4])),
        (12., 12.),
        &doc,
        &BitmapText,
    )?;
    assert_eq!(image.dimensions(), (20, 20));
    assert_eq!(image.get_pixel(5, 5).0, [255, 0, 0, 255]);
    assert_eq!(image.get_pixel(8, 8).0, [0, 0, 0, 255]);
    let background =
        ScreencopyImage::from_fn(12, 12, |x, y| Rgba([((x + y) % 2 * 255) as u8, 0, 0, 255]));
    for tool in [Tool::Pixelate, Tool::Blur] {
        let mut doc = AnnotationDocument::default();
        let mut stroke = Annotation::new(tool, Point::new(2., 2.));
        stroke.width = 4.;
        stroke.points.push(Point::new(9., 9.));
        doc.push(stroke);
        let processed = compose_export(Some(&background), (12., 12.), &doc, &BitmapText)?;
        assert!((32..224).contains(&processed.get_pixel(5, 5)[0]));
        assert_eq!(processed.get_pixel(11, 0), background.get_pixel(11, 0));
    }
    Ok(())
}

#[test]
fn zoom_anchor_and_editor_draw() {
    let viewport = rect(0, 0, 100, 100).as_rect();
    let anchor = Point::new(20., 40.);
    let view = ViewTransform::default().zoom_at(viewport, anchor, 2.0);
    assert_eq!(view.canvas_to_surface(viewport, anchor), anchor);
    let mut editor = AnnotationOverlay::new(AnnotationMode::Live, (50., 50.), None, viewport);
    editor.tools.tool = Tool::Arrow;
    editor.press(anchor, false);
    editor.motion(Point::new(80., 40.), true);
    editor.release();
    assert_eq!(
        editor.document.annotations()[0].points,
        [Point::new(10., 20.), Point::new(40., 20.)]
    );
    assert!(editor.document.undo());
    assert!(editor.document.annotations().is_empty());
}

#[test]
fn region_gesture_and_badge() {
    let mut overlay = ScreenshotRegionOverlay::new(rect(-100, 0, 200, 100), None, true, false);
    let output = OutputId(1);
    assert!(overlay
        .press(Point::new(-20., 20.), output, false, false, false)
        .is_none());
    overlay.motion(Point::new(50., 60.));
    assert!(overlay.release().is_none());
    let selection = rect(-20, 20, 70, 40);
    assert_eq!(overlay.valid_selection(), Some(selection));
    assert_eq!(
        place_region_badge(
            (200., 100.),
            Rect {
                x: 80.,
                ..selection.as_rect()
            },
            (30., 8.)
        ),
        Point::new(80., 4.)
    );
    assert!(overlay
        .press(Point::new(15., 40.), output, false, true, true)
        .is_none());
    overlay.motion(Point::new(200., 200.));
    overlay.release();
    assert_eq!(
        overlay.confirm(ConfirmAction::ForceClipboard),
        Some(RegionOutcome::Selected(
            rect(30, 60, 70, 40),
            ConfirmAction::ForceClipboard
        ))
    );
}

#[test]
fn mixed_density_composite_and_color_picker() -> Result<()> {
    let left = ScreenshotImage {
        image: solid(2, 2, [1, 2, 3, 255]),
        ..Default::default()
    };
    let right = ScreenshotImage {
        image: solid(3, 3, [255, 0, 0, 255]),
        ..Default::default()
    };
    let stitched = compose_global_region(
        rect(-2, 0, 4, 2),
        vec![
            CapturePiece {
                rect: rect(-2, 0, 2, 2),
                scale: (1., 1.),
                frame: left,
            },
            CapturePiece {
                rect: rect(0, 0, 2, 2),
                scale: (1.5, 1.5),
                frame: right,
            },
        ],
        false,
    )?;
    assert_eq!(stitched.image.dimensions(), (6, 3));
    let output = OutputId(5);
    let mut picker = ColorPickerOverlay::new(
        vec![FrozenScreenshot {
            output,
            image: stitched,
        }],
        None,
    );
    picker.aim(output, Point::new(0., 1.), (4, 2));
    assert_eq!(picker.current_color().expect("left pixel").hex(), "#010203");
    picker.nudge(1, 0, true);
    let color = picker.confirm().expect("right pixel");
    assert_eq!(color.rgb(), "rgb(255, 0, 0)");
    assert_eq!(color.hsl(), "hsl(0, 100%, 50%)");
    Ok(())
}

#[test]
fn backdrop_and_image_encoders() -> Result<()> {
    let source = solid(10, 10, [0, 255, 0, 255]);
    let backdrop = ScreenshotBackdrop {
        gradient: None,
        corner_radius: 4,
        padding: 2,
        shadow: None,
    };
    let result = apply_screenshot_backdrop(&source, &backdrop)?;
    assert_eq!(result.dimensions(), (14, 14));
    assert_eq!(result.get_pixel(2, 2)[3], 0);
    assert_eq!(result.get_pixel(5, 5).0, [0, 255, 0, 255]);
    for format in [ScreenshotFormat::Png, ScreenshotFormat::Jpeg] {
        let mut bytes = Vec::new();
        encode(&result, format, 80, &mut bytes)?;
        let decoded = image::load_from_memory(&bytes)?.into_rgba8();
        assert_eq!(decoded.dimensions(), (14, 14));
        if format == ScreenshotFormat::Png {
            assert_eq!(decoded, result);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Host {
    clipboard: Vec<u8>,
    piped: Vec<u8>,
}
impl DeliveryHost for Host {
    fn copy(&mut self, mime: &str, bytes: &[u8]) -> Result<()> {
        assert_eq!(mime, "image/png");
        self.clipboard = bytes.to_vec();
        Ok(())
    }
    fn pipe(&mut self, command: &str, png: Vec<u8>, path: Option<&Path>) -> Result<()> {
        assert_eq!(command, "test sink");
        assert!(path.is_some());
        self.piped = png;
        Ok(())
    }
    fn saved(&mut self, path: &Path) {
        assert!(path.is_file());
    }
    fn error(&mut self, error: &CaptureError) {
        panic!("{error}");
    }
    fn capture_sound(&mut self) {}
}

#[test]
fn ipc_and_mixed_format_delivery_never_overwrite() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let options = OutputOptions {
        directory: temp.path().into(),
        ..Default::default()
    };
    let request=parse_screenshot_ipc_request("--format jpg --quality=85 --copy-to-clipboard --pipe-to-command --pipe-command 'test sink' DP-1",options,None)?;
    assert_eq!(request.target, "DP-1");
    assert!(parse_screenshot_ipc_request(
        "--annotate --no-annotate",
        OutputOptions::default(),
        None
    )
    .is_err());
    let mut host = Host::default();
    let image = solid(2, 2, [255; 4]);
    let first = deliver(&mut host, image.clone(), &request.options, "fullscreen", 0)?
        .saved
        .expect("saved");
    let second = deliver(&mut host, image, &request.options, "fullscreen", 0)?
        .saved
        .expect("saved again");
    assert_ne!(first, second);
    assert!(std::fs::read(first)?.starts_with(&[255, 216]));
    assert_eq!(host.clipboard, host.piped);
    assert_eq!(image::guess_format(&host.piped)?, image::ImageFormat::Png);
    Ok(())
}

#[test]
fn region_overlay_multi_output_paint_cursor_hints_and_inputs() -> Result<()> {
    let left_out = rect(0, 0, 200, 120);
    let right_out = rect(200, 0, 200, 120);
    let desktop = rect(0, 0, 400, 120);
    let mut overlay = ScreenshotRegionOverlay::new(desktop, None, true, false);
    assert!(overlay.is_active());
    assert_eq!(
        overlay.cursor_hint_in_output(left_out, Point::new(10., 10.), false, false),
        OverlayCursorHint::Crosshair
    );

    assert!(overlay
        .press_in_output(
            OutputId(1),
            left_out,
            Point::new(150., 20.),
            false,
            false,
            false
        )
        .is_none());
    overlay.motion_in_output(right_out, Point::new(40., 80.));
    assert!(overlay.release().is_none());
    assert!(overlay.confirming());
    assert_eq!(overlay.valid_selection(), Some(rect(150, 20, 90, 60)));

    assert_eq!(
        overlay.cursor_hint_in_output(left_out, Point::new(150., 20.), false, false),
        OverlayCursorHint::NwseResize
    );
    assert_eq!(
        overlay.cursor_hint_in_output(left_out, Point::new(180., 20.), false, false),
        OverlayCursorHint::NsResize
    );
    assert_eq!(
        overlay.cursor_hint_in_output(right_out, Point::new(40., 50.), false, false),
        OverlayCursorHint::EwResize
    );
    assert_eq!(
        overlay.cursor_hint_in_output(left_out, Point::new(180., 50.), false, false),
        OverlayCursorHint::Move
    );

    let (painted_left, layout_left) = overlay.paint_output(left_out, 1.0, None, true, None)?;
    assert_eq!(painted_left.dimensions(), (200, 120));
    assert_eq!(painted_left.get_pixel(5, 5)[3], 140);
    assert_eq!(painted_left.get_pixel(180, 50)[3], 0);
    assert!(layout_left.dimension_badge.is_some());
    assert_eq!(layout_left.action_hits.len(), 8);
    assert!(layout_left
        .action_hits
        .iter()
        .all(|h| h.rect.x >= 0.0 && h.rect.right() <= f64::from(left_out.width)));
    assert!(layout_left
        .action_hits
        .iter()
        .any(|h| h.action == RegionOverlayAction::Confirm(ConfirmAction::Annotate)));
    assert!(layout_left
        .action_hits
        .iter()
        .any(|h| h.action == RegionOverlayAction::Confirm(ConfirmAction::Pin)));
    assert!(layout_left
        .action_hits
        .iter()
        .any(|h| h.action == RegionOverlayAction::Confirm(ConfirmAction::Ocr)));
    assert!(layout_left
        .action_hits
        .iter()
        .any(|h| h.action == RegionOverlayAction::Confirm(ConfirmAction::Qr)));

    let copy_hit = layout_left
        .action_hits
        .iter()
        .find(|hit| hit.action == RegionOverlayAction::Confirm(ConfirmAction::ForceClipboard))
        .expect("copy hit");
    let center = Point::new(
        copy_hit.rect.x + copy_hit.rect.width * 0.5,
        copy_hit.rect.y + copy_hit.rect.height * 0.5,
    );
    assert_eq!(
        overlay.press_in_output(OutputId(1), left_out, center, false, false, false),
        Some(RegionOutcome::Selected(
            rect(150, 20, 90, 60),
            ConfirmAction::ForceClipboard
        ))
    );
    assert!(!overlay.is_active());

    let mut key_overlay = ScreenshotRegionOverlay::new(desktop, None, true, false);
    assert!(key_overlay.handle_key("a", true, false).is_none());
    assert_eq!(key_overlay.valid_selection(), Some(desktop));
    assert_eq!(
        key_overlay.handle_key("Return", false, false),
        Some(RegionOutcome::Selected(desktop, ConfirmAction::Default))
    );

    let mut edit_overlay =
        ScreenshotRegionOverlay::new(desktop, Some(rect(20, 20, 50, 40)), true, false);
    assert_eq!(
        edit_overlay.handle_key_with_modifiers("ArrowRight", false, false, false),
        (None, true)
    );
    assert_eq!(edit_overlay.valid_selection(), Some(rect(21, 20, 50, 40)));
    assert_eq!(
        edit_overlay.handle_key_with_modifiers("ArrowDown", false, true, false),
        (None, true)
    );
    assert_eq!(edit_overlay.valid_selection(), Some(rect(21, 30, 50, 40)));
    assert_eq!(
        edit_overlay.handle_key_with_modifiers("ArrowRight", true, true, false),
        (None, true)
    );
    assert_eq!(edit_overlay.valid_selection(), Some(rect(21, 30, 60, 40)));
    assert_eq!(
        edit_overlay.handle_key_with_modifiers("ArrowUp", true, false, false),
        (None, true)
    );
    assert_eq!(edit_overlay.valid_selection(), Some(rect(21, 30, 60, 39)));
    assert_eq!(
        edit_overlay.handle_key_with_modifiers("BackSpace", false, false, false),
        (None, true)
    );
    assert_eq!(edit_overlay.valid_selection(), None);
    assert_eq!(
        edit_overlay.handle_key_with_modifiers("a", true, false, false),
        (None, true)
    );
    assert_eq!(edit_overlay.valid_selection(), Some(desktop));
    assert_eq!(
        edit_overlay.handle_key_with_modifiers("a", false, false, false),
        (
            Some(RegionOutcome::Selected(desktop, ConfirmAction::Annotate)),
            true
        )
    );

    let mut ocr_overlay =
        ScreenshotRegionOverlay::new(desktop, Some(rect(10, 10, 30, 20)), true, false);
    assert_eq!(
        ocr_overlay.handle_key_with_modifiers("o", false, false, false),
        (
            Some(RegionOutcome::Selected(
                rect(10, 10, 30, 20),
                ConfirmAction::Ocr
            )),
            true
        )
    );
    Ok(())
}

#[test]
fn color_picker_overlay_loupe_paint_zoom_nudge_and_inputs() {
    let out1 = OutputId(10);
    let out2 = OutputId(20);
    let frame1 = ScreencopyImage::from_fn(240, 180, |x, _| {
        if x < 120 {
            Rgba([220, 40, 60, 255])
        } else {
            Rgba([40, 180, 240, 255])
        }
    });
    let frame2 = solid(240, 180, [30, 200, 90, 255]);
    let mut picker = ColorPickerOverlay::new(
        vec![
            FrozenScreenshot {
                output: out1,
                image: ScreenshotImage {
                    image: frame1,
                    ..Default::default()
                },
            },
            FrozenScreenshot {
                output: out2,
                image: ScreenshotImage {
                    image: frame2,
                    ..Default::default()
                },
            },
        ],
        Some(out1),
    );
    assert!(picker.is_active());
    assert_eq!(picker.active_output(), Some(out1));
    assert_eq!(picker.outputs(), vec![out1, out2]);
    assert_eq!(picker.cursor_hint(), OverlayCursorHint::Crosshair);
    assert_eq!(picker.zoom_size(), 15);
    assert!(picker.handle_scroll(-1.0));
    assert_eq!(picker.zoom_size(), 11);

    assert!(picker.handle_pointer_motion(out1, Point::new(40.0, 90.0), (240, 180)));
    assert_eq!(
        picker.current_color(),
        Some(PickedColor {
            r: 220,
            g: 40,
            b: 60
        })
    );
    let loupe = picker.loupe_image().expect("loupe");
    assert_eq!(loupe.dimensions(), (11, 11));
    let painted = picker
        .paint_output(out1, (240, 180), 1.0)
        .expect("painted picker");
    assert_eq!(painted.dimensions(), (240, 180));
    assert!(picker.loupe_layout(out1, (240, 180)).is_some());
    assert_eq!(picker.format(), ColorFormat::Hex);
    assert!(picker.handle_key("Tab", false).is_none());
    assert_eq!(picker.format(), ColorFormat::Rgb);
    assert!(picker.handle_key("4", false).is_none());
    assert_eq!(picker.format(), ColorFormat::Oklch);
    assert!(picker.handle_key("ISO_Left_Tab", false).is_none());
    assert_eq!(picker.format(), ColorFormat::Hsl);
    assert!(picker.handle_key("1", false).is_none());
    assert_eq!(picker.format(), ColorFormat::Hex);
    assert_eq!(
        PickedColor { r: 0, g: 0, b: 0 }.oklch(),
        "oklch(0.0% 0.0000 0.0)"
    );
    assert_eq!(
        PickedColor {
            r: 255,
            g: 255,
            b: 255
        }
        .oklch(),
        "oklch(100.0% 0.0000 0.0)"
    );
    assert_eq!(
        PickedColor {
            r: 128,
            g: 128,
            b: 128
        }
        .oklch(),
        "oklch(60.0% 0.0000 0.0)"
    );
    assert_eq!(
        PickedColor { r: 255, g: 0, b: 0 }.oklch(),
        "oklch(62.8% 0.2577 29.2)"
    );
    assert_eq!(
        PickedColor { r: 0, g: 255, b: 0 }.oklch(),
        "oklch(86.6% 0.2948 142.5)"
    );
    assert_eq!(
        PickedColor { r: 0, g: 0, b: 255 }.oklch(),
        "oklch(45.2% 0.3132 264.1)"
    );

    assert!(picker.handle_key("Right", true).is_none());
    assert_eq!(picker.sample_pixel(), Some((out1, 50, 90)));
    assert_eq!(
        picker.handle_pointer_press(out2, Point::new(100.0, 100.0), (240, 180), false),
        Some(ColorPickerOutcome::Picked(PickedColor {
            r: 30,
            g: 200,
            b: 90
        }))
    );
    assert!(!picker.is_active());
}

#[test]
fn screencopy_v3_and_image_copy_negotiate_preferred_and_ten_bit_formats() -> Result<()> {
    let now = Instant::now();
    let later = now + Duration::from_secs(1);

    let mut transport = FbTransport::default();
    let mut cap = ScreencopyCapture::new(3, later);
    cap.event(FrameEvent::Buffer(spec(1, 1, 4, 1)), &mut transport, now)?;
    cap.event(FrameEvent::Buffer(spec(1, 1, 4, 0)), &mut transport, now)?;
    cap.event(
        FrameEvent::Buffer(spec(1, 1, 2, raw(*b"RG16"))),
        &mut transport,
        now,
    )?;
    cap.event(FrameEvent::BufferDone, &mut transport, now)?;
    assert_eq!(transport.format, Some(0));

    let mut unsupported_cap = ScreencopyCapture::new(3, later);
    let mut unsupported_transport = FbTransport::default();
    unsupported_cap.event(
        FrameEvent::Buffer(spec(1, 1, 2, raw(*b"RG16"))),
        &mut unsupported_transport,
        now,
    )?;
    assert!(matches!(
        unsupported_cap.event(FrameEvent::BufferDone, &mut unsupported_transport, now),
        Err(CaptureError::Format(_))
    ));

    let mut hdr_session = ImageCopySession::new(later, false);
    let mut hdr_transport = FbTransport::default();
    hdr_session.event(SessionEvent::BufferSize(1, 1), &mut hdr_transport, now)?;
    hdr_session.event(
        SessionEvent::ShmFormat(raw(*b"XB30")),
        &mut hdr_transport,
        now,
    )?;
    hdr_session.event(
        SessionEvent::ShmFormat(raw(*b"AR30")),
        &mut hdr_transport,
        now,
    )?;
    hdr_session.event(SessionEvent::Done, &mut hdr_transport, now)?;
    assert_eq!(hdr_transport.format, Some(raw(*b"AR30")));

    let mut rgb24_session = ImageCopySession::new(later, false);
    let mut rgb24_transport = FbTransport::default();
    rgb24_session.event(SessionEvent::BufferSize(2, 1), &mut rgb24_transport, now)?;
    rgb24_session.event(
        SessionEvent::ShmFormat(raw(*b"BG24")),
        &mut rgb24_transport,
        now,
    )?;
    rgb24_session.event(SessionEvent::Done, &mut rgb24_transport, now)?;
    assert_eq!(rgb24_transport.format, Some(raw(*b"BG24")));
    Ok(())
}

#[test]
fn backdrop_nan_annotation_bounds_and_save_only_delivery_are_safe() -> Result<()> {
    let source = solid(8, 8, [10, 20, 30, 255]);
    let backdrop = ScreenshotBackdrop {
        gradient: Some(([255, 0, 0, 255], [0, 0, 255, 255], f32::NAN)),
        padding: 4,
        corner_radius: 2,
        shadow: Some(crate::screenshot_backdrop::BackdropShadow {
            color: [0, 0, 0, 255],
            opacity: f32::NAN,
            blur: 4,
            offset: (1, 1),
        }),
    };
    let rendered = apply_screenshot_backdrop(&source, &backdrop)?;
    assert_eq!(rendered.get_pixel(0, 0)[3], 255);

    let mut doc = AnnotationDocument::default();
    let mut brush = Annotation::new(Tool::Brush, Point::new(0.1, 0.1));
    brush.width = 3.0;
    brush
        .points
        .push(Point::new(11.999_999_999_999, 11.999_999_999_999));
    brush.points.push(Point::new(-2.0, 14.0));
    doc.push(brush);
    let exported = compose_export(
        Some(&solid(12, 12, [255; 4])),
        (12.0, 12.0),
        &doc,
        &BitmapText,
    )?;
    assert_eq!(exported.dimensions(), (12, 12));

    let mut img = solid(12, 12, [0, 0, 0, 255]);
    crate::annotation_raster::fill_rounded_rect(
        &mut img,
        Rect {
            x: 0.0,
            y: 0.0,
            width: f64::NAN,
            height: f64::NAN,
        },
        f64::NAN,
        Rgba([255, 255, 255, 255]),
    );
    crate::annotation_raster::stroke_rect(
        &mut img,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 8.0,
            height: 8.0,
        },
        f64::NAN,
        Rgba([255, 255, 255, 255]),
    );
    crate::annotation_raster::fill_rect_alpha(
        &mut img,
        Rect {
            x: 0.0,
            y: 0.0,
            width: f64::INFINITY,
            height: 4.0,
        },
        Rgba([255, 255, 255, 255]),
    );
    crate::annotation_raster::draw_bitmap_text(
        &mut img,
        "HI",
        0.0,
        0.0,
        f64::INFINITY,
        Rgba([255, 255, 255, 255]),
    );
    assert_eq!(img.get_pixel(0, 0).0, [0, 0, 0, 255]);

    let temp = tempfile::tempdir()?;
    let explicit = temp.path().join("nested").join("exact-output.png");
    let options = OutputOptions {
        save_to_file: true,
        save_only_path: Some(explicit.clone()),
        ..Default::default()
    };
    let mut host = Host::default();
    let report = deliver(
        &mut host,
        solid(4, 4, [9, 8, 7, 255]),
        &options,
        "region",
        0,
    )?;
    assert_eq!(report.saved.as_deref(), Some(explicit.as_path()));
    assert!(explicit.is_file());

    let bomb_path = temp.path().join("bomb.png");
    let mut bomb = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(17);
    ihdr.extend_from_slice(b"IHDR");
    ihdr.extend_from_slice(&32_768u32.to_be_bytes());
    ihdr.extend_from_slice(&32_768u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let crc = |data: &[u8]| -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 == 1 {
                    (c >> 1) ^ 0xedb8_8320
                } else {
                    c >> 1
                };
            }
        }
        !c
    };
    bomb.extend_from_slice(&13u32.to_be_bytes());
    bomb.extend_from_slice(&ihdr);
    bomb.extend_from_slice(&crc(&ihdr).to_be_bytes());
    bomb.extend_from_slice(&0u32.to_be_bytes());
    bomb.extend_from_slice(b"IEND");
    bomb.extend_from_slice(&crc(b"IEND").to_be_bytes());
    std::fs::write(&bomb_path, &bomb)?;
    struct DummyBackend;
    impl crate::screenshot_capture::CaptureBackend for DummyBackend {
        fn available(&self) -> bool {
            false
        }
        fn cursor_available(&self) -> bool {
            false
        }
        fn output_frame(
            &mut self,
            _: OutputId,
            _: Option<LogicalRect>,
            _: bool,
            _: Instant,
        ) -> Result<ScreencopyImage> {
            Err(CaptureError::Unavailable)
        }
        fn cursor_frame(&mut self, _: OutputId, _: Instant) -> Result<CapturedCursor> {
            Err(CaptureError::Unavailable)
        }
        fn toplevel_frame(&mut self, _: &str, _: Instant) -> Result<ScreencopyImage> {
            Err(CaptureError::Unavailable)
        }
    }
    let service = crate::screenshot_service::ScreenshotService::new(DummyBackend, Host::default());
    assert!(service
        .open_file(&bomb_path, OutputOptions::default())
        .is_err());

    #[cfg(unix)]
    {
        let fifo_path = temp.path().join("shot.fifo");
        let c_fifo =
            std::ffi::CString::new(fifo_path.to_str().expect("fifo utf8")).expect("fifo cstring");
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(service
            .open_file(&fifo_path, OutputOptions::default())
            .is_err());
    }

    crate::annotation_raster::draw_bitmap_text(
        &mut img,
        "HI",
        4_294_967_296.0,
        0.0,
        1.0e308,
        Rgba([255, 255, 255, 255]),
    );
    assert_eq!(img.get_pixel(0, 0).0, [0, 0, 0, 255]);
    assert_eq!(
        crate::screenshot_geometry::device_bounds(f64::NAN, 10.0, 1.0, 100),
        (0, 0)
    );
    assert_eq!(
        crate::screenshot_geometry::device_bounds(-2.0, -10.0, -1.0, 100),
        (0, 0)
    );
    assert!(compose_global_region(
        rect(0, 0, 10, 10),
        vec![CapturePiece {
            rect: rect(0, 0, 10, 10),
            scale: (1.0, 1.0),
            frame: ScreenshotImage::default(),
        }],
        false,
    )
    .is_err());

    let bad_view = ViewTransform {
        zoom: f64::NAN,
        pan: Point::new(f64::NAN, f64::INFINITY),
    };
    let clamped = bad_view.clamp_pan(
        Rect {
            x: 0.0,
            y: 0.0,
            width: -10.0,
            height: 0.0,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: -5.0,
            height: f64::NAN,
        },
    );
    assert!(clamped.zoom.is_finite() && clamped.pan.finite());

    let neg_editor = AnnotationOverlay::new(
        AnnotationMode::Live,
        (-10.0, f64::NAN),
        None,
        Rect {
            x: 0.0,
            y: 0.0,
            width: -10.0,
            height: -10.0,
        },
    );
    assert_eq!(neg_editor.display_rect().width, 0.0);

    let mut resize_drag_editor = AnnotationOverlay::new(
        AnnotationMode::Live,
        (20.0, 20.0),
        None,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 20.0,
            height: 20.0,
        },
    );
    resize_drag_editor.press(Point::new(5.0, 5.0), false);
    resize_drag_editor.resize(Rect {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    });
    resize_drag_editor.motion(Point::new(10.0, 10.0), true);
    assert!(resize_drag_editor
        .document
        .annotations()
        .iter()
        .all(|a| a.points.iter().all(|p| p.finite())));

    let drag = crate::screenshot_region_gesture::RegionDrag {
        mode: crate::screenshot_region_gesture::DragMode::Move,
        start: Point::new(0.0, 0.0),
        original: rect(1, 1, 5, 5).as_rect(),
    };
    assert_eq!(
        drag.update(
            Point::new(5.0, 5.0),
            Rect {
                x: 0.0,
                y: 0.0,
                width: -10.0,
                height: 10.0,
            },
        ),
        rect(1, 1, 5, 5).as_rect()
    );

    let huge_bg = solid(4, 4, [1, 2, 3, 255]);
    let overlay = ScreenshotRegionOverlay::new(rect(0, 0, 100, 100), None, true, false);
    assert!(overlay
        .paint_output(
            rect(0, 0, 50_000, 50_000),
            16.0,
            Some(&huge_bg),
            false,
            None
        )
        .is_err());
    let picker = ColorPickerOverlay::new(
        vec![FrozenScreenshot {
            output: OutputId(1),
            image: ScreenshotImage {
                image: huge_bg,
                ..Default::default()
            },
        }],
        Some(OutputId(1)),
    );
    assert!(picker
        .paint_output(OutputId(1), (50_000, 50_000), 16.0)
        .is_none());
    Ok(())
}

#[test]
fn region_action_rows_keep_labels_and_input_aligned_on_narrow_outputs() {
    use crate::annotation_document::AnnotationPoint;
    use crate::annotation_raster::measure_bitmap_text;
    let labels = [
        "COPY", "SAVE", "ANNOTATE", "PIN", "OCR", "QR", "CONFIRM", "CANCEL",
    ];
    for (width, height, rows) in [
        (1920, 1080, false),
        (560, 480, false),
        (426, 480, true),
        (320, 480, true),
        (280, 480, true),
        (240, 480, true),
    ] {
        let output = LogicalRect {
            x: -80,
            y: 40,
            width,
            height,
        };
        let selection = LogicalRect {
            x: output.x + width / 4,
            y: output.y + height / 4,
            width: width / 2,
            height: height / 2,
        };
        let overlay = ScreenshotRegionOverlay::new(output, Some(selection), true, false);
        let layout = overlay.layout_for_output(output);
        let toolbar = layout.action_bar_bounds().expect("visible toolbar");
        assert_eq!(layout.action_hits.len(), labels.len());
        assert_eq!(toolbar.height > 42.0, rows);
        let side_margin = if rows { 7.99 } else { 7.50 };
        assert!(
            toolbar.x >= side_margin
                && toolbar.y >= 1.99
                && toolbar.right() <= f64::from(width) - side_margin
                && toolbar.bottom() <= f64::from(height) - if rows { 1.99 } else { 17.99 },
            "{width}x{height}: {toolbar:?}"
        );
        if rows {
            let sel = layout.local_selection.expect("painted selection");
            let handle = AnnotationPoint::new(sel.x + sel.width * 0.5, sel.bottom());
            assert_eq!(overlay.hit_test_action(output, handle), None);
            assert_eq!(
                overlay.cursor_hint_in_output(output, handle, false, false),
                OverlayCursorHint::NsResize
            );
            assert!(toolbar.bottom() <= sel.y || toolbar.y >= sel.bottom());
        }
        for (index, (hit, label)) in layout.action_hits.iter().zip(labels).enumerate() {
            let r = hit.rect;
            assert_eq!(r.height, 30.0);
            assert!(
                r.width >= measure_bitmap_text(label, 12.0).0 + 1.99,
                "{label} on {width}px output: {r:?}"
            );
            assert!(
                toolbar.contains(AnnotationPoint::new(r.x, r.y))
                    && toolbar.contains(AnnotationPoint::new(r.right(), r.bottom()))
            );
            let center = AnnotationPoint::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
            assert_eq!(overlay.hit_test_action(output, center), Some(hit.action));
            assert_eq!(
                overlay.cursor_hint_in_output(output, center, false, false),
                OverlayCursorHint::Default
            );
            for other in &layout.action_hits[index + 1..] {
                let q = other.rect;
                assert!(
                    r.right() <= q.x || q.right() <= r.x || r.bottom() <= q.y || q.bottom() <= r.y
                );
            }
        }
        assert_eq!(
            overlay.hit_test_action(
                output,
                AnnotationPoint::new(toolbar.x + 1.0, toolbar.y + 1.0)
            ),
            None,
            "toolbar background must not act as a button"
        );
        let (_raster, painted) = overlay
            .paint_output(output, 1.25, None, true, None)
            .expect("synthetic bitmap");
        assert_eq!(painted.action_hits, layout.action_hits);
    }
}
