//! ISO base media files: MP4, MOV, M4A/M4V, 3GP, and the image flavours HEIC/HEIF/AVIF.
//! Walks the box tree by seeking, so a `moov` at the end of a 20 GB file costs a few reads.

use std::fs::File;

use crate::bytes::*;
use crate::color;
use crate::{icc, tiff, Report, Section};

#[derive(Clone, Copy)]
struct BoxHdr {
    typ: [u8; 4],
    data: u64,
    end: u64,
}

fn read_box(f: &mut File, off: u64, limit: u64) -> Option<BoxHdr> {
    if off + 8 > limit {
        return None;
    }
    let h = read_at(f, off, 16)?;
    if h.len() < 8 {
        return None;
    }
    let size = be32(&h, 0)? as u64;
    let typ: [u8; 4] = h[4..8].try_into().ok()?;
    let (data, end) = match size {
        0 => (off + 8, limit),
        1 => (off + 16, off.checked_add(be64(&h, 8)?)?),
        s if s >= 8 => (off + 8, off.checked_add(s)?),
        _ => return None,
    };
    if end < data || end > limit {
        return None;
    }
    Some(BoxHdr { typ, data, end })
}

fn children(f: &mut File, start: u64, end: u64) -> Vec<BoxHdr> {
    let mut out = Vec::new();
    let mut off = start;
    while out.len() < 4000 {
        let Some(b) = read_box(f, off, end) else { break };
        off = b.end;
        out.push(b);
        if off >= end {
            break;
        }
    }
    out
}

fn first<'a>(list: &'a [BoxHdr], typ: &[u8; 4]) -> Option<&'a BoxHdr> {
    list.iter().find(|b| &b.typ == typ)
}

fn payload(f: &mut File, b: &BoxHdr, cap: usize) -> Vec<u8> {
    let n = ((b.end - b.data) as usize).min(cap);
    read_at(f, b.data, n).unwrap_or_default()
}

fn language(code: u16) -> String {
    if code == 0 || code == 0x7FFF {
        return String::new();
    }
    let c = |shift: u16| (((code >> shift) & 0x1F) as u8 + 0x60) as char;
    let s: String = [c(10), c(5), c(0)].iter().collect();
    if s == "und" { String::new() } else { s }
}

fn video_codec(fourcc: &str) -> &'static str {
    match fourcc {
        "avc1" | "avc3" => "AVC (H.264)",
        "hvc1" | "hev1" => "HEVC (H.265)",
        "dvh1" | "dvhe" => "HEVC with Dolby Vision",
        "dvav" | "dva1" => "AVC with Dolby Vision",
        "av01" => "AV1",
        "vp09" => "VP9",
        "vp08" => "VP8",
        "mp4v" => "MPEG-4 Visual",
        "s263" | "h263" => "H.263",
        "apch" => "Apple ProRes 422 HQ",
        "apcn" => "Apple ProRes 422",
        "apcs" => "Apple ProRes 422 LT",
        "apco" => "Apple ProRes 422 Proxy",
        "ap4h" => "Apple ProRes 4444",
        "ap4x" => "Apple ProRes 4444 XQ",
        "jpeg" | "mjpa" | "mjpb" => "Motion JPEG",
        "mjp2" => "Motion JPEG 2000",
        "vvc1" | "vvi1" => "VVC (H.266)",
        _ => "",
    }
}

fn audio_codec(fourcc: &str) -> &'static str {
    match fourcc {
        "mp4a" => "AAC / MPEG-4 Audio",
        "ac-3" => "AC-3 (Dolby Digital)",
        "ec-3" => "E-AC-3 (Dolby Digital Plus)",
        "Opus" => "Opus",
        "fLaC" => "FLAC",
        "alac" => "ALAC (Apple Lossless)",
        ".mp3" | "mp3 " => "MP3",
        "twos" | "sowt" | "lpcm" | "in24" | "in32" | "fl32" | "fl64" | "raw " => "PCM",
        "ulaw" => "µ-law",
        "alaw" => "A-law",
        "samr" => "AMR-NB",
        "sawb" => "AMR-WB",
        "mhm1" | "mha1" => "MPEG-H 3D Audio",
        "dtsc" | "dtsh" | "dtsl" | "dtse" => "DTS",
        _ => "",
    }
}

fn aac_profile(aot: u32) -> &'static str {
    match aot {
        1 => "AAC Main",
        2 => "AAC LC",
        3 => "AAC SSR",
        4 => "AAC LTP",
        5 => "HE-AAC (SBR)",
        29 => "HE-AAC v2 (SBR+PS)",
        23 => "ER AAC LC",
        39 => "ER AAC ELD",
        42 => "USAC (xHE-AAC)",
        _ => "AAC",
    }
}

