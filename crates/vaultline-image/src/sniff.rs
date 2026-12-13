//! Content-based image detection.
//!
//! Extensions lie: a PNG saved as `.jpg`, a camera file renamed to `.dat`, a
//! download with no extension at all. The viewer and the thumbnailer read the
//! first bytes only when a decode has already failed (or the extension is
//! unknown), so the happy path costs nothing extra.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Jpeg,
    Png,
    Gif,
    Webp,
    Bmp,
    Ico,
    Tiff,
    Pnm,
    Dds,
    Hdr,
    Exr,
    Qoi,
    Farbfeld,
    Avif,
    Heif,
    Jxl,
    Jp2,
    Svg,
    Unknown,
}

impl ImageKind {
    /// Stable ids shared with Kotlin (`ImageDecode`).
    pub fn id(self) -> &'static str {
        match self {
            ImageKind::Jpeg => "jpeg",
            ImageKind::Png => "png",
            ImageKind::Gif => "gif",
            ImageKind::Webp => "webp",
            ImageKind::Bmp => "bmp",
            ImageKind::Ico => "ico",
            ImageKind::Tiff => "tiff",
            ImageKind::Pnm => "pnm",
            ImageKind::Dds => "dds",
            ImageKind::Hdr => "hdr",
            ImageKind::Exr => "exr",
            ImageKind::Qoi => "qoi",
            ImageKind::Farbfeld => "farbfeld",
            ImageKind::Avif => "avif",
            ImageKind::Heif => "heif",
            ImageKind::Jxl => "jxl",
            ImageKind::Jp2 => "jp2",
            ImageKind::Svg => "svg",
            ImageKind::Unknown => "unknown",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ImageKind::Jpeg => "JPEG",
            ImageKind::Png => "PNG",
            ImageKind::Gif => "GIF",
            ImageKind::Webp => "WebP",
            ImageKind::Bmp => "BMP",
            ImageKind::Ico => "ICO",
            ImageKind::Tiff => "TIFF",
            ImageKind::Pnm => "PNM",
            ImageKind::Dds => "DDS",
            ImageKind::Hdr => "Radiance HDR",
            ImageKind::Exr => "OpenEXR",
            ImageKind::Qoi => "QOI",
            ImageKind::Farbfeld => "farbfeld",
            ImageKind::Avif => "AVIF",
            ImageKind::Heif => "HEIF",
            ImageKind::Jxl => "JPEG XL",
            ImageKind::Jp2 => "JPEG 2000",
            ImageKind::Svg => "SVG",
            ImageKind::Unknown => "unknown",
        }
    }
}

pub fn sniff(head: &[u8]) -> ImageKind {
    if head.len() >= 3 && head[..3] == [0xFF, 0xD8, 0xFF] {
        return ImageKind::Jpeg;
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return ImageKind::Png;
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return ImageKind::Gif;
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return ImageKind::Webp;
    }
    if head.starts_with(b"DDS ") {
        return ImageKind::Dds;
    }
    if head.starts_with(b"qoif") {
        return ImageKind::Qoi;
    }
    if head.starts_with(b"farbfeld") {
        return ImageKind::Farbfeld;
    }
    if head.starts_with(&[0x76, 0x2F, 0x31, 0x01]) {
        return ImageKind::Exr;
    }
    if head.starts_with(b"#?RADIANCE") || head.starts_with(b"#?RGBE") {
        return ImageKind::Hdr;
    }
    if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") || head.starts_with(b"II+\0") {
        return ImageKind::Tiff;
    }
    if head.starts_with(&[0xFF, 0x0A])
        || head.starts_with(&[0, 0, 0, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A])
    {
        return ImageKind::Jxl;
    }
    if head.starts_with(&[0, 0, 0, 0x0C, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A])
        || head.starts_with(&[0xFF, 0x4F, 0xFF, 0x51])
    {
        return ImageKind::Jp2;
    }
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return sniff_ftyp(head);
    }
    if head.len() >= 6 && head[0] == 0 && head[1] == 0 && (head[2] == 1 || head[2] == 2) && head[3] == 0 && (head[4] != 0 || head[5] != 0) {
        return ImageKind::Ico;
    }
    if head.len() >= 18 && head.starts_with(b"BM") {
        let dib = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
        if matches!(dib, 12 | 40 | 52 | 56 | 64 | 108 | 124) {
            return ImageKind::Bmp;
        }
    }
    if head.len() >= 3 && head[0] == b'P' && (b'1'..=b'6').contains(&head[1]) && head[2].is_ascii_whitespace() {
        return ImageKind::Pnm;
    }
    if looks_like_svg(head) {
        return ImageKind::Svg;
    }
    ImageKind::Unknown
}

