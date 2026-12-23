//! Static image loading (`file:///`, filesystem paths, and legacy `data:image/...;base64,...`)
//! plus media file classification.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use thiserror::Error;

/// Classification of a supported Lumen Lab visual media asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Video,
}

/// Decoded RGBA8 image ready for `wgpu` texture upload.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub aspect: f32,
    pub rgba8: Vec<u8>,
}

/// Errors encountered while resolving or decoding a media asset.
#[derive(Debug, Error)]
pub enum MediaError {
    #[error("invalid file:// URL: {0}")]
    InvalidFileUrl(String),
    #[error("invalid percent-encoding in URL: {0}")]
    InvalidPercentEncoding(String),
    #[error("invalid data URL: {0}")]
    InvalidDataUrl(String),
    #[error("base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),
    #[error("image decode error: {0}")]
    Image(#[from] image::ImageError),
    #[error("failed to read image file {path:?}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "avif", "qoi", "ico",
];

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "webm", "mov", "mkv", "avi", "m4v", "ogv", "mpg", "mpeg", "wmv",
];

/// Classifies a media file by its extension (case-insensitive).
pub fn classify_media_path(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Image)
    } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// Classifies media from leading magic bytes when an extension is unavailable.
pub fn classify_media_bytes(bytes: &[u8]) -> Option<MediaKind> {
    if image::guess_format(bytes).is_ok() {
        return Some(MediaKind::Image);
    }
    // MP4 / MOV ISO-BMFF (`....ftyp`)
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return Some(MediaKind::Video);
    }
    // WebM / MKV EBML header (`1A 45 DF A3`)
    if bytes.len() >= 4 && bytes[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return Some(MediaKind::Video);
    }
    // AVI (`RIFF....AVI `)
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"AVI " {
        return Some(MediaKind::Video);
    }
    None
}

/// Converts a `file://` URL (including Windows `file:///C:/...` with percent-encoded characters)
/// into a local [`PathBuf`].
pub fn file_url_to_path(url: &str) -> Result<PathBuf, MediaError> {
    let rest = url
        .strip_prefix("file://")
        .ok_or_else(|| MediaError::InvalidFileUrl(url.to_string()))?;

    // Strip optional `localhost` authority.
    let raw_path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !raw_path.starts_with('/') {
        return Err(MediaError::InvalidFileUrl(url.to_string()));
    }

    let decoded = percent_decode(raw_path)?;

    // On Windows-style `file:///C:/...`, strip the single leading slash before `C:`.
    let bytes = decoded.as_bytes();
    let trimmed = if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        &decoded[1..]
    } else {
        decoded.as_str()
    };

    #[cfg(windows)]
    let normalized = trimmed.replace('/', "\\");
    #[cfg(not(windows))]
    let normalized = trimmed.to_string();

    Ok(PathBuf::from(normalized))
}

/// Encodes a local filesystem path as a `file://` URL matching `src/utils/mediaFiles.js` `toFileUrl`.
pub fn path_to_file_url(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let bytes = normalized.as_bytes();
    let with_leading_slash =
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            format!("/{normalized}")
        } else {
            normalized
        };

    let encoded = with_leading_slash
        .split('/')
        .map(|segment| {
            let b = segment.as_bytes();
            if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                segment.to_string()
            } else {
                percent_encode_segment(segment)
            }
        })
        .collect::<Vec<_>>()
        .join("/");

    format!("file://{encoded}")
}

/// Parses a `data:<mime>;base64,<payload>` URL into `(mime_type, decoded_bytes)`.
pub fn parse_data_url(url: &str) -> Result<(String, Vec<u8>), MediaError> {
    let rest = url
        .strip_prefix("data:")
        .ok_or_else(|| MediaError::InvalidDataUrl("missing data: prefix".to_string()))?;
    let (meta, payload) = rest
        .split_once(',')
        .ok_or_else(|| MediaError::InvalidDataUrl("missing comma separator".to_string()))?;
    if !meta.ends_with(";base64") {
        return Err(MediaError::InvalidDataUrl(
            "only base64-encoded data URLs are supported".to_string(),
        ));
    }
    let mime = meta.trim_end_matches(";base64").to_string();
    // Strip any whitespace/newlines that legacy encoders might embed.
    let compact: String = payload
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let decoded = base64::engine::general_purpose::STANDARD.decode(compact)?;
    Ok((mime, decoded))
}

/// Loads a static image from a filesystem path, `file:///...` URL, or legacy `data:image/...;base64,...` URL.
pub fn load_image(source: &str) -> Result<DecodedImage, MediaError> {
    let dyn_img = if source.starts_with("data:") {
        let (_mime, bytes) = parse_data_url(source)?;
        image::load_from_memory(&bytes)?
    } else {
        let path = if source.starts_with("file://") {
            file_url_to_path(source)?
        } else {
            PathBuf::from(source)
        };
        let bytes = std::fs::read(&path).map_err(|source| MediaError::Io { path, source })?;
        image::load_from_memory(&bytes)?
    };

    let rgba = dyn_img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let aspect = if height > 0 {
        width as f32 / height as f32
    } else {
        1.0
    };

    Ok(DecodedImage {
        width,
        height,
        aspect,
        rgba8: rgba.into_raw(),
    })
}