const AAC_RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

/// MSB-first bit reader with Exp-Golomb, for H.264 SPS.
struct Rbsp {
    b: Vec<u8>,
    pos: usize,
}
impl Rbsp {
    fn new(nal: &[u8]) -> Self {
        // strip emulation-prevention bytes (00 00 03 -> 00 00)
        let mut b = Vec::with_capacity(nal.len());
        let mut zeros = 0;
        for &x in nal {
            if zeros >= 2 && x == 3 {
                zeros = 0;
                continue;
            }
            zeros = if x == 0 { zeros + 1 } else { 0 };
            b.push(x);
        }
        Rbsp { b, pos: 0 }
    }
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.b.get(self.pos / 8)?;
        let v = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(v as u32)
    }
    fn bits(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.bits(zeros)?)
    }
}

fn avc_details(avcc: &[u8], sec: &mut Section) {
    if avcc.len() < 7 {
        return;
    }
    let profile = avcc[1];
    let level = avcc[3];
    let name = match profile {
        66 => "Baseline",
        77 => "Main",
        88 => "Extended",
        100 => "High",
        110 => "High 10",
        122 => "High 4:2:2",
        244 => "High 4:4:4 Predictive",
        44 => "CAVLC 4:4:4 Intra",
        _ => "Other",
    };
    sec.add("Format profile", format!("{name}@L{}.{}", level / 10, level % 10));
    // SPS: bit depth and chroma format live there for the High profiles.
    let n_sps = (avcc[5] & 0x1F) as usize;
    if n_sps > 0 {
        let len = be16(avcc, 6).unwrap_or(0) as usize;
        if let Some(sps) = avcc.get(8..6 + 2 + len) {
            if sps.len() > 4 {
                let mut r = Rbsp::new(&sps[1 + 3..]);
                let high = matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135);
                let (mut chroma, mut luma_bits, mut chroma_bits) = (1u32, 0u32, 0u32);
                let mut ok = true;
                let _ = r.ue(); // sps id (after constraint/level bytes consumed above)
                if high {
                    match r.ue() {
                        Some(c) => {
                            chroma = c;
                            if c == 3 { let _ = r.bit(); }
                            luma_bits = r.ue().unwrap_or(0);
                            chroma_bits = r.ue().unwrap_or(0);
                        }
                        None => ok = false,
                    }
                }
                if ok {
                    sec.add("Bit depth", format!("{} bits", luma_bits + 8));
                    if chroma_bits != luma_bits {
                        sec.add("Chroma bit depth", format!("{} bits", chroma_bits + 8));
                    }
                    sec.add("Chroma subsampling", match chroma { 0 => "4:0:0", 1 => "4:2:0", 2 => "4:2:2", _ => "4:4:4" });
                }
            }
        }
    }
}

pub(crate) fn hevc_details(hvcc: &[u8], sec: &mut Section) {
    if hvcc.len() < 22 {
        return;
    }
    let profile = hvcc[1] & 0x1F;
    let tier = if hvcc[1] & 0x20 != 0 { "High" } else { "Main" };
    let level = hvcc[12];
    let name = match profile {
        1 => "Main",
        2 => "Main 10",
        3 => "Main Still Picture",
        4 => "Range extensions",
        5 => "High throughput",
        9 => "Screen content",
        _ => "Other",
    };
    sec.add("Format profile", format!("{name}@L{}.{}@{tier}", level / 30, (level % 30) / 3));
    sec.add("Bit depth", format!("{} bits", (hvcc[17] & 7) + 8));
    let chroma_bits = (hvcc[18] & 7) + 8;
    if chroma_bits != (hvcc[17] & 7) + 8 {
        sec.add("Chroma bit depth", format!("{chroma_bits} bits"));
    }
    sec.add("Chroma subsampling", match hvcc[16] & 3 { 0 => "4:0:0", 1 => "4:2:0", 2 => "4:2:2", _ => "4:4:4" });
}

fn av1_details(av1c: &[u8], sec: &mut Section) {
    if av1c.len() < 4 {
        return;
    }
    let profile = av1c[1] >> 5;
    let level = av1c[1] & 0x1F;
    let high = av1c[2] & 0x40 != 0;
    let twelve = av1c[2] & 0x20 != 0;
    let mono = av1c[2] & 0x10 != 0;
    let (sx, sy) = (av1c[2] & 0x08 != 0, av1c[2] & 0x04 != 0);
    let depth = if twelve { 12 } else if high { 10 } else { 8 };
    sec.add("Format profile", format!("{}@L{}.{}", ["Main", "High", "Professional"].get(profile as usize).unwrap_or(&"Other"), 2 + (level >> 2), level & 3));
    sec.add("Bit depth", format!("{depth} bits"));
    sec.add("Chroma subsampling", if mono { "4:0:0" } else { match (sx, sy) { (true, true) => "4:2:0", (true, false) => "4:2:2", _ => "4:4:4" } });
}

