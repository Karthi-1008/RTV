#![forbid(unsafe_code)]
//! Image decoding for the viewer.
//!
//! Rules that come from the hardware report (939 MB RAM, ARMv7):
//!  * **JPEG is decoded at a reduced DCT scale**, so a 20 MP camera photo is
//!    never materialised at full size. The earlier megapixel cap was a bug in
//!    practice: it rejected ordinary phone/camera photos instead of opening them.
//!  * Other formats are still capped, because they cannot be scaled while
//!    decoding without their own decoders.
//!  * EXIF orientation is applied, otherwise every portrait phone photo shows
//!    sideways.
//!  * Corrupt or unsupported input returns a typed message; never a panic.

use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use image::imageops::{self, FilterType};
use image::{ImageReader, RgbImage};
use jpeg_decoder::PixelFormat;

/// Non-JPEG formats are decoded whole, so they keep a ceiling.
pub const MAX_MEGAPIXELS_WHOLE_DECODE: u64 = 24;

#[derive(Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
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

/// Formats named in the product spec but not in this build's decoder set.
const UNSUPPORTED_EXT: &[&str] = &[
    "heic", "heif", "avif", "jxl", "jp2", "j2k", "svg", "dng", "cr2", "cr3", "nef", "nrw", "arw",
    "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "3fr", "erf", "kdc", "mrw", "x3f", "iiq",
];

pub fn decode_scaled(path: &Path, max_dim: u32) -> Result<DecodedImage, ImageError> {
    if let Some(extension) = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
    {
        if UNSUPPORTED_EXT.contains(&extension.as_str()) {
            return Err(ImageError::Unsupported(format!(
                ".{extension} needs a decoder that is not in this build yet"
            )));
        }
    }

    if looks_like_jpeg(path)? {
        decode_jpeg(path, max_dim)
    } else {
        decode_whole(path, max_dim)
    }
}

fn looks_like_jpeg(path: &Path) -> Result<bool, ImageError> {
    let mut header = [0u8; 3];
    let mut file = File::open(path).map_err(|e| ImageError::Open(e.to_string()))?;
    let read = file.read(&mut header).map_err(|e| ImageError::Open(e.to_string()))?;
    Ok(read == 3 && header == [0xFF, 0xD8, 0xFF])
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
    let mut decoder = jpeg_decoder::Decoder::new(BufReader::new(file));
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
    let orientation = decoder.exif_data().map(exif_orientation).unwrap_or(1);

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
    fn orientation_parser_handles_little_endian() {
        // II, 42, IFD0 at offset 8, one entry: 0x0112 SHORT 1 value 6.
        let tiff = [
            b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
        ];
        assert_eq!(exif_orientation(&tiff), 6);
    }

    #[test]
    fn target_size_preserves_aspect() {
        assert_eq!(target_size(4000, 3000, 1600), (1600, 1200));
        assert_eq!(target_size(800, 600, 1600), (800, 600));
        assert_eq!(target_size(3000, 4000, 1600), (1200, 1600));
    }
}
