//! Synchronous, bounded PNG/JPEG loading, the smaller PNG-only bounds of a status item's
//! icon ([`load_icon`]), and TrueType/OpenType face checks ([`fonts`]), without a UI or
//! JavaScript dependency.
//!
//! Call on a background thread. EXIF orientation is ignored. Animated PNG uses only
//! its default image (the first frame when the default image participates in animation).
//! Decoder allocation limits are best-effort, not an OS memory or CPU sandbox.
//! Native roots should be local, trusted directories: filesystem I/O has no deadline.

mod data;
pub mod fonts;
mod roots;

use std::io::{Cursor, Read};

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use thiserror::Error;

pub use roots::{AssetRoot, FileRoot};

/// Maximum encoded image payload, enforced even when file metadata is stale.
pub const MAX_ENCODED_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum width or height accepted before allocating decoded pixels.
pub const MAX_DIMENSION: u32 = 4096;
/// Maximum image area accepted before allocating decoded pixels (four mebipixels).
pub const MAX_PIXELS: u64 = 4 * 1024 * 1024;
/// Maximum returned BGRA buffer size.
pub const MAX_DECODED_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum data URI size, checked before parsing or allocating decoded payload: the
/// longest accepted header plus padded base64 of [`MAX_ENCODED_BYTES`].
pub const MAX_DATA_URI_BYTES: usize = DATA_URI_HEADER_BYTES + ENCODED_BASE64_BYTES;

/// `data:image/jpeg;base64,`, the longest header the grammar accepts.
const DATA_URI_HEADER_BYTES: usize = "data:image/jpeg;base64,".len();

#[expect(
    clippy::cast_possible_truncation,
    reason = "8 MiB fits every supported usize"
)]
const ENCODED_BASE64_BYTES: usize = (MAX_ENCODED_BYTES as usize).div_ceil(3) * 4;
/// Maximum relative source path size in bytes.
pub const MAX_PATH_BYTES: usize = 4096;

/// Maximum encoded size of a status item icon (TRAY-1): a menu bar icon is drawn 18
/// points tall, so even its 2× pixels are a few kilobytes.
pub const MAX_STATUS_ICON_BYTES: u64 = 256 * 1024;
/// Maximum width or height of a status item icon in pixels (TRAY-1).
pub const MAX_STATUS_ICON_DIMENSION: u32 = 256;
/// Maximum width of a status item icon as a multiple of its height (TRAY-1): it is drawn
/// at a fixed height in a bar the person's other items share.
pub const MAX_STATUS_ICON_ASPECT: u32 = 4;

/// Explicit source authority; no network or SVG source is supported.
#[derive(Debug, Clone)]
pub enum Source {
    /// A relative path confined to the bundle root.
    Bundle {
        /// Relative asset path; traversal and platform prefixes are rejected.
        relative: String,
    },
    /// Strict base64 PNG or JPEG data URI, bounded before decoding.
    DataUri(String),
    /// A relative path confined to the optional native file grant.
    File {
        /// Relative path; absolute paths do not grant authority.
        path: std::path::PathBuf,
    },
}

/// Native-created roots; a bundle cannot create or expand file authority through a source.
#[derive(Debug, Default)]
pub struct Roots {
    /// Optional bundle asset grant; absent grants deny bundle sources.
    pub assets: Option<AssetRoot>,
    /// Optional explicit native file grant.
    pub files: Option<FileRoot>,
}

/// A single bounded frame, row-major straight-alpha BGRA, with no EXIF rotation.
///
/// Matches GPUI 58e29b6 `platform.rs::decode_static_image_from_decoder`, which
/// converts to RGBA8 and swaps red/blue without premultiplying alpha.
#[derive(Debug, PartialEq, Eq)]
pub struct DecodedImage {
    /// Nonzero width, at most `MAX_DIMENSION`.
    pub width: u32,
    /// Nonzero height, at most `MAX_DIMENSION`.
    pub height: u32,
    /// Exactly width × height × 4 bytes, at most `MAX_DECODED_BYTES`.
    pub bgra: Vec<u8>,
}