struct Track {
    kind: String,
    id: u32,
    lang: String,
    enabled: bool,
    timescale: u32,
    duration: u64,
    width: f64,
    height: f64,
    rotation: i32,
    handler_name: String,
    samples: u64,
    sample_bytes: u64,
    fps: Option<f64>,
    created: Option<String>,
    sec: Section,
}

fn parse_track(f: &mut File, trak: &BoxHdr) -> Option<Track> {
    let kids = children(f, trak.data, trak.end);
    let mut t = Track {
        kind: String::new(), id: 0, lang: String::new(), enabled: true, timescale: 0, duration: 0,
        width: 0.0, height: 0.0, rotation: 0, handler_name: String::new(), samples: 0,
        sample_bytes: 0, fps: None, created: None, sec: Section::new("Track"),
    };

    if let Some(tkhd) = first(&kids, b"tkhd") {
        let b = payload(f, tkhd, 120);
        let v1 = b.first() == Some(&1);
        t.enabled = b.get(3).map(|x| x & 1 == 1).unwrap_or(true);
        t.id = be32(&b, if v1 { 20 } else { 12 }).unwrap_or(0);
        let m = if v1 { 52 } else { 40 };
        let (a, bb) = (be32(&b, m).unwrap_or(0) as i32, be32(&b, m + 4).unwrap_or(0) as i32);
        t.rotation = ((bb as f64).atan2(a as f64).to_degrees().round() as i32).rem_euclid(360);
        let w = if v1 { 88 } else { 76 };
        t.width = be32(&b, w).unwrap_or(0) as f64 / 65536.0;
        t.height = be32(&b, w + 4).unwrap_or(0) as f64 / 65536.0;
    }

    let mdia = first(&kids, b"mdia")?;
    let mk = children(f, mdia.data, mdia.end);
    if let Some(mdhd) = first(&mk, b"mdhd") {
        let b = payload(f, mdhd, 40);
        if b.first() == Some(&1) {
            t.created = mac_date(be64(&b, 4).unwrap_or(0));
            t.timescale = be32(&b, 20).unwrap_or(0);
            t.duration = be64(&b, 24).unwrap_or(0);
            t.lang = language(be16(&b, 32).unwrap_or(0));
        } else {
            t.created = mac_date(be32(&b, 4).unwrap_or(0) as u64);
            t.timescale = be32(&b, 12).unwrap_or(0);
            t.duration = be32(&b, 16).unwrap_or(0) as u64;
            t.lang = language(be16(&b, 20).unwrap_or(0));
        }
    }
    if let Some(hdlr) = first(&mk, b"hdlr") {
        let b = payload(f, hdlr, 200);
        t.kind = fourcc(b.get(8..12).unwrap_or(b""));
        let raw = b.get(24..).unwrap_or(b"");
        // QuickTime stores a Pascal string, MP4 a C string.
        let name = if raw.first().map(|&l| (l as usize) + 1 == raw.len()).unwrap_or(false) { &raw[1..] } else { raw };
        t.handler_name = utf8_lossy_trim(name);
    }

    let minf = first(&mk, b"minf")?;
    let mf = children(f, minf.data, minf.end);
    let stbl = first(&mf, b"stbl")?;
    let st = children(f, stbl.data, stbl.end);

    if let Some(stts) = first(&st, b"stts") {
        let b = payload(f, stts, 8 + 8 * 4096);
        let n = be32(&b, 4).unwrap_or(0) as usize;
        let mut best: (u32, u32) = (0, 0);
        for i in 0..n.min(4096) {
            let (count, delta) = (be32(&b, 8 + i * 8).unwrap_or(0), be32(&b, 12 + i * 8).unwrap_or(0));
            if count > best.0 { best = (count, delta); }
        }
        if best.1 > 0 && t.timescale > 0 {
            t.fps = Some(t.timescale as f64 / best.1 as f64);
        }
    }
    if let Some(stsz) = first(&st, b"stsz") {
        let head = payload(f, stsz, 12);
        let fixed = be32(&head, 4).unwrap_or(0) as u64;
        let count = be32(&head, 8).unwrap_or(0) as u64;
        t.samples = count;
        if fixed > 0 {
            t.sample_bytes = fixed * count;
        } else if count <= 3_000_000 {
            let table = read_at(f, stsz.data + 12, (count as usize) * 4).unwrap_or_default();
            t.sample_bytes = table.chunks_exact(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]) as u64).sum();
        }
    }
    if let Some(stsd) = first(&st, b"stsd") {
        stsd_details(f, stsd, &t.kind.clone(), &mut t);
    }
    Some(t)
}

