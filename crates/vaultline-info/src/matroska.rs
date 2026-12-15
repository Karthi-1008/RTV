//! Matroska / WebM (EBML): segment info, every track with codec, bit depth, colour
//! and HDR signalling, chapters and attachments. Cluster bodies are skipped by seeking.

use std::fs::File;

use crate::bytes::*;
use crate::color;
use crate::isobmff::hevc_details;
use crate::{Report, Section};

#[derive(Clone, Copy)]
struct El {
    id: u32,
    data: u64,
    end: u64,
    unknown: bool,
}

fn element(f: &mut File, off: u64, limit: u64) -> Option<El> {
    if off >= limit {
        return None;
    }
    let h = read_at(f, off, 12)?;
    let first = *h.first()?;
    let id_len = first.leading_zeros() as usize + 1;
    if id_len > 4 {
        return None;
    }
    let mut id = 0u32;
    for i in 0..id_len {
        id = (id << 8) | *h.get(i)? as u32;
    }
    let sfirst = *h.get(id_len)?;
    let size_len = sfirst.leading_zeros() as usize + 1;
    if size_len > 8 {
        return None;
    }
    let mut size = (sfirst as u64) & ((1u64 << (8 - size_len)) - 1);
    let mut all_ones = size == (1u64 << (8 - size_len)) - 1;
    for i in 1..size_len {
        let b = *h.get(id_len + i)? as u64;
        size = (size << 8) | b;
        if b != 0xFF {
            all_ones = false;
        }
    }
    let data = off + (id_len + size_len) as u64;
    let unknown = all_ones;
    let end = if unknown { limit } else { data.checked_add(size)?.min(limit) };
    Some(El { id, data, end, unknown })
}

fn elements(f: &mut File, start: u64, end: u64) -> Vec<El> {
    let mut out = Vec::new();
    let mut off = start;
    while out.len() < 2000 {
        let Some(e) = element(f, off, end) else { break };
        off = e.end;
        out.push(e);
        if e.unknown || off >= end {
            break;
        }
    }
    out
}

fn uint(f: &mut File, e: &El) -> u64 {
    let b = read_at(f, e.data, ((e.end - e.data) as usize).min(8)).unwrap_or_default();
    b.iter().fold(0u64, |a, &x| (a << 8) | x as u64)
}

fn float(f: &mut File, e: &El) -> f64 {
    let b = read_at(f, e.data, ((e.end - e.data) as usize).min(8)).unwrap_or_default();
    match b.len() {
        4 => f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64,
        8 => f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
        _ => 0.0,
    }
}

fn string(f: &mut File, e: &El) -> String {
    let b = read_at(f, e.data, ((e.end - e.data) as usize).min(4096)).unwrap_or_default();
    utf8_lossy_trim(&b)
}

fn codec_name(id: &str) -> &'static str {
    match id {
        "V_MPEG4/ISO/AVC" => "AVC (H.264)",
        "V_MPEGH/ISO/HEVC" => "HEVC (H.265)",
        "V_AV1" => "AV1",
        "V_VP9" => "VP9",
        "V_VP8" => "VP8",
        "V_MPEG2" => "MPEG-2 Video",
        "V_MPEG4/ISO/SP" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/AP" => "MPEG-4 Visual",
        "V_MS/VFW/FOURCC" => "VfW compatibility (see FourCC)",
        "V_THEORA" => "Theora",
        "A_AAC" | "A_AAC/MPEG4/LC" | "A_AAC/MPEG2/LC" => "AAC",
        "A_AC3" => "AC-3 (Dolby Digital)",
        "A_EAC3" => "E-AC-3 (Dolby Digital Plus)",
        "A_TRUEHD" => "TrueHD (Dolby)",
        "A_DTS" => "DTS",
        "A_DTS/EXPRESS" => "DTS Express",
        "A_DTS/LOSSLESS" => "DTS-HD Master Audio",
        "A_OPUS" => "Opus",
        "A_VORBIS" => "Vorbis",
        "A_FLAC" => "FLAC",
        "A_MPEG/L3" => "MP3",
        "A_MPEG/L2" => "MP2",
        "A_PCM/INT/LIT" | "A_PCM/INT/BIG" => "PCM",
        "A_PCM/FLOAT/IEEE" => "PCM (float)",
        "S_TEXT/UTF8" => "SubRip (SRT)",
        "S_TEXT/ASS" | "S_ASS" => "Advanced SubStation Alpha (ASS)",
        "S_TEXT/SSA" | "S_SSA" => "SubStation Alpha (SSA)",
        "S_TEXT/WEBVTT" => "WebVTT",
        "S_HDMV/PGS" => "PGS (Blu-ray bitmap subtitles)",
        "S_VOBSUB" => "VobSub (DVD bitmap subtitles)",
        "S_DVBSUB" => "DVB subtitles",
        _ => "",
    }
}

