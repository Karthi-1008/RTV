#![forbid(unsafe_code)]
//! Image decoding for the viewer.
//!
//! Rules that come from the hardware report (939 MB RAM, ARMv7):
//!  * **JPEG is decoded at a reduced DCT scale**, so a 20 MP camera photo is
//!    never materialised at full size. The earlier megapixel cap was a bug in
//!    practice: it rejected ordinary phone/camera photos instead of opening them.
//!  * **RAW files decode their embedded JPEG preview.** A 50 MB CR2/NEF/ARW holds
//!    a camera-rendered JPEG; decoding that is 20× cheaper than demosaicing and
//!    is what a 10-foot viewer actually wants. `rawler`-style full RAW pipelines
//!    need hundreds of MB and are not viable on this device.
//!  * Other formats are still capped, because they cannot be scaled while
//!    decoding without their own decoders.
//!  * AVIF is split: this crate parses the ISO-BMFF container and returns the
//!    AV1 bitstream (`avif_still`), and the shell decodes it with the TV's
//!    `video/av01` decoder. No pure-Rust AV1 decoder builds for 32-bit ARM.
//!  * EXIF orientation is applied, otherwise every portrait phone photo shows
//!    sideways.
//!  * Corrupt or unsupported input returns a typed message; never a panic.

use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use image::imageops::{self, FilterType};
use image::{ImageReader, RgbImage};
use jpeg_decoder::PixelFormat;

mod extra;
pub mod sniff;

use sniff::ImageKind;

/// Non-JPEG formats are decoded whole, so they keep a ceiling.
pub const MAX_MEGAPIXELS_WHOLE_DECODE: u64 = 24;

/// Camera RAW containers that store a ready-to-display JPEG preview.
pub const RAW_EXT: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "3fr",
    "erf", "kdc", "mrw", "x3f", "iiq", "rwl", "dcr", "k25", "mef", "mos", "gpr", "fff",
];

#[derive(Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// An AVIF still: the container has been validated and the AV1 bitstream
/// extracted. Decoding that bitstream needs the platform's AV1 decoder.
#[derive(Debug)]
pub struct AvifStill {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub obu: Vec<u8>,
}

#[derive(Debug)]
pub enum ImageError {
    Open(String),
    Unsupported(String),
    TooLarge { megapixels: u64, limit: u64 },
    Decode(String),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageError::Open(m) => write!(f, "Cannot read the file: {m}"),
            ImageError::Unsupported(m) => write!(f, "{m}"),
            ImageError::TooLarge { megapixels, limit } => write!(
                f,
                "This image is {megapixels} MP and this format must be decoded whole; the limit is {limit} MP."
            ),
            ImageError::Decode(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for ImageError {}

/// Formats that no decoder in this build handles.
const UNSUPPORTED_EXT: &[&str] = &["heic", "heif", "avif", "svg", "svgz"];

/// Thumbnails are produced, cached and re-decoded on a 1 GB device, so the
/// encoder output is capped: a 256 px preview is 8–20 KB, never megabytes.
pub const THUMBNAIL_MAX_JPEG_BYTES: usize = 4 * 1024 * 1024;

/// App background (Vault.Bg). Transparent PNG/WebP previews are composited onto
/// it instead of onto white, which is what the grid actually shows.
const THUMBNAIL_BACKDROP: [u8; 3] = [0x0C, 0x0D, 0x0F];

/// A ready-to-store preview: JPEG bytes plus the dimensions they decoded to.
#[derive(Debug)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
}

/// Decode → scale → **encode**, all in Rust, in one call.
///
/// This is the whole thumbnail pipeline for the native formats: the shell never
/// sees pixels, only a small JPEG, so the same bytes go straight into the disk
/// cache and the same code path feeds the on-screen preview.
pub fn thumbnail(path: &Path, max_dim: u32, quality: u8) -> Result<Thumbnail, ImageError> {
    let max_dim = max_dim.clamp(64, 1024);
    let quality = quality.clamp(40, 95);
    let decoded = decode_scaled(path, max_dim)?;
    encode_thumbnail(decoded.width, decoded.height, &decoded.rgba, quality)
}

/// Encodes RGBA pixels as a JPEG thumbnail (alpha composited on the app
/// backdrop). Used by `thumbnail` and by the shell for frames it had to get
/// from a platform video decoder, so every cache entry is encoded in one place.
pub fn encode_thumbnail(
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
) -> Result<Thumbnail, ImageError> {
    let pixels = (width as usize).saturating_mul(height as usize);
    if width == 0 || height == 0 || rgba.len() < pixels * 4 {
        return Err(ImageError::Decode(
            "The preview pixels are incomplete.".to_string(),
        ));
    }

    let mut rgb = Vec::with_capacity(pixels * 3);
    for chunk in rgba.chunks(4) {
        let alpha = u32::from(chunk[3]);
        if alpha == 255 {
            rgb.extend_from_slice(&chunk[..3]);
        } else {
            for (channel, backdrop) in chunk[..3].iter().zip(THUMBNAIL_BACKDROP) {
                let blended =
                    (u32::from(*channel) * alpha + u32::from(backdrop) * (255 - alpha)) / 255;
                rgb.push(blended as u8);
            }
        }
    }

    encode_rgb(width, height, &rgb, quality)
}

/// Encodes packed RGB8 as a JPEG. Split out so the shell can hand over frames
/// from a video decoder without inventing an RGBA copy first.
pub fn encode_rgb(
    width: u32,
    height: u32,
    rgb: &[u8],
    quality: u8,
) -> Result<Thumbnail, ImageError> {
    if width == 0 || height == 0 || rgb.len() < (width as usize) * (height as usize) * 3 {
        return Err(ImageError::Decode(
            "The preview pixels are incomplete.".to_string(),
        ));
    }
    let mut jpeg: Vec<u8> = Vec::with_capacity(32 * 1024);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
        &mut jpeg,
        quality.clamp(40, 95),
    );
    encoder
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| ImageError::Decode(clean(e.to_string())))?;
    if jpeg.is_empty() || jpeg.len() > THUMBNAIL_MAX_JPEG_BYTES {
        return Err(ImageError::Decode(
            "The preview encoding produced an unusable size.".to_string(),
        ));
    }
    Ok(Thumbnail {
        width,
        height,
        jpeg,
    })
}