fn stsd_details(f: &mut File, stsd: &BoxHdr, kind: &str, t: &mut Track) {
    let entry_off = stsd.data + 8;
    let Some(entry) = read_box(f, entry_off, stsd.end) else { return };
    let fcc = fourcc(&entry.typ);
    let head = read_at(f, entry.data, 90).unwrap_or_default();

    let mut codec = String::new();
    let mut sec = Section::new("");
    let child_start;

    if kind == "vide" {
        codec = video_codec(&fcc).to_string();
        sec.add("Format", if codec.is_empty() { fcc.clone() } else { codec.clone() });
        sec.add("Codec ID", fcc.clone());
        let w = be16(&head, 24).unwrap_or(0);
        let h = be16(&head, 26).unwrap_or(0);
        sec.add("Width", format!("{w} pixels"));
        sec.add("Height", format!("{h} pixels"));
        let name_len = head.get(42).copied().unwrap_or(0) as usize;
        let cname = head.get(43..43 + name_len.min(31)).map(utf8_lossy_trim).unwrap_or_default();
        if !cname.is_empty() { sec.add("Encoder (compressor name)", cname); }
        let depth = be16(&head, 74).unwrap_or(0);
        if depth != 0 && depth != 24 && depth != 32 {
            sec.add("QuickTime depth code", depth.to_string());
        }
        child_start = entry.data + 78;
    } else if kind == "soun" {
        codec = audio_codec(&fcc).to_string();
        sec.add("Format", if codec.is_empty() { fcc.clone() } else { codec.clone() });
        sec.add("Codec ID", fcc.clone());
        let version = be16(&head, 8).unwrap_or(0);
        let channels = be16(&head, 16).unwrap_or(0);
        let bits = be16(&head, 18).unwrap_or(0);
        let rate = be32(&head, 24).unwrap_or(0) as f64 / 65536.0;
        if channels > 0 { sec.add("Channel(s)", channels.to_string()); }
        if bits > 0 && fcc != "mp4a" { sec.add("Bit depth", format!("{bits} bits")); }
        if rate > 0.0 { sec.add("Sampling rate", format!("{:.1} kHz", rate / 1000.0)); }
        child_start = entry.data + 28 + match version { 1 => 16, 2 => 36, _ => 0 };
    } else {
        sec.add("Format", fcc.clone());
        sec.add("Codec ID", fcc.clone());
        child_start = entry.data + 8;
    }

    if fcc == "encv" || fcc == "enca" {
        sec.add("Encryption", "Yes (DRM-protected samples)");
    }

    let kids = children(f, child_start.min(entry.end), entry.end);
    for k in &kids {
        let name = fourcc(&k.typ);
        let b = payload(f, k, 512);
        match name.as_str() {
            "avcC" => avc_details(&b, &mut sec),
            "hvcC" => hevc_details(&b, &mut sec),
            "av1C" => av1_details(&b, &mut sec),
            "vpcC" if b.len() >= 12 => {
                sec.add("Format profile", format!("Profile {}, level {}", b[4], b[5] as f32 / 10.0));
                sec.add("Bit depth", format!("{} bits", b[6] >> 4));
                sec.add("Chroma subsampling", match (b[6] >> 1) & 7 { 0 | 1 => "4:2:0", 2 => "4:2:2", _ => "4:4:4" });
                color::add_colour(&mut sec, b[8] as u32, b[9] as u32, b[10] as u32, Some(b[6] & 1 == 1));
            }
            "colr" if b.starts_with(b"nclx") && b.len() >= 11 => {
                color::add_colour(&mut sec, be16(&b, 4).unwrap_or(0) as u32, be16(&b, 6).unwrap_or(0) as u32, be16(&b, 8).unwrap_or(0) as u32, Some(b[10] & 0x80 != 0));
            }
            "pasp" if b.len() >= 8 => {
                let (h, v) = (be32(&b, 0).unwrap_or(1), be32(&b, 4).unwrap_or(1));
                if h != v { sec.add("Pixel aspect ratio", format!("{h}:{v}")); }
            }
            "fiel" if b.len() >= 2 => {
                sec.add("Scan type", if b[0] == 1 { "Progressive" } else { "Interlaced" });
            }
            "btrt" if b.len() >= 12 => {
                sec.add("Maximum bit rate", bitrate(be32(&b, 4).unwrap_or(0) as f64));
                sec.add("Nominal bit rate", bitrate(be32(&b, 8).unwrap_or(0) as f64));
            }
            "clli" if b.len() >= 4 => {
                sec.add("Max content light level", format!("{} cd/m²", be16(&b, 0).unwrap_or(0)));
                sec.add("Max frame-average light level", format!("{} cd/m²", be16(&b, 2).unwrap_or(0)));
            }
            "mdcv" if b.len() >= 24 => {
                let max = be32(&b, 16).unwrap_or(0) as f64 / 10000.0;
                let min = be32(&b, 20).unwrap_or(0) as f64 / 10000.0;
                sec.add("Mastering display luminance", format!("min {min:.4} / max {max:.0} cd/m²"));
            }
            "dvcC" | "dvvC" if b.len() >= 4 => {
                let profile = b[2] >> 1;
                let level = ((b[2] & 1) << 5) | (b[3] >> 3);
                sec.add("HDR format", format!("Dolby Vision, profile {profile}, level {level}"));
            }
            "esds" => {
                // descriptors: 03 ES, 04 DecoderConfig, 05 DecoderSpecificInfo
                let mut p = 4usize;
                let mut guard = 0;
                while p < b.len() && guard < 12 {
                    guard += 1;
                    let tag = b[p];
                    p += 1;
                    let mut len = 0usize;
                    for _ in 0..4 {
                        let Some(&x) = b.get(p) else { break };
                        p += 1;
                        len = (len << 7) | (x & 0x7F) as usize;
                        if x & 0x80 == 0 { break; }
                    }
                    match tag {
                        0x03 => p += 3,
                        0x04 => {
                            let obj = b.get(p).copied().unwrap_or(0);
                            if obj == 0x6B || obj == 0x69 { codec = "MP3".to_string(); sec.set("Format", "MP3"); }
                            sec.add("Maximum bit rate", bitrate(be32(&b, p + 5).unwrap_or(0) as f64));
                            sec.add("Nominal bit rate", bitrate(be32(&b, p + 9).unwrap_or(0) as f64));
                            p += 13;
                        }
                        0x05 => {
                            let mut aot = (b.get(p).copied().unwrap_or(0) >> 3) as u32;
                            let mut bitpos = 5usize;
                            if aot == 31 {
                                aot = 32 + (((be16(&b, p).unwrap_or(0) >> 5) & 0x3F) as u32);
                                bitpos = 11;
                            }
                            let get = |from: usize, n: usize| -> u32 {
                                let mut v = 0u32;
                                for i in 0..n {
                                    let pos = from + i;
                                    let byte = b.get(p + pos / 8).copied().unwrap_or(0);
                                    v = (v << 1) | ((byte >> (7 - pos % 8)) & 1) as u32;
                                }
                                v
                            };
                            let idx = get(bitpos, 4) as usize;
                            let ch = get(bitpos + 4, 4);
                            sec.set("Format", aac_profile(aot));
                            if let Some(r) = AAC_RATES.get(idx) { sec.set("Sampling rate", format!("{:.1} kHz", *r as f64 / 1000.0)); }
                            if ch > 0 { sec.set("Channel(s)", if ch == 7 { "8".to_string() } else { ch.to_string() }); }
                            break;
                        }
                        _ => p += len,
                    }
                }
            }
            "dac3" if b.len() >= 3 => {
                let acmod = (b[1] >> 3) & 7;
                let lfe = (b[1] >> 2) & 1;
                let main = [2, 1, 2, 3, 3, 4, 4, 5][acmod as usize];
                sec.set("Channel(s)", (main + lfe as u32).to_string());
            }
            "dec3" if b.len() >= 5 => {
                sec.add("Bit rate (declared)", bitrate((be16(&b, 0).unwrap_or(0) >> 3) as f64 * 1000.0));
            }
            "dOps" if b.len() >= 11 => {
                sec.set("Channel(s)", b[1].to_string());
                sec.add("Original sampling rate", format!("{} Hz", be32(&b, 4).unwrap_or(0)));
            }
            _ => {}
        }
    }

    sec.title = String::new();
    t.sec = sec;
    let _ = codec;
}

