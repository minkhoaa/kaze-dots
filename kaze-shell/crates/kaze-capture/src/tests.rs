use crate::{
    annotation_document::{
        Annotation, AnnotationColor, AnnotationDocument, AnnotationPoint as Point,
        AnnotationRect as Rect, AnnotationTool as Tool,
    },
    annotation_overlay::{AnnotationMode, AnnotationOverlay},
    annotation_raster::{compose_export, BitmapText},
    annotation_view::ViewTransform,
    color_picker_overlay::ColorPickerOverlay,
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
    screenshot_region_overlay::{ConfirmAction, RegionOutcome, ScreenshotRegionOverlay},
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