/// Encodes 0xAARRGGBB pixels (what `Bitmap.getPixels` hands back) as JPEG.
pub fn encode_argb(
    width: u32,
    height: u32,
    argb: &[i32],
    quality: u8,
) -> Result<Thumbnail, ImageError> {
    let pixels = (width as usize).saturating_mul(height as usize);
    if width == 0 || height == 0 || argb.len() < pixels {
        return Err(ImageError::Decode(
            "The frame pixels are incomplete.".to_string(),
        ));
    }
    let mut rgb = Vec::with_capacity(pixels * 3);
    for value in &argb[..pixels] {
        let v = *value as u32;
        rgb.push((v >> 16) as u8);
        rgb.push((v >> 8) as u8);
        rgb.push(v as u8);
    }
    encode_rgb(width, height, &rgb, quality)
}

pub fn is_raw(extension: &str) -> bool {
    RAW_EXT.contains(&extension)
}

fn extension_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

pub fn decode_scaled(path: &Path, max_dim: u32) -> Result<DecodedImage, ImageError> {
    if let Some(extension) = extension_of(path) {
        if is_raw(&extension) {
            return decode_raw_preview(path, max_dim);
        }
        if UNSUPPORTED_EXT.contains(&extension.as_str()) {
            return Err(ImageError::Unsupported(format!(
                ".{extension} needs a decoder that is not in this build yet"
            )));
        }
    }

    // The bytes decide, not the name: a PNG called .jpg or a file with no
    // extension still opens. One 512-byte read, no extra seek for JPEG.
    match sniff::sniff_file(path).map_err(|e| ImageError::Open(e.to_string()))? {
        ImageKind::Jpeg => decode_jpeg(path, max_dim),
        ImageKind::Jxl => extra::decode_jxl(path, max_dim),
        ImageKind::Jp2 => extra::decode_jp2(path, max_dim),
        kind @ (ImageKind::Avif | ImageKind::Heif | ImageKind::Svg) => {
            Err(ImageError::Unsupported(format!(
                "This file holds {} data, which the platform decodes instead of this build",
                kind.label()
            )))
        }
        _ => decode_whole(path, max_dim),
    }
}