fn ilst_tags(f: &mut File, ilst: &BoxHdr, sec: &mut Section) {
    for item in children(f, ilst.data, ilst.end) {
        let key = match &item.typ {
            [0xA9, b'n', b'a', b'm'] => "Title",
            [0xA9, b'A', b'R', b'T'] => "Artist",
            [0xA9, b'a', b'l', b'b'] => "Album",
            b"aART" => "Album artist",
            [0xA9, b'd', b'a', b'y'] => "Recorded date",
            [0xA9, b'g', b'e', b'n'] => "Genre",
            [0xA9, b't', b'o', b'o'] => "Encoded with",
            [0xA9, b'c', b'm', b't'] => "Comment",
            [0xA9, b'w', b'r', b't'] => "Composer",
            [0xA9, b'x', b'y', b'z'] => "Location",
            b"cprt" => "Copyright",
            b"desc" => "Description",
            b"trkn" => "Track",
            b"covr" => "Cover art",
            _ => continue,
        };
        let Some(data) = children(f, item.data, item.end).into_iter().find(|b| &b.typ == b"data") else { continue };
        let b = payload(f, &data, 4096);
        match key {
            "Cover art" => sec.add(key, "Embedded"),
            "Track" => {
                if let (Some(n), Some(total)) = (be16(&b, 10), be16(&b, 12)) {
                    sec.add(key, if total > 0 { format!("{n} of {total}") } else { n.to_string() });
                }
            }
            _ => sec.add(key, String::from_utf8_lossy(b.get(8..).unwrap_or(&[])).trim().to_string()),
        }
    }
}