fn percent_decode(input: &str) -> Result<String, MediaError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(MediaError::InvalidPercentEncoding(input.to_string()));
            }
            let hi = hex_nibble(bytes[i + 1])
                .ok_or_else(|| MediaError::InvalidPercentEncoding(input.to_string()))?;
            let lo = hex_nibble(bytes[i + 2])
                .ok_or_else(|| MediaError::InvalidPercentEncoding(input.to_string()))?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| MediaError::InvalidPercentEncoding(input.to_string()))
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for &b in segment.as_bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(hex_upper(b >> 4));
            out.push(hex_upper(b & 0x0F));
        }
    }
    out
}

fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => char::from(b'0' + n),
        _ => char::from(b'A' + (n - 10)),
    }
}

/// Writes 8-bit RGBA pixels as a PNG file.
pub fn save_png(path: &Path, width: u32, height: u32, rgba8: &[u8]) -> Result<(), MediaError> {
    Ok(image::save_buffer(
        path,
        rgba8,
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )?)
}

/// Longest side of a picture for an AI app. Larger ones are only shrunk again on arrival, and
/// it is hard to point at things in smaller ones.
const ENCODED_SIDE: u32 = 1280;

/// Encodes the part `area` (left, top, right, bottom, from 0 to 1) of a picture as a JPEG in
/// base64.
pub fn encode_jpeg_base64(
    width: u32,
    height: u32,
    rgba8: &[u8],
    area: [f64; 4],
) -> Result<String, MediaError> {
    let picture = image::RgbImage::from_fn(width, height, |x, y| {
        let i = (y as usize * width as usize + x as usize) * 4;
        let px = rgba8.get(i..i + 3).unwrap_or(&[0; 3]);
        image::Rgb([px[0], px[1], px[2]])
    });
    let at = |part: f64, size: u32| (part.clamp(0.0, 1.0) * f64::from(size)).round() as u32;
    let (x, y) = (at(area[0], width), at(area[1], height));
    let w = at(area[2], width).saturating_sub(x).max(1);
    let h = at(area[3], height).saturating_sub(y).max(1);
    let mut picture = image::DynamicImage::ImageRgb8(picture).crop_imm(x, y, w, h);
    if w.max(h) != ENCODED_SIDE {
        picture = picture.resize(
            ENCODED_SIDE,
            ENCODED_SIDE,
            image::imageops::FilterType::Triangle,
        );
    }
    let mut jpeg = Vec::new();
    picture.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
        &mut jpeg, 88,
    ))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    #[test]
    fn decodes_windows_and_unix_file_urls_with_special_chars() {
        let win = file_url_to_path("file:///C:/Media/clip%20%231.mp4").expect("valid windows url");
        #[cfg(windows)]
        assert_eq!(win, PathBuf::from(r"C:\Media\clip #1.mp4"));
        #[cfg(not(windows))]
        assert_eq!(win, PathBuf::from("C:/Media/clip #1.mp4"));

        let unix =
            file_url_to_path("file:///home/vj/loops/50%25%20off%3F.png").expect("valid unix url");
        #[cfg(windows)]
        assert_eq!(unix, PathBuf::from(r"\home\vj\loops\50% off?.png"));
        #[cfg(not(windows))]
        assert_eq!(unix, PathBuf::from("/home/vj/loops/50% off?.png"));

        assert_eq!(
            path_to_file_url(Path::new(r"C:\Media\clip #1.mp4")),
            "file:///C:/Media/clip%20%231.mp4"
        );
    }

    #[test]
    fn decodes_data_url_png_to_rgba8() {
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        img.put_pixel(1, 0, Rgba([0, 255, 0, 128]));

        let mut png_bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .expect("encode png");

        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        let data_url = format!("data:image/png;base64,{b64}");

        let decoded = load_image(&data_url).expect("decode data url png");
        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.height, 1);
        assert!((decoded.aspect - 2.0).abs() < 1e-6);
        assert_eq!(decoded.rgba8, vec![255, 0, 0, 255, 0, 255, 0, 128]);
    }

    #[test]
    fn classifies_images_and_videos() {
        assert_eq!(
            classify_media_path(Path::new("loop.PNG")),
            Some(MediaKind::Image)
        );
        assert_eq!(
            classify_media_path(Path::new("clip.webm")),
            Some(MediaKind::Video)
        );
        assert_eq!(classify_media_path(Path::new("notes.txt")), None);
        assert_eq!(
            classify_media_bytes(&[0x1A, 0x45, 0xDF, 0xA3, 0x01]),
            Some(MediaKind::Video)
        );
    }
}
