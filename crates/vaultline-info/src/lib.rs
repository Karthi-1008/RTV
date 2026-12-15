//! A MediaInfo-style report for one file.
//!
//! `inspect(path)` reads only headers (the first MiB, plus seeks into the file for
//! containers whose index sits elsewhere) and returns a [`Report`]: a list of
//! titled sections of `key -> value` text, in the order a person reads them:
//! General, then Image / Video / Audio / Text tracks, then Metadata, Camera, GPS,
//! Color profile, Document, Archive.
//!
//! Nothing is decoded and nothing here allocates in proportion to the file: every
//! walk is capped by an iteration count and every read by a byte count. A damaged
//! file produces a shorter report, not an error.

mod audio;
mod bytes;
mod color;
mod document;
mod icc;
mod image;
mod isobmff;
mod matroska;
mod riff;
mod tiff;

use std::fs::File;
use std::path::Path;

use serde::Serialize;

use bytes::{grouped, human_size, read_at};

#[derive(Debug, Default, Clone, Serialize)]
pub struct Section {
    pub title: String,
    pub fields: Vec<(String, String)>,
}

impl Section {
    pub fn new(title: &str) -> Self {
        Section { title: title.to_string(), fields: Vec::new() }
    }

    pub fn add(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        if !value.is_empty() {
            self.fields.push((key.to_string(), value));
        }
    }

    /// Replaces the first field with this key, or appends it.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        if value.is_empty() {
            return;
        }
        match self.fields.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => self.fields.push((key.to_string(), value)),
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.fields.iter().any(|(k, _)| k == key)
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    /// Stable id of what the bytes are ("jpeg", "mp4", "mkv", "pdf", "text" …).
    pub kind: String,
    pub sections: Vec<Section>,
    /// True when the shell should add what the platform's MediaExtractor knows
    /// (containers parsed here only to the level of "what is it").
    pub needs_platform: bool,
}

impl Report {
    pub fn push(&mut self, section: Section) {
        if !section.is_empty() {
            self.sections.push(section);
        }
    }

    pub fn general(&mut self) -> &mut Section {
        if self.sections.is_empty() {
            self.sections.push(Section::new("General"));
        }
        &mut self.sections[0]
    }
}

/// What the first bytes say the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Jpeg, Png, Gif, Webp, Bmp, Ico, Tiff, Jxl, Jp2, Svg,
    Isobmff, Matroska, Avi, Wav, Mp3, Flac, Ogg, Aac, Aiff,
    Pdf, Zip, Ole, Rtf, Font, Gzip, Rar, SevenZ, Tar,
    Ts, Flv, Asf, MpegPs, Text, Unknown,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::Jpeg => "jpeg", Kind::Png => "png", Kind::Gif => "gif", Kind::Webp => "webp",
            Kind::Bmp => "bmp", Kind::Ico => "ico", Kind::Tiff => "tiff", Kind::Jxl => "jxl",
            Kind::Jp2 => "jp2", Kind::Svg => "svg", Kind::Isobmff => "isobmff",
            Kind::Matroska => "matroska", Kind::Avi => "avi", Kind::Wav => "wav",
            Kind::Mp3 => "mp3", Kind::Flac => "flac", Kind::Ogg => "ogg", Kind::Aac => "aac",
            Kind::Aiff => "aiff", Kind::Pdf => "pdf", Kind::Zip => "zip", Kind::Ole => "ole2",
            Kind::Rtf => "rtf", Kind::Font => "font", Kind::Gzip => "gzip", Kind::Rar => "rar",
            Kind::SevenZ => "7z", Kind::Tar => "tar", Kind::Ts => "mpegts", Kind::Flv => "flv",
            Kind::Asf => "asf", Kind::MpegPs => "mpegps", Kind::Text => "text",
            Kind::Unknown => "unknown",
        }
    }
}