pub fn inspect(file: &mut File, size: u64, ext: &str, rep: &mut Report) {
    let top = children(file, 0, size);
    let ftyp = first(&top, b"ftyp").copied();
    let (major, minor, brands) = match ftyp {
        Some(b) => {
            let p = payload(file, &b, 256);
            let brands: Vec<String> = p.get(8..).unwrap_or(&[]).chunks_exact(4).map(fourcc).collect();
            (fourcc(p.get(0..4).unwrap_or(b"")), be32(&p, 4).unwrap_or(0), brands)
        }
        None => (String::from("qt  "), 0, vec![]),
    };

    let is_image = matches!(major.as_str(), "heic" | "heix" | "hevc" | "hevx" | "heim" | "heis" | "mif1" | "msf1" | "avif" | "avis")
        && first(&top, b"moov").is_none();
    if is_image {
        image(file, &top, &major, &brands, rep);
        return;
    }

    let family = match major.as_str() {
        "qt  " => "QuickTime",
        "M4A " | "M4B " => "MPEG-4 Audio (Apple)",
        "M4V " | "M4VH" | "M4VP" => "MPEG-4 Video (Apple)",
        "3gp4" | "3gp5" | "3gp6" | "3g2a" => "3GPP",
        "crx " => "Canon CR3 (RAW)",
        _ => "MPEG-4",
    };
    {
        let g = rep.general();
        g.set("Format", family);
        g.add("Format profile", major.trim().to_string());
        if minor != 0 { g.add("Minor version", minor.to_string()); }
        g.add("Compatible brands", brands.iter().map(|s| s.trim().to_string()).collect::<Vec<_>>().join(", "));
        if first(&top, b"moof").is_some() { g.add("Fragmented", "Yes (fMP4 / streaming layout)"); }
        if let Some(first_box) = top.first() {
            g.add("Index (moov) position", if first(&top, b"moov").map(|m| m.data < first_box.end + (size / 2)).unwrap_or(false) && top.iter().position(|b| &b.typ == b"moov") < top.iter().position(|b| &b.typ == b"mdat") { "Start of file (fast start)" } else { "End of file" });
        }
    }

    let Some(moov) = first(&top, b"moov").copied() else {
        rep.general().add("Note", "No movie (moov) box: the file is incomplete or only partly written");
        return;
    };
    let mk = children(file, moov.data, moov.end);

    let (mut mv_scale, mut mv_duration) = (0u32, 0u64);
    if let Some(mvhd) = first(&mk, b"mvhd") {
        let b = payload(file, mvhd, 40);
        if b.first() == Some(&1) {
            mv_scale = be32(&b, 20).unwrap_or(0);
            mv_duration = be64(&b, 24).unwrap_or(0);
            if let Some(d) = mac_date(be64(&b, 4).unwrap_or(0)) { rep.general().add("Encoded date", d); }
        } else {
            mv_scale = be32(&b, 12).unwrap_or(0);
            mv_duration = be32(&b, 16).unwrap_or(0) as u64;
            if let Some(d) = mac_date(be32(&b, 4).unwrap_or(0) as u64) { rep.general().add("Encoded date", d); }
        }
    }
    let mut seconds = if mv_scale > 0 { mv_duration as f64 / mv_scale as f64 } else { 0.0 };
    if let Some(mvex) = first(&mk, b"mvex") {
        let mex = children(file, mvex.data, mvex.end);
        if let Some(mehd) = first(&mex, b"mehd") {
            let b = payload(file, mehd, 16);
            let d = if b.first() == Some(&1) { be64(&b, 4).unwrap_or(0) } else { be32(&b, 4).unwrap_or(0) as u64 };
            if seconds == 0.0 && mv_scale > 0 { seconds = d as f64 / mv_scale as f64; }
        }
    }

    // Tags: moov/udta/meta/ilst
    let mut tags = Section::new("Metadata");
    if let Some(udta) = first(&mk, b"udta") {
        let uk = children(file, udta.data, udta.end);
        if let Some(meta) = first(&uk, b"meta") {
            // ISO meta is a full box (4 bytes of version/flags); QuickTime's is not.
            let probe = read_at(file, meta.data, 8).unwrap_or_default();
            let start = if probe.get(4..8) == Some(b"hdlr") { meta.data } else { meta.data + 4 };
            let mc = children(file, start, meta.end);
            if let Some(ilst) = first(&mc, b"ilst") {
                ilst_tags(file, ilst, &mut tags);
            }
        }
    }

    let mut tracks = Vec::new();
    for trak in mk.iter().filter(|b| &b.typ == b"trak") {
        if let Some(t) = parse_track(file, trak) {
            tracks.push(t);
        }
    }

    let total_bits = (size as f64) * 8.0;
    if seconds > 0.0 {
        rep.general().add("Duration", duration(seconds));
        rep.general().add("Overall bit rate", bitrate(total_bits / seconds));
    }
    let counts = |k: &str| tracks.iter().filter(|t| t.kind == k).count();
    rep.general().add("Track count", format!("{} video, {} audio, {} text/other", counts("vide"), counts("soun"), tracks.len() - counts("vide") - counts("soun")));
    if let Some(v) = tracks.iter().find(|t| t.kind == "vide") {
        if let Some(fps) = v.fps { rep.general().add("Frame rate", format!("{fps:.3} FPS")); }
    }

    let (mut vi, mut ai, mut oi) = (0, 0, 0);
    for t in tracks {
        let secs = if t.timescale > 0 { t.duration as f64 / t.timescale as f64 } else { seconds };
        let title = match t.kind.as_str() {
            "vide" => { vi += 1; if vi > 1 { format!("Video #{vi}") } else { "Video".to_string() } }
            "soun" => { ai += 1; format!("Audio #{ai}") }
            "text" | "sbtl" | "subt" | "clcp" => { oi += 1; format!("Text #{oi}") }
            other => { oi += 1; format!("Other #{oi} ({})", other.trim()) }
        };
        let mut sec = Section::new(&title);
        sec.add("ID", t.id.to_string());
        for (k, v) in t.sec.fields.clone() {
            sec.add(&k, v);
        }
        if t.kind == "vide" {
            if t.width > 0.0 && t.height > 0.0 {
                sec.add("Display aspect ratio", aspect(t.width.round() as u32, t.height.round() as u32));
            }
            if let Some(fps) = t.fps { sec.add("Frame rate", format!("{fps:.3} FPS")); }
            if t.samples > 0 { sec.add("Frame count", t.samples.to_string()); }
            if t.rotation != 0 { sec.add("Rotation", format!("{}°", t.rotation)); }
        }
        if secs > 0.0 {
            sec.add("Duration", duration(secs));
            if t.sample_bytes > 0 {
                sec.add("Bit rate", bitrate(t.sample_bytes as f64 * 8.0 / secs));
                sec.add("Stream size", human_size(t.sample_bytes));
            }
        }
        sec.add("Language", t.lang.clone());
        sec.add("Title (handler)", t.handler_name.clone());
        if !t.enabled { sec.add("Enabled", "No"); }
        if let Some(c) = &t.created { sec.add("Encoded date", c.clone()); }
        rep.push(sec);
    }
    rep.push(tags);
    if let Some(w) = rep.sections.iter().find_map(|s| s.fields.iter().find(|(k, _)| k == "Encoded with").map(|(_, v)| v.clone())) {
        rep.general().add("Writing application", w);
    }
    rep.needs_platform = true; // the platform can add decoder availability and HDR flags
    let _ = ext;
}