/// Specific failures without echoing untrusted paths or data URI contents.
#[derive(Debug, Error)]
pub enum LoadError {
    /// Native root or source filesystem operation failed.
    #[error("image filesystem operation failed")]
    Io(#[from] std::io::Error),
    /// Root must identify a directory.
    #[error("image root is not a directory")]
    RootNotDirectory,
    /// Empty paths are never valid image sources.
    #[error("empty image path")]
    EmptyPath,
    /// Paths have a separate metadata budget.
    #[error("image path exceeds the path limit")]
    PathTooLong,
    /// NUL bytes cannot enter native path resolution.
    #[error("NUL in image path")]
    NulPath,
    /// Absolute paths cannot expand the root grant.
    #[error("absolute image path")]
    AbsolutePath,
    /// Parent traversal is rejected even when it would stay inside the root.
    #[error("parent traversal in image path")]
    ParentTraversal,
    /// Windows drive and UNC forms are rejected on every platform.
    #[error("Windows prefix in image path")]
    WindowsPrefix,
    /// Backslashes are rejected to avoid platform-dependent interpretation.
    #[error("backslash in image path")]
    BackslashPath,
    /// Canonical symlink target escaped the native root.
    #[error("image path escapes its root")]
    OutsideRoot,
    /// No native bundle asset grant was configured.
    #[error("bundle images are not granted")]
    BundleDenied,
    /// No native file grant was configured.
    #[error("file images are not granted")]
    FileDenied,
    /// Blocking special files and directories are never read.
    #[error("image source is not a regular file")]
    NotRegularFile,
    /// Secure descriptor-relative opening is currently Unix-only.
    #[error("secure file image loading is unsupported on this platform")]
    UnsupportedFilePlatform,
    /// Encoded payload exceeded its budget.
    #[error("encoded image exceeds the byte limit")]
    EncodedTooLarge,
    /// URI itself exceeded its budget before decoding.
    #[error("image data URI exceeds the byte limit")]
    DataUriTooLarge,
    /// Only explicit data URIs may be passed to the data source variant.
    #[error("unsupported image URI scheme")]
    UnsupportedScheme,
    /// Media allowlist excludes SVG and every type except PNG/JPEG.
    #[error("unsupported data URI media type")]
    UnsupportedMediaType,
    /// Base64 is required and extra parameters are forbidden.
    #[error("invalid image data URI grammar")]
    DataUriGrammar,
    /// Strict standard base64 including canonical padding is required.
    #[error("invalid image base64")]
    InvalidBase64,
    /// Magic bytes did not identify PNG or JPEG.
    #[error("unsupported image format")]
    UnsupportedFormat,
    /// Declared URI media type must agree with actual bytes.
    #[error("image media type does not match its bytes")]
    MediaTypeMismatch,
    /// Width, height, area or output byte count exceeded its budget.
    #[error("image dimensions exceed the limits")]
    Dimensions,
    /// Decoder rejected malformed data or its allocation limits.
    #[error("image decoding failed")]
    Decode(#[from] image::ImageError),
    /// Recoverable decoder panic is reported rather than unwound into the host.
    #[error("image decoder panicked")]
    DecoderPanic,
    /// A status item icon is over [`MAX_STATUS_ICON_BYTES`], over
    /// [`MAX_STATUS_ICON_DIMENSION`] on a side, or wider than [`MAX_STATUS_ICON_ASPECT`]
    /// times its height.
    #[error("status item icon exceeds the icon limits")]
    IconTooLarge,
}

/// Loads one PNG/JPEG default frame synchronously, enforcing source and pixel budgets.
///
/// Performs filesystem I/O and decoding; safe to move to a background thread and never
/// requires an executor. EXIF orientation and further animation frames are ignored.
/// Recoverable codec panics become typed errors; allocation limits are best-effort and
/// this function cannot impose a deadline on filesystem I/O or third-party codec code.
///
/// # Errors
/// Returns a specific source, authority, size, format or decoding failure.
pub fn load(source: &Source, roots: &Roots) -> Result<DecodedImage, LoadError> {
    let (bytes, declared) = match source {
        Source::Bundle { relative } => (
            roots
                .assets
                .as_ref()
                .ok_or(LoadError::BundleDenied)?
                .0
                .read(relative.as_ref())?,
            None,
        ),
        Source::File { path } => (
            roots
                .files
                .as_ref()
                .ok_or(LoadError::FileDenied)?
                .0
                .read(path)?,
            None,
        ),
        Source::DataUri(uri) => {
            let (bytes, format) = data::parse(uri)?;
            (bytes, Some(format))
        }
    };
    std::panic::catch_unwind(|| decode(&bytes, declared)).map_err(|_| LoadError::DecoderPanic)?
}

/// Loads a status item's icon (TRAY-1): a PNG at `relative` in the bundle's assets, by the
/// same confined path as [`Source::Bundle`], within the icon limits. PNG only, because an
/// icon drawn in the menu bar's own ink needs alpha. Reads at most
/// [`MAX_STATUS_ICON_BYTES`] and checks the size in the PNG header before decoding any
/// pixel.
///
/// Performs filesystem I/O and decoding; call it off the main thread. Recoverable codec
/// panics become typed errors, as in [`load`].
///
/// # Errors
/// Returns [`LoadError::BundleDenied`] without an assets grant, a path or filesystem
/// failure, [`LoadError::IconTooLarge`] over the icon limits,
/// [`LoadError::UnsupportedFormat`] for anything but a PNG, or a decoding failure.
pub fn load_icon(relative: &str, roots: &Roots) -> Result<DecodedImage, LoadError> {
    let assets = roots.assets.as_ref().ok_or(LoadError::BundleDenied)?;
    let bytes = assets.0.read_within(
        relative.as_ref(),
        MAX_STATUS_ICON_BYTES,
        LoadError::IconTooLarge,
    )?;
    std::panic::catch_unwind(|| decode_icon(&bytes)).map_err(|_| LoadError::DecoderPanic)?
}

/// Reads `reader` to its end, refusing with `too_large` past `limit` bytes.
fn read_bounded(reader: impl Read, limit: u64, too_large: LoadError) -> Result<Vec<u8>, LoadError> {
    dekto_fs::read_within(reader, limit).map_err(|error| match error {
        dekto_fs::ReadWithinError::TooLarge => too_large,
        dekto_fs::ReadWithinError::Io(error) => LoadError::Io(error),
    })
}

fn decode(bytes: &[u8], declared: Option<ImageFormat>) -> Result<DecodedImage, LoadError> {
    let format = image::guess_format(bytes).map_err(|_| LoadError::UnsupportedFormat)?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(LoadError::UnsupportedFormat);
    }
    if declared.is_some_and(|declared| declared != format) {
        return Err(LoadError::MediaTypeMismatch);
    }
    decode_frame(bytes, format, validate_dimensions)
}

fn decode_icon(bytes: &[u8]) -> Result<DecodedImage, LoadError> {
    if image::guess_format(bytes).ok() != Some(ImageFormat::Png) {
        return Err(LoadError::UnsupportedFormat);
    }
    decode_frame(bytes, ImageFormat::Png, validate_icon_dimensions)
}

/// Decodes the default frame of `bytes` as `format` once `check` accepts the size its
/// header gives, so no pixel is decoded for a refused size.
fn decode_frame(
    bytes: &[u8],
    format: ImageFormat,
    check: fn(u32, u32) -> Result<(), LoadError>,
) -> Result<DecodedImage, LoadError> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    validate_dimensions(width, height)?;
    check(width, height)?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return Err(LoadError::Dimensions);
    }
    let mut bgra = DynamicImage::from_decoder(decoder)?.into_rgba8().into_raw();
    if bgra.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(LoadError::Dimensions);
    }
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(DecodedImage {
        width,
        height,
        bgra,
    })
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), LoadError> {
    let area = u64::from(width) * u64::from(height);
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || area > MAX_PIXELS
        || area * 4 > MAX_DECODED_BYTES
    {
        return Err(LoadError::Dimensions);
    }
    Ok(())
}

fn validate_icon_dimensions(width: u32, height: u32) -> Result<(), LoadError> {
    if width > MAX_STATUS_ICON_DIMENSION
        || height > MAX_STATUS_ICON_DIMENSION
        || u64::from(width) > u64::from(height) * u64::from(MAX_STATUS_ICON_ASPECT)
    {
        return Err(LoadError::IconTooLarge);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