fn target_size(width: u32, height: u32, max_dim: u32) -> (u32, u32) {
    if width <= max_dim && height <= max_dim {
        return (width.max(1), height.max(1));
    }
    let factor = max_dim as f32 / width.max(height) as f32;
    (
        ((width as f32 * factor).round() as u32).max(1),
        ((height as f32 * factor).round() as u32).max(1),
    )
}

fn decode_jpeg(path: &Path, max_dim: u32) -> Result<DecodedImage, ImageError> {
    let file = File::open(path).map_err(|e| ImageError::Open(e.to_string()))?;
    decode_jpeg_reader(BufReader::new(file), max_dim, 1)
}

/// Decodes one JPEG stream from `reader`, scaling during decode where possible.
/// `fallback_orientation` is used when the JPEG has no EXIF of its own — RAW
/// previews usually inherit orientation from the container IFD.
fn decode_jpeg_reader<R: Read>(
    reader: R,
    max_dim: u32,
    fallback_orientation: u32,
) -> Result<DecodedImage, ImageError> {
    let mut decoder = jpeg_decoder::Decoder::new(reader);
    decoder.set_max_decoding_buffer_size(96 * 1024 * 1024);

    decoder
        .read_info()
        .map_err(|e| ImageError::Decode(clean(e.to_string())))?;
    let info = decoder
        .info()
        .ok_or_else(|| ImageError::Decode("The JPEG header is missing.".to_string()))?;
    let pixel_format = info.pixel_format;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let (want_w, want_h) = target_size(width, height, max_dim);

    // 1/8, 1/4, 1/2 or 1 — the decoder picks the smallest supported factor that
    // still covers the requested size.
    decoder
        .scale(want_w.min(u16::MAX as u32) as u16, want_h.min(u16::MAX as u32) as u16)
        .map_err(|e| ImageError::Decode(clean(e.to_string())))?;

    let pixels = decoder
        .decode()
        .map_err(|e| ImageError::Decode(clean(e.to_string())))?;
    let orientation = decoder
        .exif_data()
        .map(exif_orientation)
        .filter(|value| *value != 1)
        .unwrap_or(fallback_orientation);

    let info = decoder
        .info()
        .ok_or_else(|| ImageError::Decode("The JPEG could not be read.".to_string()))?;
    let (scaled_w, scaled_h) = (u32::from(info.width), u32::from(info.height));

    let rgb = to_rgb(pixel_format, scaled_w, scaled_h, pixels)?;
    let resized = if scaled_w > max_dim || scaled_h > max_dim {
        let (rw, rh) = target_size(scaled_w, scaled_h, max_dim);
        imageops::resize(&rgb, rw, rh, FilterType::Triangle)
    } else {
        rgb
    };

    let oriented = apply_orientation(resized, orientation);
    let rgba = image::DynamicImage::ImageRgb8(oriented).to_rgba8();
    Ok(DecodedImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

fn to_rgb(
    format: PixelFormat,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
) -> Result<RgbImage, ImageError> {
    match format {
        PixelFormat::RGB24 => RgbImage::from_raw(width, height, pixels)
            .ok_or_else(|| ImageError::Decode("The JPEG dimensions are inconsistent.".to_string())),
        PixelFormat::L8 => {
            let mut rgb = Vec::with_capacity(pixels.len() * 3);
            for value in pixels {
                rgb.extend_from_slice(&[value, value, value]);
            }
            RgbImage::from_raw(width, height, rgb)
                .ok_or_else(|| ImageError::Decode("The JPEG dimensions are inconsistent.".to_string()))
        }
        PixelFormat::L16 => {
            let mut rgb = Vec::with_capacity((pixels.len() / 2) * 3);
            let mut index = 0;
            while index + 1 < pixels.len() {
                let value = pixels[index];
                rgb.extend_from_slice(&[value, value, value]);
                index += 2;
            }
            RgbImage::from_raw(width, height, rgb)
                .ok_or_else(|| ImageError::Decode("The JPEG dimensions are inconsistent.".to_string()))
        }
        PixelFormat::CMYK32 => {
            let mut rgb = Vec::with_capacity((pixels.len() / 4) * 3);
            let mut index = 0;
            while index + 3 < pixels.len() {
                let k = f32::from(pixels[index + 3]);
                rgb.push((255.0 - (f32::from(pixels[index]) + k).min(255.0)) as u8);
                rgb.push((255.0 - (f32::from(pixels[index + 1]) + k).min(255.0)) as u8);
                rgb.push((255.0 - (f32::from(pixels[index + 2]) + k).min(255.0)) as u8);
                index += 4;
            }
            RgbImage::from_raw(width, height, rgb)
                .ok_or_else(|| ImageError::Decode("The JPEG dimensions are inconsistent.".to_string()))
        }
    }
}

/// Decodes the largest JPEG preview embedded in a camera RAW container.
///
/// RAW files are TIFF/ISO-BMFF wrappers around exactly such a JPEG (Canon, Nikon,
/// Sony, DNG and most others), so no demosaic pipeline is needed to *show* one.
fn decode_raw_preview(path: &Path, max_dim: u32) -> Result<DecodedImage, ImageError> {
    let Some(preview) = find_embedded_jpeg(path)? else {
        return Err(ImageError::Unsupported(
            "This RAW file has no embedded JPEG preview, so it cannot be shown without a full RAW pipeline.".to_string(),
        ));
    };

    let file = File::open(path).map_err(|e| ImageError::Open(e.to_string()))?;
    let mut file = file;
    file.seek(SeekFrom::Start(preview.offset))
        .map_err(|e| ImageError::Open(e.to_string()))?;

    let container_orientation = container_orientation(path);
    decode_jpeg_reader(BufReader::new(file), max_dim, container_orientation)
}

struct Preview {
    offset: u64,
}

/// The embedded JPEG preview of a RAW file, handed to the shell so the platform
/// decoder can open it (4× faster than the scalar Rust JPEG path on this SoC).
#[derive(Debug)]
pub struct RawPreview {
    pub width: u32,
    pub height: u32,
    pub orientation: u32,
    pub jpeg: Vec<u8>,
}

/// Largest JPEG preview inside a RAW container, as bytes.
pub fn raw_preview(path: &Path) -> Result<RawPreview, ImageError> {
    let Some(preview) = find_embedded_jpeg(path)? else {
        return Err(ImageError::Unsupported(
            "This RAW file has no embedded JPEG preview, so it cannot be shown without a full RAW pipeline.".to_string(),
        ));
    };
    let (width, height) = probe_jpeg(path, preview.offset).ok_or_else(|| {
        ImageError::Decode("The RAW preview headers could not be read.".to_string())
    })?;
    let end = find_jpeg_end(path, preview.offset)?;
    let length = end.saturating_sub(preview.offset);
    if length == 0 || length > 64 * 1024 * 1024 {
        return Err(ImageError::Decode(
            "The RAW preview has an unusable size.".to_string(),
        ));
    }

    let mut file = File::open(path).map_err(|e| ImageError::Open(e.to_string()))?;
    file.seek(SeekFrom::Start(preview.offset))
        .map_err(|e| ImageError::Open(e.to_string()))?;
    let mut jpeg = vec![0u8; length as usize];
    file.read_exact(&mut jpeg)
        .map_err(|e| ImageError::Open(e.to_string()))?;

    Ok(RawPreview {
        width,
        height,
        orientation: container_orientation(path),
        jpeg,
    })
}

/// Offset just past the `FF D9` end-of-image marker that closes the stream
/// starting at `offset`. `FF` inside entropy-coded data is byte-stuffed, so the
/// first `FF D9` really is the end of the JPEG.
fn find_jpeg_end(path: &Path, offset: u64) -> Result<u64, ImageError> {
    const CHUNK: usize = 256 * 1024;
    let mut file = File::open(path).map_err(|e| ImageError::Open(e.to_string()))?;
    file.seek(SeekFrom::Start(offset + 2))
        .map_err(|e| ImageError::Open(e.to_string()))?;

    let mut buffer = vec![0u8; CHUNK];
    let mut base = offset + 2;
    let mut carry = 0u8;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| ImageError::Open(e.to_string()))?;
        if read == 0 {
            return Err(ImageError::Decode(
                "The RAW preview is truncated (no end-of-image marker).".to_string(),
            ));
        }
        for (index, &byte) in buffer[..read].iter().enumerate() {
            if carry == 0xFF && byte == 0xD9 {
                return Ok(base + index as u64 + 1);
            }
            carry = byte;
        }
        base += read as u64;
    }
}