fn image(file: &mut File, top: &[BoxHdr], major: &str, brands: &[String], rep: &mut Report) {
    let avif = major.starts_with("avi") || brands.iter().any(|b| b == "avif" || b == "avis");
    let mut img = Section::new("Image");
    let name = if avif { "AVIF" } else { "HEIF / HEIC" };
    img.add("Format", name);
    img.add("Format profile", major.trim().to_string());
    img.add("Compatible brands", brands.iter().map(|s| s.trim().to_string()).collect::<Vec<_>>().join(", "));

    let Some(meta) = first(top, b"meta") else {
        rep.general().set("Format", name);
        rep.sections.insert(1.min(rep.sections.len()), img);
        return;
    };
    let mc = children(file, meta.data + 4, meta.end);
    let mut exif_item = false;
    if let Some(iinf) = first(&mc, b"iinf") {
        let b = payload(file, iinf, 8);
        let n = if b.first() == Some(&0) { be16(&b, 4).unwrap_or(0) as u32 } else { be32(&b, 4).unwrap_or(0) };
        img.add("Items (images, thumbnails, metadata)", n.to_string());
        exif_item = true;
    }
    let _ = exif_item;

    let (mut best_w, mut best_h) = (0u32, 0u32);
    let mut depth_line: Option<String> = None;
    let mut profile_bytes: Vec<u8> = Vec::new();
    let mut colour = Section::new("HDR / color signalling");
    let mut codec_sec = Section::new("");

    if let Some(iprp) = first(&mc, b"iprp") {
        let pk = children(file, iprp.data, iprp.end);
        if let Some(ipco) = first(&pk, b"ipco") {
            for p in children(file, ipco.data, ipco.end) {
                let b = payload(file, &p, 4096);
                match &p.typ {
                    b"ispe" if b.len() >= 12 => {
                        let (w, h) = (be32(&b, 4).unwrap_or(0), be32(&b, 8).unwrap_or(0));
                        if (w as u64) * (h as u64) > (best_w as u64) * (best_h as u64) { best_w = w; best_h = h; }
                    }
                    b"pixi" if b.len() >= 5 => {
                        let n = b[4] as usize;
                        let bits: Vec<String> = b.get(5..5 + n).unwrap_or(&[]).iter().map(|v| v.to_string()).collect();
                        if depth_line.is_none() && !bits.is_empty() {
                            let same = bits.iter().all(|x| x == &bits[0]);
                            depth_line = Some(if same { format!("{} bits per channel ({} channels)", bits[0], n) } else { format!("{} bits", bits.join(" + ")) });
                        }
                    }
                    b"colr" if b.starts_with(b"nclx") && b.len() >= 11 => {
                        color::add_colour(&mut colour, be16(&b, 4).unwrap_or(0) as u32, be16(&b, 6).unwrap_or(0) as u32, be16(&b, 8).unwrap_or(0) as u32, Some(b[10] & 0x80 != 0));
                    }
                    b"colr" if b.starts_with(b"prof") || b.starts_with(b"rICC") => profile_bytes = b[4..].to_vec(),
                    b"hvcC" => { hevc_details(&b, &mut codec_sec); codec_sec.add("Codec", "HEVC (H.265)"); }
                    b"av1C" => { av1_details(&b, &mut codec_sec); codec_sec.add("Codec", "AV1"); }
                    b"irot" if !b.is_empty() => img.add("Rotation", format!("{}°", (b[0] & 3) as u32 * 90)),
                    b"pasp" if b.len() >= 8 => img.add("Pixel aspect ratio", format!("{}:{}", be32(&b, 0).unwrap_or(1), be32(&b, 4).unwrap_or(1))),
                    _ => {}
                }
            }
        }
    }
    if best_w > 0 {
        img.add("Width", format!("{best_w} pixels"));
        img.add("Height", format!("{best_h} pixels"));
        img.add("Display aspect ratio", aspect(best_w, best_h));
    }
    for (k, v) in codec_sec.fields.iter() {
        if k == "Bit depth" {
            img.add("Bit depth", v.clone());
        } else {
            img.add(k, v.clone());
        }
    }
    if let Some(d) = depth_line {
        if !img.has("Bit depth") { img.add("Bit depth", d); } else { img.add("Bit depth (pixi)", d); }
    }
    img.add("Compression mode", "Lossy or lossless (codec dependent)");

    // EXIF inside an 'Exif' item: the first bytes of that item start with a 4-byte offset.
    let mut shown_profile = false;
    if !profile_bytes.is_empty() {
        if let Some(p) = icc::summary(&profile_bytes) {
            let mut c = Section::new("Color profile");
            c.add("Name", p.name);
            c.add("Class", p.class);
            c.add("Color space", p.space);
            c.add("ICC version", p.version);
            rep.push(c);
            shown_profile = true;
        }
    }
    rep.general().set("Format", name);
    rep.sections.insert(1.min(rep.sections.len()), img);
    rep.push(colour);
    if !shown_profile { /* nclx (if any) is the colour description */ }
    let _ = tiff::read;
}
