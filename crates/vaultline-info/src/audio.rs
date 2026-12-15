//! Stand-alone audio: MP3 (ID3 + frame header + VBR/LAME), FLAC, Ogg (Vorbis, Opus,
//! FLAC-in-Ogg), AAC (ADTS) and AIFF.

use std::fs::File;

use crate::bytes::*;
use crate::{Report, Section};

// --- MP3 --------------------------------------------------------------------------

fn syncsafe(b: &[u8], o: usize) -> Option<usize> {
    let s = b.get(o..o + 4)?;
    Some(((s[0] as usize & 0x7F) << 21) | ((s[1] as usize & 0x7F) << 14) | ((s[2] as usize & 0x7F) << 7) | (s[3] as usize & 0x7F))
}

fn id3_text(b: &[u8]) -> String {
    let Some((&enc, rest)) = b.split_first() else { return String::new() };
    match enc {
        1 | 2 => {
            if rest.starts_with(&[0xFF, 0xFE]) { utf16(&rest[2..], false) }
            else if rest.starts_with(&[0xFE, 0xFF]) { utf16(&rest[2..], true) }
            else { utf16(rest, enc == 2) }
        }
        3 => utf8_lossy_trim(rest),
        _ => cstr(rest),
    }
    .trim()
    .to_string()
}

