//! Decoders for the two formats the `image` crate does not carry: JPEG XL and
//! JPEG 2000. Both are optional cargo features (`jxl`, `jp2`, on by default) so
//! a problem in one crate can be cut out with `--no-default-features` without
//! touching the rest of the decoder.
//!
//! Both decode *whole* images on a 939 MB device, so each has its own ceiling:
//!  * JPEG XL renders into f32 channels (16 bytes per RGBA pixel before the
//!    8-bit copy), so it is capped at `JXL_MAX_MEGAPIXELS`.
//!  * JPEG 2000 can be decoded at a reduced resolution (`reduce` halves both
//!    sides per step), so the shell never materialises more than it needs and
//!    there is no megapixel ceiling.
//!
//! API note: written against jxl-oxide 0.11 and jpeg2k 0.9. If a crate bump
//! moved a method, only the function that names it needs to change.

use std::path::Path;

use super::{DecodedImage, ImageError};

/// f32 render buffers make larger JPEG XL files unaffordable here.
pub const JXL_MAX_MEGAPIXELS: u64 = 8;

#[cfg(feature = "jxl")]
pub fn decode_jxl(path: &Path, max_dim: u32) -> Result<DecodedImage, ImageError> {
    use image::imageops::{self, FilterType};
    use image::RgbaImage;
    use jxl_oxide::JxlImage;

    let image = JxlImage::builder()
        .open(path)
        .map_err(|e| ImageError::Decode(format!("Not a readable JPEG XL file: {e}")))?;
    let (width, height) = (image.width(), image.height());
    let megapixels = (u64::from(width) * u64::from(height)) / 1_000_000;
    if megapixels > JXL_MAX_MEGAPIXELS {
        return Err(ImageError::TooLarge {
            megapixels,
            limit: JXL_MAX_MEGAPIXELS,
        });
    }

    let render = image
        .render_frame(0)
        .map_err(|e| ImageError::Decode(format!("The JPEG XL image could not be decoded: {e}")))?;
    let frame = render.image_all_channels();
    let channels = frame.channels();
    let (w, h) = (frame.width() as u32, frame.height() as u32);
    let samples = frame.buf();
    let pixel_count = (w as usize) * (h as usize);
    if w == 0 || h == 0 || samples.len() < pixel_count * channels {
        return Err(ImageError::Decode(
            "The JPEG XL image data is incomplete.".to_string(),
        ));
    }

    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let mut rgba: Vec<u8> = Vec::with_capacity(pixel_count * 4);
    match channels {
        1 => {
            for px in samples.chunks_exact(1).take(pixel_count) {
                let g = to_u8(px[0]);
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        2 => {
            for px in samples.chunks_exact(2).take(pixel_count) {
                let g = to_u8(px[0]);
                rgba.extend_from_slice(&[g, g, g, to_u8(px[1])]);
            }
        }
        3 => {
            for px in samples.chunks_exact(3).take(pixel_count) {
                rgba.extend_from_slice(&[to_u8(px[0]), to_u8(px[1]), to_u8(px[2]), 255]);
            }
        }
        4 => {
            for px in samples.chunks_exact(4).take(pixel_count) {
                rgba.extend_from_slice(&[to_u8(px[0]), to_u8(px[1]), to_u8(px[2]), to_u8(px[3])]);
            }
        }
        _ => {
            return Err(ImageError::Unsupported(
                "This JPEG XL file uses a channel layout (CMYK or extra channels) that is not shown yet."
                    .to_string(),
            ))
        }
    }
    // The f32 buffers are the big allocation; release them before resizing.
    drop(frame);
    drop(render);
    drop(image);

    let buffer = RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| ImageError::Decode("The JPEG XL dimensions are inconsistent.".to_string()))?;
    if w > max_dim || h > max_dim {
        let (rw, rh) = super::target_size(w, h, max_dim);
        let resized = imageops::resize(&buffer, rw, rh, FilterType::Triangle);
        return Ok(DecodedImage {
            width: resized.width(),
            height: resized.height(),
            rgba: resized.into_raw(),
        });
    }
    Ok(DecodedImage {
        width: buffer.width(),
        height: buffer.height(),
        rgba: buffer.into_raw(),
    })
}

#[cfg(not(feature = "jxl"))]
pub fn decode_jxl(_path: &Path, _max_dim: u32) -> Result<DecodedImage, ImageError> {
    Err(ImageError::Unsupported(
        "JPEG XL support was not compiled into this build".to_string(),
    ))
}

/// Pixel size of a JPEG 2000 codestream, read from its SIZ marker
/// (`FF 4F FF 51`), which sits near the start of both raw codestreams and JP2
/// containers. No decoding happens, so the shell can pick a `reduce` factor.
#[cfg(feature = "jp2")]
fn jp2_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let limit = bytes.len().min(8192);
    let at = bytes[..limit]
        .windows(4)
        .position(|w| w == [0xFF, 0x4F, 0xFF, 0x51])?;
    let be = |offset: usize| -> Option<u32> {
        let b = bytes.get(at + offset..at + offset + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (xsiz, ysiz, xo, yo) = (be(8)?, be(12)?, be(16)?, be(20)?);
    Some((xsiz.checked_sub(xo)?, ysiz.checked_sub(yo)?))
}

#[cfg(feature = "jp2")]
pub fn decode_jp2(path: &Path, max_dim: u32) -> Result<DecodedImage, ImageError> {
    use image::imageops::{self, FilterType};
    use image::RgbaImage;
    use jpeg2k::{DecodeParameters, Image, ImagePixelData};

    let bytes = std::fs::read(path).map_err(|e| ImageError::Open(e.to_string()))?;
    if bytes.len() > 96 * 1024 * 1024 {
        return Err(ImageError::Unsupported(
            "This JPEG 2000 file is larger than 96 MB.".to_string(),
        ));
    }
    let (width, height) = jp2_size(&bytes)
        .ok_or_else(|| ImageError::Decode("Not a readable JPEG 2000 file.".to_string()))?;

    // Largest reduce factor that still leaves the long edge >= max_dim. Each
    // step halves both sides and the decode cost with it.
    let longest = width.max(height);
    let mut reduce = 0u32;
    while reduce < 5 && (longest >> (reduce + 1)) >= max_dim {
        reduce += 1;
    }

    // A codestream with fewer decomposition levels than `reduce` is refused by
    // the decoder; step down until it accepts.
    let mut decoded = None;
    let mut last_error = String::new();
    loop {
        match Image::from_bytes_with(&bytes, DecodeParameters::new().reduce(reduce)) {
            Ok(image) => {
                decoded = Some(image);
                break;
            }
            Err(e) => {
                last_error = e.to_string();
                if reduce == 0 {
                    break;
                }
                reduce -= 1;
            }
        }
    }
    let image = decoded.ok_or_else(|| {
        ImageError::Decode(format!("The JPEG 2000 image could not be decoded: {last_error}"))
    })?;

    let data = image
        .get_pixels(Some(255))
        .map_err(|e| ImageError::Decode(format!("The JPEG 2000 pixels could not be read: {e}")))?;
    let (w, h) = (data.width, data.height);
    let pixel_count = (w as usize) * (h as usize);
    let hi = |v: u16| (v >> 8) as u8;
    let mut rgba: Vec<u8> = Vec::with_capacity(pixel_count * 4);

    // `get_pixels` already converted every component into one packed layout.
    match data.data {
        ImagePixelData::L8(p) => {
            for &g in p.iter().take(pixel_count) {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        ImagePixelData::La8(p) => {
            for px in p.chunks_exact(2).take(pixel_count) {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
        }
        ImagePixelData::Rgb8(p) => {
            for px in p.chunks_exact(3).take(pixel_count) {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        ImagePixelData::Rgba8(p) => {
            let take = pixel_count * 4;
            if p.len() < take {
                return Err(ImageError::Decode(
                    "The JPEG 2000 image data is incomplete.".to_string(),
                ));
            }
            rgba.extend_from_slice(&p[..take]);
        }
        ImagePixelData::L16(p) => {
            for &v in p.iter().take(pixel_count) {
                let g = hi(v);
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        ImagePixelData::La16(p) => {
            for px in p.chunks_exact(2).take(pixel_count) {
                let g = hi(px[0]);
                rgba.extend_from_slice(&[g, g, g, hi(px[1])]);
            }
        }
        ImagePixelData::Rgb16(p) => {
            for px in p.chunks_exact(3).take(pixel_count) {
                rgba.extend_from_slice(&[hi(px[0]), hi(px[1]), hi(px[2]), 255]);
            }
        }
        ImagePixelData::Rgba16(p) => {
            for px in p.chunks_exact(4).take(pixel_count) {
                rgba.extend_from_slice(&[hi(px[0]), hi(px[1]), hi(px[2]), hi(px[3])]);
            }
        }
    }

    let buffer = RgbaImage::from_raw(w, h, rgba)
        .ok_or_else(|| ImageError::Decode("The JPEG 2000 dimensions are inconsistent.".to_string()))?;
    if w > max_dim || h > max_dim {
        let (rw, rh) = super::target_size(w, h, max_dim);
        let resized = imageops::resize(&buffer, rw, rh, FilterType::Triangle);
        return Ok(DecodedImage {
            width: resized.width(),
            height: resized.height(),
            rgba: resized.into_raw(),
        });
    }
    Ok(DecodedImage {
        width: buffer.width(),
        height: buffer.height(),
        rgba: buffer.into_raw(),
    })
}

#[cfg(not(feature = "jp2"))]
pub fn decode_jp2(_path: &Path, _max_dim: u32) -> Result<DecodedImage, ImageError> {
    Err(ImageError::Unsupported(
        "JPEG 2000 support was not compiled into this build".to_string(),
    ))
}