#[derive(Default)]
struct Mkv {
    doctype: String,
    doctype_version: u64,
    scale: u64,
    seconds: f64,
    muxing: String,
    writing: String,
    title: String,
    date: Option<String>,
    chapters: u32,
    attachments: Vec<String>,
    tracks: Vec<Section>,
    video_fps: Option<f64>,
}

fn parse_track(f: &mut File, entry: &El) -> Section {
    let mut sec = Section::new("Track");
    let mut kind = 0u64;
    let mut codec_id = String::new();
    let mut private: Vec<u8> = Vec::new();
    let mut default_duration = 0u64;
    let (mut lang, mut lang_ietf) = (String::new(), String::new());
    let mut name = String::new();
    let (mut number, mut default, mut forced) = (0u64, true, false);
    let mut codec_name_text = String::new();
    let mut video: Vec<(u32, u64)> = Vec::new();
    let mut video_el: Option<El> = None;
    let mut audio_el: Option<El> = None;
    let mut bps: Option<u32> = None;

    for e in elements(f, entry.data, entry.end) {
        match e.id {
            0xD7 => number = uint(f, &e),
            0x83 => kind = uint(f, &e),
            0x88 => default = uint(f, &e) != 0,
            0x55AA => forced = uint(f, &e) != 0,
            0x23E383 => default_duration = uint(f, &e),
            0x536E => name = string(f, &e),
            0x22B59C => lang = string(f, &e),
            0x22B59D => lang_ietf = string(f, &e),
            0x86 => codec_id = string(f, &e),
            0x258688 => codec_name_text = string(f, &e),
            0x63A2 => private = read_at(f, e.data, ((e.end - e.data) as usize).min(4096)).unwrap_or_default(),
            0xE0 => video_el = Some(e),
            0xE1 => audio_el = Some(e),
            _ => {}
        }
        let _ = &mut video;
        let _ = &mut bps;
    }

    sec.add("ID", number.to_string());
    let friendly = codec_name(&codec_id);
    sec.add("Format", if friendly.is_empty() { if codec_name_text.is_empty() { codec_id.clone() } else { codec_name_text.clone() } } else { friendly.to_string() });
    sec.add("Codec ID", codec_id.clone());

    if let Some(v) = video_el {
        let mut colour = Section::new("");
        let (mut w, mut h, mut dw, mut dh) = (0u64, 0u64, 0u64, 0u64);
        let mut interlaced = None;
        for e in elements(f, v.data, v.end) {
            match e.id {
                0xB0 => w = uint(f, &e),
                0xBA => h = uint(f, &e),
                0x54B0 => dw = uint(f, &e),
                0x54BA => dh = uint(f, &e),
                0x9A => interlaced = Some(uint(f, &e)),
                0x55B0 => {
                    let (mut mat, mut bits, mut range, mut trc, mut prim) = (2u32, 0u64, 0u64, 2u32, 2u32);
                    let (mut cll, mut fall) = (0u64, 0u64);
                    let (mut csx, mut csy) = (None, None);
                    let mut mastering = None;
                    for c in elements(f, e.data, e.end) {
                        match c.id {
                            0x55B1 => mat = uint(f, &c) as u32,
                            0x55B2 => bits = uint(f, &c),
                            0x55B3 => csx = Some(uint(f, &c)),
                            0x55B4 => csy = Some(uint(f, &c)),
                            0x55B9 => range = uint(f, &c),
                            0x55BA => trc = uint(f, &c) as u32,
                            0x55BB => prim = uint(f, &c) as u32,
                            0x55BC => cll = uint(f, &c),
                            0x55BD => fall = uint(f, &c),
                            0x55D0 => {
                                let (mut lmax, mut lmin) = (0.0, 0.0);
                                for m in elements(f, c.data, c.end) {
                                    match m.id { 0x55D9 => lmax = float(f, &m), 0x55DA => lmin = float(f, &m), _ => {} }
                                }
                                mastering = Some((lmin, lmax));
                            }
                            _ => {}
                        }
                    }
                    color::add_colour(&mut colour, prim, trc, mat, match range { 1 => Some(false), 2 => Some(true), _ => None });
                    if bits > 0 { colour.add("Bits per channel (color element)", bits.to_string()); }
                    if let (Some(x), Some(y)) = (csx, csy) {
                        colour.add("Chroma subsampling", match (x, y) { (1, 1) => "4:2:0", (1, 0) => "4:2:2", (0, 0) => "4:4:4", _ => "Other" });
                    }
                    if cll > 0 { colour.add("Max content light level", format!("{cll} cd/m²")); }
                    if fall > 0 { colour.add("Max frame-average light level", format!("{fall} cd/m²")); }
                    if let Some((min, max)) = mastering {
                        colour.add("Mastering display luminance", format!("min {min:.4} / max {max:.0} cd/m²"));
                    }
                }
                _ => {}
            }
        }
        sec.add("Width", format!("{w} pixels"));
        sec.add("Height", format!("{h} pixels"));
        if dw > 0 && dh > 0 && (dw != w || dh != h) {
            sec.add("Display size", format!("{dw} × {dh}"));
            sec.add("Display aspect ratio", aspect(dw as u32, dh as u32));
        } else {
            sec.add("Display aspect ratio", aspect(w as u32, h as u32));
        }
        if default_duration > 0 {
            sec.add("Frame rate", format!("{:.3} FPS", 1e9 / default_duration as f64));
        }
        if let Some(i) = interlaced {
            sec.add("Scan type", match i { 1 => "Interlaced", 2 => "Progressive", _ => "Unknown" });
        }
        // Codec-private data carries bit depth and profile for AVC/HEVC.
        if codec_id == "V_MPEGH/ISO/HEVC" {
            hevc_details(&private, &mut sec);
        } else if codec_id == "V_MPEG4/ISO/AVC" && private.len() >= 4 {
            let profile = private[1];
            sec.add("Format profile", format!("{}@L{}.{}", match profile { 66 => "Baseline", 77 => "Main", 88 => "Extended", 100 => "High", 110 => "High 10", 122 => "High 4:2:2", 244 => "High 4:4:4 Predictive", _ => "Other" }, private[3] / 10, private[3] % 10));
            sec.add("Bit depth", if profile == 110 || profile == 122 || profile == 244 { "10 bits or more (see profile)" } else { "8 bits" });
        } else if codec_id == "V_AV1" && private.len() >= 4 {
            let high = private[2] & 0x40 != 0;
            let twelve = private[2] & 0x20 != 0;
            sec.add("Bit depth", format!("{} bits", if twelve { 12 } else if high { 10 } else { 8 }));
        }
        for (k, v) in colour.fields {
            sec.add(&k, v);
        }
    }
    if let Some(a) = audio_el {
        let (mut rate, mut out_rate, mut ch, mut depth) = (0.0, 0.0, 0u64, 0u64);
        for e in elements(f, a.data, a.end) {
            match e.id {
                0xB5 => rate = float(f, &e),
                0x78B5 => out_rate = float(f, &e),
                0x9F => ch = uint(f, &e),
                0x6264 => depth = uint(f, &e),
                _ => {}
            }
        }
        if ch > 0 { sec.add("Channel(s)", ch.to_string()); }
        if rate > 0.0 { sec.add("Sampling rate", format!("{:.1} kHz", rate / 1000.0)); }
        if out_rate > 0.0 && out_rate != rate { sec.add("Output sampling rate", format!("{:.1} kHz (SBR)", out_rate / 1000.0)); }
        if depth > 0 { sec.add("Bit depth", format!("{depth} bits")); }
    }

    let language = if !lang_ietf.is_empty() { lang_ietf } else { lang };
    sec.add("Language", if language == "und" { String::new() } else { language });
    sec.add("Title", name);
    sec.add("Default", if default { "Yes" } else { "No" });
    if forced { sec.add("Forced", "Yes"); }
    sec.title = match kind {
        1 => "Video".to_string(),
        2 => "Audio".to_string(),
        17 => "Text".to_string(),
        _ => "Other".to_string(),
    };
    sec
}