/// Streaming scan for `FF D8 FF` start-of-image markers, then a header probe to
/// pick the biggest preview. Stops as soon as a preview of at least 1.6 MP is
/// found, which is larger than the 720p panel and covers every camera preview.
fn find_embedded_jpeg(path: &Path) -> Result<Option<Preview>, ImageError> {
    const CHUNK: usize = 512 * 1024;
    const SCAN_LIMIT: u64 = 64 * 1024 * 1024;
    const MAX_CANDIDATES: usize = 24;
    const GOOD_ENOUGH: u64 = 1_600_000;

    let mut file = File::open(path).map_err(|e| ImageError::Open(e.to_string()))?;
    let mut buffer = vec![0u8; CHUNK];
    let mut pending: Vec<u8> = Vec::new();
    let mut base = 0u64;
    let mut candidates = 0usize;
    let mut best: Option<(u64, u64)> = None; // (offset, area)

    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| ImageError::Open(e.to_string()))?;
        if read == 0 {
            break;
        }

        let mut window = Vec::with_capacity(read + pending.len());
        window.extend_from_slice(&pending);
        window.extend_from_slice(&buffer[..read]);
        let window_start = base.saturating_sub(pending.len() as u64);

        let mut index = 0usize;
        while index + 3 <= window.len() {
            if window[index] == 0xFF
                && window[index + 1] == 0xD8
                && window[index + 2] == 0xFF
                && (index == 0 || window[index - 1] != 0xFF)
                && candidates < MAX_CANDIDATES
            {
                candidates += 1;
                let offset = window_start + index as u64;
                if let Some((width, height)) = probe_jpeg(path, offset) {
                    let area = u64::from(width) * u64::from(height);
                    if area > best.map(|(_, a)| a).unwrap_or(0) {
                        best = Some((offset, area));
                    }
                    if area >= GOOD_ENOUGH {
                        return Ok(best.map(|(offset, _)| Preview { offset }));
                    }
                }
            }
            index += 1;
        }

        // Keep the last two bytes so a marker split across chunks is still seen.
        pending = window[window.len().saturating_sub(2)..].to_vec();
        base += read as u64;
        if base >= SCAN_LIMIT {
            break;
        }
    }

    Ok(best.map(|(offset, _)| Preview { offset }))
}