pub fn mp3(file: &mut File, size: u64, head: &[u8], rep: &mut Report) {
    let mut meta = Section::new("Metadata");
    let mut audio = Section::new("Audio");
    let mut audio_start = 0usize;

    if head.starts_with(b"ID3") && head.len() >= 10 {
        let ver = head[3];
        let tag_size = syncsafe(head, 6).unwrap_or(0);
        audio_start = 10 + tag_size;
        meta.add("ID3v2 version", format!("2.{ver}"));
        let mut p = 10usize;
        let end = audio_start.min(head.len());
        while p + 10 <= end {
            let (id, len, hdr) = if ver == 2 {
                (fourcc(&[head[p], head[p + 1], head[p + 2], b' ']).trim().to_string(), ((head[p + 3] as usize) << 16) | ((head[p + 4] as usize) << 8) | head[p + 5] as usize, 6)
            } else {
                let l = if ver == 4 { syncsafe(head, p + 4).unwrap_or(0) } else { be32(head, p + 4).unwrap_or(0) as usize };
                (fourcc(&head[p..p + 4]), l, 10)
            };
            if id.starts_with('\0') || id.contains('?') || len == 0 || p + hdr + len > end { break; }
            let body = &head[p + hdr..p + hdr + len];
            let key = match id.as_str() {
                "TIT2" | "TT2" => "Title", "TPE1" | "TP1" => "Artist", "TALB" | "TAL" => "Album",
                "TPE2" | "TP2" => "Album artist", "TYER" | "TYE" | "TDRC" => "Year", "TCON" | "TCO" => "Genre",
                "TRCK" | "TRK" => "Track", "TPOS" | "TPA" => "Disc", "TCOM" | "TCM" => "Composer",
                "TENC" | "TEN" => "Encoded by", "TSSE" | "TSS" => "Encoder settings", "TBPM" | "TBP" => "BPM",
                "APIC" | "PIC" => { meta.add("Cover art", "Embedded"); p += hdr + len; continue; }
                "COMM" | "COM" => {
                    if body.len() > 4 {
                        let mut v = vec![body[0]];
                        v.extend_from_slice(&body[4..]);
                        meta.add("Comment", id3_text(&v));
                    }
                    p += hdr + len;
                    continue;
                }
                _ => { p += hdr + len; continue; }
            };
            meta.add(key, id3_text(body));
            p += hdr + len;
        }
    }

    // First MPEG frame.
    let scan_to = head.len().saturating_sub(4);
    let mut at = audio_start;
    let mut found = None;
    while at < scan_to {
        if head[at] == 0xFF && head[at + 1] & 0xE0 == 0xE0 {
            let h = be32(head, at).unwrap_or(0);
            let version_bits = (h >> 19) & 3;
            let layer_bits = (h >> 17) & 3;
            let br_idx = ((h >> 12) & 15) as usize;
            let sr_idx = ((h >> 10) & 3) as usize;
            if version_bits != 1 && layer_bits != 0 && br_idx != 0 && br_idx != 15 && sr_idx != 3 {
                found = Some((at, h));
                break;
            }
        }
        at += 1;
    }

    let mut seconds = 0.0;
    if let Some((at, h)) = found {
        let version = match (h >> 19) & 3 { 3 => 1u8, 2 => 2, _ => 25 };
        let layer = 4 - ((h >> 17) & 3) as usize; // 1..3
        let br_idx = ((h >> 12) & 15) as usize;
        let sr_idx = ((h >> 10) & 3) as usize;
        let mode = (h >> 6) & 3;
        const MPEG1: [[u32; 15]; 3] = [
            [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
            [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
            [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        ];
        const MPEG2: [[u32; 15]; 3] = [
            [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        ];
        let kbps = if version == 1 { MPEG1[layer - 1][br_idx] } else { MPEG2[layer - 1][br_idx] };
        let rate = match (version, sr_idx) {
            (1, 0) => 44100, (1, 1) => 48000, (1, _) => 32000,
            (2, 0) => 22050, (2, 1) => 24000, (2, _) => 16000,
            (_, 0) => 11025, (_, 1) => 12000, (_, _) => 8000,
        };
        let samples_per_frame: u32 = match (layer, version) { (1, _) => 384, (2, _) => 1152, (3, 1) => 1152, _ => 576 };
        let channels = if mode == 3 { 1 } else { 2 };

        audio.add("Format", format!("MPEG Audio, {}", match version { 1 => "version 1", 2 => "version 2", _ => "version 2.5" }));
        audio.add("Format profile", format!("Layer {layer}"));
        audio.add("Channel(s)", channels.to_string());
        audio.add("Channel mode", ["Stereo", "Joint stereo", "Dual channel", "Mono"][mode as usize]);
        audio.add("Sampling rate", format!("{:.1} kHz", rate as f64 / 1000.0));
        audio.add("Frame size", format!("{samples_per_frame} samples"));

        // Xing / Info / VBRI header
        let side = match (version, channels) { (1, 2) => 32, (1, _) => 17, (_, 2) => 17, _ => 9 };
        let x = at + 4 + side + if (h >> 16) & 1 == 0 { 2 } else { 0 };
        let tag = head.get(x..x + 4).unwrap_or(b"");
        let vbri = head.get(at + 36..at + 40).map(|t| t == b"VBRI").unwrap_or(false);
        let mut frames = None;
        if tag == b"Xing" || tag == b"Info" {
            let flags = be32(head, x + 4).unwrap_or(0);
            if flags & 1 != 0 { frames = be32(head, x + 8); }
            audio.add("Bit rate mode", if tag == b"Xing" { "Variable (VBR)" } else { "Constant (CBR, Info header)" });
            // LAME encoder string sits 120 bytes into the Xing header when all fields are present.
            if let Some(enc) = head.get(x + 120..x + 129) {
                let s = cstr(enc);
                if s.starts_with("LAME") || s.starts_with("Lavf") || s.starts_with("Lavc") { audio.add("Encoded with", s); }
            }
        } else if vbri {
            frames = be32(head, at + 14);
            audio.add("Bit rate mode", "Variable (VBR, Fraunhofer VBRI)");
        } else {
            audio.add("Bit rate mode", "Constant (CBR)");
        }
        match frames {
            Some(f) if f > 0 => {
                seconds = f as f64 * samples_per_frame as f64 / rate as f64;
                audio.add("Frame count", f.to_string());
                let payload = size.saturating_sub(audio_start as u64) as f64;
                audio.add("Bit rate", format!("{} (average)", bitrate(payload * 8.0 / seconds)));
            }
            _ => {
                audio.add("Bit rate", bitrate(kbps as f64 * 1000.0));
                let payload = size.saturating_sub(audio_start as u64 + 128) as f64;
                seconds = payload * 8.0 / (kbps as f64 * 1000.0);
            }
        }
    } else {
        audio.add("Format", "MPEG Audio (no frame found in the first MiB)");
    }

    // ID3v1 at the end of the file.
    if size >= 128 {
        if let Some(t) = read_at(file, size - 128, 128) {
            if t.starts_with(b"TAG") {
                if !meta.has("Title") { meta.add("Title", cstr(&t[3..33]).trim().to_string()); }
                if !meta.has("Artist") { meta.add("Artist", cstr(&t[33..63]).trim().to_string()); }
                if !meta.has("Album") { meta.add("Album", cstr(&t[63..93]).trim().to_string()); }
                meta.add("ID3v1", "present");
            }
        }
    }

    let g = rep.general();
    g.set("Format", "MPEG Audio");
    if seconds > 0.0 { g.add("Duration", duration(seconds)); g.add("Overall bit rate", bitrate(size as f64 * 8.0 / seconds)); }
    rep.push(audio);
    rep.push(meta);
}

// --- FLAC -------------------------------------------------------------------------

fn vorbis_comments(b: &[u8], meta: &mut Section) {
    let vendor_len = le32(b, 0).unwrap_or(0) as usize;
    if let Some(v) = b.get(4..4 + vendor_len) { meta.add("Encoder", String::from_utf8_lossy(v).to_string()); }
    let mut p = 4 + vendor_len;
    let count = le32(b, p).unwrap_or(0) as usize;
    p += 4;
    for _ in 0..count.min(500) {
        let Some(len) = le32(b, p).map(|l| l as usize) else { break };
        let Some(s) = b.get(p + 4..p + 4 + len) else { break };
        if let Some((k, v)) = String::from_utf8_lossy(s).split_once('=').map(|(k, v)| (k.to_string(), v.to_string())) {
            let key = match k.to_ascii_uppercase().as_str() {
                "TITLE" => "Title", "ARTIST" => "Artist", "ALBUM" => "Album", "ALBUMARTIST" => "Album artist",
                "DATE" | "YEAR" => "Date", "GENRE" => "Genre", "TRACKNUMBER" => "Track", "DISCNUMBER" => "Disc",
                "COMPOSER" => "Composer", "COMMENT" | "DESCRIPTION" => "Comment", "REPLAYGAIN_TRACK_GAIN" => "ReplayGain (track)",
                "REPLAYGAIN_ALBUM_GAIN" => "ReplayGain (album)", "ORGANIZATION" | "LABEL" => "Label", "ISRC" => "ISRC",
                _ => "",
            };
            if !key.is_empty() { meta.add(key, v); }
        }
        p += 4 + len;
    }
}

pub fn flac(file: &mut File, size: u64, rep: &mut Report) {
    let mut audio = Section::new("Audio");
    let mut meta = Section::new("Metadata");
    let mut off = 4u64;
    let (mut rate, mut channels, mut bits, mut total) = (0u32, 0u32, 0u32, 0u64);
    let mut guard = 0;
    let mut pictures = 0;
    let mut seekpoints = 0u32;
    loop {
        guard += 1;
        if guard > 200 { break; }
        let Some(h) = read_at(file, off, 4) else { break };
        if h.len() < 4 { break; }
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7F;
        let len = ((h[1] as u64) << 16) | ((h[2] as u64) << 8) | h[3] as u64;
        let body = read_at(file, off + 4, len.min(1 << 20) as usize).unwrap_or_default();
        match kind {
            0 if body.len() >= 18 => {
                let v = be64(&body, 10).unwrap_or(0);
                rate = (v >> 44) as u32;
                channels = ((v >> 41) & 7) as u32 + 1;
                bits = ((v >> 36) & 31) as u32 + 1;
                total = v & 0xF_FFFF_FFFF;
                audio.add("Block size", format!("{}–{} samples", be16(&body, 0).unwrap_or(0), be16(&body, 2).unwrap_or(0)));
            }
            3 => seekpoints = (len / 18) as u32,
            4 => vorbis_comments(&body, &mut meta),
            6 => pictures += 1,
            _ => {}
        }
        off += 4 + len;
        if last || off >= size { break; }
    }
    audio.add("Format", "FLAC");
    audio.add("Format/Info", "Free Lossless Audio Codec");
    audio.add("Channel(s)", channels.to_string());
    audio.add("Sampling rate", format!("{:.1} kHz", rate as f64 / 1000.0));
    audio.add("Bit depth", format!("{bits} bits"));
    audio.add("Compression mode", "Lossless");
    let seconds = if rate > 0 { total as f64 / rate as f64 } else { 0.0 };
    if seconds > 0.0 {
        audio.add("Bit rate", format!("{} (average)", bitrate(size as f64 * 8.0 / seconds)));
        audio.add("Duration", duration(seconds));
    }
    if pictures > 0 { meta.add("Cover art", format!("{pictures} embedded picture(s)")); }
    if seekpoints > 0 { meta.add("Seek points", seekpoints.to_string()); }
    let g = rep.general();
    g.set("Format", "FLAC");
    if seconds > 0.0 { g.add("Duration", duration(seconds)); g.add("Overall bit rate", bitrate(size as f64 * 8.0 / seconds)); }
    rep.push(audio);
    rep.push(meta);
}

// --- Ogg --------------------------------------------------------------------------

pub fn ogg(file: &mut File, size: u64, head: &[u8], rep: &mut Report) {
    let mut audio = Section::new("Audio");
    let mut meta = Section::new("Metadata");
    // First page: header (27 bytes + segment table), first packet follows.
    let segs = head.get(26).copied().unwrap_or(0) as usize;
    let first = head.get(27 + segs..).unwrap_or(&[]);
    let mut rate = 0u32;
    let mut preskip = 0u32;
    let mut family = "Ogg";

    if first.starts_with(b"\x01vorbis") && first.len() >= 30 {
        family = "Vorbis";
        audio.add("Format", "Vorbis");
        audio.add("Channel(s)", first[11].to_string());
        rate = le32(first, 12).unwrap_or(0);
        audio.add("Sampling rate", format!("{:.1} kHz", rate as f64 / 1000.0));
        let nominal = le32(first, 20).unwrap_or(0) as i32;
        if nominal > 0 { audio.add("Nominal bit rate", bitrate(nominal as f64)); }
        audio.add("Compression mode", "Lossy");
    } else if first.starts_with(b"OpusHead") && first.len() >= 19 {
        family = "Opus";
        audio.add("Format", "Opus");
        audio.add("Channel(s)", first[9].to_string());
        preskip = le16(first, 10).unwrap_or(0) as u32;
        audio.add("Original sampling rate", format!("{} Hz", le32(first, 12).unwrap_or(0)));
        audio.add("Compression mode", "Lossy");
        rate = 48000;
    } else if first.starts_with(b"\x7fFLAC") {
        family = "FLAC";
        audio.add("Format", "FLAC (in Ogg)");
        audio.add("Compression mode", "Lossless");
    } else if first.starts_with(b"\x80theora") {
        family = "Theora";
        let mut v = Section::new("Video");
        v.add("Format", "Theora");
        v.add("Width", format!("{} pixels", be32(first, 14).map(|x| x >> 8).unwrap_or(0)));
        rep.push(v);
    } else if first.starts_with(b"Speex   ") {
        family = "Speex";
        audio.add("Format", "Speex");
    }

    // Comments are in the second page(s): search the first 64 KiB.
    for key in [&b"\x03vorbis"[..], &b"OpusTags"[..]] {
        if let Some(at) = head.windows(key.len()).position(|w| w == key) {
            vorbis_comments(&head[at + key.len()..], &mut meta);
            break;
        }
    }

    // Duration from the last page's granule position.
    let tail_len = size.min(64 * 1024) as usize;
    let mut seconds = 0.0;
    if let Some(tail) = read_at(file, size.saturating_sub(tail_len as u64), tail_len) {
        if let Some(at) = tail.windows(4).rposition(|w| w == b"OggS") {
            let granule = le64(&tail, at + 6).unwrap_or(0) as i64;
            if granule > 0 && rate > 0 {
                seconds = (granule - preskip as i64).max(0) as f64 / rate as f64;
            }
        }
    }
    if seconds > 0.0 {
        audio.add("Duration", duration(seconds));
        audio.add("Bit rate", format!("{} (average)", bitrate(size as f64 * 8.0 / seconds)));
    }
    let g = rep.general();
    g.set("Format", "Ogg");
    g.add("Codec family", family);
    if seconds > 0.0 { g.add("Duration", duration(seconds)); g.add("Overall bit rate", bitrate(size as f64 * 8.0 / seconds)); }
    rep.push(audio);
    rep.push(meta);
    rep.needs_platform = family == "Theora";
}

// --- AAC (ADTS) / AIFF -----------------------------------------------------------

pub fn aac(head: &[u8], size: u64, rep: &mut Report) {
    let mut audio = Section::new("Audio");
    if head.len() >= 7 {
        let profile = (head[2] >> 6) + 1;
        let idx = ((head[2] >> 2) & 15) as usize;
        let ch = ((head[2] & 1) << 2) | (head[3] >> 6);
        audio.add("Format", "AAC (ADTS)");
        audio.add("Format profile", match profile { 1 => "Main", 2 => "LC", 3 => "SSR", _ => "LTP" });
        if let Some(r) = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350].get(idx) {
            audio.add("Sampling rate", format!("{:.1} kHz", *r as f64 / 1000.0));
        }
        audio.add("Channel(s)", if ch == 7 { "8".to_string() } else { ch.to_string() });
        audio.add("MPEG version", if head[1] & 8 == 0 { "MPEG-4" } else { "MPEG-2" });
    }
    audio.add("Stream size", human_size(size));
    rep.general().set("Format", "AAC (ADTS)");
    rep.push(audio);
}

pub fn aiff(head: &[u8], size: u64, rep: &mut Report) {
    let mut audio = Section::new("Audio");
    let mut at = 12usize;
    while at + 8 <= head.len() {
        let id = &head[at..at + 4];
        let len = be32(head, at + 4).unwrap_or(0) as usize;
        if id == b"COMM" && head.len() >= at + 26 {
            let ch = be16(head, at + 8).unwrap_or(0);
            let frames = be32(head, at + 10).unwrap_or(0) as f64;
            let bits = be16(head, at + 14).unwrap_or(0);
            // 80-bit extended float sample rate
            let exp = (be16(head, at + 16).unwrap_or(0) & 0x7FFF) as i32 - 16383;
            let mant = be64(head, at + 18).unwrap_or(0) as f64 / (1u64 << 63) as f64;
            let rate = mant * 2f64.powi(exp);
            audio.add("Format", if &head[8..12] == b"AIFC" { "AIFF-C" } else { "AIFF (PCM)" });
            audio.add("Channel(s)", ch.to_string());
            audio.add("Bit depth", format!("{bits} bits"));
            audio.add("Sampling rate", format!("{:.1} kHz", rate / 1000.0));
            if rate > 0.0 { audio.add("Duration", duration(frames / rate)); }
            audio.add("Compression mode", "Lossless (uncompressed)");
            break;
        }
        at += 8 + len + (len & 1);
    }
    rep.general().set("Format", "AIFF");
    let _ = size;
    rep.push(audio);
}
