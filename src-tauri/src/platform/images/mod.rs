pub(crate) mod preview_visibility;
pub mod thumbnail_cache;
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];

pub(crate) fn has_supported_image_extension(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

pub(crate) const MAX_DECODE_DIMENSION: u32 = 8_192;
pub(crate) const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) fn decode_bounded_image_from_bytes_with_limits(
    bytes: &[u8],
    max_dimension: u32,
    max_alloc_bytes: u64,
) -> Result<image::DynamicImage, image::ImageError> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_dimension);
    limits.max_image_height = Some(max_dimension);
    limits.max_alloc = Some(max_alloc_bytes);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    reader.decode()
}

pub(crate) fn decode_bounded_image_from_bytes(
    bytes: &[u8],
) -> Result<image::DynamicImage, image::ImageError> {
    decode_bounded_image_from_bytes_with_limits(bytes, MAX_DECODE_DIMENSION, MAX_DECODE_ALLOC_BYTES)
}

pub(crate) fn decode_bounded_image_from_path(
    path: &std::path::Path,
) -> Result<image::DynamicImage, image::ImageError> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    reader.limits(limits);
    reader.decode()
}