/// Reads just the JPEG headers at `offset`; no pixel data is decoded.
fn probe_jpeg(path: &Path, offset: u64) -> Option<(u32, u32)> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut decoder = jpeg_decoder::Decoder::new(BufReader::new(file));
    decoder.set_max_decoding_buffer_size(1);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    if info.width < 64 || info.height < 64 {
        return None;
    }
    Some((u32::from(info.width), u32::from(info.height)))
}

/// RAW containers are TIFF-based, so IFD0 orientation is read the same way.
fn container_orientation(path: &Path) -> u32 {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(_) => return 1,
    };
    let mut head = [0u8; 4096];
    let read = file.read(&mut head).unwrap_or(0);
    exif_orientation(&head[..read])
}

/// Parses an AVIF container and returns the AV1 bitstream of the primary image.
pub fn avif_still(path: &Path) -> Result<AvifStill, ImageError> {
    let mut file = File::open(path).map_err(|e| ImageError::Open(e.to_string()))?;
    let data = avif_parse::read_avif(&mut file)
        .map_err(|e| ImageError::Decode(format!("Not a readable AVIF file: {e}")))?;
    let metadata = data
        .primary_item_metadata()
        .map_err(|e| ImageError::Decode(format!("This AVIF has no usable AV1 stream: {e}")))?;
    let obu: Vec<u8> = data.primary_item.into_iter().collect();
    if obu.is_empty() {
        return Err(ImageError::Decode("This AVIF contains no image data.".to_string()));
    }
    Ok(AvifStill {
        width: metadata.max_frame_width.get(),
        height: metadata.max_frame_height.get(),
        bit_depth: metadata.bit_depth,
        obu,
    })
}

