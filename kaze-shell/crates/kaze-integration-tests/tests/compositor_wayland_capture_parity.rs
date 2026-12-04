#![deny(clippy::unwrap_used)]

use std::error::Error;
use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};
use kaze_capture::screenshot_geometry::LogicalRect;
use kaze_capture::screenshot_image::crop_capture;
use kaze_compositors::sway::sway_runtime as sway;
use kaze_wayland::core_wl::output_scale::{
    logical_to_physical_ceil, physical_to_logical, scale_numerator_from_factor,
};

#[test]
fn sway_stream_wayland_scale_and_capture_crop_encode_offline() -> Result<(), Box<dyn Error>> {
    let first = sway::frame(sway::WORKSPACE_EVENT, br#"{"change":"focus"}"#)?;
    let second = sway::frame(sway::GET_INPUTS, br#"[]"#)?;
    let mut stream = first[..5].to_vec();
    assert!(sway::decode(&mut stream)?.is_empty());
    stream.extend_from_slice(&first[5..]);
    stream.extend_from_slice(&second);
    let frames = sway::decode(&mut stream)?;
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].kind, sway::WORKSPACE_EVENT);
    assert_eq!(frames[1].kind, sway::GET_INPUTS);
    assert!(stream.is_empty());

    let numerator = scale_numerator_from_factor(1.5);
    assert_eq!(numerator, 180);
    assert_eq!(logical_to_physical_ceil(80.0, numerator), 120);
    assert_eq!(physical_to_logical(120.0, numerator), 80.0);

    let mut source = RgbaImage::new(8, 6);
    for (x, y, pixel) in source.enumerate_pixels_mut() {
        *pixel = Rgba([x as u8, y as u8, 17, 255]);
    }
    let cropped = crop_capture(
        &source,
        (8, 6),
        LogicalRect {
            x: 2,
            y: 1,
            width: 3,
            height: 4,
        },
    )?;
    assert_eq!(cropped.dimensions(), (3, 4));
    assert_eq!(cropped.get_pixel(0, 0), &Rgba([2, 1, 17, 255]));
    let mut encoded = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(cropped).write_to(&mut encoded, ImageFormat::Png)?;
    assert!(encoded.get_ref().starts_with(b"\x89PNG\r\n\x1a\n"));
    Ok(())
}