/// ISO-BMFF `ftyp` box: AVIF and HEIF share the container, so the brand list
/// decides. `mif1` alone is ambiguous and is treated as AVIF only when an
/// `avif`/`avis` brand is listed too.
fn sniff_ftyp(head: &[u8]) -> ImageKind {
    let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let end = size.clamp(16, head.len());
    let mut avif = &head[8..12] == b"avif" || &head[8..12] == b"avis";
    let mut heif = false;
    let mut at = 16;
    while at + 4 <= end {
        let brand = &head[at..at + 4];
        if brand == b"avif" || brand == b"avis" {
            avif = true;
        }
        if matches!(brand, b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1") {
            heif = true;
        }
        at += 4;
    }
    let major = &head[8..12];
    if matches!(major, b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis") {
        heif = true;
    }
    if avif {
        ImageKind::Avif
    } else if heif || major == b"mif1" || major == b"msf1" {
        ImageKind::Heif
    } else {
        ImageKind::Unknown
    }
}

fn looks_like_svg(head: &[u8]) -> bool {
    let text = match std::str::from_utf8(head) {
        Ok(t) => t,
        // A cut-off multi-byte character at the end of the window is fine.
        Err(e) => std::str::from_utf8(&head[..e.valid_up_to()]).unwrap_or(""),
    };
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("<svg") {
        return true;
    }
    (trimmed.starts_with("<?xml") || trimmed.starts_with("<!DOCTYPE svg") || trimmed.starts_with("<!--"))
        && trimmed.contains("<svg")
}

pub fn sniff_file(path: &Path) -> io::Result<ImageKind> {
    let mut file = File::open(path)?;
    let mut head = [0u8; 512];
    let mut filled = 0;
    while filled < head.len() {
        match file.read(&mut head[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(sniff(&head[..filled]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_common_signatures() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), ImageKind::Jpeg);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), ImageKind::Png);
        assert_eq!(sniff(b"GIF89a...."), ImageKind::Gif);
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WEBPVP8 "), ImageKind::Webp);
        assert_eq!(sniff(b"II*\0\x08\0\0\0"), ImageKind::Tiff);
        assert_eq!(sniff(&[0xFF, 0x0A, 0, 0]), ImageKind::Jxl);
        assert_eq!(sniff(b"<?xml version=\"1.0\"?><svg xmlns=\"x\"/>"), ImageKind::Svg);
    }

    #[test]
    fn avif_and_heif_are_told_apart() {
        let mut avif = vec![0, 0, 0, 24];
        avif.extend_from_slice(b"ftypavif");
        avif.extend_from_slice(&[0, 0, 0, 0]);
        avif.extend_from_slice(b"mif1avif");
        assert_eq!(sniff(&avif), ImageKind::Avif);

        let mut heic = vec![0, 0, 0, 24];
        heic.extend_from_slice(b"ftypheic");
        heic.extend_from_slice(&[0, 0, 0, 0]);
        heic.extend_from_slice(b"mif1heic");
        assert_eq!(sniff(&heic), ImageKind::Heif);
    }

    #[test]
    fn plain_text_is_not_an_image() {
        assert_eq!(sniff(b"hello world"), ImageKind::Unknown);
    }
}