fn decode_whole(path: &Path, max_dim: u32) -> Result<DecodedImage, ImageError> {
    let reader = ImageReader::open(path)
        .map_err(|e| ImageError::Open(e.to_string()))?
        .with_guessed_format()
        .map_err(|e| ImageError::Open(e.to_string()))?;

    let (width, height) = reader.into_dimensions().map_err(|e| match e {
        image::ImageError::Unsupported(inner) => ImageError::Unsupported(inner.to_string()),
        other => ImageError::Decode(clean(other.to_string())),
    })?;

    let megapixels = (u64::from(width) * u64::from(height)) / 1_000_000;
    if megapixels > MAX_MEGAPIXELS_WHOLE_DECODE {
        return Err(ImageError::TooLarge {
            megapixels,
            limit: MAX_MEGAPIXELS_WHOLE_DECODE,
        });
    }

    let decoded = ImageReader::open(path)
        .map_err(|e| ImageError::Open(e.to_string()))?
        .with_guessed_format()
        .map_err(|e| ImageError::Open(e.to_string()))?
        .decode()
        .map_err(|e| match e {
            image::ImageError::Unsupported(inner) => ImageError::Unsupported(inner.to_string()),
            other => ImageError::Decode(clean(other.to_string())),
        })?;

    let scaled = if width > max_dim || height > max_dim {
        let (w, h) = target_size(width, height, max_dim);
        decoded.resize_exact(w, h, FilterType::Triangle)
    } else {
        decoded
    };

    let rgba = scaled.to_rgba8();
    Ok(DecodedImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

fn apply_orientation(image: RgbImage, orientation: u32) -> RgbImage {
    match orientation {
        2 => imageops::flip_horizontal(&image),
        3 => imageops::rotate180(&image),
        4 => imageops::flip_vertical(&image),
        5 => imageops::rotate90(&imageops::flip_horizontal(&image)),
        6 => imageops::rotate90(&image),
        7 => imageops::rotate270(&imageops::flip_horizontal(&image)),
        8 => imageops::rotate270(&image),
        _ => image,
    }
}

/// Minimal TIFF/EXIF reader for tag 0x0112 (Orientation).
fn exif_orientation(tiff: &[u8]) -> u32 {
    if tiff.len() < 8 {
        return 1;
    }
    let little_endian = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return 1,
    };

    let read_u16 = |at: usize| -> Option<u32> {
        let bytes = tiff.get(at..at + 2)?;
        Some(if little_endian {
            u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))
        } else {
            u32::from(u16::from_be_bytes([bytes[0], bytes[1]]))
        })
    };
    let read_u32 = |at: usize| -> Option<u32> {
        let b = tiff.get(at..at + 4)?;
        Some(if little_endian {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };

    let Some(ifd_offset) = read_u32(4).map(|v| v as usize) else {
        return 1;
    };
    let Some(count) = read_u16(ifd_offset) else {
        return 1;
    };

    for index in 0..count as usize {
        let entry = ifd_offset + 2 + index * 12;
        if read_u16(entry) == Some(0x0112) {
            // SHORT value is stored in the value field, 8 bytes into the entry.
            return read_u16(entry + 8).unwrap_or(1);
        }
    }
    1
}

/// EXIF orientation (1–8) of a JPEG or RAW file without decoding pixels.
///
/// The shell needs this when it hands a big JPEG to the platform decoder, which
/// is much faster on this SoC but does not apply orientation itself.
pub fn orientation_of(path: &Path) -> u32 {
    let Ok(mut file) = File::open(path) else {
        return 1;
    };
    let mut head = vec![0u8; 128 * 1024];
    let read = file.read(&mut head).unwrap_or(0);
    let head = &head[..read];

    if let Some(position) = head.windows(6).position(|w| w == b"Exif\0\0") {
        let orientation = exif_orientation(&head[position + 6..]);
        if orientation != 1 {
            return orientation;
        }
    }
    exif_orientation(head)
}

fn clean(message: String) -> String {
    if message.contains("Not enough bytes") {
        "The file is empty or truncated.".to_string()
    } else if message.contains("does not support the color type") {
        "This image uses a pixel layout the decoder does not support yet.".to_string()
    } else {
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tiny_jpeg(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                pixels.extend_from_slice(&[(x % 256) as u8, (y % 256) as u8, 128]);
            }
        }
        let mut out = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80);
        encoder
            .encode(&pixels, width, height, image::ExtendedColorType::Rgb8)
            .expect("encode");
        out
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("vaultline-test-{}-{name}", std::process::id()));
        path
    }

    #[test]
    fn refuses_a_missing_file_with_a_typed_error() {
        let err = decode_scaled(Path::new("/definitely/not/here.png"), 256).unwrap_err();
        assert!(matches!(err, ImageError::Open(_)));
    }

    #[test]
    fn unsupported_formats_say_why() {
        let err = decode_scaled(Path::new("/tmp/IMG_0001.heic"), 256).unwrap_err();
        assert!(err.to_string().contains("not in this build"));
    }

    #[test]
    fn raw_files_show_their_embedded_preview() {
        // A RAW container is a wrapper around a JPEG preview; the scanner must
        // find it without any knowledge of the vendor's IFD layout.
        let jpeg = tiny_jpeg(320, 200);
        let path = temp_path("preview.cr2");
        let mut file = File::create(&path).expect("create");
        // TIFF header with IFD0 orientation = 6, like a portrait camera RAW.
        let mut tiff = vec![b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00];
        tiff.extend_from_slice(&[0x01, 0x00, 0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00]);
        tiff.resize(512, 0);
        file.write_all(&tiff).expect("header");
        file.write_all(&jpeg).expect("jpeg");
        file.write_all(&[0u8; 128]).expect("tail");
        drop(file);

        // IFD0 orientation 6 rotates the 320×200 preview to portrait.
        let decoded = decode_scaled(&path, 1280).expect("decode preview");
        assert_eq!((decoded.width, decoded.height), (200, 320));

        // The same preview, as bytes the platform decoder can take.
        let preview = raw_preview(&path).expect("extract preview");
        assert_eq!((preview.width, preview.height), (320, 200));
        assert_eq!(&preview.jpeg[..3], &[0xFF, 0xD8, 0xFF]);
        assert_eq!(&preview.jpeg[preview.jpeg.len() - 2..], &[0xFF, 0xD9]);
        assert_eq!(preview.orientation, 6);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn raw_without_preview_says_so() {
        let path = temp_path("empty.nef");
        std::fs::write(&path, [0u8; 2048]).expect("write");
        let err = decode_scaled(&path, 1280).unwrap_err();
        assert!(err.to_string().contains("no embedded JPEG preview"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn orientation_parser_handles_little_endian() {
        // II, 42, IFD0 at offset 8, one entry: 0x0112 SHORT 1 value 6.
        let tiff = [
            b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
        ];
        assert_eq!(exif_orientation(&tiff), 6);
    }

    #[test]
    fn thumbnail_is_a_small_jpeg() {
        let path = temp_path("thumb.jpg");
        std::fs::write(&path, tiny_jpeg(800, 600)).expect("write");
        let thumb = thumbnail(&path, 256, 78).expect("thumbnail");
        assert!(thumb.width <= 256 && thumb.height <= 256);
        assert_eq!((thumb.width, thumb.height), (256, 192));
        assert_eq!(&thumb.jpeg[..3], &[0xFF, 0xD8, 0xFF]);
        assert_eq!(&thumb.jpeg[thumb.jpeg.len() - 2..], &[0xFF, 0xD9]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn thumbnail_composites_transparency_onto_the_backdrop() {
        // One fully transparent pixel and one opaque white pixel.
        let rgba = [0u8, 0, 0, 0, 255, 255, 255, 255];
        let thumb = encode_thumbnail(2, 1, &rgba, 90).expect("encode");
        assert_eq!((thumb.width, thumb.height), (2, 1));
        assert!(!thumb.jpeg.is_empty());
        // Incomplete pixel buffers are refused instead of reading past the end.
        assert!(encode_thumbnail(2, 1, &rgba[..4], 90).is_err());
    }

    #[test]
    fn argb_frames_encode_like_rgba_ones() {
        // 0xFFRRGGBB is the layout Bitmap.getPixels returns.
        let argb: [i32; 2] = [0xFF00_0000u32 as i32, 0xFFFF_FFFFu32 as i32];
        let thumb = encode_argb(2, 1, &argb, 80).expect("encode");
        assert_eq!(&thumb.jpeg[..3], &[0xFF, 0xD8, 0xFF]);
        assert!(encode_argb(2, 1, &argb[..1], 80).is_err());
    }

    #[test]
    fn target_size_preserves_aspect() {
        assert_eq!(target_size(4000, 3000, 1600), (1600, 1200));
        assert_eq!(target_size(800, 600, 1600), (800, 600));
        assert_eq!(target_size(3000, 4000, 1600), (1200, 1600));
    }
}
