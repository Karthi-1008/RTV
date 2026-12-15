//! RIFF containers: AVI (video) and WAV (audio, including broadcast WAV).

use std::fs::File;

use crate::bytes::*;
use crate::{Report, Section};

struct Chunk {
    id: [u8; 4],
    data: u64,
    size: u64,
}

fn chunks(f: &mut File, start: u64, end: u64) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut off = start;
    while off + 8 <= end && out.len() < 5000 {
        let Some(h) = read_at(f, off, 8) else { break };
        if h.len() < 8 { break; }
        let id: [u8; 4] = h[0..4].try_into().unwrap_or([0; 4]);
        let size = le32(&h, 4).unwrap_or(0) as u64;
        out.push(Chunk { id, data: off + 8, size });
        off += 8 + size + (size & 1);
    }
    out
}

fn wave_format(tag: u16) -> &'static str {
    match tag {
        1 => "PCM",
        2 => "Microsoft ADPCM",
        3 => "PCM (IEEE float)",
        6 => "A-law",
        7 => "µ-law",
        0x11 => "IMA ADPCM",
        0x50 | 0x55 => "MP3 / MPEG audio",
        0x161 => "Windows Media Audio",
        0x2000 => "AC-3",
        0x2001 => "DTS",
        0xFF | 0x1610 => "AAC",
        0xFFFE => "Extensible",
        _ => "Other",
    }
}

fn video_fourcc(fcc: &str) -> &'static str {
    match fcc.to_ascii_uppercase().as_str() {
        "H264" | "X264" | "AVC1" | "DAVC" => "AVC (H.264)",
        "HEVC" | "HEV1" | "H265" => "HEVC (H.265)",
        "XVID" | "DIVX" | "DX50" | "FMP4" | "MP4V" | "DIV3" | "MP43" => "MPEG-4 Visual",
        "MJPG" => "Motion JPEG",
        "WMV1" | "WMV2" | "WMV3" => "Windows Media Video",
        "VP80" => "VP8",
        "VP90" => "VP9",
        "" => "",
        _ => "",
    }
}

pub fn avi(file: &mut File, size: u64, rep: &mut Report) {
    let top = chunks(file, 12, size);
    let mut micro = 0u64;
    let mut total_frames = 0u64;
    let (mut vi, mut ai) = (0, 0);
    for c in &top {
        if &c.id != b"LIST" {
            continue;
        }
        let kind = read_at(file, c.data, 4).unwrap_or_default();
        if kind != b"hdrl" {
            continue;
        }
        for h in chunks(file, c.data + 4, c.data + c.size) {
            if &h.id == b"avih" {
                let b = read_at(file, h.data, 56).unwrap_or_default();
                micro = le32(&b, 0).unwrap_or(0) as u64;
                total_frames = le32(&b, 16).unwrap_or(0) as u64;
            }
            if &h.id == b"LIST" {
                let k = read_at(file, h.data, 4).unwrap_or_default();
                if k != b"strl" { continue; }
                let kids = chunks(file, h.data + 4, h.data + h.size);
                let strh = kids.iter().find(|x| &x.id == b"strh");
                let strf = kids.iter().find(|x| &x.id == b"strf");
                let (Some(strh), Some(strf)) = (strh, strf) else { continue };
                let sh = read_at(file, strh.data, 56).unwrap_or_default();
                let sf = read_at(file, strf.data, strf.size.min(64) as usize).unwrap_or_default();
                let kind = fourcc(sh.get(0..4).unwrap_or(b""));
                let handler = fourcc(sh.get(4..8).unwrap_or(b""));
                let scale = le32(&sh, 20).unwrap_or(1).max(1) as f64;
                let rate = le32(&sh, 24).unwrap_or(0) as f64;
                let length = le32(&sh, 32).unwrap_or(0) as f64;
                if kind == "vids" {
                    vi += 1;
                    let mut s = Section::new(if vi == 1 { "Video" } else { "Video #2" });
                    let comp = fourcc(sf.get(16..20).unwrap_or(b""));
                    let known = video_fourcc(&comp);
                    s.add("Format", if known.is_empty() { comp.clone() } else { known.to_string() });
                    s.add("Codec ID", comp);
                    s.add("Handler", handler);
                    let (w, h) = (le32(&sf, 4).unwrap_or(0) as i32, le32(&sf, 8).unwrap_or(0) as i32);
                    s.add("Width", format!("{} pixels", w.abs()));
                    s.add("Height", format!("{} pixels", h.abs()));
                    s.add("Display aspect ratio", aspect(w.unsigned_abs(), h.unsigned_abs()));
                    let bits = le16(&sf, 14).unwrap_or(0);
                    s.add("Bit depth", format!("{bits} bits per pixel (container field; the codec may use more)"));
                    if rate > 0.0 { s.add("Frame rate", format!("{:.3} FPS", rate / scale)); }
                    if length > 0.0 { s.add("Frame count", format!("{length:.0}")); }
                    rep.push(s);
                } else if kind == "auds" {
                    ai += 1;
                    let mut s = Section::new(&format!("Audio #{ai}"));
                    let tag = le16(&sf, 0).unwrap_or(0);
                    s.add("Format", wave_format(tag));
                    s.add("Codec ID", format!("0x{tag:04X}"));
                    s.add("Channel(s)", le16(&sf, 2).unwrap_or(0).to_string());
                    s.add("Sampling rate", format!("{:.1} kHz", le32(&sf, 4).unwrap_or(0) as f64 / 1000.0));
                    s.add("Bit rate", bitrate(le32(&sf, 8).unwrap_or(0) as f64 * 8.0));
                    let bits = le16(&sf, 14).unwrap_or(0);
                    if bits > 0 { s.add("Bit depth", format!("{bits} bits")); }
                    rep.push(s);
                }
            }
        }
    }
    let g = rep.general();
    g.set("Format", "AVI");
    g.add("Format/Info", "Audio Video Interleave");
    if micro > 0 && total_frames > 0 {
        let seconds = total_frames as f64 * micro as f64 / 1e6;
        g.add("Duration", duration(seconds));
        g.add("Overall bit rate", bitrate(size as f64 * 8.0 / seconds));
        g.add("Frame rate", format!("{:.3} FPS", 1e6 / micro as f64));
    }
    rep.needs_platform = true;
}