pub fn inspect(file: &mut File, size: u64, rep: &mut Report) {
    let top = elements(file, 0, size);
    let mut m = Mkv { scale: 1_000_000, ..Default::default() };
    for e in &top {
        match e.id {
            0x1A45DFA3 => {
                for c in elements(file, e.data, e.end) {
                    match c.id {
                        0x4282 => m.doctype = string(file, &c),
                        0x4287 => m.doctype_version = uint(file, &c),
                        _ => {}
                    }
                }
            }
            0x18538067 => {
                // Segment: walk its children, skipping clusters by size.
                let mut off = e.data;
                let mut guard = 0;
                while guard < 100_000 {
                    guard += 1;
                    let Some(c) = element(file, off, size) else { break };
                    match c.id {
                        0x1549A966 => {
                            for i in elements(file, c.data, c.end) {
                                match i.id {
                                    0x2AD7B1 => m.scale = uint(file, &i).max(1),
                                    0x4489 => m.seconds = float(file, &i),
                                    0x4D80 => m.muxing = string(file, &i),
                                    0x5741 => m.writing = string(file, &i),
                                    0x7BA9 => m.title = string(file, &i),
                                    0x4461 => {
                                        let b = read_at(file, i.data, 8).unwrap_or_default();
                                        if b.len() == 8 {
                                            let ns = i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                                            m.date = Some(unix_date(978_307_200 + ns / 1_000_000_000));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        0x1654AE6B => {
                            for t in elements(file, c.data, c.end) {
                                if t.id == 0xAE {
                                    let sec = parse_track(file, &t);
                                    if sec.title == "Video" && m.video_fps.is_none() {
                                        m.video_fps = sec.fields.iter().find(|(k, _)| k == "Frame rate").and_then(|(_, v)| v.split(' ').next()?.parse().ok());
                                    }
                                    m.tracks.push(sec);
                                }
                            }
                        }
                        0x1043A770 => {
                            for ch in elements(file, c.data, c.end) {
                                if ch.id == 0x45B9 {
                                    m.chapters += elements(file, ch.data, ch.end).iter().filter(|x| x.id == 0xB6).count() as u32;
                                }
                            }
                        }
                        0x1941A469 => {
                            for a in elements(file, c.data, c.end) {
                                if a.id == 0x61A7 {
                                    for f_el in elements(file, a.data, a.end) {
                                        if f_el.id == 0x466E {
                                            m.attachments.push(string(file, &f_el));
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    if c.unknown {
                        break;
                    }
                    off = c.end;
                    if off >= size {
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    let seconds = m.seconds * m.scale as f64 / 1e9;
    {
        let g = rep.general();
        g.set("Format", if m.doctype == "webm" { "WebM" } else { "Matroska" });
        g.add("Format version", format!("Version {}", m.doctype_version));
        if seconds > 0.0 {
            g.add("Duration", duration(seconds));
            g.add("Overall bit rate", bitrate(size as f64 * 8.0 / seconds));
        }
        if let Some(fps) = m.video_fps { g.add("Frame rate", format!("{fps:.3} FPS")); }
        g.add("Title", m.title.clone());
        g.add("Encoded date", m.date.clone().unwrap_or_default());
        g.add("Writing application", m.writing.clone());
        g.add("Writing library", m.muxing.clone());
        if m.chapters > 0 { g.add("Chapters", m.chapters.to_string()); }
        if !m.attachments.is_empty() { g.add("Attachments", m.attachments.join(", ")); }
    }
    let (mut vi, mut ai, mut ti) = (0, 0, 0);
    for mut s in m.tracks {
        match s.title.as_str() {
            "Video" => { vi += 1; if vi > 1 { s.title = format!("Video #{vi}"); } }
            "Audio" => { ai += 1; s.title = format!("Audio #{ai}"); }
            "Text" => { ti += 1; s.title = format!("Text #{ti}"); }
            _ => {}
        }
        rep.push(s);
    }
    rep.needs_platform = true;
}
