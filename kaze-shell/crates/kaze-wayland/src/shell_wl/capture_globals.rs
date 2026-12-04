pub use wayland_client;
pub use wayland_protocols::ext::{foreign_toplevel_list, image_capture_source, image_copy_capture};
pub use wayland_protocols_wlr::screencopy;

use wayland_protocols::ext::{
    image_capture_source::v1::client::{
        ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;

super::global_group!(ScreencopyGlobals {
    manager: ZwlrScreencopyManagerV1 => 1..=3, ZwlrScreencopyManagerV1::destroy;
});

super::global_group!(ImageCaptureGlobals {
    copy_capture_manager: ExtImageCopyCaptureManagerV1 => 1..=1, ExtImageCopyCaptureManagerV1::destroy;
    output_source_manager: ExtOutputImageCaptureSourceManagerV1 => 1..=1, ExtOutputImageCaptureSourceManagerV1::destroy;
    foreign_toplevel_source_manager: ExtForeignToplevelImageCaptureSourceManagerV1 => 1..=1, ExtForeignToplevelImageCaptureSourceManagerV1::destroy;
});