pub fn wav(file: &mut File, size: u64, rep: &mut Report) {
    let all = chunks(file, 12, size);
    let mut audio = Section::new("Audio");
    let mut meta = Section::new("Metadata");
    let (mut byte_rate, mut data_len) = (0u32, 0u64);
    let mut bits = 0u16;
    let mut channels = 0u16;
    let mut rate = 0u32;
    let mut tag = 0u16;

    for c in &all {
        match &c.id {
            b"fmt " => {
                let b = read_at(file, c.data, c.size.min(40) as usize).unwrap_or_default();
                tag = le16(&b, 0).unwrap_or(0);
                channels = le16(&b, 2).unwrap_or(0);
                rate = le32(&b, 4).unwrap_or(0);
                byte_rate = le32(&b, 8).unwrap_or(0);
                bits = le16(&b, 14).unwrap_or(0);
                if tag == 0xFFFE && b.len() >= 26 {
                    let valid = le16(&b, 18).unwrap_or(0);
                    let sub = le16(&b, 24).unwrap_or(0);
                    tag = sub;
                    if valid > 0 && valid != bits { audio.add("Valid bits per sample", valid.to_string()); }
                    audio.add("Channel mask", format!("0x{:X}", le32(&b, 20).unwrap_or(0)));
                }
            }
            b"data" => data_len = c.size,
            b"LIST" => {
                let k = read_at(file, c.data, 4).unwrap_or_default();
                if k == b"INFO" {
                    for i in chunks(file, c.data + 4, c.data + c.size) {
                        let b = read_at(file, i.data, i.size.min(1024) as usize).unwrap_or_default();
                        let key = match &i.id {
                            b"INAM" => "Title", b"IART" => "Artist", b"IPRD" => "Album", b"ICMT" => "Comment",
                            b"ICRD" => "Creation date", b"ISFT" => "Software", b"IGNR" => "Genre", b"ICOP" => "Copyright",
                            _ => continue,
                        };
                        meta.add(key, utf8_lossy_trim(&b));
                    }
                }
            }
            b"bext" => {
                let b = read_at(file, c.data, c.size.min(602) as usize).unwrap_or_default();
                meta.add("Broadcast description", utf8_lossy_trim(b.get(0..256).unwrap_or(&[])));
                meta.add("Originator", utf8_lossy_trim(b.get(256..288).unwrap_or(&[])));
                meta.add("Origination date", utf8_lossy_trim(b.get(320..330).unwrap_or(&[])));
            }
            b"cue " => meta.add("Cue points", "present"),
            b"smpl" => meta.add("Sampler loops", "present"),
            _ => {}
        }
    }

    audio.add("Format", wave_format(tag));
    audio.add("Channel(s)", channels.to_string());
    audio.add("Sampling rate", format!("{:.1} kHz", rate as f64 / 1000.0));
    audio.add("Bit depth", if bits > 0 { format!("{bits} bits{}", if tag == 3 { " (floating point)" } else { "" }) } else { String::new() });
    audio.add("Bit rate", bitrate(byte_rate as f64 * 8.0));
    audio.add("Compression mode", if matches!(tag, 1 | 3) { "Lossless (uncompressed)" } else { "Depends on codec" });
    let seconds = if byte_rate > 0 { data_len as f64 / byte_rate as f64 } else { 0.0 };
    let g = rep.general();
    g.set("Format", "Wave");
    if seconds > 0.0 { g.add("Duration", duration(seconds)); }
    g.add("Overall bit rate", bitrate(byte_rate as f64 * 8.0));
    rep.push(audio);
    rep.push(meta);
}
