use image::{DynamicImage, ImageReader, Limits, RgbaImage};
use kaze_core::Color;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;

const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;

pub fn validate_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > MAX_IMAGE_DIMENSION
        || height > MAX_IMAGE_DIMENSION
        || u64::from(width) * u64::from(height) * 4 > MAX_IMAGE_BYTES
    {
        return Err(format!(
            "unsupported wallpaper dimensions: {width}×{height}"
        ));
    }
    Ok(())
}

pub fn solid_color(path: &Path) -> Result<Option<Color>, String> {
    let Some(value) = path.to_str().and_then(|path| path.strip_prefix("color:")) else {
        return Ok(None);
    };
    let Some(hex) = value.strip_prefix('#') else {
        return Err("wallpaper color must use color:#RRGGBB".into());
    };
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("wallpaper color must use color:#RRGGBB".into());
    }
    Ok(Color::from_hex(value))
}

fn is_heif(path: &Path) -> Result<bool, String> {
    let mut file =
        File::open(path).map_err(|e| format!("failed opening {}: {e}", path.display()))?;
    let mut file_header = [0; 512];
    let size = file
        .read(&mut file_header)
        .map_err(|e| format!("failed inspecting {}: {e}", path.display()))?;
    if size < 16 || &file_header[4..8] != b"ftyp" {
        return Ok(false);
    }
    let [a, b, c, d, ..] = file_header;
    let ftyp_size = u32::from_be_bytes([a, b, c, d]);
    let (brand_offset, compatible_offset, ftyp_size) = if ftyp_size == 1 {
        if size < 24 {
            return Ok(false);
        }
        let extended = u64::from_be_bytes(
            file_header[8..16]
                .try_into()
                .map_err(|e| format!("invalid HEIF size: {e}"))?,
        );
        (16, 24, extended)
    } else {
        (8, 16, u64::from(ftyp_size))
    };
    let ftyp_size = ftyp_size.min(size as u64) as usize;
    if ftyp_size < compatible_offset {
        return Ok(false);
    }
    let supported = |brand: &[u8]| {
        matches!(
            brand,
            b"avif"
                | b"avis"
                | b"mif1"
                | b"msf1"
                | b"heic"
                | b"heim"
                | b"heis"
                | b"heix"
                | b"hevc"
                | b"hevm"
                | b"hevs"
                | b"hevx"
        )
    };
    Ok(supported(&file_header[brand_offset..brand_offset + 4])
        || file_header[compatible_offset..ftyp_size]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|brand| supported(brand)))
}