fn sniff(head: &[u8], ext: &str) -> Kind {
    let starts = |s: &[u8]| head.starts_with(s);
    if starts(&[0xFF, 0xD8, 0xFF]) { return Kind::Jpeg; }
    if starts(&[0x89, b'P', b'N', b'G']) { return Kind::Png; }
    if starts(b"GIF8") { return Kind::Gif; }
    if head.len() >= 12 && &head[0..4] == b"RIFF" {
        return match &head[8..12] {
            b"WEBP" => Kind::Webp,
            b"WAVE" => Kind::Wav,
            b"AVI " | b"AVIX" => Kind::Avi,
            _ => Kind::Unknown,
        };
    }
    if starts(b"fLaC") { return Kind::Flac; }
    if starts(b"OggS") { return Kind::Ogg; }
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) { return Kind::Matroska; }
    if head.len() >= 12 && &head[4..8] == b"ftyp" { return Kind::Isobmff; }
    if head.len() >= 12 && &head[4..8] == b"moov" || head.len() >= 12 && &head[4..8] == b"mdat" && ext == "mov" {
        return Kind::Isobmff;
    }
    if starts(b"%PDF") { return Kind::Pdf; }
    if starts(&[0xD0, 0xCF, 0x11, 0xE0]) { return Kind::Ole; }
    if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") { return Kind::Zip; }
    if starts(b"{\\rtf") { return Kind::Rtf; }
    if starts(b"FORM") && head.len() >= 12 && (&head[8..12] == b"AIFF" || &head[8..12] == b"AIFC") {
        return Kind::Aiff;
    }
    if starts(&[0xFF, 0x0A]) || starts(&[0, 0, 0, 0x0C, b'J', b'X', b'L', b' ']) { return Kind::Jxl; }
    if starts(&[0, 0, 0, 0x0C, b'j', b'P', b' ', b' ']) || starts(&[0xFF, 0x4F, 0xFF, 0x51]) { return Kind::Jp2; }
    if starts(&[0, 0, 1, 0]) && head.len() >= 6 && (head[4] != 0 || head[5] != 0) { return Kind::Ico; }
    if starts(b"II*\0") || starts(b"MM\0*") { return Kind::Tiff; }
    if starts(b"BM") && head.len() >= 18 {
        let dib = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
        if matches!(dib, 12 | 40 | 52 | 56 | 64 | 108 | 124) { return Kind::Bmp; }
    }
    if starts(b"ID3") { return Kind::Mp3; }
    if starts(&[0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11]) { return Kind::Asf; }
    if starts(b"FLV\x01") { return Kind::Flv; }
    if starts(&[0, 0, 1, 0xBA]) { return Kind::MpegPs; }
    if starts(&[0x1F, 0x8B]) { return Kind::Gzip; }
    if starts(b"Rar!\x1A\x07") { return Kind::Rar; }
    if starts(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) { return Kind::SevenZ; }
    if starts(&[0, 1, 0, 0]) || starts(b"OTTO") || starts(b"true") || starts(b"wOFF") || starts(b"wOF2") {
        return Kind::Font;
    }
    if head.len() > 262 && &head[257..262] == b"ustar" { return Kind::Tar; }
    if head.len() >= 565 && head[0] == 0x47 && head[188] == 0x47 && head[376] == 0x47 { return Kind::Ts; }
    if head.len() >= 780 && head[4] == 0x47 && head[196] == 0x47 && head[388] == 0x47 { return Kind::Ts; }
    // MPEG audio / ADTS only by extension: a bare 0xFF sync is too common to trust.
    if head.len() >= 4 && head[0] == 0xFF && (head[1] & 0xE0) == 0xE0 {
        if ext == "aac" { return Kind::Aac; }
        if matches!(ext, "mp3" | "mp2" | "mpa") { return Kind::Mp3; }
    }
    if head.starts_with(&[0xFF, 0xF1]) || head.starts_with(&[0xFF, 0xF9]) {
        return Kind::Aac;
    }
    let text_start = head.iter().skip_while(|c| c.is_ascii_whitespace()).take(512).copied().collect::<Vec<u8>>();
    if text_start.starts_with(b"<svg") || (text_start.starts_with(b"<?xml") && String::from_utf8_lossy(head).contains("<svg")) {
        return Kind::Svg;
    }
    if document::looks_like_text(head) { return Kind::Text; }
    Kind::Unknown
}

const HEAD_BYTES: usize = 1024 * 1024;