fn regular_image_reader(path: &Path) -> Result<ImageReader<BufReader<File>>, String> {
    let mut reader = ImageReader::open(path)
        .map_err(|e| format!("failed opening {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("failed inspecting {}: {e}", path.display()))?;
    let mut limits = Limits::default();
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_BYTES);
    reader.limits(limits);
    Ok(reader)
}

pub fn validate(path: &Path) -> Result<(), String> {
    if solid_color(path)?.is_some() {
        return Ok(());
    }
    if !path.is_file() {
        return Err(format!("wallpaper file not found: {}", path.display()));
    }
    if is_heif(path)? {
        // Actual decoding is deferred to the wallpaper worker, including the
        // optional system codec lookup and any container validation errors.
        return Ok(());
    }
    let (width, height) = regular_image_reader(path)?
        .into_dimensions()
        .map_err(|e| format!("invalid image {}: {e}", path.display()))?;
    validate_dimensions(width, height)
}

pub fn decode(path: &Path) -> Result<DynamicImage, String> {
    let decoded = (|| {
        let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES {
            return Err("wallpaper must be a regular image file within the size limit".into());
        }
        if is_heif(path)? {
            return heif::decode(path).map(DynamicImage::ImageRgba8);
        }
        regular_image_reader(path)?
            .decode()
            .map_err(|e| e.to_string())
    })();
    decoded.map_err(|err| format!("failed decoding {}: {err}", path.display()))
}

// Keep the JPEG, PNG, and WebP paths independent of the optional libheif runtime.
mod heif {
    use super::*;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::ptr::{self, NonNull};

    #[repr(C)]
    struct HeifError {
        code: c_int,
        subcode: c_int,
        message: *const c_char,
    }

    impl HeifError {
        fn check(self) -> Result<(), String> {
            if self.code == 0 {
                return Ok(());
            }
            if self.message.is_null() {
                return Err(format!("libheif error {}:{}", self.code, self.subcode));
            }
            // SAFETY: libheif returns a NUL-terminated error string borrowed from
            // a live context or image. Copy it before calling libheif again.
            Err(unsafe { CStr::from_ptr(self.message) }
                .to_string_lossy()
                .into_owned())
        }
    }

    struct Library(NonNull<c_void>);

    impl Library {
        fn open() -> Result<Self, String> {
            // SAFETY: the library name is NUL-terminated and the handle is owned.
            let library = unsafe {
                libc::dlopen(c"libheif.so.1".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL)
            };
            NonNull::new(library).map(Self).ok_or_else(|| {
                "HEIF/AVIF support requires libheif.so.1 and a compatible decoder".into()
            })
        }

        unsafe fn function<T: Copy>(&self, name: &CStr) -> Result<T, String> {
            // SAFETY: the caller supplies the C signature of this libheif symbol.
            // The library stays open until all calls and destructors finish.
            let addr = unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) };
            if addr.is_null() {
                return Err(format!("libheif is missing {}", name.to_string_lossy()));
            }
            debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of_val(&addr));
            // SAFETY: every caller uses an `extern "C" fn` of pointer size.
            Ok(unsafe { std::mem::transmute_copy(&addr) })
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: this handle came from a successful dlopen and is owned.
            unsafe { libc::dlclose(self.0.as_ptr()) };
        }
    }

    struct Runtime(unsafe extern "C" fn());

    impl Drop for Runtime {
        fn drop(&mut self) {
            // SAFETY: this guard exists only after a successful heif_init().
            unsafe { (self.0)() };
        }
    }

    type Release = unsafe extern "C" fn(*mut c_void);

    struct Handle {
        ptr: NonNull<c_void>,
        release: Release,
    }

    impl Handle {
        fn new(ptr: *mut c_void, release: Release) -> Result<Self, String> {
            let ptr = NonNull::new(ptr).ok_or("libheif returned an empty handle")?;
            Ok(Self { ptr, release })
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: this is the owned libheif object for this release function.
            unsafe { (self.release)(self.ptr.as_ptr()) };
        }
    }

    pub fn decode(path: &Path) -> Result<RgbaImage, String> {
        type Init = unsafe extern "C" fn(*mut c_void) -> HeifError;
        type Deinit = unsafe extern "C" fn();
        type ContextNew = unsafe extern "C" fn() -> *mut c_void;
        type ContextLimit = unsafe extern "C" fn(*mut c_void, c_int);
        type ReadFile =
            unsafe extern "C" fn(*mut c_void, *const c_char, *const c_void) -> HeifError;
        type PrimaryHandle = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> HeifError;
        type ImageDimension = unsafe extern "C" fn(*const c_void) -> c_int;
        type Decode = unsafe extern "C" fn(
            *const c_void,
            *mut *mut c_void,
            c_int,
            c_int,
            *const c_void,
        ) -> HeifError;
        type Plane = unsafe extern "C" fn(*const c_void, c_int, *mut c_int) -> *const u8;
        type PlaneDimension = unsafe extern "C" fn(*const c_void, c_int) -> c_int;
        const RGB: c_int = 1;
        const INTERLEAVED_RGBA: c_int = 11;
        const INTERLEAVED_CHANNEL: c_int = 10;

        let library = Library::open()?;
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: all symbols below use the libheif C ABI and the documented
        // signatures. All object pointers are checked and owned by RAII guards.
        // The optional read/decode options may be null by the C API contract.
        unsafe {
            let init = library.function::<Init>(c"heif_init")?;
            let deinit = library.function::<Deinit>(c"heif_deinit")?;
            let alloc = library.function::<ContextNew>(c"heif_context_alloc")?;
            let free = library.function::<Release>(c"heif_context_free")?;
            let limit =
                library.function::<ContextLimit>(c"heif_context_set_maximum_image_size_limit")?;
            let threads =
                library.function::<ContextLimit>(c"heif_context_set_max_decoding_threads")?;
            let read = library.function::<ReadFile>(c"heif_context_read_from_file")?;
            let primary =
                library.function::<PrimaryHandle>(c"heif_context_get_primary_image_handle")?;
            let release_handle = library.function::<Release>(c"heif_image_handle_release")?;
            let width = library.function::<ImageDimension>(c"heif_image_handle_get_width")?;
            let height = library.function::<ImageDimension>(c"heif_image_handle_get_height")?;
            let decode = library.function::<Decode>(c"heif_decode_image")?;
            let release_image = library.function::<Release>(c"heif_image_release")?;
            let plane = library.function::<Plane>(c"heif_image_get_plane_readonly")?;
            let plane_width = library.function::<PlaneDimension>(c"heif_image_get_width")?;
            let plane_height = library.function::<PlaneDimension>(c"heif_image_get_height")?;

            init(ptr::null_mut()).check()?;
            let _runtime = Runtime(deinit);
            let context = Handle::new(alloc(), free)?;
            let ctx = context.ptr.as_ptr();
            // libheif interprets this argument as the square root of max area.
            limit(ctx, 8_192);
            threads(ctx, 0);
            read(ctx, path.as_ptr(), ptr::null()).check()?;
            let mut primary_ptr = ptr::null_mut();
            let result = primary(ctx, &mut primary_ptr);
            let primary_guard = Handle::new(primary_ptr, release_handle);
            result.check()?;
            let primary = primary_guard?;
            let primary_ptr = primary.ptr.as_ptr();
            validate_dimensions(
                width(primary_ptr).max(0) as u32,
                height(primary_ptr).max(0) as u32,
            )?;

            let mut image_ptr = ptr::null_mut();
            let result = decode(
                primary_ptr,
                &mut image_ptr,
                RGB,
                INTERLEAVED_RGBA,
                ptr::null(),
            );
            let image_guard = Handle::new(image_ptr, release_image);
            result.check()?;
            let image = image_guard?;
            let image_ptr = image.ptr.as_ptr();
            let width = plane_width(image_ptr, INTERLEAVED_CHANNEL).max(0) as u32;
            let height = plane_height(image_ptr, INTERLEAVED_CHANNEL).max(0) as u32;
            validate_dimensions(width, height)?;
            let row_bytes = width as usize * 4;
            let mut stride = 0;
            let plane = plane(image_ptr, INTERLEAVED_CHANNEL, &mut stride);
            if plane.is_null() || stride < 0 || (stride as usize) < row_bytes {
                return Err("libheif returned an invalid RGBA plane".into());
            }
            let stride = stride as usize;
            let len = (height as usize - 1)
                .checked_mul(stride)
                .and_then(|offset| offset.checked_add(row_bytes))
                .filter(|len| *len <= isize::MAX as usize)
                .ok_or("libheif RGBA plane is too large")?;
            // The last row need not carry stride padding beyond its RGBA bytes.
            let plane = std::slice::from_raw_parts(plane, len);
            let mut rgba = Vec::with_capacity(row_bytes * height as usize);
            for row in plane.chunks(stride) {
                rgba.extend_from_slice(&row[..row_bytes]);
            }
            RgbaImage::from_raw(width, height, rgba)
                .ok_or_else(|| "invalid libheif RGBA image".into())
        }
    }
}