pub fn inspect(path: &Path) -> Report {
    let mut rep = Report::default();
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();

    {
        let general = rep.general();
        general.title = "General".to_string();
        general.add("File name", name.clone());
        general.add("Folder", path.parent().and_then(|p| p.to_str()).unwrap_or(""));
        general.add("File size", format!("{} ({} bytes)", human_size(size), grouped(size)));
        if let Some(modified) = meta.as_ref().and_then(|m| m.modified().ok()) {
            if let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH) {
                general.add("Modified", bytes::unix_date(since.as_secs() as i64));
            }
        }
        if !ext.is_empty() {
            general.add("Extension", ext.clone());
        }
    }

    let Ok(mut file) = File::open(path) else {
        rep.general().add("Error", "The file could not be opened.");
        return rep;
    };
    let head = read_at(&mut file, 0, HEAD_BYTES).unwrap_or_default();
    if head.is_empty() {
        rep.general().add("Format", "Empty file");
        rep.kind = "empty".to_string();
        return rep;
    }

    let kind = sniff(&head, &ext);
    rep.kind = kind.id().to_string();
    if let Some(note) = extension_note(kind, &ext, &head) {
        rep.general().add("Extension check", note);
    }

    match kind {
        Kind::Jpeg => image::jpeg(&head, &mut rep),
        Kind::Png => image::png(&mut file, size, &mut rep),
        Kind::Gif => image::gif(&mut file, size, &mut rep),
        Kind::Webp => image::webp(&mut file, size, &mut rep),
        Kind::Bmp => image::bmp(&head, size, &mut rep),
        Kind::Ico => image::ico(&head, &mut rep),
        Kind::Tiff => image::tiff_file(&mut file, size, &ext, &mut rep),
        Kind::Jxl => image::jxl(&mut file, size, &mut rep),
        Kind::Jp2 => image::jp2(&mut file, size, &mut rep),
        Kind::Svg => image::svg(&head, &mut rep),
        Kind::Isobmff => isobmff::inspect(&mut file, size, &ext, &mut rep),
        Kind::Matroska => matroska::inspect(&mut file, size, &mut rep),
        Kind::Avi => riff::avi(&mut file, size, &mut rep),
        Kind::Wav => riff::wav(&mut file, size, &mut rep),
        Kind::Mp3 => audio::mp3(&mut file, size, &head, &mut rep),
        Kind::Flac => audio::flac(&mut file, size, &mut rep),
        Kind::Ogg => audio::ogg(&mut file, size, &head, &mut rep),
        Kind::Aac => audio::aac(&head, size, &mut rep),
        Kind::Aiff => audio::aiff(&head, size, &mut rep),
        Kind::Pdf => document::pdf(&mut file, size, &mut rep),
        Kind::Zip => document::zip_family(path, &ext, &mut rep),
        Kind::Ole => document::ole(&ext, &mut rep),
        Kind::Rtf => document::rtf(&head, &mut rep),
        Kind::Font => document::font(&mut file, size, &head, &mut rep),
        Kind::Gzip | Kind::Rar | Kind::SevenZ | Kind::Tar => document::archive_other(kind.id(), &head, &mut rep),
        Kind::Ts | Kind::Flv | Kind::Asf | Kind::MpegPs => {
            let g = rep.general();
            g.set("Format", match kind {
                Kind::Ts => "MPEG Transport Stream",
                Kind::Flv => "Flash Video",
                Kind::Asf => "Windows Media (ASF)",
                _ => "MPEG Program Stream",
            });
            rep.needs_platform = true;
        }
        Kind::Text => document::text(&mut file, size, &head, &ext, &mut rep),
        Kind::Unknown => {
            let g = rep.general();
            g.set("Format", "Unknown");
            g.add("First bytes", bytes::hex(&head, 16));
        }
    }
    rep
}

/// Says when the name and the bytes disagree (a PNG called .jpg).
fn extension_note(kind: Kind, ext: &str, head: &[u8]) -> Option<String> {
    let expected: &[&str] = match kind {
        Kind::Jpeg => &["jpg", "jpeg", "jpe", "jfif", "jfi", "pjpeg", "pjp"],
        Kind::Png => &["png", "apng"],
        Kind::Gif => &["gif"],
        Kind::Webp => &["webp"],
        Kind::Bmp => &["bmp", "dib"],
        Kind::Ico => &["ico", "cur"],
        Kind::Wav => &["wav", "wave"],
        Kind::Flac => &["flac"],
        Kind::Pdf => &["pdf"],
        Kind::Matroska => &["mkv", "webm", "mka", "mk3d"],
        Kind::Avi => &["avi"],
        Kind::Ogg => &["ogg", "oga", "ogv", "ogx", "opus", "spx"],
        _ => return None,
    };
    if ext.is_empty() {
        return Some(format!("no extension; the content is {}", kind.id()));
    }
    if expected.contains(&ext) {
        return None;
    }
    let _ = head;
    Some(format!("the extension says .{ext} but the content is {}", kind.id()))
}
